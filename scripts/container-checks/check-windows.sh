#!/bin/sh
# Windows cross-check only: clippy for every crate, with and without the
# terminal UI, and with the GUI alone (no tui, no migrate — the lean,
# flash-only build) — the combination that exercises the shared
# elevate/flash_client modules' Windows UAC path without the terminal UI's
# own code pulling windows-sys in too.
set -eu
mkdir -p /w
tar -C /src --exclude=./target --exclude=./.claude --exclude='*/.claude' -cf - . | tar -C /w -xf -
cd /w
export CARGO_TERM_COLOR=never
apt-get update -qq >/dev/null
apt-get install -y -qq --no-install-recommends gcc-mingw-w64-x86-64 >/dev/null
rustup component add clippy >/dev/null 2>&1
rustup target add x86_64-pc-windows-gnu >/dev/null 2>&1
echo "===== windows clippy ====="
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -q -- -D warnings && echo "windows clippy ok"
cargo clippy -p etcher-cli --no-default-features --features migrate --all-targets --target x86_64-pc-windows-gnu -q -- -D warnings && echo "windows clippy without the terminal UI ok (the real agent-build feature set)"
cargo clippy -p etcher-cli --no-default-features --features gui --all-targets --target x86_64-pc-windows-gnu -q -- -D warnings && echo "windows clippy with the GUI alone (no terminal UI, no migrate) ok"
echo "===== done ====="
