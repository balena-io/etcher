//! `etcher`: the command-line front end. Designed to be driven by people and
//! by agents alike: `--json` switches every command to machine-readable
//! output (NDJSON events on stdout, logs on stderr), nothing ever prompts,
//! and exit codes are stable (see [`Exit`]). Run without a command in a
//! terminal, it opens the interactive terminal UI ([`tui`]).

mod elevate;
mod flash_client;
mod fmt;
#[cfg(feature = "gui")]
mod gui;
mod helper;
mod human;
#[cfg(feature = "gui")]
mod i18n;
mod settings;
mod telemetry;
#[cfg(feature = "tui")]
mod tui;
mod update;
#[cfg(feature = "usbboot")]
mod usbboot;
mod write;

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::{ArgAction, CommandFactory, Parser, Subcommand};
use etcher_core::{CancelToken, ErrorCode, EtcherError, Event, EventSink, NdjsonSink};
use etcher_drives::{AssessedDrive, ImageRequirements};
use etcher_flash::{FileTarget, FlashOptions, Target};
use etcher_image::{BalenaImage, Image, SourceInput, SourceMetadata};
use write::OpenDrives;

#[derive(Parser)]
#[command(name = "etcher", version, about = "Flash and clone disk images")]
struct Cli {
    /// Machine-readable output: NDJSON events on stdout, logs on stderr.
    #[arg(long, global = true)]
    json: bool,

    /// More logging on stderr (-v, -vv).
    #[arg(short, long, action = ArgAction::Count, global = true)]
    verbose: u8,

    /// Answer the crash/usage reporting consent question once and for all,
    /// non-interactively — same effect as `etcher telemetry on|off`, or
    /// answering whichever front end's own prompt/dialog would otherwise
    /// show (see `telemetry::apply_startup_consent`). `ETCHER_TELEMETRY_
    /// CONSENT` is the env var equivalent, for a script that would rather
    /// not add a flag.
    #[arg(long, global = true, value_enum)]
    telemetry: Option<TelemetryConsentArg>,

