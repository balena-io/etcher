# Manual Testing

A script of manual tests for behavior that's hardware-dependent, interactive, or otherwise impractical to fully automate — real drives, privilege prompts, GUI rendering. Automated coverage already exists elsewhere and isn't duplicated here: `cargo test` (format/constraint/pipeline unit and integration tests, snapshot tests of the `--json` NDJSON contract), the loop-device/`hdiutil` e2e tests (`apps/etcher-cli/tests/e2e_*.rs`), and the GUI's own headless layout tests plus `egui_kittest` pixel-diff snapshots (`apps/etcher-cli/src/gui/{snapshot,pixel}_tests.rs`, see `scripts/update-gui-snapshots.sh`). There is no Spectron (or equivalent) end-to-end UI test harness for any of the three front ends, so interactive flows below do need a real run.

There are three front ends over the same library crates — the CLI, the terminal UI, and the native GUI — with meaningfully different interaction models, so most sections below call out which front end(s) they apply to.

## Source selection

- [ ] Flash an uncompressed image
- [ ] Flash a gzip, bzip2, xz, and zstd image
- [ ] Flash a zip image, including one nested inside another compressed format
- [ ] Flash a zip archive containing more than one file; expect Etcher to pick the largest entry automatically (there's no "choose which image" dialog)
- [ ] Attempt to flash a DMG image; expect it to be refused outright (`UnsupportedFormat`), not silently misread
- [ ] Flash an image whose size is not a multiple of 512 bytes, compressed and uncompressed
- [ ] Flash an archive image containing a `.meta/image.bmap` (sparse write) and one containing a `.meta/manifest.json` (recommended drive size)
- [ ] Flash a balenaOS image and confirm `image inspect`/the UI shows its device type and version, read from the boot partition
- [ ] (CLI, terminal UI) Select/pass a path that doesn't exist or isn't readable; expect a clear error, not a panic
- [ ] (CLI, terminal UI, GUI) Flash from an `http(s)://` URL; on all three front ends, confirm the write starts before the whole download has finished (pipelined), by watching the destination file/drive grow while the download is still in progress; confirm Cancel still works while the download itself is in progress, not just once a flash has started
- [ ] Flash an `etcher://` deep link from the CLI (`etcher flash etcher://https://...`)
- [ ] (GUI) Register the `etcher://` protocol (macOS `Info.plist` `CFBundleURLTypes`, the Windows installer's registry key, or Linux's `x-scheme-handler/etcher` `.desktop` entry — whichever the build targets) and open an `etcher://https://...` link from a browser or another app; confirm the GUI launches and shows the "Continue?" confirmation dialog with the exact method and URL before fetching anything, and that Cancel leaves it unfetched

## Drive selection

- [ ] (terminal UI, GUI) Open the drive picker with zero, one, and several candidate drives attached
- [ ] (terminal UI) Multi-select several drives with Space, then confirm with Enter; confirm Enter alone (nothing checked) falls back to "just the highlighted row"
- [ ] (GUI) Multi-select several drives in the drive modal
- [ ] Insert a locked (write-protected) drive and expect the "Locked" status to refuse it
- [ ] Select a drive smaller than the image ("Too small") and one smaller than the image's recommended size but still big enough ("Not recommended" warning, not a refusal)
- [ ] Select a drive the image file itself lives on ("Source drive"), and confirm it's refused
- [ ] Select an unusually large (> 128 GB) drive and confirm the "Large drive" warning appears but doesn't block the flash
- [ ] Select a drive that looks like a system/internal drive; confirm it's shown in the list (with its "System drive" badge) but cannot be selected, in the GUI drive picker, the TUI drive picker, and `etcher drives list --all`. There is no override, in the UI or on the CLI: it is refused unconditionally, the same as a locked or too-small drive.

## Flashing process

- [ ] Unplug the destination drive mid-flash or mid-verify; expect a clear per-destination failure, and (with several destinations) confirm the others keep writing
- [ ] (CLI) Omit `--yes` for a destructive flash/clone; expect a refusal naming the destination, not a silent no-op
- [ ] (CLI) Run with `--no-verify` and confirm no read-back/checksum step happens
- [ ] Flash to several destinations at once and confirm one destination's failure doesn't stop the others
- [ ] Flash a bmap-carrying image and confirm progress still reaches 100% even though unmapped ranges are skipped

## Privilege / elevation

Behavior differs per OS — see `docs/architecture.md`'s privilege-model section for the design.

- [ ] **macOS:** flash as a non-root user; confirm the `authopen`/Touch ID (or password) prompt appears, and cancelling it surfaces a clear "cancelled" error rather than a generic failure
- [ ] **Linux (terminal UI/CLI):** confirm `sudo` prompts in the same terminal; reject it and confirm a clean cancellation
- [ ] **Linux (GUI):** confirm `pkexec`'s graphical prompt appears; test with no polkit authentication agent running and confirm the error names that as the likely cause, rather than a bare exit code
- [ ] **Windows:** confirm the UAC prompt appears (terminal UI and CLI); reject it and confirm a clean cancellation
- [ ] Already running as root/Administrator: confirm no prompt appears at all, on every OS

## Clone

- [ ] Clone a real drive to a file, and a real drive to another drive
- [ ] Attempt to clone a drive to itself (`--from` and `--to` the same device); expect a refusal
- [ ] Attempt to clone a drive to a file that lives on that same drive's own mounted filesystem; expect a refusal

## Raspberry Pi usbboot

- [ ] Attach a Compute Module (CM1/CM3 generation, and separately a CM4) in USB boot-loader mode; confirm it's detected and brought up as an ordinary drive
- [ ] On a machine with no cached copy of the legacy `kernel.img`/`kernel7.img` yet, boot a CM1/CM3-generation device and confirm the lazy fetch happens (network required the first time only — check it isn't re-downloaded on a second run)
- [ ] Attach a CM5-generation device; confirm it's detected but refused with a clear "unsupported" error, not a hang or a crash

## Auto-update

- [ ] (CLI) `etcher update` with a newer release published; confirm it's detected, and that `--yes` installs and verifies the downloaded asset against its published `SHA256SUMS` line before applying it
- [ ] (terminal UI, GUI) Confirm the update notice appears when a newer release exists, and that it's just a notice — nothing downloads or installs without explicit action
- [ ] Set `ETCHER_DISABLE_UPDATE_CHECK` and confirm no check happens on any front end
- [ ] (GUI only) Toggle "Automatically check for updates" off in the Settings panel and confirm it's actually persisted across a restart; the terminal UI has no equivalent toggle, only the env var

## Terminal UI specifics

- [ ] Open bare `etcher` in a real terminal; confirm it opens the terminal UI, not the GUI or a usage error
- [ ] Run `etcher` or `etcher tui` with no TTY on stdin/stdout, or with `--json`; confirm a clean precondition error, not a ratatui panic
- [ ] Close the terminal (not the app) mid-flash; confirm the elevated helper doesn't linger as an orphaned process
- [ ] Ctrl-C the terminal UI while idle and while flashing; confirm it exits cleanly in both cases

## GUI specifics

- [ ] Launch by double-clicking the packaged app (macOS `.app`, Linux `.desktop`, Windows shortcut) with no terminal attached at all; confirm it opens the GUI, not a hang
- [ ] On Linux, launch with no `DISPLAY`/`WAYLAND_DISPLAY` set (e.g. over a bare SSH session); confirm it fails fast with a clear message within a few seconds, not an indefinite hang
- [ ] Open the Settings panel (gear icon); confirm the two cosmetic toggles ("Anonymously report errors", the always-on trim toggle) do nothing functionally, while "Automatically check for updates" is real and persists
- [ ] Attempt to change the image or drive selection while a flash is in progress
- [ ] Flash consecutive images without restarting the app
- [ ] Remove the selected drive right before confirming the flash
