#!/bin/sh
# Runs the Linux loop-device e2e tests (apps/etcher-cli/tests/e2e_linux_flash.rs):
# real etcher flash/clone against a losetup-backed block device. Needs root
# and CAP_SYS_ADMIN (losetup, /dev/loop-control), so this container must run
# --privileged, unlike check.sh's.
set -eu
section() { printf '\n===== %s =====\n' "$1"; }

mkdir -p /w
tar -C /src --exclude=./target --exclude=./.claude --exclude='*/.claude' -cf - . | tar -C /w -xf -
cd /w
export CARGO_TERM_COLOR=never

section "toolchain"
rustc --version

section "losetup available"
losetup --version

# A privileged container's /dev is only populated once, at container start.
# `losetup --find` asks the *host* kernel for a free loop index, which on a
# host that already has loop devices in use (snaps on Ubuntu commonly hold
# loop0..loop20+) can be well past whatever nodes this container started
# with — lsblk still sees it (it reads the live /sys/block), but opening it
# fails with ENOENT because the device node itself was never created here.
section "ensure loop device nodes exist"
for i in $(seq 0 255); do [ -e "/dev/loop$i" ] || mknod -m 660 "/dev/loop$i" b 7 "$i"; done

section "build"
cargo build -q -p etcher-cli

# The pkexec exit-code mapping (apps/etcher-cli/src/elevate.rs) doesn't need
# the `gui` feature to compile or run — it's gated on `target_os = "linux"`
# only — so this doesn't need the GUI's own Linux system dependencies
# (X11/Wayland/GTK dev headers for eframe/rfd) just to check it; building
# `--features gui` for real on Linux is a separate, not-yet-done check.
section "unit tests (including the pkexec exit-code mapping, real processes, no polkit needed)"
cargo test -q -p etcher-cli --lib

section "e2e: loop-device flash and clone"
cargo test -q -p etcher-cli --test e2e_linux_flash -- --ignored --test-threads=1 --nocapture