    /// Without a command, `etcher` opens the terminal UI (in a terminal only).
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum TelemetryConsentArg {
    On,
    Off,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect disk images.
    Image {
        #[command(subcommand)]
        command: ImageCommand,
    },
    /// List drives and whether they can be written to.
    Drives {
        #[command(subcommand)]
        command: DrivesCommand,
    },
    /// Write an image to one or more destinations.
    Flash(FlashArgs),
    /// Boot a Raspberry Pi Compute Module (in USB boot-loader mode) into
    /// mass-storage mode, without flashing it — see `drives list`'s
    /// `awaiting_usbboot` entries for the port to pass here.
    #[cfg(feature = "usbboot")]
    Usbboot(UsbbootArgs),
    /// Read a drive and write it to file(s) or other drive(s) — the reverse
    /// of `flash`.
    Clone(CloneArgs),
    /// Print the JSON Schemas of `--json` output.
    Schema,
    /// Check for a newer release, and install it with `--yes`.
    ///
    /// Notify-only otherwise: this always does a fresh check (unlike the
    /// background notice the other commands and front ends show, this
    /// ignores ETCHER_DISABLE_UPDATE_CHECK and the persisted toggle — an
    /// explicit `etcher update` always actually checks). Self-installing is
    /// only possible for an AppImage or a macOS `.app`; a `.msi` install
    /// downloads and launches the real Windows Installer instead of
    /// restarting in place, and `.deb`/`.rpm` installs (and anything this
    /// doesn't recognise) report a plain download link — see
    /// `update::apply`'s module doc for why those aren't self-installed.
    Update {
        /// Actually install the update, if one is available.
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Turn crash/usage reporting to balena.io on or off, or show its
    /// current state — see `telemetry`'s module doc for exactly what that
    /// means and what's sent. Off by default; never prompts.
    Telemetry {
        #[command(subcommand)]
        command: TelemetryCommand,
    },
    /// Open the interactive terminal UI (what `etcher` alone does in a terminal).
    #[cfg(feature = "tui")]
    Tui {
        /// Start with this image selected.
        #[arg(long)]
        image: Option<PathBuf>,
    },
    /// Open the native GUI window, replicating Etcher's look.
    #[cfg(feature = "gui")]
    Gui {
        /// Start with this image selected.
        #[arg(long)]
        image: Option<PathBuf>,
        /// Boot a detected Compute Module into mass-storage mode as soon
        /// as it's seen, with no "Boot" click needed. Still only once per
        /// Compute Module (tracked by its usbboot port) until it's
        /// unplugged and replugged, so a failed boot doesn't retry in a
        /// tight loop.
        #[arg(long)]
        auto_boot_usbboot: bool,
        /// How the Linux `.desktop` file and the Windows protocol-handler
        /// registry key (see `assets/gui/linux/io.balena.etcher.desktop`
        /// and `wix/main.wxs`) hand a clicked `etcher://` link to this
        /// binary: as a single trailing argument after `--`, not as
        /// `--image`'s value. That's deliberate, not cosmetic — `--` makes
        /// clap stop parsing flags, so a link containing a literal `"`
        /// that breaks out of the WiX command line's quoting lands here as
        /// one more rejected positional instead of being parsed as
        /// `--auto-boot-usbboot` or some other flag.
        #[arg(last = true)]
        link: Option<String>,
    },
    /// Installs the WinUSB driver this build was shipped with, covering
    /// every known Raspberry Pi boot-ROM device id (internal — triggered by
    /// `usbboot`/the GUI's
    /// "Boot" action after they hit the "no WinUSB driver bound" error, via
    /// an elevated relaunch of this same subcommand; see
    /// `etcher_usbboot::install_winusb_driver`'s own doc for the full
    /// picture). Must already run elevated: fails outright otherwise.
    #[cfg(all(windows, feature = "usbboot"))]
    #[command(hide = true)]
    InstallUsbbootDriver {
        /// Also write the outcome (`{"ok":{"reboot_needed":…}}` or
        /// `{"err":{…}}`) to this file: the elevated relaunch has no console
        /// shared with the process that started it, so this is how that
        /// process learns what happened beyond an exit code.
        #[arg(long)]
        result_file: Option<PathBuf>,
    },
    /// Elevated helper started by the terminal UI (internal).
    #[command(hide = true)]
    Helper {
        /// Terminal UI address to connect back to (loopback only).
        #[arg(long)]
        connect: String,
        /// File holding the token that proves the terminal UI started us.
        #[arg(long)]
        token_file: PathBuf,
        /// Append logs here: the terminal UI cannot see the helper's output.
        #[arg(long)]
        log_file: Option<PathBuf>,
        /// Fork into the background at once, so the `sudo` that started us
        /// returns as soon as the password is accepted (Unix).
        #[arg(long)]
        detach: bool,
    },
}

#[derive(Subcommand)]
enum ImageCommand {
    /// Show format, size, partitions and metadata of an image.
    Inspect {
        /// Image file (raw, .gz, .bz2, .xz, .zst, .zip, or nested).
        source: PathBuf,
    },
}

#[derive(Subcommand)]
enum TelemetryCommand {
    /// Turn crash/usage reporting on. Opt-in, so this is the only thing
    /// that ever does.
    On,
    /// Turn crash/usage reporting off.
    Off,
    /// Show whether it's currently on, and why if an env var is overriding
    /// the persisted setting.
    Status,
    /// Deliberately panic, to check a crash report actually reaches the
    /// configured Sentry destination end to end. Debug builds only — never
    /// compiled into a release binary.
    #[cfg(debug_assertions)]
    TestCrash,
}

#[derive(Subcommand)]
enum DrivesCommand {
    /// List drives. System drives are hidden unless `--all` is given.
    List {
        /// Check each drive against this image (size, source drive).
        #[arg(long)]
        image: Option<PathBuf>,

        /// Include system drives.
        #[arg(long)]
        all: bool,
    },
}

#[derive(clap::Args)]
struct FlashArgs {
    /// Image file to write.
    source: PathBuf,

    /// Destination(s): drives (`/dev/disk4`, `/dev/sdb`, `\\\\.\\PhysicalDrive1`,
    /// see `etcher drives list`) or image files. Several are written in parallel.
    #[arg(long = "to", required = true, num_args = 1..)]
    to: Vec<PathBuf>,

    /// Skip reading the destinations back to verify them.
    #[arg(long)]
    no_verify: bool,

    /// Confirm erasing drives and overwriting existing files.
    #[arg(short = 'y', long)]
    yes: bool,

    /// Allow writing to drives that look like system drives.
    #[arg(long)]
    allow_system_drive: bool,
}

#[derive(clap::Args)]
#[cfg(feature = "usbboot")]
struct UsbbootArgs {
    /// Port to boot, from `drives list`'s `awaiting_usbboot` entries
    /// (the bare port key, or the same value prefixed with `usbboot:`).
    #[arg(long = "to")]
    to: String,
}

#[derive(clap::Args)]
struct CloneArgs {
    /// Drive to read from (see `etcher drives list`). Not unmounted first:
    /// cloning a drive that's actively being written to elsewhere can give
    /// an inconsistent image, the same caveat any raw disk read has.
    #[arg(long = "from")]
    from: PathBuf,

    /// Destination(s): drives or image files. Several are written in parallel.
    #[arg(long = "to", required = true, num_args = 1..)]
    to: Vec<PathBuf>,

    /// Skip reading the destinations back to verify them.
    #[arg(long)]
    no_verify: bool,

    /// Confirm erasing drives and overwriting existing files.
    #[arg(short = 'y', long)]
    yes: bool,

    /// Allow writing to drives that look like system drives.
    #[arg(long)]
    allow_system_drive: bool,
}

/// Process exit codes. Part of the CLI contract for agents: do not renumber.
#[derive(Clone, Copy, Debug)]
#[repr(u8)]
pub(crate) enum Exit {
    Success = 0,
    Failure = 1,
    // 2 is used by clap for usage errors.
    Precondition = 3,
    PartialFailure = 4,
    Validation = 5,
    Cancelled = 130,
}

impl From<ErrorCode> for Exit {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::Precondition
            | ErrorCode::InvalidDestination
            | ErrorCode::UnknownHostKey
            | ErrorCode::HostKeyChanged
            | ErrorCode::AuthFailed => Exit::Precondition,
            ErrorCode::Validation => Exit::Validation,
            ErrorCode::Cancelled => Exit::Cancelled,
            _ => Exit::Failure,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // The elevated helper never gets telemetry: it runs as root (Linux/
    // Windows) and can't see the invoking user's own consent setting
    // (`pkexec` strips the environment, and it doesn't share the invoking
    // user's config directory either) — see `telemetry`'s module doc.
    if !matches!(cli.command, Some(Command::Helper { .. })) {
        telemetry::apply_startup_consent(
            cli.telemetry.map(|t| matches!(t, TelemetryConsentArg::On)),
            cli.json,
        );
        telemetry::init();
        telemetry::install_panic_hook();
    }
    // Spawned before the real command runs, read back only just before exit
    // (see `notify_update`): one-shot commands are never slowed down or
    // changed by this, and `--json` never sees it at all — stdout's NDJSON/
    // single-object contract stays untouched either way.
    let update_check = (!cli.json).then(|| update::spawn_check(env!("CARGO_PKG_VERSION")));
    let exit = run(&cli);
    // Most real usage never touches a long-lived UI (`tui`/`gui`): a plain
    // `etcher flash`/`clone`/`usbboot` records its usage event and then
    // returns from `run` almost immediately, well before a background
    // thread started by `telemetry::record` would otherwise get scheduled —
    // so without this, those events are lost silently almost every time.
    telemetry::flush(std::time::Duration::from_secs(2));
    if let Some(rx) = update_check {
        notify_update(rx);
    }
    exit
}

fn run(cli: &Cli) -> ExitCode {
    let Some(command) = &cli.command else {
        return no_command(cli);
    };
    let log_file = match command {
        Command::Helper { log_file, .. } => log_file.clone(),
        #[cfg(feature = "tui")]
        Command::Tui { .. } => Some(tui::log_path()),
        _ => None,
    };
    init_logging(cli.verbose, log_file.as_deref());

    // `Tui`/`Gui` report their own `AppStarted` from inside `tui::run`/
    // `gui::run` (also the entry point from `no_command`'s double-click
    // path, which never reaches this match at all); `Helper` and
    // `Telemetry` aren't really "using" Etcher, so neither reports one.
    if !matches!(command, Command::Helper { .. } | Command::Telemetry { .. }) {
        #[cfg(feature = "tui")]
        let is_tui = matches!(command, Command::Tui { .. });
        #[cfg(not(feature = "tui"))]
        let is_tui = false;
        #[cfg(feature = "gui")]
        let is_gui = matches!(command, Command::Gui { .. });
        #[cfg(not(feature = "gui"))]
        let is_gui = false;
        if !is_tui && !is_gui {
            // Only a real CLI command reaches here (`Tui`/`Gui` ask through
            // their own prompt/dialog instead — see `tui::run`/`gui::App`).
            // Prompts only when nothing already settled it (a flag, an env
            // var) and there's an actual terminal to ask on; `--json` is
            // never prompted, even run by hand from a real terminal —
            // `main`'s `apply_startup_consent` already accepted it for this
            // session only (see that fn's own doc). A script/agent with no
            // TTY and no `--json` (unusual, but possible) is left undecided
            // rather than blocked on a prompt that will never get an answer.
            if !telemetry::is_decided() && !cli.json && std::io::stdin().is_terminal() {
                telemetry::prompt_consent_interactively();
            }
            telemetry::record(telemetry::Event::AppStarted {
                frontend: telemetry::Frontend::Cli,
            });
        }
    }

    let result = match command {
        Command::Image {
            command: ImageCommand::Inspect { source },
        } => inspect(source, cli.json),
        Command::Drives {
            command: DrivesCommand::List { image, all },
        } => list_drives(image.as_deref(), *all, cli.json),
        Command::Flash(args) => run_flash(args, cli.json),
        #[cfg(feature = "usbboot")]
        Command::Usbboot(args) => run_usbboot(args, cli.json),
        #[cfg(all(windows, feature = "usbboot"))]
        Command::InstallUsbbootDriver { result_file } => {
            run_install_usbboot_driver(cli.json, result_file.as_deref())
        }
        Command::Clone(args) => run_clone(args, cli.json),
        Command::Schema => schema(),
        Command::Update { yes } => run_update(*yes, cli.json),
        Command::Telemetry { command } => run_telemetry(command, cli.json),
        #[cfg(feature = "tui")]
        Command::Tui { image } => tui::run(image.clone(), cli.json),
        #[cfg(feature = "gui")]
        Command::Gui {
            image,
            auto_boot_usbboot,
            link,
        } => {
            // `link` (after `--`) wins over `--image` when both are somehow
            // given: it's how the OS protocol handlers (desktop file/WiX)
            // invoke this, so it reflects what the user actually clicked.
            let source = link.clone().map(PathBuf::from).or_else(|| image.clone());
            gui::run(source, *auto_boot_usbboot)
        }
        Command::Helper {
            connect,
            token_file,
            detach,
            ..
        } => helper::run(connect, token_file, *detach),
    };
    finish(cli, result)
}

/// Prints a one-line stderr warning if a newer version was already found by
/// the time the command is done — never blocks, and never affects the
/// command's own exit code. A bounded wait (not an unbounded `recv()`):
/// most real commands (flash, clone, a download) easily outlast the check,
/// but a near-instant one (`etcher schema`) might not, in which case this
/// silently finds nothing this time — same as "no update" — and the next
/// invocation picks up the result once the cache refresh (started here)
/// finishes in the background.
fn notify_update(rx: std::sync::mpsc::Receiver<Option<update::UpdateNotice>>) {
    if let Ok(Some(notice)) = rx.recv_timeout(std::time::Duration::from_millis(200)) {
        eprintln!(
            "warning: a newer version of Etcher is available (v{}): {}",
            notice.version, notice.url
        );
    }
}

/// Bare `etcher`: the terminal UI when a person is at a terminal; the native
/// GUI when it isn't (a double-clicked `Etcher.app`/`.desktop`/shortcut, a
/// Dock/Start-menu/Spotlight launch — none of which has a TTY on stdin or
/// stdout, on any of the three platforms); a usage error (exit 2) only for
/// `--json`, so scripts and agents still never land in a UI. This widens
/// what was, until 2026-12-12, a macOS-only exception for a packaged
/// `Etcher.app` (detected by `current_exe()` path): that case already had
/// no TTY either, so it's just the general "no TTY, not `--json`" rule's
/// first instance, not a separate case anymore.
///
/// A genuinely headless launch (a cron job, a systemd service, an SSH
/// session with no X forwarding, a CI step, an agent that forgot `--json`)
/// must still fail fast rather than hang waiting for a display that will
/// never appear — `linux_has_no_display_server`/`spawn_gui_watchdog` exist
/// for exactly that; see their own doc comments for why it takes both.
#[cfg_attr(not(any(feature = "tui", feature = "gui")), allow(unused_variables))]
fn no_command(cli: &Cli) -> ExitCode {
    #[cfg(feature = "tui")]
    if !cli.json && std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        init_logging(cli.verbose, Some(&tui::log_path()));
        return finish(cli, tui::run(None, false));
    }
    #[cfg(feature = "gui")]
    if !cli.json && !linux_has_no_display_server() {
        spawn_gui_watchdog();
        return finish(cli, gui::run(None, false));
    }
    Cli::command()
        .error(
            clap::error::ErrorKind::MissingSubcommand,
            "a command is required (the terminal UI opens only in a terminal)",
        )
        .exit()
}

/// Fast, Linux-only check: true only when neither `DISPLAY` nor
/// `WAYLAND_DISPLAY` is set, i.e. there is clearly no X11/Wayland socket to
/// connect to — skips even trying to open the GUI rather than let
/// `eframe`/`glow` attempt (and fail) a connection on its own. macOS and
/// Windows have no equivalent reliable env-var signal (a window server/
/// compositor is assumed present unless proven otherwise), so this always
/// returns `false` there; `spawn_gui_watchdog` is what catches a missing
/// display on those two.
#[cfg(feature = "gui")]
fn linux_has_no_display_server() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("DISPLAY").is_none_or(|v| v.is_empty())
        && std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty())
}

