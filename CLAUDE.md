# Project Carver: notes for Claude

Carver merges balenaEtcher, takeover and migrator into one Rust workspace:
- it flashes OS images to drives (Etcher's job);
- it migrates existing Linux and Windows devices onto balenaOS and into balenaCloud.

All logic is in Rust, in one `carver` binary with two thin front ends over the same crates:
- an interactive terminal UI (ratatui, `apps/carver-cli/src/tui/`), opened by bare `carver` in a terminal or `carver tui [--image <file>]`;
- one-line commands, designed for scripts and agents as well as people.

The Tauri desktop app was deleted on 2026-11-19 and replaced by the terminal UI. Older notes below that say "GUI" describe runs of the desktop app, which used the same library calls.

Read these first: [`README.md`](README.md) (status, CLI and terminal UI usage, platform support), [`docs/architecture.md`](docs/architecture.md) (design, with the 2026-11-17 and 2026-11-19 decisions at the top).

## Terminal UI (2026-11-19): migrated a Pi 5 from macOS

**First real run (2026-11-19):** the user migrated the Raspberry Pi 5 (reflashed with Raspberry Pi OS, `pi`/`raspberry` via `userconf.txt`) from the terminal UI on their Mac. The new-host confirmation wrote the key to their real `~/.ssh/known_hosts`, and the Pi came up in balenaCloud (fleet not stated). Not yet tried from the terminal UI: flashing a real drive (and so the `sudo` helper path), Linux and Windows terminals.

- Behind the `tui` Cargo feature (default on; pulls in `ratatui` 0.30 and, on Windows, `windows-sys`). Agents build with `--no-default-features` (`scripts/build-agents-in-container.sh`, CI musl and Windows arm64 jobs).
- Bare `carver` without a TTY on stdin and stdout, or with `--json`, is a usage error (exit 2; test `bare_carver_without_a_terminal_is_a_usage_error`).
- Modules: `app.rs` (steps, keys, dialogs), `browse.rs` (file browser), `targets.rs` (drives + hosts, polled on threads), `flash.rs` (the old GUI `flash.rs`, ported), `elevate.rs`, `migrate.rs` (the old `MigrateStep.tsx` phases), `doc.rs` (one-row-per-line layout with focus and cursor), `input.rs`, `theme.rs`, `fmt.rs`. Background work reports back as `tui::Msg` over an mpsc channel; the event loop polls keys every 200 ms.
- Flash elevation: the UI leaves raw mode/alternate screen, runs `sudo -- carver -v helper --connect … --token-file … --log-file … --detach` in the foreground (SIGINT ignored in the UI meanwhile), then takes the screen back. `--detach` forks: the parent returns to sudo, the child redirects stdio to `/dev/null`, `setsid`s and connects. Test: `detached_helper_returns_at_once_and_connects`. Windows: UAC `runas`, no suspend.
- UI logs go to `$TMPDIR/carver-tui.log` (not stderr, which would corrupt the screen).
- Tests: render/key tests with ratatui `TestBackend` in `app.rs`, plus browser/input/wrap unit tests. The sandbox allows neither ptys nor tmux sockets, so the user has to try it in a real terminal.
- SSH user names and ports are kept per address for the session only (the GUI used localStorage). The migrate form's *SSH port* starts as the selected address's port (22 if none) and overrides it for check, prepare and commit; the step's `address` stays the step 2 selection, which keys its messages.
- **Empty passwords (2026-11-19):** `Auth::Password("")` tries SSH's "none" method, then an empty password; the terminal UI's *Connect* no longer requires a password. Checked against throwaway OpenSSH (`PermitEmptyPasswords yes`) and Dropbear (`-B`) servers with a password-less root; the Dropbear log shows the blank-password route. Not yet tried against a real balenaOS development device.
- `carver tui` without a terminal (or with `--json`) is a precondition error (exit 3), not a ratatui panic; it uses `ratatui::try_init`. Test: `tui_without_a_terminal_fails_cleanly`.
- **Windows tests under Wine (2026-11-19):** cross-build `carver.exe` and `cargo test --no-run` binaries for `x86_64-pc-windows-gnu` in `rust:1-bookworm`, then run them in `debian:trixie --platform linux/amd64` with `wine` (Wine 10). Bookworm's Wine 8 can't: Rust's std needs `bcryptprimitives.dll`. Put the sources at `/w` and `carver.exe` at `/w/target/x86_64-pc-windows-gnu/debug/` (the paths baked into the tests). All carver-cli unit and CLI tests passed, and so did the agent smoke test.
- **Multi-drive flashing in step 2 (2026-11-30):** the core pipeline (`carver-flash`) and CLI (`carver flash --to A --to B ...`) already fanned out to several destinations; only the terminal UI was single-select. `tui::targets::Target` changed from `Drive { device: String }` to `Drives(Vec<String>)`. Space on a drive row toggles its membership without leaving step 2 (`Action::ToggleDrive`, handled in `App::on_target_action`); Enter confirms whatever is already checked, falling back to "just the highlighted row" when nothing is (so the old single-select muscle memory — just press Enter — still works unchanged). Host selection is still single (migration only ever targets one device); Space on a host/saved row behaves like Enter, same as before. `confirm_flash` now assesses every selected device, refuses if any is gone or unselectable, and sets `allow_system` if *any* of them is a system drive. Checkbox glyph is `[x]`/`[ ]` for drives (vs. `●`/`○` still used for hosts, which stay single-select). Test: `tui::app::tests::space_selects_several_drives_without_leaving_step_2` — catalogs a real bug found while writing it: an early version of the Enter handler re-added whatever drive the cursor was resting on (even if the user had just unchecked it with Space), because it unconditionally "ensured the current row's inclusion" instead of just confirming the checked set.

## Where work paused (2026-11-17)

**Flashing:** the (old) GUI flash flow worked as far as opening the raw device. Each step was seen to work:
- the admin prompt;
- the helper's root check and its drive checks;
- unmounting the drive;
- streaming the image from the GUI to the helper.

**Last error:** opening `/dev/rdisk4` *as root* failed with EPERM. My hypothesis, unconfirmed: macOS privacy protection (TCC), which charges raw disk access to the app responsible for the process. In development that's the terminal that ran `npm run tauri dev`.

The user was asked to:
1. grant that terminal Full Disk Access (or Files and Folders → Removable Volumes);
2. quit and reopen it;
3. retry from the GUI;
4. try `sudo target/debug/carver flash <img> --to /dev/disk4 --yes` from the same terminal.

The terminal UI now starts the helper with `sudo` from the same terminal, so it is attributed like the CLI; if `sudo carver flash` works, the terminal UI should too. If not, look at `/usr/libexec/authopen` (the UI gets an open fd for the raw device). The macOS error mapping is `open_error` in `crates/carver-drives/src/macos.rs`.

**First real write (2026-11-17):** a GUI flash on macOS reached 100%, then failed at the final sync with ENOTTY: `File::sync_all` is `F_FULLFSYNC` on macOS, which raw disks reject. Fixed with `DKIOCSYNCHRONIZE` in `crates/carver-drives/src/target.rs`; not yet re-run. Nothing has been run against sam-nuc yet; the Pi 5 has been migrated (see below).

**Migration from the device itself (2026-11-18): reported working on a Raspberry Pi through Raspberry Pi Connect, from release v0.1.0** (the repo was made public for it). for a Pi reachable only through Raspberry Pi Connect. `scripts/migrate-to-balena.sh` (a template; `scripts/render-migrate-script.sh` fills in the repo, tag and agent SHA-256s; `./create_releases.sh` builds the agents, renders it and publishes a GitHub release with `gh`; the user makes the repo public temporarily to test) takes `<balena user> <API token|-> <fleet> [--prepare-only]`, downloads the agent, runs `carver migrate prepare --fleet … --token-stdin`, waits 10 s, then `carver migrate commit --yes`. The Rust side is `carver-cloud` (whoami, fleet/device type pine queries, `GET /download?…&fileType=.gz`, `POST /download-config`) and `carver_migrate::prepare_from_fleet`. Checked against the live API without a token: the pine field names, and that `/download` accepts `version=latest` but ignores `Range`. The `curl` one-liner only works while the repo is public. Session tokens (JWTs) work as well as API keys; API keys are preferred because they can be revoked.

## Next steps, in order

1. **Try the terminal UI in a real terminal**, then **get a first real flash through on macOS** with it (see above). Then try Linux, then Windows.
   - **`authopen` is wired into the real flash path on macOS** (see the privilege section above): `open_device` uses it, and neither `carver flash` nor the terminal UI need `sudo`/elevation there any more. What's left here is the actual real-drive test: flash a real USB stick (or SD card) with `carver flash <img> --to /dev/diskN --yes` (no `sudo`) from a normal terminal, and from the terminal UI, and confirm the Touch ID/password prompt appears and the write actually completes — this exercises the new code path for the first time outside unit tests.
2. **Linux migration: a takeover rewrite from scratch** (the user's choice, not a port). Use upstream takeover only as a reference (summary in `docs/architecture.md` §6).
   - **Built (2026-11-17), up to prepare; not yet run on a real device:**
     - `carver-image`: `Image::balena()` reads `resin-boot`/`flash-boot` (fatfs, read-only) for `device-type.json`, `os-release` and `config.json`; `check_config` checks a config against the image. `BalenaConfig` never shows `apiKey`/`deviceApiKey`.
     - `carver-migrate` (new crate, runs on the target): `Machine::detect` (model, boot disk via `/proc/self/mountinfo` + sysfs, refuses LVM/dm root, memory, free space, network stack), `check` (CPU, Pi model ↔ device type table, disk size, memory ≥ image file + 256 MiB for commit, space), `capture_network` (NM Wi-Fi/Ethernet profiles copied; `wpa_supplicant` networks converted to NM keyfiles), `prepare` (stages `image`, `config.json`, `network/*.nmconnection` in `/var/lib/carver`, root-only; `state.json` world-readable, no secrets). Everything reads through a root path so it is tested against a fake `/proc`/`/sys`.
     - Agent CLI: `carver migrate check` (no root) and `carver migrate prepare` (root).
     - Operator: `carver remote migrate <host> --image … [--config …]` = `carver_remote::prepare_migration`: local image/config check and SHA-256, agent push, device check, resumable image upload to `~/.carver/image` (with an `image.sha256` marker so a resume never mixes images), config upload (0600, deleted after), then `sudo carver migrate prepare` streaming its stage events back (`Session::exec_streaming`).
     - UI: step 1 shows balenaOS details; the migrate step has config.json (image's or picked in the file browser), a sudo password field for key logins, *Prepare migration*, and a prepared summary.
   - **Root on the target (decided 2026-11-17):** `sudo -n` if it needs no password; otherwise `sudo -S -p ''` with the password on stdin (password logins reuse the SSH password; key logins ask for it). Root logins skip sudo.
   - **Test target:** the user's Raspberry Pi running Raspberry Pi OS (needs a 64-bit kernel: agents are x86_64/arm64 only). sam-nuc (Ubuntu, x86_64) is still available. Either may be wiped only after the user confirms. Flasher images are refused for migration (generic x86 balenaOS downloads are often flashers; extracting the inner image is still to do).
   - **Prepare ran successfully on the user's Raspberry Pi 5** (Raspberry Pi OS, `/dev/mmcblk0` 31.9 GB, raspberrypi5 balenaOS 7.4.2, config.json from the image, Ethernet/DHCP) on 2026-11-17.
   - **Commit worked on the Pi 5 (2026-11-17):** it came back as balenaOS 2026.7.2 and shows online and idle in fleet `sam_duffield/new-etcher-test` (checked with `balena device list`). Carver had shown the version as 7.4.2 because it read `META_BALENA_VERSION` (the meta-balena layer version) from `os-release`; it now prefers `VERSION_ID`. The user has not yet said how far progress streamed before the link dropped.
   - **How commit works.** It does *not* replace PID 1 as the earlier plan said: `carver migrate commit` checks (state, boot disk, `MemAvailable` ≥ image + 192 MiB, refuses UEFI, stops an active hardware watchdog via systemd `RuntimeWatchdogUSec=0` or refuses), copies agent/image/config/network into a tmpfs at `/run/carver-commit`, and `exec`s the hidden `migrate commit-worker` from there (`setsid`, SIGHUP/TERM ignored, `mlockall`). The worker turns swap off, unmounts FAT partitions on the boot disk, `FIFREEZE`s the rest (`/` last; undone on any failure), writes the image with `carver-flash` to the raw disk (no `O_EXCL`; fsync + `BLKFLSBUF` before verifying), installs `config.json` and `system-connections/*.nmconnection` into `resin-boot` with fatfs, then `reboot(RB_AUTOBOOT)` without syncing. A failed write is retried once; if it still fails the machine is *not* rebooted. Code: `crates/carver-migrate/src/{commit,sys}.rs`.
   - **Operator side:** `carver remote commit <host> --yes` / `carver_remote::commit_migration`, terminal UI *Switch to balenaOS…* with a confirmation. Losing the link after any `ExpectedDisconnect` stage is treated as expected; then it waits up to 15 min for an SSH banner on port 22222 at the same host.
   - If the freeze approach proves unreliable on other machines, fall back to takeover's PID 1 replacement (`docs/architecture.md` §6).
   - **Still to do:** UEFI (set the EFI boot entry), flasher images on x86 (extract the inner image), reporting progress through balenaCloud once the device registers.
3. **Windows migration:** a migrator rewrite on the same prepare/commit model. Use native APIs, not diskpart or netsh text parsing (see `docs/architecture.md` §7). Refuse if BitLocker is on unless the user explicitly overrides. Test on a Windows VM.
4. **Packaging:**
   - ship `carver` with `dist/agents/` next to it (`find_agent` looks there);
   - signing and notarisation;
   - push to a remote so CI can run. `.github/workflows/ci.yml` has never run, including the Windows arm64 agent job.
5. **Etcher parity leftovers:** HTTP (URL) source, DMG, clone drive, Raspberry Pi usbboot, updater, i18n.
   - **bmap sparse writes done (2026-11-30):** `BlockMap::mapped_byte_ranges()` (`crates/carver-image/src/meta.rs`) turns the already-parsed `.bmap` into sorted, merged byte ranges. `carver-flash`'s `Source.block_map` carries them through the pipeline: unmapped chunks are never sent to `write_at`, never hashed into the running checksum, and `verify()` skips reading them back too (bmap's contract is that unmapped bytes are don't-care, not necessarily zero, so verifying them would be wrong, not just wasteful). Progress still reaches 100%: each writer's position counter advances for skipped chunks too, since "nothing to do there" is itself forward progress. Wired through both paths: the CLI's direct `flash()` (reads `Image::metadata().block_map` itself) and the terminal UI → helper IPC path (`ImageRequirements.block_map` → `StreamedImage.block_map` as `carver_core::ipc::MappedRange`, since `carver-core` can't depend on `carver-image`). Proven end-to-end in `crates/carver-flash/tests/pipeline.rs`'s `sparse_write_skips_unmapped_ranges_and_still_verifies` (pre-fills the destination with a marker byte and checks it survives in unmapped regions); not yet tried flashing a real bmap-carrying image (balenaOS) to a real drive, since that's still blocked on the flashing-to-a-real-drive work above. HTTP (URL) source is still not done — etcher-sdk's own `http.ts` is `@deprecated`, supports only `Range`-gated resume and basic auth; worth doing better (bearer/token auth, graceful non-range fallback) rather than porting it as-is.

## Decisions the user made (don't relitigate)

- **UI (2026-11-19):** a ratatui terminal UI replaces the Tauri/React app. Bare `carver` opens it in a terminal; the one-line commands stay for scripts. The first milestone was Etcher parity.
- **Privilege:** the UI is unprivileged and starts an elevated `carver helper` for each flash, via `sudo` in the same terminal (UAC on Windows). Not "run the whole UI as root".
- **Privilege, macOS wired in (2026-11-30):** `crates/carver-drives/src/macos.rs`'s `open_device` now opens every raw device through `crates/carver-drives/src/authopen.rs` instead of a plain `open(2)`, so Carver itself never needs to be root on macOS. Confirmed against a real raw disk: `/usr/libexec/authopen -o 2 /dev/rdiskN` from an unprivileged terminal prompted Touch ID and returned without error, where `sudo carver flash` hit the TCC EPERM (see "Where work paused" below) — this clears the actual blocker, not just the `sudo` prompt. Cancelling the prompt fails with `AuthorizationCreate failed: The authorization was canceled by the user.` on stderr, which `authopen_failed` maps to `ErrorCode::Cancelled` (matches on "authorization" in the message). Both callers were updated to stop requiring elevation on macOS: `apps/carver-cli/src/write.rs`'s `OpenDrives::open` (shared by `carver flash` and `carver helper`) skips its `is_elevated()` precondition on macOS, and `apps/carver-cli/src/tui/elevate.rs` spawns the helper directly there (`needs_terminal()` is false, no `sudo` wrapping) since `authopen`'s prompt is its own GUI dialog, not a terminal one. `check_for_flash` and the rest of the untrusted-input checks still run before any open, unchanged. **Not yet run:** an actual flash to a real drive through this path (only the standalone `authopen` CLI invocation and the unit/integration tests have been checked; see "Next steps" below).
- **Privilege, direction for Linux (2026-11-30, not yet built):** same idea, UDisks2's `OpenDevice` over D-Bus/polkit, action `org.freedesktop.udisks2.open-device[-system]` — unverified, see open questions in docs/architecture.md. Linux keeps the root `sudo carver helper` for now.
- **Windows has no equivalent to `authopen`/UDisks2:** `\\.\PhysicalDriveN` write access is gated by a static ACL the I/O manager checks at `CreateFile`, not a brokered grant, so Windows keeps the UAC `carver helper` as is.
- **Low bandwidth:** migration must work over links of 1–5 MB/s, so no persistent tunnel; uploads and downloads are resumable.
- **Visible stages:** the user must *see* each stage, including the agent upload, with link health ("last reply Ns ago").
- **config.json:** supplied by the user; there is no balenaCloud login yet. The image comes from step 1 of the UI. Exception: the on-device path (`migrate prepare --fleet`, `migrate-to-balena.sh`) has balenaCloud generate it with the user's API token.
- **On-device migration script:** takes balenaCloud user name, API token and fleet as arguments and migrates without further confirmation (a 10 s Ctrl-C countdown).
- **Agents:** pre-built for Linux and Windows on x86_64 and arm64, uploaded over SSH. Never compile on the target.
- **Step 2:** A) USB drives; B) network devices, from an mDNS scan plus a typed address (Tailscale/VPN hosts, Windows PCs).
- **CLI parity:** the commands must offer everything the terminal UI does.

