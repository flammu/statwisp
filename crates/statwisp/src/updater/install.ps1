$ErrorActionPreference = 'Stop'
$target = [IO.Path]::GetFullPath($env:SW_TARGET)
$directory = [IO.Path]::GetDirectoryName($target)
$marker = [IO.Path]::Combine($directory, 'statwisp.portable')
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\StatWisp_is1'
$portable = $env:SW_PORTABLE -eq '1'
$payload = $env:SW_PAYLOAD
$stage = [IO.Path]::GetDirectoryName($payload)
if ([IO.Path]::GetFileName($stage) -notlike 'statwisp-*' -or $directory -eq $stage) {
    throw 'Invalid staging directory'
}
$backup = [IO.Path]::Combine($stage, 'previous.exe')
$start = [Diagnostics.ProcessStartInfo]::new($target)
$start.UseShellExecute = $false
if ($env:SW_CONFIG) { $start.Arguments = [string][char]34 + $env:SW_CONFIG + [char]34 }

function Assert-StatWispRegistration($ExpectedVersion) {
    $record = Get-ItemProperty -LiteralPath $key
    if ($record.DisplayName -cne 'StatWisp' -or $record.DisplayVersion -cne $ExpectedVersion -or
        !$record.InstallLocation -or ![IO.Path]::IsPathRooted($record.InstallLocation) -or
        [IO.Path]::GetFullPath([IO.Path]::Combine($record.InstallLocation, 'statwisp.exe')) -ne $target -or
        [IO.File]::Exists($marker)) {
        throw 'The registered installation does not match the update target'
    }
}

function Get-StatWispOutput($Argument) {
    $probe = [Diagnostics.ProcessStartInfo]::new($target, $Argument)
    $probe.UseShellExecute = $false
    $probe.RedirectStandardOutput = $true
    $check = [Diagnostics.Process]::Start($probe)
    $output = $check.StandardOutput.ReadToEndAsync()
    if (!$check.WaitForExit(15000)) {
        $check.Kill()
        $check.WaitForExit()
        throw "Timed out checking $Argument"
    }
    if ($check.ExitCode -ne 0) { throw "Cannot check $Argument" }
    return $output.Result.Trim()
}

function Get-StatWispHash($Path) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $stream = [IO.File]::OpenRead($Path)
        try { return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '') }
        finally { $stream.Dispose() }
    } finally {
        $sha.Dispose()
    }
}

$canRestore = $false
$parentExited = $false
try {
    $parent = Get-Process -Id $env:SW_PARENT -ErrorAction SilentlyContinue
    if ($parent -and !$parent.WaitForExit(30000)) { throw 'StatWisp is still running' }
    $parentExited = $true
    if ($portable) {
        if (![IO.File]::Exists($marker) -or
            [IO.File]::Exists([IO.Path]::Combine($directory, 'Uninstall StatWisp.exe')) -or
            [IO.File]::Exists([IO.Path]::Combine($directory, 'unins000.exe'))) {
            throw 'Cannot confirm a portable installation'
        }
    } else {
        Assert-StatWispRegistration $env:SW_CURRENT
    }
    if ((Get-StatWispHash $payload) -ne $env:SW_PAYLOAD_SHA256) {
        throw 'Update payload changed after verification'
    }
    [IO.File]::Open($target, 'Open', 'ReadWrite', 'None').Dispose()
    [IO.File]::Copy($target, $backup)
    $canRestore = $true
    if ($portable) {
        [IO.File]::Copy($payload, $target, $true)
    } else {
        # NSIS consumes the unquoted remainder of the command line after /D=.
        $arguments = '/S /UPDATE /D=' + $directory
        $setup = Start-Process -FilePath $payload -ArgumentList $arguments -PassThru -Wait
        if ($setup.ExitCode -ne 0) { throw 'Installer failed' }
        Assert-StatWispRegistration $env:SW_VERSION
    }
    if ((Get-StatWispOutput '--version') -cne ('StatWisp ' + $env:SW_VERSION) -or
        (Get-StatWispOutput '--update-source') -ne $env:SW_REPOSITORY -or
        (Get-StatWispOutput '--update-public-key') -cne $env:SW_PUBLIC_KEY) {
        throw 'Unexpected installed version, update source or public key'
    }
    $updated = [Diagnostics.Process]::Start($start)
    if ($updated.WaitForExit(5000) -and $updated.ExitCode -ne 0) {
        throw 'The updated application failed during startup'
    }
    $canRestore = $false
} catch {
    $message = 'StatWisp update failed. Please retry or download the release manually.'
    if ($canRestore) {
        try {
            [IO.File]::Copy($backup, $target, $true)
            $canRestore = $false
        } catch {
            $message = "StatWisp could not restore the previous executable. Backup: $backup"
        }
        if (!$portable -and !$canRestore) {
            try {
                Assert-StatWispRegistration $env:SW_VERSION
                Set-ItemProperty -LiteralPath $key -Name DisplayVersion -Value $env:SW_CURRENT
            } catch {
                Write-Warning 'Could not confirm the updated registration for rollback'
            }
        }
    }
    if ($parentExited -and !$canRestore) {
        try { [Diagnostics.Process]::Start($start) | Out-Null }
        catch { $message = "StatWisp could not restart. Check the installation at $target" }
    }
    (New-Object -ComObject WScript.Shell).Popup($message, 30, 'StatWisp', 16)
    exit 1
} finally {
    if (!$canRestore) {
        Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
    }
}