/// Spawns a background thread that ends the process if the GUI window
/// never actually starts rendering within a few seconds — the backstop for
/// what `linux_has_no_display_server` can't catch: macOS/Windows with no
/// window server session (this sandbox, an SSH session, a service account),
/// or a Linux `DISPLAY` that's set but stale/dead. `eframe::run_native`
/// blocks the thread that calls it (required to be the main thread on
/// macOS) with no built-in way to cancel it once called, so there is no
/// cooperative way back from a hang — ending the whole process is the only
/// way out. Confirmed needed: a bare, TTY-less launch in this sandbox (no
/// display server at all) hung indefinitely without this.
#[cfg(feature = "gui")]
fn spawn_gui_watchdog() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(5));
        if !gui::has_started() {
            eprintln!(
                "error: a command is required (the terminal UI opens only in \
                 a terminal, and the native GUI didn't start within 5s — is a \
                 display available?)"
            );
            std::process::exit(2);
        }
    });
}

fn finish(cli: &Cli, result: Result<Exit, EtcherError>) -> ExitCode {
    let exit = match result {
        Ok(exit) => exit,
        Err(error) => {
            if cli.json {
                NdjsonSink::new(std::io::stdout()).emit(Event::Failed {
                    error: error.clone(),
                });
            } else {
                eprintln!("error: {}", error.message);
                eprintln!("{}", error.code.user_message());
            }
            error.code.into()
        }
    };
    ExitCode::from(exit as u8)
}

