# Project Carver

Carver brings together [balenaEtcher](https://github.com/balena-io/etcher), [takeover](https://github.com/balena-os/takeover) and [migrator](https://github.com/balena-os/migrator) as one Rust codebase. It will:

- flash OS images to drives (the job Etcher does today);
- migrate existing Linux and Windows devices onto balenaOS and into balenaCloud.

All the logic is in Rust. The `carver` binary has two thin front ends over the same library crates: an interactive terminal UI (ratatui), which opens when you run `carver` on its own, and one-line commands that you can chain in scripts and that agents can drive.

See [`docs/architecture.md`](docs/architecture.md) for the full design and roadmap.

## Status

As of 2026-12-07 ([`CLAUDE.md`](CLAUDE.md) has the detailed hand-over;
[`docs/etcher-parity.md`](docs/etcher-parity.md) tracks the Etcher-parity
milestone specifically — a feature-by-feature checklist, not duplicated
here):

| Crate | What it does | State |
|---|---|---|
| `carver-core` | Event/progress/stage protocol, error codes, cancellation | ✅ |
| `carver-image` | Raw, gzip, bzip2, xz, zstd, zip (nested too), MBR/GPT, `.meta` manifest, bmap; balenaOS boot partition (device type, version, `config.json`); `http(s)://` and `etcher://` URL sources. The CLI pipelines a URL flash (writing as it downloads) instead of downloading fully first; the terminal UI and GUI still download fully first | ✅ (DMG not yet) |
| `carver-flash` | Write to many destinations in parallel, retries, xxh3 verification, sparse (bmap) writes that skip unmapped regions | ✅ |
| `carver-drives` | Drive listing (macOS IOKit, Linux `lsblk`, Windows IOCTLs), Etcher's drive/image checks, unmount/lock and unbuffered raw writes | ✅ on macOS, including a real flash to a real USB stick (CLI, terminal UI and GUI, unprivileged via `authopen`); 🚧 built but not run against a real drive yet on Linux or Windows |
| `carver-remote` | mDNS discovery, SSH (host key trust-on-first-use, password/key login), OS/CPU detection, resumable agent and image upload with stage events, `sudo` with the password on stdin, remote *prepare* and *commit* | ✅ Linux migration run end to end on a Raspberry Pi 5; Windows next |
| `carver-migrate` | On the target: machine checks (model, boot disk, memory, free space), network capture (NetworkManager profiles, `wpa_supplicant` converted to NetworkManager), `prepare` staging under `/var/lib/carver`, `commit` (freeze the old system, write balenaOS from memory, install config, reboot) | ✅ run on a Raspberry Pi 5; not yet on x86 (UEFI refused for now) |
| `carver-cloud` | balenaCloud API client for the on-device path: API token check, fleet and device type lookup, balenaOS download, `config.json` generation with a provisioning key | ✅ run against balenaCloud from a Raspberry Pi (release v0.1.0); also tested against a fake API |
| `carver-cli` | Commands: `carver image inspect`, `carver drives list`, `carver hosts list/add/remove/probe`, `carver flash`, `carver remote check/migrate/commit`, `carver migrate check/prepare [--fleet]/commit` (on the target), `carver schema` | ✅ parity with the terminal UI |
| `carver-cli` (terminal UI) | `carver` / `carver tui`: in-terminal file browser; USB drives or network hosts; flashing through an elevated helper started with `sudo` (image streamed to it) with progress; migration (SSH login, host-key confirmation, config.json from the image or a picked file, upload and staging, then a confirmed switch-over, all with a stage timeline) | ✅ replaced the Tauri desktop app on 2026-11-19; migrated a Raspberry Pi 5 from macOS the same day, and has since flashed a real USB stick on macOS |
| `carver-cli` (`gui` feature) | `carver gui [--image <file>]`: a native window replicating Etcher's look (`egui`/`eframe`, pure Rust — no Electron, no webview), additive alongside the terminal UI. All three steps are real, flashing in-process (no helper), unprivileged on macOS via `authopen` | 🚧 off by default; flashing a real USB stick confirmed on macOS. Needs administrator rights on Linux/Windows (no elevation story yet there); Done/Failed screens are still placeholders |

Next up: packaging and distribution (see `docs/etcher-parity.md`'s closing
note) is most of what's left to call Etcher parity finished; separately,
Linux migration on x86 (UEFI boot entry, flasher images), then Windows
migration (the migrator rewrite).

## Platform support

What has been checked where, as of 2026-12-07. "Built" means it compiles and
passes clippy; "tested" means the test suite ran there.

The terminal UI replaced the Tauri desktop app on 2026-11-19. Rows that say
"from the GUI" record runs of the old desktop app, which drove the same
library calls the terminal UI now uses. On 2026-11-19 the terminal UI
migrated a Raspberry Pi 5 from macOS (Raspberry Pi OS → balenaOS, joined
balenaCloud, host key added to `~/.ssh/known_hosts`).

| | macOS | Linux | Windows |
|---|---|---|---|
| Image inspection, flashing to files | Tested | Tested (Debian container); agents tested in Alpine (arm64, and x86_64 emulated) | Tested under Wine 10 (x86_64, emulated): CLI tests and the agent; not yet on real Windows |
| Drive listing (`drives list`, terminal UI step 2A) | Tested on hardware (IOKit) | Tested against real `lsblk` (VM disks) | Built; untested |
| Flashing to drives (macOS: unprivileged, via `authopen`; Linux CLI as root, terminal UI via `sudo` helper; Windows: Administrator/UAC) | Tested: a real USB stick flashed cleanly from the CLI, terminal UI and GUI via `authopen` (2026-12-07), including a flash pipelined straight from a URL download | Built; not yet run against a real drive | Built; untested |
| Remote agent upload (`remote check`, terminal UI *Connect and check*) | Tested against an OpenSSH server in Docker (Linux arm64 target), including resume | Agent tested on Linux arm64 (Alpine) | Agent built (x86_64); untested |
| Migration prepare (`remote migrate`, terminal UI *Prepare migration*) | Run from the GUI against a Raspberry Pi 5 (Raspberry Pi OS, Ethernet); run again from the terminal UI on 2026-11-19 | `carver migrate check/prepare` run on that Pi; also tested against a fake `/proc`, `/sys` and `/etc` | Built (cross-compiled); Windows targets are refused for now |
| Migration from the device itself (`migrate-to-balena.sh`, `carver migrate prepare --fleet`) | n/a | Run on a Raspberry Pi through Raspberry Pi Connect from release v0.1.0 (2026-11-18, reported working); also tested against a fake balenaCloud API and a fake `/proc`, `/sys` and `/etc`. Not yet run on x86 | Not supported |
| Switch-over (`remote commit`, terminal UI *Switch to balenaOS*) | Run from the GUI against a Raspberry Pi 5; run again from the terminal UI on 2026-11-19 (the Pi joined balenaCloud) | `carver migrate commit` run on that Pi (Raspberry Pi OS → balenaOS 2026.7.2, joined its fleet); not yet run on x86. UEFI machines are refused for now | Not supported yet |
| Network discovery (`hosts list`, terminal UI step 2B) | Needs the Local Network permission | Built and unit-tested; not yet tried against a real LAN | Built; untested. Windows Defender Firewall asks to allow Carver on first scan |
| SSH reachability, saved hosts | Tested | Tested | Built |
| Terminal UI | Run: migrated a Raspberry Pi 5 (2026-11-19); flashed a real USB stick (2026-12-07) | Render tests pass (Debian container); not yet run in a real terminal | Render tests pass under Wine 10; not yet run in a real console |

Known platform caveats:
- **Windows:** mDNS shares UDP 5353 with Windows' own DNS Client. If the
  port can't be shared, the subnet sweep falls back to unicast replies, which
  the firewall may block. Windows PCs are best added by address.
- **Linux:** the sweep shares UDP 5353 with Avahi so replies arrive as normal
  mDNS, which ufw's default rules and firewalld's `mdns` service allow.
- **macOS raw disk access:** the old desktop app's helper, and later `sudo
  carver flash`, got "Operation not permitted" opening `/dev/rdiskN` even as
  root — macOS privacy protection (TCC), which checks the *app* responsible
  for the process (the terminal, for both of those). Fixed (2026-11-30):
  Carver no longer opens the raw device itself or needs to be root to do so.
  It asks `/usr/libexec/authopen` (a setuid helper built for exactly this:
  authorize, then open one named path and hand back the descriptor) for the
  device, which clears the TCC block and prompts with a normal macOS
  authentication dialog (Touch ID or password) the first time. `carver
  flash` and the terminal UI both work without `sudo` on macOS now.
  Confirmed end to end on 2026-12-07 with a real flash to a real USB stick
  from the CLI, the terminal UI and the GUI.

## Layout

```
crates/carver-core    shared protocol types (no OS dependencies)
crates/carver-image   image sources and formats
crates/carver-flash   write pipeline
crates/carver-drives  drive listing and drive/image compatibility checks
crates/carver-remote  network hosts: mDNS discovery, SSH, agent upload, remote prepare
crates/carver-migrate on-device migration: machine checks, network capture, staging
crates/carver-cloud   balenaCloud API calls for migrating straight into a fleet
apps/carver-cli       the `carver` binary: commands, and the terminal UI (src/tui/)
tests/fixtures        test images from etcher-sdk (see NOTICE)
scripts/              agent builds, the one-line migration script, Docker-based Linux/Windows checks
dist/agents/          pre-built migration agents (built, not committed)
docs/                 architecture and roadmap
```

## Build and test

```sh
cargo build
cargo test
cargo clippy --all-targets
```

The terminal UI is behind the `tui` Cargo feature, which is on by default.
Run it with `cargo run`, or `cargo run -- tui --image <file>`.

Linux and Windows checks run in Docker; see
[`scripts/container-checks/`](scripts/container-checks/README.md).

Size-optimised static build, used for the binary that gets pushed to devices being migrated (without the terminal UI):

```sh
cargo build --profile release-small -p carver-cli --no-default-features
```

## Using the terminal UI

Run `carver` on its own in a terminal (or `carver tui --image <file>` to start with an image selected). It follows Etcher's three steps:

1. **Image:** Enter opens a file browser. Type to filter, or paste a path or `http(s)://`/`etcher://` URL and press Enter. Tab shows all files.
2. **Target:** A) USB drives (`s` shows system drives; Space checks one or more to flash the same image to all of them at once, Enter confirms whatever is checked or just the highlighted drive if nothing is) or B) network devices: saved addresses, `a` to add one by address, and hosts found with mDNS (`h` shows hosts without SSH). `r` re-checks a host and `d` removes a saved address.
3. **Flash** a drive, after a confirmation, or **Migrate** a network device: SSH login (user, port, then a password or key; the port starts as the device's own, e.g. 22222 for balenaOS development images), host-key check, agent upload, `config.json`, *Prepare migration*, then *Switch to balenaOS*.

← and → move between the step list on the left and the current step on the right, whether or not anything is selected yet. In the step list, ↑/↓ choose a step; inside a step, ↑/↓ and Enter work as usual. In a text field ← moves the cursor first and leaves the field only from its start. Tab and Shift-Tab also change step. `q` (or Ctrl-C in a text field) quits. Logs go to `carver-tui.log` in the temp folder, not to the screen.

Without a terminal (in a script, or with `--json`), bare `carver` is a usage error (exit 2), so scripts never end up in the UI.

## Using the CLI

```sh
carver image inspect balena.img.zip
carver drives list --image raspios.img.xz              # add --all to include system drives
carver hosts list                                      # saved addresses + Linux/Windows hosts on the LAN (add --all for hosts without SSH)
carver hosts add 100.64.0.7                            # save a Tailscale/VPN host or Windows PC (shared with the terminal UI)
carver hosts remove 100.64.0.7
carver hosts probe 100.64.0.7                          # SSH reachability + OS guess, without saving
carver remote check sam-nuc.local --user sam           # SSH in, detect OS/CPU, upload and test the Carver agent
echo | carver remote check dev-device.local:22222 --user root --password-stdin   # an account with no password (balenaOS development images)
carver remote migrate pi.local --user pi --image balena-raspberrypi4-64.img.zip   # check, upload and stage a migration (changes nothing yet)
carver remote commit pi.local --user pi --yes          # ERASES the Pi's disk: switch it over to balenaOS, then wait for it
carver flash raspios.img.xz --to out1.img out2.img
carver --json flash image.img.gz --to out.img --yes   # NDJSON events on stdout
carver flash https://example.com/raspios.img.xz --to out.img   # downloads first, then flashes (etcher:// links work too)
carver schema                                          # JSON Schema of --json output
```

Writing to a drive erases it, so it needs `--yes`, and administrator rights:

```sh
sudo carver flash raspios.img.xz --to /dev/disk4 --yes        # macOS (Linux: /dev/sdX)
carver flash raspios.img.xz --to \\.\PhysicalDrive2 --yes    # Windows, from an Administrator terminal
```

System drives (internal, not removable) are refused unless you add `--allow-system-drive`.
The terminal UI runs unprivileged. For each flash it steps aside and runs
`sudo carver helper …` in the same terminal, so sudo asks for your password
there; on Windows it shows the UAC prompt instead. If Carver already runs as
root or Administrator, there is no prompt. The helper re-checks the request
itself. The terminal UI reads and decompresses the image and streams it to
the helper, which never opens files: macOS privacy protection stops root
reading your Downloads folder, and a root process should not open whatever
path it is handed.

The commands mirror the terminal UI: `drives list` is step 2A (system drives hidden unless `--all`), `hosts list` is step 2B (hosts without SSH hidden unless `--all`). Saved host addresses live in `<config dir>/carver/hosts.json` (`~/Library/Application Support/carver` on macOS, `~/.config/carver` on Linux, `%APPDATA%\carver` on Windows), shared by both; set `CARVER_CONFIG_DIR` to use another folder.

### Agent contract

- `--json` puts machine-readable output on stdout: one JSON object per line, tagged by `type` (`progress`, `destination_failed`, `done`, `failed`, …). Logs go to stderr.
- Nothing ever prompts. Overwriting an existing destination needs `--yes`.
- Exit codes are stable:

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | Failure (see the `failed` event's `error.code`) |
| 2 | Usage error |
| 3 | Precondition not met (e.g. missing `--yes`, invalid destination) |
| 4 | Partial failure: some destinations failed, others succeeded |
| 5 | Verification failed |
| 130 | Cancelled |

## Migrating a Raspberry Pi (or other Linux device) from the device itself

> **Prefer migrating from a separate machine.** If you can reach the device
> over SSH from another computer, use the Carver CLI there
> ([`carver remote migrate`](#preparing-a-migration), then
> [`carver remote commit`](#switching-over)) or the terminal UI instead of this method.
> That way:
>
> - the device is checked before anything is uploaded;
> - uploads resume after a dropped link;
> - you watch every stage from your own machine, which then waits for balenaOS
>   to come back;
> - your balenaCloud API key never goes to the device, because you supply
>   `config.json`.
>
> Use the method below only when all you have is a web-based terminal on the
> device itself, such as the remote shell of
> [Raspberry Pi Connect](https://www.raspberrypi.com/software/connect/).

From a shell on the device, one command downloads Carver, checks the device,
downloads balenaOS for your fleet and switches the device over. When it
reboots, the device joins your balenaCloud fleet.

> **This erases the device's boot disk.** Everything on it (the OS, your files,
> Raspberry Pi Connect itself) is replaced by balenaOS and cannot be
> recovered. Copy off anything you need first.

### What you need

- **A supported device:**
  - **Raspberry Pi 3, 4, 400, 5, Compute Module 4 or Zero 2 W**, running Raspberry Pi
    OS (or another Linux) with a **64-bit kernel**. `uname -m` must print
    `aarch64`. A 32-bit kernel (`armv7l`, `armv6l`) is refused. On a Pi 3 or
    later, install 64-bit Raspberry Pi OS, or add `arm_64bit=1` to
    `config.txt` and reboot. The Raspberry Pi 2 and Zero/Zero W cannot run a
    64-bit kernel.
  - **x86_64 PCs are not supported yet in practice.** UEFI machines are
    refused, and balenaCloud's generic x86 images are installer (flasher)
    images, which Carver cannot use yet.
  - **A plain disk layout:** `/` must be on an ordinary partition of the boot
    disk, not on LVM or an encrypted volume.
- **Root:** `sudo` on the device, plus `curl` and `sha256sum` (both are
  installed on Raspberry Pi OS).
- **Memory and space:** enough RAM to hold the compressed image during the
  switch-over (the image plus about 256 MiB), and the same again free on
  disk under `/var/lib`. Carver checks both and says if either is short.
- **Network:** a working internet connection. Ethernet with DHCP needs nothing
  more. Wi-Fi and other NetworkManager connections are copied into balenaOS,
  and older `wpa_supplicant` Wi-Fi settings are converted, so a device on
  Wi-Fi comes back on the same network.
- **A balenaCloud account:**
  - **your user name** (shown by `balena whoami`);
  - **a fleet** for the device. Its device type should match the device, e.g.
    *Raspberry Pi 5* for a Pi 5. A fleet of another device type works only if
    it has the same CPU architecture; Carver checks this before downloading
    anything.
  - **an API key:** create one in the balenaCloud dashboard's account
    preferences, or with `balena api-key generate carver`. You can revoke it
    once the device is online.

### Steps

Run these in the device's web terminal (for Raspberry Pi Connect, open a
*Remote shell* from [connect.raspberrypi.com](https://connect.raspberrypi.com)).

1. **Check the CPU:**

   ```sh
   uname -m      # must print aarch64 (or x86_64)
   ```

2. **Do a dry run.** `--prepare-only` runs every check, downloads balenaOS and
   gets a `config.json` for the fleet, then stops. Nothing about how the device
   runs changes. Replace the three values:

   ```sh
   curl -fsSL https://github.com/samuel-duffield1/project-carver/releases/latest/download/migrate-to-balena.sh \
     | sudo bash -s -- <balenaCloud user name> - <fleet> --prepare-only
   ```

   - `-` in place of the API key makes the script ask for it; what you type is
     not shown. You can also put the key there directly (see *Keeping the API
     key private* below).
   - `<fleet>` is the fleet's name if it is in your own organisation (e.g.
     `my-pis`), or `organisation/fleet` (e.g. `acme/my-pis`).

   Each stage prints as it runs:

   - signing in to balenaCloud;
   - finding the fleet;
   - checking the device: model, disk, memory and space, and the device type it
     will get;
   - downloading balenaOS, with a progress bar;
   - getting `config.json` from balenaCloud;
   - staging the image, `config.json` and network settings.

   It ends with a summary such as `Prepared: raspberrypi5 6.1.0 will replace
   /dev/mmcblk0 …` and the network connections that will be carried over. If a
   check fails, it says why and stops with nothing changed.

3. **Migrate.** Run the same command without `--prepare-only`:

   ```sh
   curl -fsSL https://github.com/samuel-duffield1/project-carver/releases/latest/download/migrate-to-balena.sh \
     | sudo bash -s -- <balenaCloud user name> - <fleet>
   ```

   It prepares again (downloading balenaOS again), then counts down from 10.
   **Press Ctrl-C during the countdown to stop**; after that the boot disk is
   erased. Carver writes balenaOS from memory, installs `config.json` and the
   network settings, and reboots. Your shell session (Raspberry Pi Connect or
   SSH) ends at some point during this. That is expected.

4. **Wait for the device in balenaCloud.** After the reboot, the device should
   appear in the fleet in the balenaCloud dashboard (or `balena device list
   --fleet <fleet>`) within a few minutes, depending on its connection. From
   then on, manage it through balenaCloud: Raspberry Pi Connect no longer runs
   on it.

### Keeping the API key private

You can put the key on the command line instead of `-`:

```sh
curl -fsSL …/migrate-to-balena.sh | sudo bash -s -- <user name> <API key> <fleet>
```

Other users of the device can then see it in the process list while the script
runs, and it stays in your shell history. On a device only you use, that may
not matter; otherwise use `-`. To pass it without typing it, set
`BALENA_API_TOKEN` and keep it through `sudo`:

```sh
read -rs BALENA_API_TOKEN && export BALENA_API_TOKEN    # paste the key, then Enter
curl -fsSL …/migrate-to-balena.sh | sudo --preserve-env=BALENA_API_TOKEN bash -s -- <user name> - <fleet>
```

The script hands the key to Carver through a pipe, never on a command line, and
Carver sends it only to `https://api.balena-cloud.com`. The key is never
written to disk. The device gets a separate provisioning key in its
`config.json`, which expires after 7 days.

### If something goes wrong

- **A check fails** (wrong CPU, fleet for another architecture, too little
  memory or space, API key refused): nothing has changed. Fix what it reports
  and run the command again. Preparing can be repeated; each run downloads
  balenaOS again and creates a new provisioning key.
- **The switch-over refuses to start:** for example, a hardware watchdog it
  cannot stop, or the device has too little free memory at that moment. The
  device carries on as before; the message says what to change.
- **Writing balenaOS fails partway:** the device keeps running from memory
  without rebooting, but its disk no longer holds a working system. Reflash
  the SD card or disk by hand (with Carver or balenaEtcher).
- **The device does not show up in the fleet:** give it time on slow links.
  If it never appears, check the network: a Wi-Fi network that needs a
  captive portal or was set up outside NetworkManager may not have carried
  over. Connect it with Ethernet, or reflash the disk with an image downloaded
  from the fleet.

### Exit codes

The script exits with Carver's [exit codes](#agent-contract): 3 for a failed
check or a refused API key, 2 for wrong arguments, 1 for other failures.

### Running Carver without the script

On the device, as root:

```sh
sudo BALENA_API_TOKEN=… carver migrate prepare --fleet org/fleet [--device-type …] [--os-version …]
sudo carver migrate commit --yes
```

`prepare --fleet` also takes `--user`, `--token-stdin` and `--balena-domain`
(for openBalena); `carver migrate prepare --help` lists them.

### Publishing a release

The `curl` command downloads the script from the latest GitHub release.
`./create_releases.sh` builds one locally and uploads it with the `gh` CLI. It:

- builds the static Linux agents (Docker);
- fills in [`scripts/migrate-to-balena.sh`](scripts/migrate-to-balena.sh) with
  the repository, the tag and the agents' SHA-256s;
- creates the release at the current commit, which must be committed and
  pushed.

`--dry-run` builds without publishing, and `--help` lists the other options.
The repository must be public for the anonymous download to work. The script
only runs an agent whose SHA-256 matches the one written into it.

## Migration agents

Migrating a device runs a pre-built `carver` agent on it; nothing is compiled
on the target. Carver detects the target's OS and CPU over SSH, uploads the
matching agent to `~/.carver/` in acknowledged 64 KiB chunks (resuming after a
dropped link, then checking its SHA-256) and runs it there.

Build the agents into `dist/agents/` with Docker:

```sh
scripts/build-agents.sh      # Linux x86_64 + arm64 (static musl), Windows x86_64
```

Windows arm64 (`aarch64-pc-windows-msvc`) is built by the `agent-windows-arm64`
CI job, because the cross toolchain cannot link it. Carver looks for agents in
`CARVER_AGENTS_DIR`, `agents/` next to the program, or `dist/agents/` in a
checkout.

### Preparing a migration

`carver remote migrate <host> --user <user> --image <balenaOS image> [--config config.json]`
(the terminal UI's *Prepare migration* button) runs these stages:

1. **Check the image** here: it must be a balenaOS image with a usable
   `config.json`, its own (balenaCloud images downloaded for a fleet carry
   one) or one passed with `--config`, for the same device type.
2. **Connect, detect the OS and upload the agent**, as `remote check` does.
3. **Check the device** (`carver migrate check` on the target, no root): CPU
   and model against the image's device type, boot disk size, memory (the
   image file is held in memory while switching over, so a compressed image
   needs less), free space. Nothing is uploaded if this fails.
4. **Upload the image** to `~/.carver/image` in acknowledged chunks, resuming
   after drops; skipped if the device already has it.
5. **Upload config.json** if one was supplied (mode 0600, removed once staged).
6. **Prepare** as root (`sudo carver migrate prepare` on the target): moves
   the image to `/var/lib/carver`, checks its SHA-256, stages `config.json`
   and the device's network settings there, root-only. Its stages stream
   back live.

Nothing about how the device runs changes. For `sudo`, password logins reuse the SSH password;
key logins read `CARVER_SUDO_PASSWORD` or prompt (Enter if `sudo` needs no
password). The password only goes to `sudo`'s standard input.

### Switching over

`carver remote commit <host> --user <user> --yes` (the terminal UI's *Switch to
balenaOS…*, after a confirmation) erases the machine's boot disk. On the
machine, `sudo carver migrate commit --yes`:

1. **Checks** that the staged image still matches, the boot disk is the one it
   was prepared for, there is free memory for the image, and no hardware
   watchdog would reset the machine mid-write (it asks systemd to stop one,
   and refuses if that fails). UEFI machines are refused for now: Carver does
   not set the EFI boot entry yet.
2. **Copies the agent, image and configuration into a tmpfs** and re-executes
   the agent from there with its memory locked, so it never reads the disk again.
3. **Stops writes to the disk** without shutting anything down: swap on it is
   turned off, FAT partitions are unmounted, and the other filesystems, `/`
   last, are frozen (`FIFREEZE`); programs that write to them just wait. If
   anything fails up to here, it is undone and the machine carries on.
4. **Writes balenaOS** to the raw disk and verifies it, then installs
   `config.json` and the network profiles (`system-connections/`) into `resin-boot`.
5. **Reboots** straight away (the `reboot` system call).

The SSH link usually lasts until the reboot, so progress streams back, but it
may drop any time after step 3; those stages show as *expected disconnect*.
Carver then waits up to 15 minutes for balenaOS to answer on its SSH port
(22222) at the same address. If writing fails partway, the machine is left
running from memory without rebooting, and its disk has to be reflashed by hand.

SSH host keys live in your OpenSSH `~/.ssh/known_hosts`
(`%USERPROFILE%\.ssh\known_hosts` on Windows), the same file `ssh` uses: a
host `ssh` already trusts is trusted by Carver too. A new host is added only
after you confirm its fingerprint (`--trust SHA256:…` on the CLI). A changed
key is refused; if you know why it changed (the OS was reinstalled, say),
remove the old one with `ssh-keygen -R <host>` (`ssh-keygen -R '[<host>]:<port>'`
for a port other than 22) and connect again.

## Licence

Apache-2.0. Includes code and test data derived from balena projects; see [NOTICE](NOTICE).