## Invariants to keep

- **The helper never opens user-supplied paths.** The UI streams the image (`carver_core::ipc` frames). The helper re-runs `carver_drives::check_for_flash` itself and treats the UI as untrusted. On Linux and Windows the helper is still root/Administrator; on macOS (2026-11-30) it isn't elevated at all — the only privilege crossing is `authopen`'s own prompt for the one device path it's about to open, inside `open_device`. The re-validation (and the UI/helper process split) stays, since it's still useful defense in depth, even though it's no longer a privilege boundary there.
- **Helper channel:** loopback TCP plus a 256-bit token, which lives in a 0600 file and never goes on a command line. The helper connects only to loopback addresses.
- **Bare `carver` never opens the UI without a terminal** (stdin and stdout both TTYs, no `--json`).
- **SSH host keys:**
  - trust a new key only after the user confirms its fingerprint (`UNKNOWN_HOST_KEY`, with the fingerprint in `error.detail`);
  - a changed key (`HOST_KEY_CHANGED`) is never accepted automatically;
  - keys live only in the user's OpenSSH `~/.ssh/known_hosts` (user's decision, 2026-11-19; `crates/carver-remote/src/known_hosts.rs`). Carver reads it forgivingly (skips lines it can't parse; understands hashed names, `*`/`?`, `!`, `@revoked`), asks the server for key types already recorded first, and appends `host key` / `[host]:port key` lines after a confirmed first login. `ssh-keygen -R` forgets a key. The old `<config dir>/carver/known_hosts.json` is no longer read.
- **Typed addresses** are parsed strictly (`TargetAddress`) and never interpolated into a shell. Windows commands go through PowerShell `-EncodedCommand`.
- **Secrets:** never log or persist passwords, and never log Wi-Fi passphrases. balenaCloud API tokens reach `carver` only via stdin or `BALENA_API_TOKEN` (never argv), go only to the HTTPS API host, and are never written to disk; the staged `config.json` holds only the provisioning key.
- **CLI contract:**
  - `--json` gives NDJSON events tagged by `type`, with camelCase fields;
  - exit codes are stable (0/1/2/3/4/5/130, see README);
  - nothing ever prompts without a TTY;
  - `carver schema` documents the outputs.
- **Shared state:** the UI and the commands share `<config dir>/carver/hosts.json`; `CARVER_CONFIG_DIR` overrides the location. Host keys are in `~/.ssh/known_hosts`, so tests that connect must set `HOME` to a temp folder, or they write to the real file.
- **README "Platform support" stays honest:** "built" means it compiles and passes clippy, "tested" means it ran there. Don't claim more.

## Building and testing

```sh
cargo build && cargo test && cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p carver-cli --no-default-features --all-targets -- -D warnings   # agent build (no UI)
cargo run                                            # the terminal UI (needs a real terminal)
scripts/build-agents.sh                              # agents into dist/agents (Docker)
```

**Linux and Windows checks** run in Docker; see `scripts/container-checks/README.md`.

**Remote end-to-end test without a real device:** run a throwaway OpenSSH server on localhost, then `remote check` against it. The test password is a literal; delete the config folder afterwards. Stop the container when done (`docker stop carver-sshd`).
```sh
docker run -d --rm --name carver-sshd -p 127.0.0.1:2222:2222 \
  -e PASSWORD_ACCESS=true -e USER_NAME=carver -e USER_PASSWORD=carver-test \
  lscr.io/linuxserver/openssh-server:latest
echo carver-test | CARVER_CONFIG_DIR=$TMPDIR/carver-e2e HOME=$TMPDIR/carver-e2e \
  target/debug/carver remote check 127.0.0.1:2222 --user carver --password-stdin --trust <fingerprint>
```

## Claude Code sandbox quirks (this machine)

- **cargo:** it can't write `~/.cargo`. Use `export CARGO_HOME=$TMPDIR/cargo-home` and allow `crates.io`, `index.crates.io` and `static.crates.io`.
- **Rust toolchain is stale (found 2026-11-30):** the installed `rustc`/`cargo` here is 1.78.0, older than this workspace's `rust-version` (1.88, for edition 2024 and `resolver = "3"`), so `cargo build`/`test`/`clippy` all fail immediately on the workspace manifest (`resolver` setting `3` is not valid`). `rustup update stable` also fails in the sandbox: it can't create a temp file under `~/.rustup/tmp` (not writable here). There's no newer toolchain available another way either (Homebrew's own network calls are blocked too). Ask the user to run `rustup update stable` (or any 1.88+ toolchain) outside the sandbox, then hand back any `cargo build`/`test`/`clippy` command for them to run and report the output, rather than trying it here again.
- **docker:** only works as a single standalone `docker …` call: no `cd`, pipes or redirects. Mount read-only, and pass scripts via a mounted folder.
- **Untestable in the sandbox:**
  - running the terminal UI interactively (no ptys, and tmux can't create its socket) and the sudo prompt;
  - sending mDNS (multicast sends get EPERM; receiving works);
  - `diskutil`;
  - raw disk access.

  Ask the user to run these from a normal terminal, not with `!`; a `!` command may run inside the sandbox.
- **Git:** the repo exists (`main`, no commits yet). Commit only when asked.
