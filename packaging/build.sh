#!/bin/bash
set -euo pipefail
cd -P "$(dirname "$0")/.."

# Apply remapping to dependencies too, including paths with spaces.
if [[ -n ${CARGO_ENCODED_RUSTFLAGS:-} ]]; then
    flags=("$CARGO_ENCODED_RUSTFLAGS")
else
    read -r -a flags <<< "${RUSTFLAGS:-}"
fi
sysroot=$(rustc --print sysroot)
flags+=(
    "--remap-path-prefix=$HOME=~"
    "--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo"
    "--remap-path-prefix=$sysroot=rust"
    "--remap-path-prefix=$PWD=."
)
IFS=$'\x1f'
CARGO_ENCODED_RUSTFLAGS="${flags[*]}" cargo rustc --locked --release -p statwisp \
    --bin statwisp --target-dir target -- "$@"

if LC_ALL=C grep -aFq -e "$HOME/" -e "$PWD/" target/release/statwisp; then
    echo "The release binary contains a local build path" >&2
    exit 1
fi
