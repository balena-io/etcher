# Project Carver: Etcher + Takeover + Migrator in one Rust workspace

## Context

Three balena tools currently do overlapping jobs with separate code:
- **Etcher** writes images to drives. It's Electron + TypeScript, and the core logic lives in `etcher-sdk`.
- **Takeover** migrates Linux devices onto balenaOS. It's Rust, but a single binary crate with no library layer.
- **Migrator** migrates Windows PCs onto balenaOS. It's TypeScript, Windows-only, last released in 2023, and most of its logic lives in `etcher-sdk/lib/migrator`.

The goal is one product, **Carver**, built from:
- a Rust core for everything (no TypeScript business logic);
- an interactive terminal UI (ratatui) in the `carver` binary (originally a Tauri 2 desktop app with a React + TS frontend; replaced on 2026-11-19, see below);
- a CLI that is a first-class interface for agents.

Carver should keep Etcher's flashing features and add brownfield migration of Linux and Windows devices into balenaCloud. Migration must work over low-bandwidth links (1–5 MB/s or less). The operator or agent must be able to *see* each stage, including the transfer of the binary to the target, so they can tell that the link is alive and work is progressing.

Sources:
- https://github.com/balena-io/etcher (local: `~/Projects/etcher` @ 2fe1c06b, v2.1.7)
- https://github.com/balena-io-modules/etcher-sdk (local: `~/Projects/etcher-sdk` @ d572e64, v10.2.16)
- https://github.com/balena-os/takeover (v0.10.8)
- https://github.com/balena-os/migrator (v0.3.3)

All four are Apache-2.0, so code may be ported if attribution is kept (NOTICE file).

**Decisions already made by the user:**
- Frontend: React + TypeScript.
- Location: `~/Projects/project-carver`. The directory is empty, so it gets its own `git init`, separate from the `~/Projects` parent repo.
- First milestone: **Etcher parity**. Takeover and Migrator come in later phases on the same core.
- Privilege: the UI is unprivileged and starts an **elevated helper process** only when needed.
- Migration: an **autonomous on-device job** with **short, resumable remote triggers** and a stage-by-stage view of progress and link health. No persistent tunnel.

**Decisions made during the build (2026-11-17), which override the plan below where they differ:**
- **config.json is supplied by the user.** There is no balenaCloud login yet; the balenaOS image comes from step 1 of the UI. Phase 5 (`carver-balena`) is deferred.
- **Migration from the device itself (2026-11-18).** For devices reachable only through a shell on them (Raspberry Pi Connect), a script published with each GitHub release (`scripts/migrate-to-balena.sh`, released by `./create_releases.sh` with the `gh` CLI) takes a balenaCloud user name, API token and fleet, downloads the agent from the same release (SHA-256 pinned in the script), runs `carver migrate prepare --fleet` and then `commit`. `carver-cloud` (ureq + rustls with bundled roots) makes the balenaCloud calls on the device: whoami, fleet and device type (pine `/v7`), `GET /download` for the plain image, `POST /download-config` for a `config.json` with a provisioning key that expires after 7 days. The endpoints follow balena-sdk's `models/os.ts` and open-balena-api's `features/device-config`. The device type must be the fleet's, or the machine's own with the fleet's CPU architecture. The interactive UI still has no balenaCloud login.
- **Takeover is rewritten from scratch,** not ported. Upstream takeover is a reference only (section 6).
- **Migration is remote-first with pre-built agents.** Carver detects the target's OS and CPU over SSH and uploads a pre-built `carver` agent: Linux x86_64/arm64 (static musl) or Windows x86_64/arm64. Nothing is compiled on the target.
- **Step 2 has two target sources:** A) USB drives; B) network devices, found by mDNS (service browsing plus a reverse-lookup sweep of the subnet) or typed in (Tailscale/VPN hosts, Windows PCs).
- **Test targets:** sam-nuc (Ubuntu), a Raspberry Pi running Raspberry Pi OS, and a Windows VM. The user runs the destructive tests.
- **config.json can come from the image.** balenaOS images downloaded for a fleet already carry one in `resin-boot`; Carver reads it (and `device-type.json`) without writing the image anywhere, and a separately supplied file overrides it. Either is checked against the image's device type.
- **Root on Linux targets is `sudo`.** `sudo -n` when no password is needed, otherwise `sudo -S` with the password on stdin (the SSH password for password logins; asked for with key logins). The password is never logged or stored.