fn init_logging(verbose: u8, log_file: Option<&Path>) {
    // fatfs warns about FAT layouts that mkfs.vfat (and so balenaOS) uses
    // routinely; only its errors matter here.
    let default = match verbose {
        0 => "warn,fatfs=error",
        1 => "info,fatfs=error",
        _ => "debug",
    };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(default));
    let file = log_file.and_then(|path| {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()
    });
    match file {
        Some(file) => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::sync::Mutex::new(file))
            .with_ansi(false)
            .init(),
        None => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .with_ansi(std::io::stderr().is_terminal())
            .init(),
    }
}

/// `etcher image inspect --json` output: the image's metadata, plus what
/// its boot partition says if it is a balenaOS image.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct InspectOutput<'a> {
    #[serde(flatten)]
    metadata: &'a SourceMetadata,
    balena: Option<BalenaImage>,
}

/// `etcher update --json` output: one plain JSON object, same convention as
/// `InspectOutput`/`drives list`'s (not an NDJSON event stream) — download/
/// apply progress during `--yes` goes to stderr instead (see `run_update`).
#[derive(serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct UpdateOutput {
    current_version: String,
    latest_version: String,
    applied: bool,
    message: String,
}

/// `drives list --json` output. Was a bare `Vec<AssessedDrive>` before
/// usbboot support; wrapped in an object so a Compute Module waiting in
/// boot ROM mode (not a drive yet) can be listed alongside ordinary
/// drives without ambiguity in a script parsing the array.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct DrivesListOutput {
    drives: Vec<AssessedDrive>,
    #[cfg(feature = "usbboot")]
    usbboot: Vec<usbboot::UsbbootEntry>,
}

/// Drops every event after the first `Done`/`Failed`. Needed only for a
/// pipelined URL flash: a zip's entry data can end (so the flash finishes
/// and emits `Done`) well before the rest of the file — its central
/// directory and end-of-central-directory record — has actually finished
/// downloading, so the download thread can still be emitting its own
/// `StageChanged` after that point. The CLI contract promises `Done`/
/// `Failed` is the last event on `--json`'s stdout; without this gate, a
/// late one from the still-running download thread could land after it.
struct TerminalGate<S> {
    inner: S,
    done: std::sync::atomic::AtomicBool,
}

