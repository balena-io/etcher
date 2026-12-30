# Etcher parity checklist

What Etcher (this tool) needs to match real balenaEtcher's own feature set
(the "Milestone 1: Etcher parity" project). Kept small on purpose; see
[`CLAUDE.md`](../CLAUDE.md) for the day-by-day narrative and
[`architecture.md`](architecture.md) for the full design and the
etcher-sdk-to-this-tool file mapping. Platform-by-platform test status
lives in [`README.md`](../README.md)'s "Platform support" table, not
repeated here.

| Feature | Status | Notes |
|---|---|---|
| Flash a local image to one or more drives | ✅ Done | CLI `--to A --to B`, terminal UI multi-select (Space), GUI's multi-select drive modal. Real USB-stick flash confirmed on macOS (CLI, TUI, GUI) |
| Flash from a URL, `etcher://` deep links | ✅ Done | All three front ends pipeline the download with the write (2026-12-12) instead of downloading fully first; the TUI/GUI also keep their "Downloading…" status (and, in the GUI, its Cancel button) visible until the download actually finishes or a flash starts. `etcher://` also unwraps balenaCloud's actual "Flash with Etcher" format — a percent-encoded JSON request descriptor (`{method, url, headers, data}`, a POST with a bearer-token header), not a bare `http(s)://` URL (found 2026-12-29 when a real balenaCloud link failed; the bare-URL case was the only one tested before) |
| Decompression: gzip, bzip2, xz, zip (incl. nested), zstd | ✅ Done | zstd is an addition, not in upstream balenaEtcher |
| DMG images | ❌ Missing | Explicitly refused (`UnsupportedFormat`), not parsed at all |
| bmap sparse writes | ✅ Done | Unit/integration-tested (skips unmapped ranges, still verifies); not yet proven against a real balenaOS `.bmap` image on physical media |
| Drive constraints (locked, too small, system drive, source drive, large-drive warning) | ✅ Done | Shared by CLI, terminal UI and the elevated helper |
| Post-flash verification (checksum re-read) | ✅ Done | xxh3, same seed as etcher-sdk |
| Clone a drive to a file (or another drive) | 🚧 Partial | `etcher clone --from <dev> --to <dev\|file>` (CLI) and "Clone drive" in the GUI (wired 2026-12-11, reusing Etcher's own drive-picker screen for source/destination) both built; the terminal UI has no clone UI at all, just a mention in its tagline. macOS in-process path (CLI and GUI) run end to end against real `hdiutil`/loop virtual drives on macOS and Linux; the Linux/Windows elevated-helper path (clone-to-file streams the source back over a second connection so the helper never opens the destination file) is built and unit/IPC-tested only, never run for real |
| Raspberry Pi usbboot (compute modules) | ✅ Done | `etcher-usbboot` (protocol, drive-appearance heuristic, lazy per-device-type blobs fetched from this project's own releases) wired into `flash`/`clone --to`/`--from usbboot:<port>` and `drives list`'s `awaiting_usbboot`; proven on real CM4 hardware on macOS (2026-12-25), Windows (2026-12-25, see below) and Linux (2026-12-29, GUI, after fixing a missing udev rule — see `assets/linux/60-balena-etcher-usbboot.rules`) |
| Windows driverless-device detection (usbboot) | ✅ Done (see `docs/windows-usbboot-driver.md` for the threat model) | A bare Compute Module with no driver bound is invisible to `nusb` on Windows (no enabled `GUID_DEVINTERFACE_USB_DEVICE` interface until a driver starts it), so `etcher_usbboot::scan` also walks cfgmgr32's present-device list and derives the same port key from `LocationPaths`. Booting such a device from an explicit user action (`usbboot`/`flash`/`clone`, the GUI's "Boot" link — never `--auto-boot-usbboot`) relaunches `etcher install-usbboot-driver` elevated (one UAC prompt), which installs a WinUSB package covering every known Raspberry Pi boot-ROM product id, signed with balena's own release certificate (see `crates/etcher-usbboot/src/windows_driver.rs`), then boots. An earlier design (a single-use, per-machine self-signed certificate whose private key was deleted right after) was verified end-to-end on real CM4 hardware (2026-12-28). It was replaced with one that reuses balena's own release-signing certificate instead of minting one per machine (no certificate is added to any trust store at all); verified end-to-end on real CM4 hardware the next day (2026-12-29): one UAC prompt, no separate publisher-consent dialog, booted. `ERROR_ACCESS_DENIED` with a driver bound is a separate case: another program holding the device (NovaStar NovaLCT's `MarsServerProvider.exe`, confirmed with `handle.exe`) or security software (Malwarebytes, earlier); the error hint names both |
| Auto-update | ✅ Done | Background check (CLI/TUI/GUI) against GitHub Releases, opt-out via `ETCHER_DISABLE_UPDATE_CHECK` or the GUI's Settings toggle; downloads, checksum- and (on macOS) code-signing-verifies, then relaunches itself (AppImage, `.app`) or hands off to the platform installer (`.msi`); `.deb`/`.rpm` deliberately excluded (an elevated install from a user-writable temp path is a privilege-escalation surface) in favor of a plain link to the release page |
| OS registers this tool as the `etcher://` handler (double-click a link elsewhere) | ❌ Missing (deliberately, for now) | Argv/CLI-level parsing already works (`etcher flash etcher://...`); packaging itself is no longer the blocker (see below) — the `.app`/`.desktop`/WiX packaging built this session deliberately leaves out `CFBundleURLTypes`/`MimeType=x-scheme-handler`/WiX URL-protocol registration, since on macOS the scheme would arrive as an Apple Event that nothing in this binary handles yet (`winit`/`eframe` support unconfirmed) — registering the scheme with no real handler would mean the OS silently drops clicked links instead of just not claiming them |
| Localization (i18n) | ❌ Missing | English only |
| Packaging, signing, notarization | 🚧 Built, not yet run for real | Flowzone-based signed installers wired for all three platforms (`.github/actions/publish/action.yml`, `.github/workflows/flowzone.yml`): macOS `.app`/`.dmg` (codesigned, notarized, the Finder-background `.dmg` layout restored via `dmgbuild`, cross-compiling both architectures from one runner), Windows `.msi` (WiX, `apps/etcher-cli/wix/`, plus a `winget.yml` manifest), Linux `.deb`/`.rpm` (an AppImage used to be built too, removed while it's in doubt whether linuxdeploy's output even works correctly for this binary). Never actually triggered: this work hasn't been pushed to a remote yet (10 commits ahead of `origin/master`), same reason `.github/workflows/ci.yml` has never run either |
| Native GUI matching real Etcher's visual design | 🚧 Partial | All three steps repainted against real v2.1.12 assets (colors, real Etcher/FontAwesome icon and logo SVGs, real Funnel fonts, exact spacing/margins from source) and pixel-checked against real side-by-side screenshots (2026-12-08), including the running/Done/Failed two-pane screens; flashing *and* cloning wired and confirmed on a real/virtual drive on macOS; Linux/Windows elevation (`pkexec`/UAC dialog) built for both, not yet run for real; URL downloads pipeline with the write and keep their own progress/Cancel UI visible until finished (2026-12-12) |
| Terminal UI (not a real-Etcher feature; replaces the dropped Tauri/React desktop app) | ✅ Done | Real flash confirmed from a real terminal on macOS; no clone UI (CLI and GUI only) |
| Scriptable CLI (not a real-Etcher feature; built for agents and CI) | ✅ Done | Full command surface, `--json` NDJSON contract, stable exit codes |

## Where this leaves the milestone

The functional core (flash, verify, every compression format but DMG, drive
safety checks, URL sources — all three now pipelined — usbboot, and clone)
is done, and proven on real hardware on macOS for everything except clone
(clone proven against virtual drives only — `hdiutil` on macOS, loop
devices on Linux, not yet a real USB stick or SD card on any platform).
usbboot is now proven on real CM4 hardware on all three platforms (see the
table above). Packaging is wired for all three platforms and has been
pushed and run through CI since; what's left to call "Etcher parity"
actually finished is mostly
wiring the `etcher://` OS handler (blocked on confirming `winit`/`eframe`'s
Apple Event support, not on packaging anymore) and i18n. None of the
missing items block using it today from a terminal or a script; they block
it looking and installing like a finished consumer app.