**Decisions made on 2026-11-19, which override everything above and below where they differ:**
- **A terminal UI replaces the Tauri desktop app.** `apps/carver-gui` (Tauri 2, React + TypeScript) is deleted. The interactive front end is a ratatui terminal UI inside the `carver` binary (`apps/carver-cli/src/tui/`), with the same three steps and flows as the desktop app. The one-line commands stay as they were, so scripts can chain them.
- **Entry point:** bare `carver` opens the terminal UI when stdin and stdout are terminals (and `--json` is not given); otherwise it is a usage error (exit 2), so scripts and agents never land in it. `carver tui [--image <file>]` opens it explicitly. The UI is behind the `tui` Cargo feature, on by default. Agents are built with `--no-default-features --features migrate` — `tui` and `gui` are off, but `migrate` (`carver-migrate`/`carver-remote`/`carver-cloud`) has to stay, since the on-device agent runs `carver migrate prepare`/`commit` locally.
- **Privilege:** the terminal UI stays unprivileged. For each flash it hands the terminal back to the shell and runs `sudo carver helper … --detach`, so sudo asks for the password in that terminal. `--detach` makes the helper fork and return to sudo at once; the child connects back over the existing loopback-plus-token channel. On Windows the helper is started with UAC (`ShellExecuteExW` `runas`). Already root or Administrator: no prompt. The helper still never opens the image; the UI streams it. On macOS, raw disk access is then charged to the terminal app, as for `sudo carver flash`.
- **SSH host keys live only in the user's OpenSSH `~/.ssh/known_hosts`**, shared with `ssh` (replacing Carver's own `known_hosts.json`). Unknown keys still need the user's confirmation and are then appended; changed keys are refused and `ssh-keygen -R` removes the old one.
- **No webview, no hand-written TypeScript types.** The UI uses the Rust types directly. File choosing is an in-terminal browser.
- **The switch-over freezes the old system instead of replacing PID 1 (2026-11-17).** The agent copies itself and the image into a tmpfs, re-executes from there with its memory locked, turns swap off, unmounts FAT partitions and freezes the other filesystems on the boot disk (`FIFREEZE`), writes balenaOS, installs `config.json` and network profiles, and calls `reboot(2)`. Much less new code than takeover's init replacement; anything failing before the first write is undone; SSH usually survives long enough to stream progress. Risks: a hardware watchdog fed by a stalled systemd (stopped first, or the commit is refused) and programs blocking on the frozen root. Takeover's PID 1 approach (§6) is the fallback if this proves unreliable.
- **Staging lives in `/var/lib/carver`**, not `/var/tmp`, which any user can create entries in. Secrets (`config.json`, network profiles) are root-only; `state.json` holds no secrets and is readable by the SSH user so `carver migrate check` can see what is already prepared.

