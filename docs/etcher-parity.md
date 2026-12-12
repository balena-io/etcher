# Etcher parity checklist

What Carver needs to match balenaEtcher's own feature set (the "Milestone 1:
Etcher parity" project — not migration, which is a separate, later Carver
capability). Kept small on purpose; see [`CLAUDE.md`](../CLAUDE.md) for the
day-by-day narrative and [`architecture.md`](architecture.md) for the full
design and the etcher-sdk-to-Carver file mapping. Platform-by-platform test
status lives in [`README.md`](../README.md)'s "Platform support" table, not
repeated here.

| Feature | Status | Notes |
|---|---|---|
| Flash a local image to one or more drives | ✅ Done | CLI `--to A --to B`, terminal UI multi-select (Space), GUI's multi-select drive modal. Real USB-stick flash confirmed on macOS (CLI, TUI, GUI) |
| Flash from a URL, `etcher://` deep links | ✅ Done | Downloads first on all three front ends; the CLI additionally *pipelines* the download with the write (2026-12-07) instead of downloading fully first — TUI/GUI don't yet |
| Decompression: gzip, bzip2, xz, zip (incl. nested), zstd | ✅ Done | zstd is a Carver addition, not in upstream Etcher |
| DMG images | ❌ Missing | Explicitly refused (`UnsupportedFormat`), not parsed at all |
| bmap sparse writes | ✅ Done | Unit/integration-tested (skips unmapped ranges, still verifies); not yet proven against a real balenaOS `.bmap` image on physical media |
| Drive constraints (locked, too small, system drive, source drive, large-drive warning) | ✅ Done | Shared by CLI, terminal UI and the elevated helper |
| Post-flash verification (checksum re-read) | ✅ Done | xxh3, same seed as etcher-sdk |
| Clone a drive to a file | ❌ Missing | Not built |
| Raspberry Pi usbboot (compute modules) | ❌ Missing | Not built |
| Windows driverless-device detection (usbboot) | ❌ Missing | Not built |
| Auto-update | ❌ Missing | No update mechanism; moot until there's a packaged build to update |
| OS registers Carver as the `etcher://` handler (double-click a link elsewhere) | ❌ Missing | Argv/CLI-level parsing already works (`carver flash etcher://...`); registering as the system handler needs packaging (no `.app`/installer yet) and, on macOS, Apple Event handling that isn't confirmed |
| Localization (i18n) | ❌ Missing | English only |
| Packaging, signing, notarization | ❌ Missing | No `.app`/`.dmg`/`.msi`/`.deb`; CI has never run |
| Native GUI matching Etcher's visual design | 🚧 Partial | Steps 1–2 (image, drive select) real; flashing wired and confirmed on a real drive on macOS; Linux/Windows elevation unsolved; Done/Failed screens are placeholders, not Etcher's real two-pane layout |
| Terminal UI (not an Etcher feature; replaces the dropped Tauri/React desktop app) | ✅ Done | Real migration and real flash both confirmed from a real terminal on macOS |
| Scriptable CLI (not an Etcher feature; built for agents and CI) | ✅ Done | Full command surface, `--json` NDJSON contract, stable exit codes |

## Where this leaves the milestone

The functional core (flash, verify, every compression format but DMG, drive
safety checks, URL sources) is done and proven on real hardware on macOS.
What's left to call "Etcher parity" actually finished is almost entirely
**packaging and distribution** (signing, an installer, the `etcher://` OS
handler, an updater) plus the features upstream Etcher has that Carver
never built towards (clone, usbboot, i18n). None of the missing items block
using Carver today from a terminal or a script; they block it looking and
installing like a finished consumer app.