impl<S: EventSink> TerminalGate<S> {
    fn new(inner: S) -> Self {
        Self {
            inner,
            done: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

impl<S: EventSink> EventSink for TerminalGate<S> {
    fn emit(&self, event: Event) {
        use std::sync::atomic::Ordering;
        if self.done.load(Ordering::Acquire) {
            return;
        }
        let terminal = matches!(event, Event::Done { .. } | Event::Failed { .. });
        self.inner.emit(event);
        if terminal {
            self.done.store(true, Ordering::Release);
        }
    }
}

/// Downloads `source` first if it names a URL (plain `http(s)://`, or
/// Etcher's `etcher://` deep-link scheme); otherwise returns it unchanged.
/// The returned `TempDir`, if any, must outlive every use of the path (it
/// deletes the file on drop) — including `etcher_flash::flash`, which
/// reopens it.
///
/// `stdout_progress`: `flash --json`'s stdout is already an NDJSON event
/// stream, so the download's `StageChanged` events belong there too. But
/// `inspect`/`drives list --json` print one plain JSON object, not an event
/// stream (tested, and depended on): their download progress goes to
/// stderr instead, so stdout still holds exactly that one object.
fn resolve_cli_source(
    source: &Path,
    json: bool,
    stdout_progress: bool,
) -> Result<(PathBuf, Option<tempfile::TempDir>), EtcherError> {
    match etcher_image::resolve_source(&source.to_string_lossy())? {
        SourceInput::Path(path) => Ok((path, None)),
        SourceInput::Url(request) => {
            let cancel = CancelToken::new();
            let (dir, path) = match (json, stdout_progress) {
                (true, true) => etcher_image::fetch_to_temp(
                    &request,
                    &NdjsonSink::new(std::io::stdout()),
                    &cancel,
                )?,
                (true, false) => etcher_image::fetch_to_temp(
                    &request,
                    &NdjsonSink::new(std::io::stderr()),
                    &cancel,
                )?,
                (false, _) => {
                    etcher_image::fetch_to_temp(&request, &human::StagePrinter::new(), &cancel)?
                }
            };
            Ok((path, Some(dir)))
        }
    }
}

fn inspect(source: &Path, json: bool) -> Result<Exit, EtcherError> {
    let (source, _temp) = resolve_cli_source(source, json, false)?;
    let image = Image::open(&source)?;
    let meta = image.metadata();
    let balena = image.balena()?.map(|b| b.image);
    if json {
        let out = InspectOutput {
            metadata: meta,
            balena,
        };
        println!(
            "{}",
            serde_json::to_string(&out).expect("metadata serialises")
        );
    } else {
        human::print_metadata(meta);
        if let Some(b) = &balena {
            human::print_balena(b);
        }
    }
    Ok(Exit::Success)
}

fn list_drives(image: Option<&Path>, all: bool, json: bool) -> Result<Exit, EtcherError> {
    let requirements = match image {
        Some(path) => {
            let (path, _temp) = resolve_cli_source(path, json, false)?;
            let opened = Image::open(&path)?;
            Some(ImageRequirements::new(&path, opened.metadata()))
        }
        None => None,
    };
    let mut drives: Vec<AssessedDrive> =
        etcher_drives::assess(etcher_drives::list()?, requirements.as_ref());
    let total = drives.len();
    if !all {
        drives.retain(|d| !d.drive.is_system);
    }
    #[cfg(feature = "usbboot")]
    let usbboot_entries = usbboot::list_entries();
    if json {
        let out = DrivesListOutput {
            drives,
            #[cfg(feature = "usbboot")]
            usbboot: usbboot_entries,
        };
        println!("{}", serde_json::to_string(&out).expect("drives serialise"));
    } else {
        human::print_drives(&drives, total - drives.len());
        #[cfg(feature = "usbboot")]
        human::print_usbboot_entries(&usbboot_entries);
    }
    Ok(Exit::Success)
}

fn run_flash(args: &FlashArgs, json: bool) -> Result<Exit, EtcherError> {
    let cancel = CancelToken::new();

    // `--json`'s download and flash events share one sink once the source
    // is a URL: a pipelined download runs on its own thread, concurrently
    // with the flash reading from it, and a single `NdjsonSink` serializes
    // each line under one lock, so the two can never interleave (see
    // `etcher_image::fetch_streaming`'s doc comment). Human output doesn't
    // need this: the download's own `StagePrinter` and the flash's own
    // `ProgressSink` only draw cosmetic progress bars, same as before
    // pipelining.
    let json_events: Option<Arc<dyn EventSink>> = json.then(|| {
        Arc::new(TerminalGate::new(NdjsonSink::new(std::io::stdout()))) as Arc<dyn EventSink>
    });

    // `_opened` (named so rustc doesn't warn it's unread) stays bound for
    // the rest of this function: a `StreamingDownload` cancels itself and
    // joins its thread on drop, so it must outlive the flash it feeds, not
    // just the match below.
    enum Opened {
        Local,
        // Held only for its `Drop`, never read.
        Streaming(#[allow(dead_code)] etcher_image::StreamingDownload),
    }
    let (image, _opened, telemetry_source) =
        match etcher_image::resolve_source(&args.source.to_string_lossy())? {
            SourceInput::Path(path) => {
                (Image::open(&path)?, Opened::Local, telemetry::Source::File)
            }
            SourceInput::Url(request) => {
                let events = match &json_events {
                    Some(sink) => sink.clone(),
                    None => Arc::new(human::StagePrinter::new()),
                };
                let download = etcher_image::fetch_streaming(&request, events, &cancel)?;
                let image =
                    Image::open_growing(&download.path, download.state.clone(), download.total)?;
                (image, Opened::Streaming(download), telemetry::Source::Url)
            }
        };

    #[cfg(feature = "usbboot")]
    let (usbboot_targets, rest): (Vec<&PathBuf>, Vec<&PathBuf>) = args
        .to
        .iter()
        .partition(|p| usbboot::parse_target(&p.to_string_lossy()).is_some());
    #[cfg(not(feature = "usbboot"))]
    let rest: Vec<&PathBuf> = args.to.iter().collect();

    #[cfg(feature = "usbboot")]
    if usbboot_targets.len() > 1 {
        return Err(EtcherError::new(
            ErrorCode::Precondition,
            "only one usbboot: target is supported per flash",
        ));
    }
    #[cfg(feature = "usbboot")]
    let booted_drive: Option<PathBuf> = match usbboot_targets.first() {
        Some(target) => {
            let target_str = target.to_string_lossy().into_owned();
            let port_key = usbboot::parse_target(&target_str).unwrap();
            Some(usbboot::boot_and_resolve(
                port_key,
                json_events.as_ref(),
                &cancel,
                true,
            )?)
        }
        None => None,
    };

    #[cfg_attr(not(feature = "usbboot"), allow(unused_mut))]
    let (mut devices, files): (Vec<&PathBuf>, Vec<&PathBuf>) =
        rest.into_iter().partition(|p| is_device_path(p));
    #[cfg(feature = "usbboot")]
    if let Some(path) = &booted_drive {
        devices.push(path);
    }
    let source_canon = std::fs::canonicalize(image.path())
        .map_err(|e| EtcherError::io(format!("opening {}", image.path().display()), e))?;
    check_files(
        &files,
        args.yes,
        |p| p == source_canon,
        "is the source image",
    )?;
    confirm_erase(&devices, args.yes)?;

    let reader = image.reader()?;
    let root_position = reader.root_position_handle();
    let source = etcher_flash::Source {
        size: image.metadata().size,
        compressed_size: image.metadata().compressed_size,
        reader: Box::new(reader),
        root_position,
        block_map: image
            .metadata()
            .block_map
            .as_ref()
            .map(etcher_image::BlockMap::mapped_byte_ranges),
    };
    let requirements = ImageRequirements::new(image.path(), image.metadata());
    let options = FlashOptions {
        verify: !args.no_verify,
        ..FlashOptions::default()
    };
    let targets = (devices.len() + files.len()) as u32;
    let verify = options.verify;
    let result = write_source(
        source,
        &requirements,
        &devices,
        &files,
        options,
        image.metadata().name.clone(),
        json_events,
        args.allow_system_drive,
        &cancel,
    );
    telemetry::record(telemetry::Event::FlashFinished {
        outcome: telemetry_outcome(&result),
        source: telemetry_source,
        targets,
        verify,
    });
    result
}

/// Maps a front end's own `Result<Exit, EtcherError>` to a telemetry
/// outcome: `Ok` (including `Exit::Cancelled`, since a cancelled flash
/// still returns `Ok` here — see `Exit`'s own variants) is success unless
/// the exit itself says otherwise, and any `Err` reports its `ErrorCode`'s
/// `Debug` name only, never the human message that goes with it (see
/// `telemetry::Outcome::Failed`'s own doc for why).
fn telemetry_outcome(result: &Result<Exit, EtcherError>) -> telemetry::Outcome {
    match result {
        Ok(Exit::Success) => telemetry::Outcome::Success,
        Ok(Exit::Cancelled) => telemetry::Outcome::Cancelled,
        Ok(exit) => telemetry::Outcome::Failed(format!("{exit:?}")),
        Err(e) => telemetry_outcome_for_error(e.code),
    }
}

/// Same mapping as [`telemetry_outcome`]'s `Err` arm, for a command whose
/// own result type isn't `Result<Exit, EtcherError>` (clone, usbboot: both
/// return their actual value on success, not an `Exit`).
fn telemetry_outcome_for_error(code: ErrorCode) -> telemetry::Outcome {
    if code == ErrorCode::Cancelled {
        telemetry::Outcome::Cancelled
    } else {
        telemetry::Outcome::Failed(format!("{code:?}"))
    }
}

#[cfg(feature = "usbboot")]
fn run_usbboot(args: &UsbbootArgs, json: bool) -> Result<Exit, EtcherError> {
    let cancel = CancelToken::new();
    let json_events: Option<Arc<dyn EventSink>> = json.then(|| {
        Arc::new(TerminalGate::new(NdjsonSink::new(std::io::stdout()))) as Arc<dyn EventSink>
    });
    let port_key = usbboot::parse_target(&args.to).unwrap_or(&args.to);

    let result = usbboot::boot_and_resolve(port_key, json_events.as_ref(), &cancel, true);
    telemetry::record(telemetry::Event::UsbbootBoot {
        outcome: match &result {
            Ok(_) => telemetry::Outcome::Success,
            Err(e) => telemetry_outcome_for_error(e.code),
        },
    });
    let drive = result?;

    if let Some(events) = &json_events {
        events.emit(Event::Done {
            bytes_written: 0,
            successful: vec![drive.display().to_string()],
            failed: Vec::new(),
        });
    } else {
        println!("{}", drive.display());
    }
    Ok(Exit::Success)
}

#[cfg(all(windows, feature = "usbboot"))]
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct InstallUsbbootDriverOutput {
    reboot_needed: bool,
}

/// Installs the WinUSB driver package this build was shipped with — see
/// `etcher_usbboot::install_winusb_driver`'s own doc for the full picture.
#[cfg(all(windows, feature = "usbboot"))]
fn run_install_usbboot_driver(
    json: bool,
    result_file: Option<&std::path::Path>,
) -> Result<Exit, EtcherError> {
    let result = etcher_usbboot::install_winusb_driver()
        .map(|reboot_needed| InstallUsbbootDriverOutput { reboot_needed });
    if let Some(path) = result_file {
        let text = serde_json::to_string(&usbboot::InstallResult::from(&result))
            .expect("install result serialises");
        // `create_new`, not a plain overwrite: the unelevated parent picked
        // this path and it must not already exist, so a symlink or junction
        // planted there in the gap before this elevated process reaches
        // this point can't redirect the write anywhere else.
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| EtcherError::io(format!("writing {}", path.display()), e))?;
    }
    let output = result?;
    let reboot_needed = output.reboot_needed;
    if json {
        println!(
            "{}",
            serde_json::to_string(&output).expect("install-usbboot-driver output serialises")
        );
    } else if reboot_needed {
        println!("WinUSB driver installed; Windows says a reboot is needed to finish.");
    } else {
        println!("WinUSB driver installed.");
    }
    Ok(Exit::Success)
}

/// Builds destinations from already-checked `devices`/`files` (overwrite,
/// erase confirmation and source-collision checks are the caller's job,
/// since what counts as "the source" differs between an image file and a
/// drive), opens any drives, runs the flash pipeline against `source`, and
/// reports the exit code. Shared by `flash` and `clone`: once the bytes are
/// assembled into a [`etcher_flash::Source`], writing them out is identical
/// either way — this is the whole reason `clone` stayed small.
#[allow(clippy::too_many_arguments)]
fn write_source(
    source: etcher_flash::Source,
    requirements: &ImageRequirements,
    devices: &[&PathBuf],
    files: &[&PathBuf],
    options: FlashOptions,
    progress_name: String,
    json_events: Option<Arc<dyn EventSink>>,
    allow_system_drive: bool,
    cancel: &CancelToken,
) -> Result<Exit, EtcherError> {
    let mut targets: Vec<Box<dyn Target>> = Vec::new();
    for path in files {
        let target = FileTarget::create(path)
            .map_err(|e| EtcherError::io(format!("opening {}", path.display()), e))?;
        targets.push(Box::new(target));
    }
    let drives = if devices.is_empty() {
        None
    } else {
        let names: Vec<String> = devices.iter().map(|d| d.display().to_string()).collect();
        let (drives, drive_targets) = OpenDrives::open(requirements, &names, allow_system_drive)?;
        targets.extend(drive_targets);
        Some(drives)
    };

    let result = if let Some(events) = &json_events {
        etcher_flash::flash_source(source, targets, &options, events.as_ref(), cancel)
    } else {
        let sink = human::ProgressSink::new(progress_name);
        let result = etcher_flash::flash_source(source, targets, &options, &sink, cancel);
        if let Ok(outcome) = &result {
            sink.finish(outcome);
        }
        result
    };
    if let Some(drives) = drives {
        drives.finish();
    }
    let outcome = result?;
    Ok(if outcome.failed.is_empty() {
        Exit::Success
    } else {
        Exit::PartialFailure
    })
}

/// Refuses to erase any drive destinations without `--yes`.
fn confirm_erase(devices: &[&PathBuf], yes: bool) -> Result<(), EtcherError> {
    if !devices.is_empty() && !yes {
        let list: Vec<String> = devices.iter().map(|d| d.display().to_string()).collect();
        return Err(EtcherError::new(
            ErrorCode::Precondition,
            format!(
                "this erases everything on {}; pass --yes to confirm",
                list.join(", ")
            ),
        ));
    }
    Ok(())
}

/// File destinations: require `--yes` to overwrite, refuse to list the same
/// file twice, and refuse any path `forbidden` flags as part of the source
/// (an image file being flashed onto itself; a clone destination that would
/// land back on the drive it's reading from).
fn check_files(
    files: &[&PathBuf],
    yes: bool,
    forbidden: impl Fn(&Path) -> bool,
    forbidden_msg: &str,
) -> Result<(), EtcherError> {
    let invalid = |msg: String| Err(EtcherError::new(ErrorCode::InvalidDestination, msg));
    let mut seen = std::collections::HashSet::new();
    for path in files {
        let meta = match std::fs::metadata(path) {
            Ok(meta) => Some(meta),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            // Anything else (e.g. access denied) could be a device or a file we
            // must not clobber, so refuse rather than guess.
            Err(e) => return Err(EtcherError::io(format!("checking {}", path.display()), e)),
        };
        let resolved = resolve(path);
        if !seen.insert(resolved.clone()) {
            return invalid(format!("{} is listed more than once", path.display()));
        }
        if forbidden(&resolved) {
            return invalid(format!("{} {forbidden_msg}", path.display()));
        }
        let Some(meta) = meta else {
            continue; // New file.
        };
        if !meta.is_file() {
            return invalid(format!(
                "{} is not a regular file or a drive Etcher recognises",
                path.display()
            ));
        }
        if !yes {
            return Err(EtcherError::new(
                ErrorCode::Precondition,
                format!(
                    "{} already exists; pass --yes to overwrite it",
                    path.display()
                ),
            ));
        }
    }
    Ok(())
}

fn run_clone(args: &CloneArgs, json: bool) -> Result<Exit, EtcherError> {
    let cancel = CancelToken::new();
    let json_events: Option<Arc<dyn EventSink>> = json.then(|| {
        Arc::new(TerminalGate::new(NdjsonSink::new(std::io::stdout()))) as Arc<dyn EventSink>
    });

    #[cfg(feature = "usbboot")]
    let resolved_from: PathBuf = match usbboot::parse_target(&args.from.to_string_lossy()) {
        Some(port_key) => usbboot::boot_and_resolve(port_key, json_events.as_ref(), &cancel, true)?,
        None => args.from.clone(),
    };
    #[cfg(not(feature = "usbboot"))]
    let resolved_from: PathBuf = args.from.clone();

    let source_drive = etcher_drives::find(&resolved_from.to_string_lossy())?;

    #[cfg(feature = "usbboot")]
    let (usbboot_targets, rest): (Vec<&PathBuf>, Vec<&PathBuf>) = args
        .to
        .iter()
        .partition(|p| usbboot::parse_target(&p.to_string_lossy()).is_some());
    #[cfg(not(feature = "usbboot"))]
    let rest: Vec<&PathBuf> = args.to.iter().collect();

    #[cfg(feature = "usbboot")]
    if usbboot_targets.len() > 1 {
        return Err(EtcherError::new(
            ErrorCode::Precondition,
            "only one usbboot: target is supported per clone",
        ));
    }
    #[cfg(feature = "usbboot")]
    let booted_to: Option<PathBuf> = match usbboot_targets.first() {
        Some(target) => {
            let target_str = target.to_string_lossy().into_owned();
            let port_key = usbboot::parse_target(&target_str).unwrap();
            Some(usbboot::boot_and_resolve(
                port_key,
                json_events.as_ref(),
                &cancel,
                true,
            )?)
        }
        None => None,
    };

    #[cfg_attr(not(feature = "usbboot"), allow(unused_mut))]
    let (mut devices, files): (Vec<&PathBuf>, Vec<&PathBuf>) =
        rest.into_iter().partition(|p| is_device_path(p));
    #[cfg(feature = "usbboot")]
    if let Some(path) = &booted_to {
        devices.push(path);
    }
    for device in &devices {
        let dest = etcher_drives::find(&device.to_string_lossy())?;
        if dest.device == source_drive.device {
            return Err(EtcherError::new(
                ErrorCode::InvalidDestination,
                format!("{} is the source drive", device.display()),
            ));
        }
    }
    check_files(
        &files,
        args.yes,
        |p| etcher_drives::drive_contains_path(&source_drive, p),
        "is on the source drive",
    )?;
    confirm_erase(&devices, args.yes)?;

    // Like `OpenDrives::open`: macOS gets per-device authorization from
    // `authopen` when it actually opens the drive, and never needs this
    // process itself to be elevated; Linux and Windows have no equivalent
    // for a raw read, so they need the same precondition writing already does.
    if !cfg!(target_os = "macos") && !etcher_drives::is_elevated() {
        let how = if cfg!(windows) {
            "run Etcher from an Administrator terminal"
        } else {
            "run it with sudo"
        };
        return Err(EtcherError::new(
            ErrorCode::Precondition,
            format!("reading a drive needs administrator rights; {how}"),
        ));
    }
    let block_device = etcher_drives::open_for_read(&source_drive)?;
    let root_position = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let source = etcher_flash::Source {
        size: Some(source_drive.size),
        compressed_size: None,
        reader: Box::new(etcher_flash::TargetReader::new(
            block_device,
            source_drive.size,
            root_position.clone(),
        )),
        root_position,
        block_map: None,
    };
    let requirements = ImageRequirements {
        size: Some(source_drive.size),
        ..Default::default()
    };

    let options = FlashOptions {
        verify: !args.no_verify,
        ..FlashOptions::default()
    };
    let result = write_source(
        source,
        &requirements,
        &devices,
        &files,
        options,
        // Distinct from a plain destination name: this is a read FROM the
        // drive, and the progress bar should not read like "writing to the
        // drive you're trying to back up."
        format!(
            "a copy of {} ({})",
            source_drive.description, source_drive.device
        ),
        json_events,
        args.allow_system_drive,
        &cancel,
    );
    telemetry::record(telemetry::Event::CloneFinished {
        outcome: telemetry_outcome(&result),
    });
    result
}

/// Raw device paths: `/dev/...` on Unix, `\\.\...` (e.g. `\\.\PhysicalDrive1`)
/// and `\\?\GLOBALROOT\...` on Windows.
fn is_device_path(path: &Path) -> bool {
    let s = path.to_string_lossy().replace('/', "\\");
    let lower = s.to_ascii_lowercase();
    lower.starts_with("\\\\.\\")
        || lower.starts_with("\\\\?\\globalroot")
        || (cfg!(unix) && path.starts_with("/dev"))
}

/// Absolute, symlink-free path for comparing destinations. For a file that
/// does not exist yet, resolve its directory instead.
fn resolve(path: &Path) -> PathBuf {
    std::fs::canonicalize(path)
        .or_else(|e| match (path.parent(), path.file_name()) {
            (Some(dir), Some(name)) => {
                let dir = if dir.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    dir
                };
                std::fs::canonicalize(dir).map(|d| d.join(name))
            }
            _ => Err(e),
        })
        .unwrap_or_else(|_| path.to_path_buf())
}

/// Checks for a newer release and, with `--yes`, installs it. See
/// `Command::Update`'s doc for the user-facing behavior and
/// `update::apply`'s module doc for the security model behind it.
fn run_update(yes: bool, json: bool) -> Result<Exit, EtcherError> {
    let current_version = env!("CARGO_PKG_VERSION");
    let tag = update::fetch_latest_release_tag().ok_or_else(|| {
        EtcherError::new(
            ErrorCode::Unreachable,
            "could not check for a new release; check the network connection",
        )
    })?;
    let Some(notice) = update::notice_for(current_version, &tag) else {
        print_update_output(
            json,
            &UpdateOutput {
                current_version: current_version.to_string(),
                latest_version: current_version.to_string(),
                applied: false,
                message: format!("Etcher v{current_version} is already up to date."),
            },
        );
        return Ok(Exit::Success);
    };

    if !yes {
        let message = match update::apply::how_to_update() {
            update::apply::Method::ManualLink => format!(
                "a newer version (v{}) is available; download it from {}",
                notice.version, notice.url
            ),
            _ => format!(
                "a newer version (v{}) is available; run `etcher update --yes` to install it",
                notice.version
            ),
        };
        return Err(EtcherError::new(ErrorCode::Precondition, message));
    }

    let cancel = CancelToken::new();
    let events: Box<dyn EventSink> = if json {
        Box::new(NdjsonSink::new(std::io::stderr()))
    } else {
        Box::new(human::StagePrinter::new())
    };
    let applied = update::apply::apply_update(&notice, events.as_ref(), &cancel)?;

    match applied {
        update::apply::Applied::LaunchedInstaller => {
            print_update_output(
                json,
                &UpdateOutput {
                    current_version: current_version.to_string(),
                    latest_version: notice.version.clone(),
                    applied: true,
                    message: "the Windows Installer has been launched; follow its prompts to finish updating"
                        .to_string(),
                },
            );
            Ok(Exit::Success)
        }
        update::apply::Applied::Relaunch { path } => {
            // Report success before attempting the relaunch itself: a
            // failed relaunch (an unusual environment, a blocked spawn)
            // shouldn't turn an update that already succeeded into a
            // reported failure — the new version is already installed
            // either way; only *restarting into it automatically* might
            // not have worked.
            print_update_output(
                json,
                &UpdateOutput {
                    current_version: current_version.to_string(),
                    latest_version: notice.version.clone(),
                    applied: true,
                    message: format!(
                        "Etcher has been updated to v{} and will now restart.",
                        notice.version
                    ),
                },
            );
            update::apply::relaunch(&path);
            Ok(Exit::Success)
        }
    }
}

/// `etcher telemetry on|off|status --json` output: one plain JSON object,
/// same convention as `UpdateOutput`.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct TelemetryStatusOutput {
    /// The persisted setting itself (what the GUI's Settings toggle and
    /// this command's `on`/`off` change) — doesn't account for an env var
    /// override; see `overridden_off_by_env`.
    enabled: bool,
    /// Set when `DO_NOT_TRACK` or `ETCHER_TELEMETRY=0` is forcing telemetry
    /// off regardless of `enabled` — see `telemetry::enabled_now`.
    overridden_off_by_env: bool,
    message: String,
}

fn run_telemetry(command: &TelemetryCommand, json: bool) -> Result<Exit, EtcherError> {
    match command {
        TelemetryCommand::On => telemetry::set_enabled(true),
        TelemetryCommand::Off => telemetry::set_enabled(false),
        TelemetryCommand::Status => {}
        #[cfg(debug_assertions)]
        TelemetryCommand::TestCrash => panic!("etcher telemetry test-crash: deliberate test panic"),
    }
    let enabled = telemetry::is_enabled();
    let overridden_off_by_env = enabled && telemetry::env_override_off();
    let message = match command {
        TelemetryCommand::On if !telemetry::has_any_destination() => {
            "Crash and usage reporting to balena.io is now on, but this build has nowhere to \
             send it (only an official release does)."
                .to_string()
        }
        TelemetryCommand::On => "Crash and usage reporting to balena.io is now on.".to_string(),
        TelemetryCommand::Off => "Crash and usage reporting to balena.io is now off.".to_string(),
        TelemetryCommand::Status if overridden_off_by_env => format!(
            "Crash and usage reporting to balena.io is {}, but DO_NOT_TRACK/ETCHER_TELEMETRY \
             is forcing it off for this run.",
            if enabled { "on" } else { "off" }
        ),
        TelemetryCommand::Status if enabled && !telemetry::has_any_destination() => {
            "Crash and usage reporting to balena.io is on, but this build has nowhere to send \
             it (only an official release does)."
                .to_string()
        }
        TelemetryCommand::Status => format!(
            "Crash and usage reporting to balena.io is {}.",
            if enabled { "on" } else { "off" }
        ),
        #[cfg(debug_assertions)]
        TelemetryCommand::TestCrash => unreachable!("panics above before reaching this match"),
    };
    let output = TelemetryStatusOutput {
        enabled,
        overridden_off_by_env,
        message,
    };
    if json {
        println!(
            "{}",
            serde_json::to_string(&output).expect("telemetry output serialises")
        );
    } else {
        println!("{}", output.message);
    }
    Ok(Exit::Success)
}

fn print_update_output(json: bool, output: &UpdateOutput) {
    if json {
        println!(
            "{}",
            serde_json::to_string(output).expect("update output serialises")
        );
    } else {
        println!("{}", output.message);
    }
}

fn schema() -> Result<Exit, EtcherError> {
    let schemas = serde_json::json!({
        "event": schemars::schema_for!(Event),
        "sourceMetadata": schemars::schema_for!(SourceMetadata),
        "imageInspect": schemars::schema_for!(InspectOutput<'static>),
        "drives": schemars::schema_for!(DrivesListOutput),
        "update": schemars::schema_for!(UpdateOutput),
        "telemetry": schemars::schema_for!(TelemetryStatusOutput),
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&schemas).expect("schemas serialise")
    );
    Ok(Exit::Success)
}

#[cfg(all(test, feature = "gui"))]
mod gui_link_arg_tests {
    use super::*;

    /// `gui --` (no link at all): the plain Linux `.desktop`/WiX launch with
    /// an empty `%u`, or just someone typing `etcher gui --` by hand. Must
    /// still open the GUI with no image preselected, not error out — this
    /// is the ordinary app-launcher path, not just the deep-link one.
    #[test]
    fn gui_with_trailing_dashes_and_no_link_parses() {
        let cli = Cli::try_parse_from(["etcher", "gui", "--"]).expect("parses");
        match cli.command {
            Some(Command::Gui { link, .. }) => assert_eq!(link, None),
            _ => panic!("expected Command::Gui"),
        }
    }

    /// The real deep-link shape: one URL after `--`.
    #[test]
    fn gui_with_one_link_after_dashes_parses() {
        let cli = Cli::try_parse_from(["etcher", "gui", "--", "etcher://x"]).expect("parses");
        match cli.command {
            Some(Command::Gui { link, .. }) => {
                assert_eq!(link.as_deref(), Some("etcher://x"))
            }
            _ => panic!("expected Command::Gui"),
        }
    }

    /// A link containing a literal `"` that broke out of the WiX command
    /// line's quoting, smuggling in an extra flag — must be rejected, not
    /// silently accepted as `--auto-boot-usbboot`: everything after `--` is
    /// positional, and `link` only takes one value.
    #[test]
    fn gui_with_smuggled_flag_after_dashes_is_rejected() {
        let result = Cli::try_parse_from([
            "etcher",
            "gui",
            "--",
            "etcher://x",
            "--auto-boot-usbboot",
            "",
        ]);
        assert!(result.is_err(), "expected a parse error");
    }
}