**Decision made on 2026-11-30, overriding the privilege decision above on macOS:**
- **macOS replaces the `sudo carver helper` with `authopen`**, a setuid-root helper built for exactly this: authorize, then open one named path and hand back the descriptor, rather than "give you a root shell." `crates/carver-drives/src/authopen.rs` implements the flow: `UnixStream::pair()` for the return channel, exec `authopen -stdoutpipe -o <mode> <path>` (never `-extauth`/`AuthorizationRef` FFI — turned out unnecessary: without `-extauth`, `authopen` does its own Authorization Services prompt, a normal GUI dialog, which is exactly what's wanted here), then read the fd back via `recvmsg`/`SCM_RIGHTS`. `crates/carver-drives/src/macos.rs`'s `open_device` calls it instead of a plain `open(2)`; `BlockDevice::new(drive, file)` in `target.rs` didn't need to change, since the fd just becomes a `File` as before. Two call sites stopped requiring elevation to match: `apps/carver-cli/src/write.rs`'s `OpenDrives::open` (shared by `carver flash` and `carver helper`) skips its root precondition on macOS, and `apps/carver-cli/src/tui/elevate.rs` spawns the helper directly there instead of through `sudo` (`needs_terminal()` is false on macOS: `authopen`'s prompt is its own window, not a terminal one).
  - **Confirmed against a real raw disk (2026-11-30):** `/usr/libexec/authopen -o 2 /dev/rdiskN` from an unprivileged terminal prompted Touch ID and returned without error, where `sudo carver flash` hit the TCC EPERM described below — this clears the actual blocker, not just the `sudo` prompt. The authorization right turned out not to need confirming by hand: `authopen` computes it itself from the path and requested mode (`sys.openfile.readwrite.<path>`, per `man authopen`).
  - **Not yet run:** an actual flash to a real drive through this path — only the standalone `authopen` CLI check and the unit/integration tests (`crates/carver-drives/src/authopen.rs`, which round-trips a real fd over `SCM_RIGHTS` against a file the test process can already open, so it runs without a prompt) have been checked.
  - **Linux: decided against (2026-12-08), not just deferred.** `OpenDevice(mode, options) -> fd` over UDisks2's D-Bus Block interface was the candidate — the same idea as `authopen` — but checking its own docs first (`storaged.org`'s UDisks2 API reference, the `org.freedesktop.UDisks2.policy.in` source) turned up a reason not to build it, not just open questions to resolve later: both polkit actions that gate it (`org.freedesktop.udisks2.open-device` and `-system`) default to `auth_admin_keep` for an active session, meaning the calling user still has to authenticate *as an administrator* (a password, just via a polkit GUI dialog instead of a terminal) — not merely confirm their own identity the way `authopen`'s Touch ID/password prompt does for any logged-in macOS user. The only real win left over plain `sudo` would be that the `carver` process itself never runs as root (a scoped fd instead of a root shell) — true, but a narrower benefit than macOS's, and no real-world tool (GNOME Disks, Fedora Media Writer, Raspberry Pi Imager, balenaEtcher, usbimager) was found using `OpenDevice` for whole-disk flashing to derive confidence from; whether it even works against a whole-disk `Block` object (not just partitions) was never verified against a real `udisksd`. Given the project's own scope decision (2026-12-08: the "Etcher" use case — flashing a local disk on a real desktop session — not the on-device migration agent, which is fine requiring root on minimal systems), **Linux keeps classic privilege escalation**, the same answer as Windows below: `sudo`/root for the CLI, the UAC-equivalent `sudo carver helper` for the terminal UI and GUI. Not revisited unless a concrete, verified precedent turns up.
  - **Windows has no equivalent.** `\\.\PhysicalDriveN` write access is gated by a static ACL on the device object, checked by the I/O manager at `CreateFile` time — by default only Administrators have it, with no brokered-fd service to ask for a scoped grant. The only ways to change that are system-wide (editing the device-class ACL or Group Policy), which trades "root for one flash" for "write access to all raw disks for this account forever" — worse, not better. Windows keeps the UAC `carver helper` as built.
  - **Invariant updated:** "the helper never opens user-supplied paths" (below) now notes that the helper is only root/Administrator on Linux and Windows; on macOS the only privilege crossing left is `authopen`'s own per-device prompt inside `open_device`, and the UI/helper split and re-validation (`check_for_flash`) stay as defense in depth even though they're no longer a privilege boundary there.
  - Sources: `authopen(1)`; https://tech.dreamleaves.org/posts/how-to-write-to-dev-rdiskx-without-root-a-look-at-macos-authopen/ (describes Raspberry Pi Imager's use of `authopen`); UDisks2 Block interface and polkit-actions docs at storaged.org (describing udisks 2.11.0 — treat as version-specific); Microsoft's "Restricted Direct Disk Access and Volume Access in Windows" and "ACLs and the Device Stack" (both older docs, no 2026 equivalent found).

**Decision made on 2026-11-30, `etcher_parity` branch: a native GUI, replicating Etcher's look only.** The first attempt at this (same date) ported Etcher's actual Electron/React/TypeScript GUI code (`lib/gui`, `lib/shared`) into the repo wholesale, meaning to replace only its backend-integration seam (`modules/api.ts`'s `spawnChildAndConnect`, confirmed to be the *only* place the renderer talks to a backend — both drive-scanning and flashing go through it) with calls into `carver`. That approach was dropped before anything was committed: no Etcher code, no Electron/Node/sidecar process at all — only the visual design (layout, colors) is being replicated, in Rust, with `egui`/`eframe` (pure Rust, no webview, compiles into the same `carver` binary). This is additive: the terminal UI (2026-11-19 decision) stays as it is; `carver gui` is a third front end over the same library crates, not a replacement for either of the other two. See CLAUDE.md's "Etcher parity leftovers" item 6 for implementation status.

**Decision made on 2026-11-30, `etcher_parity` branch: flash from a URL by downloading it, not by streaming it.** Etcher-sdk's own `http.ts` reads the remote file at arbitrary offsets via HTTP `Range` requests and never touches local disk. That was considered and rejected here: balenaCloud's `/download` endpoint — the one behind the "Flash with Etcher" button, and so the main real-world use of this feature — ignores `Range` entirely (checked against the live API without a token; see the 2026-11-17 decision above). A `Range`-based source would simply fail against that case. Instead, a URL is downloaded whole into a fresh temp directory first, and everything downstream (`Image::open`, bmap, partition probing) runs exactly as it does for a local file, unchanged. Tradeoff, stated plainly: nothing is written until the whole download finishes, and it needs free disk space equal to the download's size. `resolve_source` also recognizes Etcher's `etcher://` deep-link scheme (mirroring `etcher.ts`'s own parsing) so a "Flash with Etcher" link already works at the argv/CLI level; actually registering as the system's `etcher://` handler needs packaging, which isn't built yet, and is unconfirmed on macOS (the scheme arrives as an Apple Event there, not argv — needs checking against whatever `winit`/`eframe` exposes before promising it). See CLAUDE.md's "Etcher parity leftovers" item 5 for implementation status.

---

## Workspace layout

```
project-carver/
├── Cargo.toml                 # [workspace], shared deps/profiles, edition 2024
├── NOTICE                     # attribution: etcher, etcher-sdk, takeover, migrator
├── crates/
│   ├── carver-core/           # protocol + events + errors + cancellation + job/stage model (no OS deps)
│   ├── carver-image/          # sources & formats: file, http(range), block device; gz/bz2/xz/zstd/zip/dmg; bmap; .meta manifest; partition tables
│   ├── carver-drives/         # per-OS enumeration, unmount/lock, raw open (direct I/O), drive constraints
│   ├── carver-flash/          # write pipeline: fan-out to N dests, aligned I/O, retries, verify, sparse writes
│   ├── carver-netcfg/         # NetworkManager keyfile gen + parsers (wpa_supplicant, connman, NM, Windows WLAN)
│   ├── carver-balena/         # balenaCloud/openBalena API: auth, fleets, OS versions, download, config.json, device pre-register, progress reporting
│   ├── carver-job/            # on-device job runner: prepare→commit state machine, state.json + events.ndjson, detach (systemd-run / Windows task)
│   ├── carver-takeover/       # [cfg(linux)] port of takeover as a library (stage1/init/stage2)
│   ├── carver-migrate-win/    # [cfg(windows)] Rust rewrite of migrator using native Windows APIs
│   ├── carver-remote/         # SSH transport (russh), chunked resumable upload, status polling, link-health metrics
│   └── carver-usbboot/        # [feature] rusb port of rpiboot for Pi CM (later in parity phase)
├── apps/
│   ├── carver-cli/            # bin `carver` — clap; also hidden `helper`, and takeover PID1/stage2 roles on Linux
│   └── (carver-gui/)          # Tauri 2 desktop app: removed 2026-11-19; the terminal UI lives in carver-cli/src/tui
└── tests/fixtures/            # ported from etcher-sdk/tests/data
```

**Dependency rules:**
- `carver-core` has no dependencies on the other crates.
- The CLI (including its terminal UI) depends on the library crates. Library crates never depend on the apps.
- The CLI binary must build as **static musl** for the 5 takeover targets (x86_64, aarch64, armv7hf, armv6hf, i686). Its terminal UI is a default Cargo feature left out of those builds, and the usbboot/libusb support sits behind a Cargo feature that is off for musl builds.

---

## Key design elements

### 1. One protocol for the UI, the CLI and the helper (`carver-core`)
- **Types:** `Request` enum (Scan, InspectSource, Flash, Cancel, …) and `Event` enum (Log, DrivesChanged, Progress, StageChanged, Done, Failed). They use `serde` and `schemars`.
- **Progress fields** match etcher-sdk's so the UI port is direct (`etcher-sdk/lib/multi-write.ts`, `createCompleteOnProgress`): `type: decompressing|flashing|verifying|finished`, `position`, `bytes`, `speed`, `averageSpeed`, `percentage`, `eta`, `active`, `failed`, `size`, `compressedSize`, `blockmappedSize`, `sparse`.
- **Stage model** (used for migration and remote): `Stage { id, title, state: pending|active|done|failed|stalled|expected_disconnect, bytes_done, bytes_total, rate, eta, last_heartbeat }`.
- **Same NDJSON everywhere.** The CLI's `--json` output, the helper IPC and the remote status replies all use this format, so agents, the UI and the helper share one schema. `carver schema` prints the JSON Schemas.

### 2. Privilege model (replaces Etcher's unauthenticated WebSocket sidecar)
- **What runs unprivileged in the UI process:** drive scanning, source inspection, URL metadata and settings.
- **What runs in the elevated helper:** only writes, migration and usbboot. The helper is the same `carver` binary, started as `carver helper --connect <socket> --token-file <file>` (with `--detach` under sudo).
- **How the helper is elevated (as built since 2026-11-19):**
  - macOS and Linux: `sudo` in the terminal the UI runs in, with the UI suspended while sudo asks for the password.
  - Windows: `ShellExecuteExW` with the `runas` verb (UAC).
  - (The desktop app used `NSAppleScript` on macOS and `pkexec` on Linux.)
- **IPC channel (as built, `carver_core::ipc`):**
  - The *UI* listens on a loopback TCP port (on every OS, rather than Unix sockets and named pipes) and the helper connects back.
  - The helper must present a 256-bit token, read from a 0600 file in a 0700 folder. The token is never put on a command line.
  - The helper exits when the connection closes, which replaces Etcher's heartbeat.
- **The helper never opens the image.** The UI reads and decompresses it and streams the bytes to the helper as length-prefixed frames, with end and cancel frames. Two reasons: macOS privacy protection stops a root helper reading the user's Downloads folder, and a root process that opens whatever path it is handed is a confused deputy.
- **As built,** the helper forks away from sudo and detaches (`setsid`, SIGHUP ignored, stdio on `/dev/null`). It logs to a per-flash file the UI creates.
- **Threat model:**
  - Etcher's root WebSocket on 127.0.0.1:3435 has no authentication (`etcher/lib/util/api.ts`, `ETCHER_SERVER_ID` unused). Carver closes that hole.
  - The UI is treated as untrusted. The helper **re-runs the drive constraints itself**: it refuses system drives, and any drive that contains the source, unless the request has an explicit override flag, and it logs every override.

### 3. Flashing parity (port of etcher-sdk)

| etcher-sdk / etcher | Carver |
|---|---|
| `lib/source-destination/{file,http,block-device}.ts` | `carver-image::source::{File,Http,BlockDevice}`. `reqwest` with rustls, HTTP Range when `accept-ranges`, basic auth |
| gzip / bzip2 / xz / zip / DMG (`@balena/udif`) | `flate2`, `bzip2`, `liblzma`, `zip`, plus **zstd** (new). DMG is ported by hand (check crates.io first) |
| mimetype detection, recursive inner source (`getInnerSource`) | magic-byte sniffing + recursive unwrap |
| zip `.meta/` manifest, `image.bmap` (`zip.ts:325`) | `carver-image::meta`, bmap via `quick-xml` |
| `partitioninfo` | `gptman` + `mbrman` |
| `ConfiguredSource` (config.json + NM files into the boot partition) | `fatfs` writes into the boot partition, used by "Flash for balenaCloud" (phase 5) |
| `multi-destination.ts` fan-out, per-dest failure | `carver-flash`: one reader thread, bounded channels to N writer threads; a failed destination doesn't stop the others |
| `block-write-stream.ts`: O_DIRECT, O_EXCL / O_EXLOCK, F_NOCACHE, 1 MiB chunks, RMW for unaligned writes, Windows writes the first buffer last | same behaviour with aligned buffers (Linux `O_DIRECT\|O_EXCL`, macOS `F_NOCACHE` + `/dev/rdiskN`, Windows `FILE_FLAG_NO_BUFFERING` + volume lock/dismount) |
| verify: xxHash3 (seed `"ETCH"`), per-block crc32/sha1/sha256 for sparse writes | `xxhash-rust` (xxh3), `crc32fast`, `sha1`/`sha2` |
| retries: 5× linear backoff on transient errnos → `EUNPLUGGED` (`lib/errors.ts`) | same table per OS |
| `drivelist` | `carver-drives`: Linux sysfs (+ `lsblk --json` fallback); macOS DiskArbitration + IOKit (`objc2-*`); Windows SetupAPI + `IOCTL_STORAGE_*` (`windows` crate) |
| `mountutils` unmount, Windows `diskpart clean` | Linux `umount2`, macOS `DADiskUnmount(Whole\|Force)`, Windows `FSCTL_LOCK_VOLUME`/`FSCTL_DISMOUNT_VOLUME` + `IOCTL_DISK_DELETE_DRIVE_LAYOUT` (no diskpart text parsing) |
| `lib/shared/drive-constraints.ts` (locked, small, containsImage; warnings system, large >128 GB, sizeNotRecommended) | `carver-drives::constraints`, shared by the UI and the helper |
| `node-raspberrypi-usbboot`, `winusb-driver-generator` | `carver-usbboot` (rusb) and Windows driverless detection, late in milestone 1 |
| settings, auto-update, Sentry, `etcher://` scheme, i18n | Tauri plugins: store, updater, deep-link. Sentry is optional and behind a setting. i18n via `react-i18next` (en, zh-CN, zh-TW) |

**Not ported:** BalenaS3 sources, BeagleBone usbboot, the EtcherPro LED and device-tag code.

**UI port:** port the React screens and flows from `etcher/lib/gui/app/` (source selector with File, URL and Clone; drive selector; Flash page; results; settings), replacing `rendition` with a light component library. The error-code-to-message table in `pages/main/Flash.tsx` moves to Rust as `CarverError` codes so the CLI shows the same messages.

### 4. CLI for agents (`apps/carver-cli`)
- **Commands:**
  - `carver drives list`, `carver image inspect <src>`
  - `carver flash <src> --to <dev>… [--no-verify]`, `carver clone --from <dev> --to <dev|file>`
  - `carver balena {login,fleets,os-versions,config generate}`
  - `carver migrate {prepare,commit,status}` (on the device; detects Linux or Windows)
  - `carver remote {launch,status,logs,commit}` (from the operator machine)
  - `carver schema`
- **Agent-safe defaults:**
  - `--json` writes NDJSON events to stdout and logs to stderr.
  - It never prompts when stdin is not a TTY.
  - Destructive commands require `--yes` **and** `--confirm-device <path>` matching the target.
  - Exit codes are stable and documented.
- **Hidden roles:** `carver helper` (the UI's elevated half). On Linux, `main` also detects PID 1 for takeover init and accepts `__stage2`, as takeover does today (`takeover/src/main.rs`).
- **Later (optional):** `carver mcp`, an MCP server exposing the same commands.

### 5. Migration model: an autonomous on-device job with visible stages

**Why no tunnel:** takeover's stage 2 kills every process on the old root, including `sshd`, before it flashes. Windows migration ends in a reboot. A persistent session cannot outlast the job, so the design assumes the operator will disconnect.

**Pipeline and the operator's view.** The terminal UI shows a stage timeline. The CLI emits `StageChanged` and `Progress` NDJSON.

1. **Connect & detect.** `russh` SSH (pure Rust, so no system ssh needed on Windows operator machines). Windows targets use the built-in OpenSSH Server, so there is a single transport. Detect OS/arch, free disk, RAM and Secure Boot.
2. **Upload binary (chunked & resumable).**
   - Upload the matching static `carver` (zstd-compressed, built with `opt-level="z"`, LTO and strip) over SFTP in 256 KB–1 MB chunks, written at offsets.
   - **Each acknowledged chunk advances the progress bar.**
   - On reconnect, stat the remote partial file and resume from the last acknowledged offset.
   - Finish by checking sha256 on the target (`sha256sum` or `Get-FileHash`).
   - Alternative bootstrap: `--bootstrap fetch` has the device download the binary itself from a release URL, and the operator polls the size of the partial file.
3. **Upload manifest.** A few KB of JSON: fleet, OS version, generated `config.json` with a pre-registered UUID, network options.
4. **Launch detached job.** On Linux, `systemd-run --unit carver-job-<id>` (fallback `setsid nohup`). On Windows, a one-shot scheduled task running as SYSTEM. The SSH session can now drop safely.
5. **Prepare (on the device; safe and resumable; the device keeps running normally):**
   - preflight checks;
   - resumable image download from balenaCloud (HTTP Range with resume, checksum);
   - network config capture;
   - backup;
   - stage everything on local disk.
6. **Ready to commit.** An optional gate where the operator or agent confirms (`carver remote commit`). It can also auto-commit.
7. **Commit.** Takeover pivot and flash, or the Windows partition, bootloader and reboot steps. The UI marks this stage **expected_disconnect** so a dropped link is not shown as a failure.
8. **Device online.** Polled through the balenaCloud API with the pre-registered UUID.

**Link health (separate from progress):**
- `carver remote status --since <seq>` is a short exec each time. It returns only the new events from `events.ndjson`, a few hundred bytes. It runs every 5–10 s.
- The UI shows: last-ack age, RTT, a throughput sparkline, and the states **Connected / Slow / Stalled** (no ack for N s; auto-retry with backoff) **/ Reconnected** (resumed at offset X).

**Progress without SSH:**
- The device is pre-registered in balenaCloud (equivalent to `balena device register`, see https://docs.balena.io/reference/balena-cli/latest/#device-register), and the job reports its stage via the API.
- The balenaOS→balenaOS case already uses this pattern: takeover sends `PATCH /v6/device` HUP progress (`takeover/src/stage2.rs`).
- **Unverified:** which device fields to use for brownfield provisioning progress. Confirm against the balena API docs before building it.
- The device-side `state.json` and takeover's fallback log on `resin-data` cover the case where the API cannot be reached.

**Site cache (optional, later):** `carver serve` on an on-site laptop downloads the image once over the WAN and serves it to devices over the LAN with Range support.

### 6. Takeover (`carver-takeover`): superseded

**The user chose a rewrite from scratch (2026-11-17).** The notes below were written for a port; treat them as a reference for what upstream does and which upstream bugs to avoid, not as the plan.

- Import `takeover/src/**` with attribution and convert it into a library:
  - replace the clap `Options` threading with a typed `TakeoverPlan` built from the job manifest;
  - make the module API public and limited to what callers need, instead of `pub(crate)` everywhere;
  - replace the global `mod_logger` with `tracing` plus an `Event` sink.
- Reuse in place: device detection (`stage1/device_impl/*`), network parsers (`stage1/wifi_config/*`, which move to `carver-netcfg`), `block_device_info`, `loop_device`, `init.rs`, `stage2.rs`, and the EFI and Jetson handling.
- **Fixes during the port:**
  - Flash in-process with `carver-flash` instead of piping to an external `dd`.
  - Turn on image validation (`DO_VALIDATE` is currently false).
  - Fix the reused `nwmgr_cfgs` index (`stage1.rs:141-143`), which probably leaves only the last wifi file.
  - Add `generic-amd64` and Jetson NX to the download allow-list (`image_retrieval.rs:26`).
  - Generate config.json through `carver-balena` instead of relying on the unused embedded `.config_json_section`.

### 7. Windows migrator rewrite (`carver-migrate-win`)
- **Keep migrator's approach** (`etcher-sdk/lib/migrator/index.ts:147-484`):
  - shrink C:;
  - create partitions;
  - copy the flasher image's `flash-boot` and `flash-rootA` partitions;
  - write NetworkManager keyfiles into the boot partition;
  - copy `/EFI/BOOT` to the ESP;
  - apply the grub `next_entry=flash` one-shot boot with a `windows` chainload entry;
  - `bcdedit /set {bootmgr} path \EFI\Boot\bootx64.efi`;
  - reboot.
- **Replace text parsing with native APIs:**

  | Today | Replacement |
  |---|---|
  | diskpart scripts | WMI Storage API (`MSFT_Partition.Resize`, `MSFT_Disk.CreatePartition`) through the `wmi` crate. These don't depend on the system language |
  | WiFiProfileManagement PowerShell module + `netsh` regex | Native WiFi API (`WlanGetProfile` with `WLAN_PROFILE_GET_PLAINTEXT_KEY`) |
  | hardcoded `PhysicalDrive0` | resolve the disk behind C: with `IOCTL_STORAGE_GET_DEVICE_NUMBER` |

- **New safety checks:**
  - BitLocker status (`Win32_EncryptableVolume`): refuse, or suspend with explicit consent;
  - Secure Boot state;
  - battery/AC;
  - Windows version.
- **New capabilities:**
  - config.json injection and image download from the API, so `balena os configure` is no longer needed beforehand;
  - a **rollback journal** that can undo the bcdedit change, the partitions and the shrink if commit fails before reboot.
- **Security:**
  - WiFi passphrases are never logged (migrator logs them with `--verbose`, `networking-analyzer.ts:91`);
  - profile names and SSIDs are sanitised before being used in paths.

---

## Phases

Status as of 2026-11-17: phases 0–3 are built. Phase 4 is open, except Windows drive listing, which is done. Phase 8 step 1 (agent upload) is built ahead of phases 6–7, because migration is remote-first.

**Milestone 1: Etcher parity**
0. **Scaffold.**
   - `git init`, workspace `Cargo.toml`, NOTICE, rustfmt/clippy config.
   - CI on GitHub Actions (or Flowzone): fmt, clippy and tests on linux, macos and windows, plus musl cross builds via `cross`.
   - Tauri app scaffold created with `create-tauri-app` (React + TS).
1. **Core and images.**
   - `carver-core` protocol and events.
   - `carver-image`: file source plus gz/bz2/xz/zstd/zip, partition info, `.meta` manifest.
   - `carver-flash`: write to a file destination, xxh3 verify, multi-destination.
   - CLI: `image inspect` and `flash` to an image file.
   - Port the etcher-sdk fixtures and tests.
2. **Drives.** `carver-drives` for all three OSes: enumeration, constraints, unmount/lock, direct I/O. CLI `drives list` and `flash` to real devices with `--json`.
3. **Helper and GUI.**
   - Elevated `carver helper` with authenticated IPC.
   - Tauri backend commands.
   - React UI port: source (file/URL), drive selector, flash, progress, results, settings.
4. **Remaining parity:** this list is superseded — see [`docs/etcher-parity.md`](etcher-parity.md) for the current, kept-up-to-date checklist (bmap sparse writes and a URL source are done; an HTTP `Range` source was decided against, not just deferred — see the 2026-11-30 decision above; clone, DMG, usbboot, driverless detection, an updater, deep-link OS registration, i18n and packaging/signing are all still open).

**Later milestones**

5. **balenaCloud integration** (`carver-balena`, `carver-netcfg`): login with API key or session token stored in the OS keychain (`keyring`), fleets, OS versions, download, config.json, device pre-registration. Adds a **"Flash for balenaCloud"** flow to the GUI and CLI.
6. **Linux migration:** `carver-takeover` and `carver-job`. Local `carver migrate prepare|commit|status` on the device, plus a GUI wizard when the app runs on the device itself.
7. **Windows migration:** `carver-migrate-win` on the same job model.
8. **Remote orchestration:** `carver-remote`, covering chunked resumable upload, detached launch, status polling, the link-health UI and the stage timeline in the GUI.
9. **Extras:** `carver serve` (site LAN cache) and `carver mcp`.

---

## Risks and open items
- **Bandwidth:** the target is "1–5 MB/s". If that means **megabits**, a 1 GB image takes about 2.3 h at 1 Mbit/s. The design already allows for that (resumable download in prepare, no session dependency), but compressed transfer and the site cache matter more in that case.
- **DMG:** there may be no maintained Rust crate, in which case `@balena/udif` (ADC, LZFSE, zlib, bzip2) has to be ported by hand.
- **macOS:** raw disk access needs `/dev/rdisk` plus an elevated helper. Notarisation and signing of the sidecar must be planned with the release process. **Open (2026-11-17):** even as root, opening `/dev/rdisk4` failed with EPERM, most likely privacy protection (TCC) attributing the helper to the terminal that started the dev build. This is unconfirmed. It may need Full Disk Access for that app, or `authopen`, or an `SMAppService` helper in the signed app.
- **Windows:** writing a physical disk requires locking and dismounting every volume on it, or writes fail. etcher-sdk works around this by writing the first buffer last (`block-write-stream.ts`), and Carver keeps that behaviour.
- **Static musl + libusb:** usbboot stays behind a feature and is excluded from the takeover/remote binary.
- **Destructive end-to-end tests** need VMs: QEMU with OVMF for Linux takeover and UEFI Windows. These run nightly or manually rather than on every PR.

## Verification
- **Unit/integration (all OSes, CI):** ported etcher-sdk format tests (`etcher-sdk/tests/*.spec.ts` with `tests/data/` fixtures). Flash each fixture to a temp file and compare it with the expected hash. Test partition-table parsing against `tests/data/images/*-partitions.json`.
- **Real block devices (Linux CI):** `losetup` loop devices as destinations. Cover multi-destination with one destination failing on purpose, a verify mismatch, and the retry path using an error-injection writer.
- **CLI contract:** snapshot tests of `--json` NDJSON against `carver schema`, a non-TTY no-prompt test, and a check that `--confirm-device` mismatch refuses.
- **Helper security:** connecting without the right token is rejected, and the helper refuses system drives even when the UI asks for them.
- **Terminal UI:** render and key-handling tests with ratatui's `TestBackend`; manual runs of `carver` flashing a Raspberry Pi OS image and a balenaOS `.zip` to a USB stick on each OS.
- **Migration (phases 6–8):**
  - QEMU VMs (Debian/Ubuntu with OVMF; Windows 11 with OVMF), run with `prepare`, then `commit`, and check that the device appears online in a test fleet.
  - Remote tests run through `tc netem`, throttling to 1 Mbit/s with 5% loss and forced disconnects during upload. Pass: the upload resumes from the acknowledged offset, the UI shows Stalled then Reconnected, and the job finishes after the operator disconnects.

---
Co-authored with Claude

*Review for accuracy before sharing; no personal data included. Items marked "unverified" need confirmation against upstream docs.*
