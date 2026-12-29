param([switch]$TestInstall)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Join-Path $PSScriptRoot '..')
$version = (cargo pkgid --locked -p statwisp).Split('#')[-1]
$repository = if ($env:STATWISP_UPDATE_REPOSITORY) { $env:STATWISP_UPDATE_REPOSITORY } else { 'disabled' }
$publicKey = if ($env:STATWISP_UPDATE_PUBLIC_KEY) { $env:STATWISP_UPDATE_PUBLIC_KEY } else { 'disabled' }
$name = "StatWisp-$version-windows-x86_64"
$out = if ($env:STATWISP_DIST_DIR) {
    [IO.Path]::GetFullPath($env:STATWISP_DIST_DIR, $PWD.Path)
} else {
    Join-Path $PWD 'target/dist'
}
$thumbprint = $env:STATWISP_WINDOWS_SIGN_THUMBPRINT
$timestamp = $env:STATWISP_WINDOWS_TIMESTAMP_URL
if ($thumbprint -or $timestamp) {
    if ($thumbprint -notmatch '^[a-fA-F0-9]{40}$' -or $timestamp -notmatch '^https://[^\s]+$') {
        throw 'Specify a certificate thumbprint and an HTTPS timestamp URL to sign StatWisp'
    }
    $signTool = (Get-Command signtool.exe -CommandType Application -ErrorAction Stop).Source
}
$stage = [System.IO.Directory]::CreateTempSubdirectory("statwisp-")
$retainStage = $false

