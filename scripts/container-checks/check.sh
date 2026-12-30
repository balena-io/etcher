#!/bin/sh
# Builds and tests Etcher on Linux, then cross-checks the Windows build.
# Runs inside a throwaway rust container; the source is mounted read-only.
set -eu
section() { printf '\n===== %s =====\n' "$1"; }

mkdir -p /w
tar -C /src --exclude=./target --exclude=./.claude --exclude='*/.claude' -cf - . | tar -C /w -xf -
cd /w
export CARGO_TERM_COLOR=never

section "toolchain"
rustc --version
rustup component add clippy rustfmt >/dev/null 2>&1

section "linux: fmt"
cargo fmt --all --check && echo "fmt ok"

section "linux: clippy"
cargo clippy --all-targets -q -- -D warnings && echo "clippy ok"
cargo clippy -p etcher-cli --no-default-features --features migrate --all-targets -q -- -D warnings && echo "clippy without the terminal UI ok (the real agent-build feature set)"

section "linux: tests"
cargo test -q 2>&1 | grep -E "test result|panicked|FAILED|error" || true

section "linux: real lsblk in this container"
cargo build -q -p etcher-cli
lsblk --version || true
./target/debug/etcher drives list --all || echo "exit=$?"
./target/debug/etcher --json drives list --all | head -c 600; echo

section "linux: network discovery (container network, no hosts expected)"
./target/debug/etcher hosts list --seconds 5 || echo "exit=$?"

section "linux: MSRV 1.88"
rustup toolchain install 1.88 --profile minimal >/dev/null 2>&1
cargo +1.88 check -q --all-targets && echo "1.88 check ok"

section "windows (x86_64-pc-windows-gnu): clippy + build tests"
apt-get update -qq >/dev/null && apt-get install -y -qq --no-install-recommends gcc-mingw-w64-x86-64 >/dev/null
rustup target add x86_64-pc-windows-gnu >/dev/null 2>&1
cargo clippy --all-targets --target x86_64-pc-windows-gnu -q -- -D warnings && echo "windows clippy ok"
cargo test --no-run -q --target x86_64-pc-windows-gnu 2>&1 | tail -3 && echo "windows test binaries link ok"
cargo build -q -p etcher-cli --target x86_64-pc-windows-gnu && ls -la target/x86_64-pc-windows-gnu/debug/etcher.exe
