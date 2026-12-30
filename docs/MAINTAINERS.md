# Maintaining Etcher

This document is meant to serve as a guide for maintainers to perform common tasks.

## Releasing

Releases are automated end to end by [Flowzone][flowzone] (`.github/workflows/flowzone.yml`); there is no manual packaging or upload step in normal operation.

### How a release happens

1. **Versioning.** Every PR's commits must follow [COMMIT-GUIDELINES.md](COMMIT-GUIDELINES.md) (a `Change-Type: patch|minor|major` footer, or a `<type>:` subject prefix). `versionbot` reads these to bump `Cargo.toml`'s workspace version and append to `.versionbot/CHANGELOG.yml` automatically — there's nothing to do by hand here.
2. **Build and test on every PR.** `flowzone.yml` runs on `pull_request`/`pull_request_target`. Two independent things happen: Flowzone's own Rust project-type detection (triggered by the root `Cargo.toml`) cross-compiles and runs `cargo fmt`/`cargo clippy`/`cargo test` against several Linux targets via `cross` (useful for MSRV and Linux-arch coverage, but it never runs on a real macOS or Windows host, and can't run the CLI's own subprocess-spawning integration tests under its QEMU emulation); separately, `custom_test_matrix` runs `.github/actions/test` natively on each of the 3 OSes (`ubuntu-22.04`, `windows-2022`, `macos-latest-xlarge`) — the same fmt/clippy/test, but exercising the real `macos.rs`/`windows.rs`/`authopen.rs` code paths and the CLI integration tests properly.
3. **Publish on merge.** When a PR is merged, Flowzone checks out the versioned commit and runs `.github/actions/publish/action.yml` on each OS in the matrix, which:
   - builds `etcher` in release mode with the `gui` feature (so the one binary has the CLI, the terminal UI and the native GUI);
   - **Linux:** packages it as `.deb` (`cargo deb`) and `.rpm` (`cargo generate-rpm`) — an AppImage (`linuxdeploy`) used to be built here too, removed while it's in doubt whether linuxdeploy's output even works correctly for this binary; also stages the two legacy Raspberry Pi `usbboot` kernel images (`kernel.img`/`kernel7.img`) as release assets, since `crates/etcher-usbboot/src/fetch.rs` downloads them lazily from this project's own GitHub release rather than embedding them — bump both the pinned commit/SHA-256s there and in this step together if upstream's blobs ever change;
   - **Windows:** builds a `.msi` with `cargo wix`, then code-signs both `etcher.exe` and the `.msi` via DigiCert Signing Manager (`smctl`/`signtool`);
   - **macOS:** cross-builds both `aarch64-apple-darwin` and `x86_64-apple-darwin` on one runner, assembles `Etcher.app` by hand, codesigns and notarizes it (`codesign` + `xcrun notarytool` + `stapler`), then builds a Finder-background `.dmg` (`dmgbuild`, `assets/dmg/settings.py`) and codesigns/notarizes that too — Apple requires the distributed artifact itself to carry notarization, not just the `.app` inside it;
   - uploads everything, plus a `SHA256SUMS.*.txt` per platform, as a `gh-release-*` build artifact, which Flowzone collects into the GitHub release.
4. **WinGet.** `.github/workflows/winget.yml` fires on `release: released` and submits the `.msi` to the `Balena.Etcher` WinGet manifest automatically (`vedantmgoyal2009/winget-releaser`) — no manual `winget-pkgs` PR needed for a normal release.

### Before merging a release-worthy PR

- [Manually test](MANUAL-TESTING.md) anything the automated suite can't reasonably cover on your own machine — real drive writes, privilege escalation (`authopen`/`sudo`/`pkexec`/UAC), GUI rendering — on whichever OS you have available. CI's matrix covers build/lint/unit tests on all three OSes, not hardware-dependent behavior.
- If you can, pull down the artifacts Flowzone produces for the PR (same `gh-release-*` naming the merged build uses) and sanity-check the signed binary before it goes out, rather than only after release.

### Secrets this pipeline needs

All consumed via `fromJSON(inputs.secrets)` in `publish/action.yml`, managed through Flowzone/GitHub's org secrets — not something to set locally:

- Apple: `APPLE_SIGNING` (+ password), `XCODE_APP_LOADER_EMAIL`/`_PASSWORD`/`_TEAM_ID` (notarization).
- Windows/DigiCert: `SM_CLIENT_CERT_FILE_B64`/`_PASSWORD`, `SM_HOST`, `SM_API_KEY`, `SM_CODE_SIGNING_CERT_SHA1_HASH`.
- `WINGET_PAT` (winget.yml only).

### Dealing with a problematic release

If a release goes out with a serious regression:

1. Mark the GitHub release as a pre-release (or delete it outright) and, if a tag was pushed, consider deleting that too — this is the one place Etcher's distribution lives now; there is no separate S3 bucket, Bintray project or CDN to also clean up.
2. If it already reached WinGet, you'll need a follow-up PR against [`microsoft/winget-pkgs`](https://github.com/microsoft/winget-pkgs) to pull or supersede the manifest — `winget-releaser` only pushes forward on a new release, it doesn't revert one.
3. Ship the fix as a new patch release through the normal flow above rather than trying to amend the bad one in place.
4. Post a note on the [Etcher forum][balena-forum-etcher] either way, so users mid-download know what happened.

### Generating binaries locally (without pushing a release)

Useful for reproducing a packaging problem without waiting on CI:

```sh
# The binary itself (every front end)
cargo build --release -p etcher-cli --features gui

# Linux packages
cargo install cargo-deb cargo-generate-rpm --locked
cargo deb -p etcher-cli --no-build --no-strip
cargo generate-rpm -p apps/etcher-cli

# Windows installer (needs the WiX Toolset)
cargo install cargo-wix --locked
cargo wix -p etcher-cli --no-build --nocapture

# macOS .dmg (needs dmgbuild: python3 -m pip install dmgbuild)
dmgbuild -s assets/dmg/settings.py -D app=<path to Etcher.app> \
  -D icon=assets/icon.icns -D background=assets/dmg/background.png \
  "Etcher" Etcher.dmg
```

None of this signs or notarizes anything — that needs the real Apple/DigiCert credentials above, which only exist in CI. A locally built `.app`/`.msi` is fine for testing packaging layout, but macOS Gatekeeper and Windows SmartScreen will both flag an unsigned binary as untrusted.

[flowzone]: https://github.com/product-os/flowzone
[balena-forum-etcher]: https://forums.balena.io/c/etcher
