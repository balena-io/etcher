# Etcher in Rust: architecture

## Scope

This is a Rust rewrite of [balenaEtcher](https://github.com/balena-io/etcher): a tool that flashes OS images to drives, and clones drives back to image files. It replaces the Electron + TypeScript app (core logic in `etcher-sdk`) with one Rust workspace and no Node runtime.

What it does:

- flash a local file or a URL (including `etcher://` deep links) to one or more drives, with decompression, partition-aware sparse (bmap) writes, and post-write verification;
- clone a drive to a file or another drive;
- bring a Raspberry Pi Compute Module up from USB boot mode as an ordinary drive (`usbboot`);
- check for and install updates;
- present all of that through three front ends over the same library crates: one-line commands for scripts and agents, an interactive terminal UI, and a native desktop GUI that keeps Etcher's look.

---

## Workspace layout

```
etcher/
├── Cargo.toml                 # [workspace], shared deps/profiles, edition 2024
├── NOTICE                     # attribution: etcher, etcher-sdk
├── crates/
│   ├── etcher-core/           # protocol: Event/Request, FlashProgress, Stage, errors, cancellation, IPC framing
│   ├── etcher-image/          # sources & formats: file, http(s), growing (pipelined) download; gz/bz2/xz/zstd/zip (incl. nested); bmap; .meta manifest; partition tables; balenaOS boot-partition reader
│   ├── etcher-drives/         # per-OS drive enumeration, unmount/lock, raw open (direct I/O), constraints, macOS authopen
│   ├── etcher-flash/          # write pipeline: fan-out to N destinations, aligned I/O, retries, verify, sparse writes, clone source
│   └── etcher-usbboot/        # rusb/nusb port of rpiboot for Raspberry Pi Compute Modules
├── apps/
│   └── etcher-cli/            # bin `etcher` — clap commands; hidden `helper` role; tui/ and gui/ front ends; update/
└── tests/fixtures/            # ported from etcher-sdk/tests/data
```

**Dependency rules:**

- `etcher-core` has no dependency on the other crates.
- `etcher-cli` (including its terminal UI and GUI) depends on the library crates. Library crates never depend on the app.
- `tui`, `gui` and `usbboot` are all on by default, and all three can be dropped individually (or all at once with `--no-default-features`) for a leaner build — e.g. one that wants to stay free of the `nusb`/USB dependency, or of the GUI's windowing stack.

---

## Key design elements

### 1. One protocol for the CLI, the terminal UI, the GUI and the elevated helper (`etcher-core`)

- **Types:** `Request` (Flash, Cancel, …) and `Event` (Log, Progress, StageChanged, DestinationFailed, Done, Failed), both `serde` + `schemars`, tagged by `type`, camelCase fields.
- **Progress fields** match etcher-sdk's so the port is direct (`etcher-sdk/lib/multi-write.ts`, `createCompleteOnProgress`): `type: decompressing|flashing|verifying|finished`, `position`, `bytes`, `speed`, `averageSpeed`, `percentage`, `eta`, `active`, `failed`, `size`, `compressedSize`, `blockmappedSize`, `sparse`.
- **Stage model**, reused for anything with discrete named phases (a URL download, an update check/apply): `Stage { id, title, state: pending|active|done|failed, bytes_done, bytes_total, rate, eta }`.
- **One NDJSON format everywhere.** `etcher --json`'s stdout stream, the elevated helper's IPC, and the GUI's internal event channel all carry the same `Event` enum, so `etcher schema` documents one contract for every caller, human or automated.

### 2. Privilege model (replaces Etcher's WebSocket sidecar)

- **What runs unprivileged:** drive scanning, source inspection (local file or URL metadata), image decompression and parsing.
- **What runs in the elevated helper:** only the raw write. The helper is the same `etcher` binary, started as `etcher helper --connect <addr> --token-file <file>`.
- **How the helper is elevated:**
  - **macOS:** not elevated at all. `etcher_drives::macos::open_device` opens the raw device through `authopen` (`/usr/libexec/authopen`, Apple's own setuid-root broker for exactly this: authorize, then open one named path and hand back the descriptor over `SCM_RIGHTS`), which prompts Touch ID or a password itself. `etcher`'s own process never needs to be root. Confirmed on real hardware: the CLI, the terminal UI and the GUI have each flashed a real USB stick this way.
  - **Linux:** classic privilege escalation — `sudo` in a terminal (CLI, terminal UI) or `pkexec` for a caller with no terminal (the GUI). UDisks2's `OpenDevice` over D-Bus was considered as a possible `authopen` equivalent and rejected: its polkit actions (`org.freedesktop.udisks2.open-device[-system]`) default to `auth_admin_keep` even for an active session, so the user still authenticates as an administrator, just via a different dialog — a narrower win than macOS's "the process itself never runs as root".
  - **Windows:** `ShellExecuteExW` with the `runas` verb (UAC). There is no brokered-fd alternative: `\\.\PhysicalDriveN` write access is gated by a static ACL the I/O manager checks at `CreateFile`, not a per-request grant.
  - **IPC channel (`etcher_core::ipc`):** the UI listens on a loopback TCP port (same scheme on every OS, rather than Unix sockets plus named pipes) and the helper connects back, presenting a 256-bit token read from a 0600 file in a 0700 folder — the token is never put on a command line. The helper exits when the connection closes.
  - **The elevated helper never opens a user-supplied path.** It only opens the destination drive. The unprivileged caller (CLI, terminal UI or GUI) reads and decompresses the source image itself and streams the decoded bytes to the helper as length-prefixed frames, instead of handing it a path to open. Two reasons: if the helper opened the source file itself on macOS, a root process would need its own TCC grant to read the user's Downloads folder, separate from whatever let the unprivileged caller read it; and more generally, a privileged process that opens whatever path it is told to is a "confused deputy" (it could be made to open a file the caller itself has no right to read).
- **Threat model:** Etcher's Electron-era root WebSocket on 127.0.0.1 had weak authentication. This closes that hole, and treats the caller as untrusted on the other side too: the helper **re-runs the drive constraints itself** — refuses system drives and any drive containing the source unless the request carries an explicit override, and logs every override.

### 3. Flashing pipeline (port of etcher-sdk)

| etcher-sdk / etcher                                                                                   | This port                                                                                                                                               |
| ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `lib/source-destination/{file,http,block-device}.ts`                                                  | `etcher-image::source::{File,Http,BlockDevice}`; `ureq` with rustls                                                                                     |
| gzip / bzip2 / xz / zip                                                                               | `flate2`, `bzip2`, `liblzma`, `zip`, plus **zstd** (addition)                                                                                           |
| mimetype detection, recursive inner source (`getInnerSource`)                                         | magic-byte sniffing + recursive unwrap, including nested zips                                                                                           |
| zip `.meta/` manifest, `image.bmap`                                                                   | `etcher-image::meta`, bmap parsed with `quick-xml`                                                                                                      |
| `partitioninfo`                                                                                       | `gptman` + `mbrman`                                                                                                                                     |
| `multi-destination.ts` fan-out, per-destination failure                                               | `etcher-flash`: one reader thread, bounded channels to N writer threads; a failed destination doesn't stop the others                                   |
| `block-write-stream.ts`: O_DIRECT, O_EXCL/O_EXLOCK, F_NOCACHE, 1 MiB chunks, RMW for unaligned writes | aligned buffers per OS (Linux `O_DIRECT\|O_EXCL`, macOS `F_NOCACHE` + `/dev/rdiskN`, Windows `FILE_FLAG_NO_BUFFERING` + volume lock/dismount)           |
| verify: xxHash3 (seed `"ETCH"`)                                                                       | `xxhash-rust` (xxh3); unmapped bmap ranges are skipped, both when writing and when verifying, since their contents are don't-care, not necessarily zero |
| retries: linear backoff on transient errnos                                                           | same table per OS                                                                                                                                       |
| `drivelist`                                                                                           | `etcher-drives`: Linux sysfs + `lsblk --json` fallback; macOS DiskArbitration + IOKit; Windows SetupAPI + `IOCTL_STORAGE_*`                             |
| `mountutils` unmount                                                                                  | Linux `umount2`, macOS `DADiskUnmount`, Windows `FSCTL_LOCK_VOLUME`/`FSCTL_DISMOUNT_VOLUME` (no diskpart text parsing)                                  |
| `lib/shared/drive-constraints.ts`                                                                     | `etcher-drives::constraints`, shared by every front end and the elevated helper                                                                         |
| `node-raspberrypi-usbboot`                                                                            | `etcher-usbboot` (USB via `nusb`)                                                                                                                       |

**Flash from a URL** downloads rather than streams at arbitrary offsets. The old Electron app's `etcher-sdk` read a remote file at arbitrary offsets via HTTP `Range` requests and never touched local disk, but balenaCloud's `/download` endpoint behind "Flash with Etcher" ignores `Range` entirely, so that approach would fail against the main real-world case — it is not carried over. Instead the CLI _pipelines_ the sequential download with the write — `etcher-image::url_source`'s `fetch_streaming` starts the download on a background thread and returns a growing file as soon as headers are seen; `Image::open_growing` reads it with a streaming zip/format scanner instead of the eager, seeking-based path a fully-downloaded file uses — so writing to the drive overlaps the download instead of waiting for it to finish. The terminal UI and GUI pipeline it the same way, keeping the download's own progress view and Cancel control up until the download actually finishes (not just until metadata is read) or a flash starts. `resolve_source` also unwraps the `etcher://` deep-link scheme the old app used, so links generated by balenaCloud's "Flash with Etcher" button keep working.

**Clone** (`etcher clone --from <dev> --to <dev|file>`) reuses the flash pipeline rather than being a parallel code path: `TargetReader<T: Target>` is a plain `Read` built on a drive's existing `read_at`, so `flash_source` sees an ordinary byte stream and never knows the bytes came from a drive. Clone opens its source read-only (no unmount, no write-path setup), and refuses a destination that is the same drive as the source, or a file that lives on one of the source drive's own mountpoints.

**Not ported:** BalenaS3 sources, the EtcherPro device-tag code and LED support.

### 4. The CLI (`apps/etcher-cli`)

- **Commands:** `etcher image inspect <src>`, `etcher drives list`, `etcher flash <src> --to <dev>… [--no-verify]`, `etcher clone --from <dev> --to <dev|file>`, `etcher usbboot …`, `etcher update [--apply]`, `etcher schema`.
- **Agent-safe defaults:** `--json` writes NDJSON events to stdout and logs to stderr; nothing ever prompts when stdin is not a TTY; destructive commands require `--yes`; exit codes are stable and documented in the README.
- **Hidden role:** `etcher helper`, the elevated half the terminal UI and GUI spawn for a privileged write.
- **Entry point:** bare `etcher` with no subcommand and no `--json` opens the terminal UI when stdin and stdout are both terminals, and falls back to the native GUI otherwise — a double-clicked `Etcher.app`, `.desktop` file or Windows shortcut has no TTY either, so this covers every "launched by clicking an icon" case on all three platforms, not just packaged macOS app bundles. `--json` is still always a usage error (exit 2) with no subcommand, so a script or agent invocation never lands in a UI. A genuinely headless launch with no display either (cron, a systemd service, SSH with no X forwarding, CI, an agent that forgot `--json`) fails fast instead of hanging: a fast `DISPLAY`/`WAYLAND_DISPLAY` check skips the GUI attempt outright on Linux, and a background watchdog exits the process if the GUI window hasn't started rendering within 5 seconds on any platform.

### 5. Terminal UI (`apps/etcher-cli/src/tui`)

A ratatui UI, opened by bare `etcher` or `etcher tui [--image <file>]`: an in-terminal file browser for picking a source (local path or URL), drive selection (multi-select with Space, confirm with Enter), and a flash screen with live progress. It talks to the elevated helper the same way the GUI does (`flash_client`, shared between both). Background work (drive polling, the helper connection) reports back over an mpsc channel; the event loop polls keys every 200 ms. It never opens without a real terminal — with no TTY or with `--json` it is a precondition error (exit 3), not a panic.

### 6. Native GUI (`apps/etcher-cli/src/gui`, `gui` feature)

A window built with `egui`/`eframe` (`glow` backend, not `wgpu` — a static window with no shader work doesn't need it) replicating old Etcher's visual design: dark charcoal shell, square-cornered buttons, pale-yellow accent, real embedded Etcher/Font Awesome icon and logo SVGs and the real "Funnel Sans"/"Funnel Display" fonts (see `NOTICE` for licensing and exact provenance — all colors and layout numbers are read from Etcher's own `theme.ts`/`.tsx` source, not eyeballed from screenshots). Steps mirror Etcher's: source selection (file, URL, or clone), drive selection, and a two-pane running/finished screen. Flashing on macOS calls the flash pipeline directly, in-process, unprivileged (`authopen`); on Linux and Windows it goes through the same elevated helper as the terminal UI, started with `pkexec`/UAC instead of a terminal `sudo` prompt (`elevate::spawn_graphical`). It is additive: the terminal UI is not replaced, and the one-line commands are unaffected.

The finished-screen's "What's next?" panel (real Etcher's "Etcher Featured Project"/success-banner, used to be a live `efp.balena.io` web view) is now a static, locally-drawn stand-in here. That makes it built-in content, not something published or updated outside this repo the way the real EFP site is.

### 7. Raspberry Pi usbboot (`etcher-usbboot`, `usbboot` feature)

A Rust port of `node-raspberrypi-usbboot`: detects a Compute Module sitting in USB boot-loader mode over `nusb`, pushes the second-stage bootloader and boot files, and brings it up as an ordinary mass-storage drive that the rest of the pipeline can flash normally.

**Boot blobs are mostly embedded, but two are fetched lazily.** Most of the vendored firmware (`crates/etcher-usbboot/blobs/`, a little over 1 MiB) is compiled directly into the binary with `include_bytes!`. Two legacy kernel images (`kernel.img`/`kernel7.img`, for the original BCM2835/2836/2837 Pi generation) are the exception — together they're about 27 MiB, which would roughly **triple** this binary's size for a feature (`usbboot`) that's on by default and most users never touch. Instead they're downloaded on first actual use and cached on disk (so it's a one-time cost per machine, not per boot), verified by SHA-256 against the exact bytes the crate used to ship directly. The download comes from this project's own GitHub Release assets — the same release tag as the running binary's version first, falling back to the latest published release for an untagged dev build — never from upstream or any third party, so no outside source is ever trusted for boot-ROM firmware. A fully offline "blobs bundled" build was considered and deliberately deferred rather than built speculatively; it's a candidate only if real usage shows the network dependency is actually a problem.

### 8. Auto-update (`apps/etcher-cli/src/update`)

A background check against GitHub's releases API (reusing the `ureq` stack already pulled in for URL sources), shared by the CLI, the terminal UI and the GUI. A downloaded update asset is verified against its published `SHA256SUMS` line (a real cryptographic hash — `sha2` — unlike the xxh3 checksum the flash pipeline uses, which only needs to catch accidental corruption, not a tampered download) before it is applied and the binary restarts.

### 9. Packaging

Signed installers (`.dmg` on macOS with the Finder-background layout, `.msi` on Windows via `cargo wix`, `.deb`/`.rpm` on Linux) are built and published through Flowzone. The Debian/RPM package name stays `balena-etcher`, matching the old Electron packages, so an existing install upgrades in place. Linux packaging declares its dynamically loaded (`dlopen`'d by `winit`/`glutin`, so invisible to `$auto`/`auto-req`) windowing/GL dependencies explicitly, plus `policykit-1` for the GUI's `pkexec` elevation path.

---

## Risks and open items

- **DMG images** are refused outright (`UnsupportedFormat`); there is no maintained Rust crate for Apple's format (ADC, LZFSE), and porting `@balena/udif` by hand hasn't been done.
- **macOS raw disk access** depends on `authopen`'s own Authorization Services prompt; a user who denies it gets `ErrorCode::Cancelled`, not a retry loop.
- **Windows raw-disk writes** require locking and dismounting every volume on the physical disk first, or writes fail partway; etcher-sdk's write-the-first-buffer-last workaround (`block-write-stream.ts`) is kept.
- **Static builds and `usbboot`:** the `nusb`/USB dependency stays behind a feature so a build that doesn't need Compute Module support can drop it.
- **Destructive end-to-end tests** need real or virtual block devices (`hdiutil`-attached images on macOS, loop devices on Linux via a privileged container, a VHD on Windows) and so run manually or in a dedicated CI job rather than on every PR.

## Verification

- **Unit/integration (all OSes, CI):** ported etcher-sdk format tests against `tests/fixtures`. Flash each fixture to a temp file and compare it with the expected hash; test partition-table parsing against the fixtures' own partition-layout JSON.
- **Real block devices:** `losetup` loop devices on Linux (multi-destination with one destination failing on purpose, a verify mismatch, the retry path via an error-injection writer); `hdiutil`-attached virtual drives on macOS, including a real flash through the actual `authopen` write path and an independent byte-for-byte read-back of the raw device.
- **CLI contract:** snapshot tests of `--json` NDJSON against `etcher schema`, a non-TTY no-prompt test, stable exit codes.
- **Helper security:** connecting without the right token is rejected, and the helper refuses system drives even when the caller asks for an override without the explicit flag.
- **Terminal UI:** render and key-handling tests with ratatui's `TestBackend`, plus manual runs flashing a real image to a USB stick on each OS.
- **GUI:** headless layout tests that run a full `egui::Context` pass with no display server and assert on the resulting widget rects (catches pixel-level regressions without needing a GPU or a screen), plus pixel-diff snapshot tests (`egui_kittest`, needs a real GPU adapter) for CI/manual runs before a release.

## TODO

- CM5 support for usbboot
- e2e testing for windows
