# Contributing Guide

Thanks for your interest in contributing to this project! This document aims to serve as a friendly guide for making your first contribution.

## High-level Etcher overview

Make sure you check out [`architecture.md`][ARCHITECTURE], which explains how all the pieces fit together.

## Developing

### Prerequisites

#### Common

- [Rust](https://rustup.rs), installed via `rustup` (stable; the workspace's minimum supported version is 1.95, pinned in `Cargo.toml`'s `rust-version` — higher than the language itself needs, because the `gui` feature's own dependencies (egui/eframe) require it)
- The `clippy` and `rustfmt` components: `rustup component add clippy rustfmt`

Everything else — decompression, checksums, USB device access — is a pure-Rust or vendored-C dependency pulled in by Cargo; there's no separate system package to install for them (in particular, no `libusb`/`libudev` development package is needed, unlike the old Node/`libusb`-based tooling).

#### Windows

- The MSVC build tools (`link.exe`), via rustup's default `x86_64-pc-windows-msvc` toolchain — installing Rust from [rustup.rs](https://rustup.rs) offers to install these for you if they're missing.
- To build the `.msi` installer locally (not needed for ordinary development): the [WiX Toolset](https://wixtoolset.org) and `cargo install cargo-wix`.

#### macOS

- The Xcode Command Line Tools (`xcode-select --install`). A full Xcode install is not required.

#### Linux

- A C toolchain (`gcc`/`clang`) and `pkg-config` — usually already present, or installed with your distribution's "build essentials" group (e.g. `sudo apt install build-essential pkg-config`).
- To build with the `gui` feature (on by default): nothing extra at compile time — `winit`/`glutin` `dlopen` their windowing/GL libraries (X11, Wayland, GL/EGL) at runtime rather than linking them, so there's no `-dev` package to install just to build. You do need those libraries installed to actually _run_ a GUI build; see `apps/etcher-cli/Cargo.toml`'s packaging metadata for the exact runtime package list (`libgl1`, `libegl1`, `libxkbcommon0`, `libx11-6`, `libxcursor1`, `libxrandr2`, `libxi6`, `libwayland-client0`, plus `util-linux` for drive listing and `policykit-1` for `pkexec`).

### Cloning the project

```sh
git clone https://github.com/balena-io/etcher
cd etcher
```

### Running the application

```sh
# The CLI: flash or clone a drive
cargo run -- flash <image> --to <device>
cargo run -- clone --from <device> --to <file>

# The interactive terminal UI (opens by default when etcher is run with no
# subcommand in a real terminal)
cargo run

# The native GUI, replicating Etcher's look
cargo run --features gui -- gui
```

A release build of the full binary (every front end) is:

```sh
cargo build --release
```

## Testing

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Given the nature of this application, not everything can be unit or integration tested from a developer's own machine. In particular:

- Writing to a real raw disk or USB stick.
- Platform-specific privilege escalation (`authopen` on macOS, `sudo`/`pkexec` on Linux, UAC on Windows).
- GUI visual regressions that need a real GPU to render and diff (`scripts/update-gui-snapshots.sh` regenerates those snapshots; run it from a real desktop, and review every `.new.png` against a real Etcher screenshot before accepting it).

`scripts/container-checks/` runs fmt, clippy (with and without the terminal UI), the test suite, and a Windows cross-build/clippy check inside a throwaway `rust:1-bookworm` Docker container, without needing a Linux or Windows machine — see that folder's `README.md`. `e2e.sh` in the same folder additionally flashes and clones a real (loop-device-backed) drive, and needs `--privileged`.

We encourage contributors to exercise the application on as many real operating systems as they can before sending a pull request, especially anything touching drive access or privilege escalation.

_The test suite and clippy/fmt checks run automatically on pull requests via Flowzone._

We make use of [EditorConfig] to communicate indentation, line endings and other text editing defaults. We encourage you to install the relevant plugin in your text editor of choice to avoid having to fix any issues during the review process.

## Updating a dependency

- Update the version in the relevant crate's `Cargo.toml` (or `[workspace.dependencies]` in the root `Cargo.toml` for a shared one).
- Run `cargo update -p <crate>` (or `cargo update` for everything) and commit the resulting `Cargo.lock` alongside the `Cargo.toml` change.

## Commit Guidelines

See [COMMIT-GUIDELINES.md][COMMIT-GUIDELINES] for a thorough guide on how to write commit messages.

## Sending a pull request

When sending a pull request, consider the following guidelines:

- Write a concise commit message explaining your changes.

- If applies, write more descriptive information in the commit body.

- Mention the operating systems with the corresponding versions in which you tested your changes.

- If your change affects the visuals of the application, consider attaching a screenshot, and regenerate the GUI's pixel snapshots if it's a GUI change.

- Refer to the issue/s your pull request fixes, so they're closed automatically when your pull request is merged.

- Write a descriptive pull request title.

- Squash commits when possible, for example, when committing review changes.

Before your pull request can be merged, the following conditions must hold:

- `cargo fmt --all --check` and `cargo clippy --all-targets -- -D warnings` pass with no warnings.

- `cargo test` passes.

- The coding style aligns with the project's convention.

- Your changes are confirmed to be working in recent versions of the operating systems we support.

Don't hesitate to get in touch if you have any questions or need any help!

[ARCHITECTURE]: architecture.md
[COMMIT-GUIDELINES]: COMMIT-GUIDELINES.md
[EditorConfig]: http://editorconfig.org