function Invoke-StatWispBuild {
    $previous = $env:CARGO_ENCODED_RUSTFLAGS
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
    $flags = @(
        if ($previous) { $previous } elseif ($env:RUSTFLAGS) { $env:RUSTFLAGS.Trim() -split ' +' }
        "--remap-path-prefix=$HOME=~"
        "--remap-path-prefix=$cargoHome=cargo"
        "--remap-path-prefix=$(rustc --print sysroot)=rust"
        "--remap-path-prefix=$($PWD.Path)=."
    )
    try {
        $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
        cargo build --release --locked --bin statwisp --target-dir target
    } finally {
        $env:CARGO_ENCODED_RUSTFLAGS = $previous
    }
    $bytes = [IO.File]::ReadAllBytes((Join-Path $PWD 'target/release/statwisp.exe'))
    $text = [Text.Encoding]::UTF8.GetString($bytes).Replace('/', '\')
    foreach ($path in $HOME, $PWD.Path) {
        if ($text.Contains("$path\", [StringComparison]::OrdinalIgnoreCase)) {
            throw 'The release binary contains a local build path'
        }
    }
}

function Invoke-CheckedProcess($File, $Arguments) {
    $process = Start-Process -FilePath $File -ArgumentList $Arguments -PassThru -Wait
    if ($process.ExitCode -ne 0) { throw "$File exited with $($process.ExitCode)" }
}

function Assert-StatWispSignature($File, [switch]$Sign) {
    if (!$thumbprint) { return }
    if ($Sign) {
        & $signTool sign /fd SHA256 /sha1 $thumbprint /tr $timestamp /td SHA256 $File
        if ($LASTEXITCODE -ne 0) { throw "Could not sign $File" }
    }
    & $signTool verify /pa /tw /all $File
    if ($LASTEXITCODE -ne 0 -or (Get-AuthenticodeSignature -LiteralPath $File).SignerCertificate.Thumbprint -ne $thumbprint) {
        throw "Unexpected signer or missing timestamp for $File"
    }
}

function Test-StatWisp($File) {
    Assert-StatWispSignature $File
    Invoke-CheckedProcess $File '--help'
    $checks = @{ '--version' = "StatWisp $version"; '--update-source' = $repository; '--update-public-key' = $publicKey }
    foreach ($check in $checks.GetEnumerator()) {
        $probe = [Diagnostics.ProcessStartInfo]::new($File, $check.Key)
        $probe.UseShellExecute = $false
        $probe.RedirectStandardOutput = $true
        $process = [Diagnostics.Process]::Start($probe)
        $output = $process.StandardOutput.ReadToEndAsync()
        if (!$process.WaitForExit(15000)) {
            $process.Kill()
            $process.WaitForExit()
            throw "Timed out checking $($check.Key)"
        }
        $actual = $output.Result.TrimEnd()
        if ($process.ExitCode -ne 0 -or $actual -cne $check.Value) {
            throw "Unexpected $($check.Key) from $File, got '$actual'"
        }
    }
}

function Test-StatWispUpgrade($Directory, $Payload, $ParentId, [switch]$Portable) {
    $update = Join-Path $stage 'statwisp-update'
    New-Item -ItemType Directory -Path $update | Out-Null
    Copy-Item -LiteralPath $Payload -Destination "$update/new.exe"
    $helper = [Diagnostics.ProcessStartInfo]::new("$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe")
    $helper.UseShellExecute = $false
    foreach ($arg in '-NoProfile', '-NonInteractive', '-Command', (Get-Content -Raw 'crates/statwisp/src/updater/install.ps1')) {
        $helper.ArgumentList.Add($arg)
    }
    $helper.Environment['SW_PARENT'] = [string]$ParentId
    $helper.Environment['SW_TARGET'] = Join-Path $Directory 'statwisp.exe'
    $helper.Environment['SW_PAYLOAD'] = Join-Path $update 'new.exe'
    $helper.Environment['SW_PAYLOAD_SHA256'] = (Get-FileHash -LiteralPath $Payload -Algorithm SHA256).Hash
    $helper.Environment['SW_REPOSITORY'] = $repository
    $helper.Environment['SW_PUBLIC_KEY'] = $publicKey
    $helper.Environment['SW_CURRENT'] = '0.0.0'
    $helper.Environment['SW_VERSION'] = $version
    $helper.Environment['SW_PORTABLE'] = if ($Portable) { '1' } else { '0' }
    $helper.Environment['SW_CONFIG'] = '--version'
    $process = [Diagnostics.Process]::Start($helper)
    $process.WaitForExit()
    if ($process.ExitCode -ne 0 -or (Test-Path -LiteralPath $update)) {
        throw 'In-app update helper failed'
    }
    Test-StatWisp "$Directory/statwisp.exe"
}

try {
    Invoke-StatWispBuild
    New-Item -ItemType Directory -Force $out | Out-Null
    $stagedArchive = Join-Path $stage "$name.zip"
    $archive = Join-Path $out "$name.zip"
    $binary = Join-Path $stage 'statwisp.exe'
    Copy-Item -LiteralPath 'target/release/statwisp.exe' -Destination $binary
    Assert-StatWispSignature $binary -Sign
    $marker = Join-Path $stage 'statwisp.portable'
    Set-Content -LiteralPath $marker -Value 'StatWisp portable' -Encoding ascii
    Copy-Item -LiteralPath 'LICENSE' -Destination $stage.FullName
    cargo run --locked --release -p statwisp-archive --target-dir target -- zip $stage.FullName $stagedArchive
    if ($LASTEXITCODE -ne 0) { throw 'Portable ZIP creation failed' }
    Expand-Archive -LiteralPath $stagedArchive -DestinationPath (Join-Path $stage 'portable')
    foreach ($entry in 'statwisp.exe', 'LICENSE', 'statwisp.portable') {
        if ((Get-FileHash -LiteralPath "$stage/$entry").Hash -ne (Get-FileHash -LiteralPath "$stage/portable/$entry").Hash) {
            throw "ZIP content mismatch for $entry"
        }
    }
    Test-StatWisp "$stage/portable/statwisp.exe"

    $nsis = "$stage/nsis.zip"
    curl.exe -fsSL --retry 3 -o $nsis 'https://downloads.sourceforge.net/project/nsis/NSIS%203/3.13/nsis-3.13.zip'
    if ((Get-FileHash $nsis -Algorithm SHA256).Hash -ne 'ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8') {
        throw 'NSIS archive checksum mismatch'
    }
    Expand-Archive -Path $nsis -DestinationPath $stage
    $setup = Join-Path $out "$name-setup.exe"
    $defines = @("/DAppVersion=$version", "/DAppBinary=$binary", "/DSetupPath=$setup")
    if ($env:STATWISP_UPDATE_REPOSITORY) {
        $defines += "/DAppRepository=$env:STATWISP_UPDATE_REPOSITORY"
    }
    & "$stage/nsis-3.13/makensis.exe" /WX @defines 'packaging/windows.nsi'
    if ($LASTEXITCODE -ne 0) { throw 'Installer creation failed' }
    Assert-StatWispSignature $setup -Sign
    [IO.File]::Move($stagedArchive, $archive, $true)
    Get-Item $binary, $archive, $setup | Select-Object Name, Length
    if (!$TestInstall) { return }

    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\StatWisp_is1'
    $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'StatWisp.lnk'
    if ((Test-Path $key) -or (Test-Path $shortcut)) {
        throw 'Run installation checks under a user without an existing StatWisp installation.'
    }
    $retainStage = $true
    foreach ($file in 'statwisp.exe', 'LICENSE', 'Uninstall StatWisp.exe', 'unins000.exe', 'statwisp.portable') {
        $occupied = Join-Path $stage "Occupied $file"
        New-Item -ItemType Directory -Path $occupied | Out-Null
        $existing = Join-Path $occupied $file
        [IO.File]::WriteAllText($existing, 'Keep this file')
        $rejected = Start-Process -FilePath $setup -ArgumentList "/S /D=$occupied" -PassThru -Wait
        if ($rejected.ExitCode -eq 0 -or [IO.File]::ReadAllText($existing) -cne 'Keep this file' -or
            @(Get-ChildItem -LiteralPath $occupied -Force).Count -ne 1 -or (Test-Path $key) -or (Test-Path $shortcut)) {
            throw "Installer did not preserve an existing $file"
        }
    }
    $installed = Join-Path $stage ('StatWisp Test ' + [char]0x6D4B + [char]0x8BD5)
    Invoke-CheckedProcess $setup "/S /D=$installed"
    Test-StatWisp "$installed/statwisp.exe"
    $registered = Get-ItemProperty -LiteralPath $key
    if ($registered.InstallLocation -ne $installed -or $registered.DisplayVersion -cne $version) {
        throw 'Incorrect initial StatWisp registration'
    }

    $wrong = Join-Path $stage 'Wrong directory'
    $rejected = Start-Process -FilePath $setup -ArgumentList "/S /UPDATE /D=$wrong" -PassThru -Wait
    if ($rejected.ExitCode -eq 0 -or (Test-Path -LiteralPath $wrong)) {
        throw 'Installer accepted a mismatched update directory'
    }
    New-Item -ItemType Directory -Path $wrong | Out-Null
    Copy-Item -LiteralPath "$installed/Uninstall StatWisp.exe" -Destination $wrong
    $stale = Start-Process -FilePath "$wrong/Uninstall StatWisp.exe" -ArgumentList "/S _?=$wrong" -PassThru -Wait
    if ($stale.ExitCode -eq 0 -or (Get-ItemProperty -LiteralPath $key).InstallLocation -ne $installed -or
        !(Test-Path $shortcut)) {
        throw 'An obsolete uninstaller did not protect the registered installation'
    }

    Test-StatWispUpgrade "$stage/portable" $binary $rejected.Id -Portable
    Set-ItemProperty -LiteralPath $key -Name DisplayVersion -Value '0.0.0'
    Test-StatWispUpgrade $installed $setup $rejected.Id
    $registered = Get-ItemProperty -LiteralPath $key
    if ($registered.InstallLocation -ne $installed -or $registered.DisplayVersion -cne $version -or
        $registered.DisplayIcon -ne (Join-Path $installed 'statwisp.exe') -or !(Test-Path $shortcut)) {
        throw 'Missing or incorrect StatWisp registration after update'
    }
    Invoke-CheckedProcess "$installed/Uninstall StatWisp.exe" "/S _?=$installed"
    if ((Test-Path "$installed/statwisp.exe") -or (Test-Path $key) -or (Test-Path $shortcut)) {
        throw 'Uninstall left StatWisp files or registration behind'
    }
    $retainStage = $false
} finally {
    if ($retainStage) {
        Write-Warning "Installation checks failed. Test files are retained at $($stage.FullName). Check the registered installation and uninstall the test copy before removing this directory."
    } else {
        Remove-Item -LiteralPath $stage.FullName -Recurse -Force
    }
}
