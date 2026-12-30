//! The interactive terminal UI: what `etcher` opens when run without a
//! command in a terminal. Etcher's three steps — image, target, then flash
//! a USB drive — over the same library calls as the one-line commands.
//!
//! The UI runs unprivileged. Flashing starts the elevated `etcher helper`
//! through `sudo` in this terminal (UAC on Windows) and streams the image to
//! it ([`flash`]). Slow work runs on threads that report back as [`Msg`]s.

mod app;
mod browse;
mod doc;
mod flash;
mod fmt;
mod targets;
mod theme;

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use etcher_core::{ErrorCode, EtcherError, Event, Result};
use etcher_image::{BalenaBoot, SourceMetadata};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, KeyEventKind};
use ratatui::crossterm::{cursor, execute, terminal};

use crate::Exit;

/// How often the screen refreshes without input (for timers such as
/// "last reply 4s ago").
const TICK: Duration = Duration::from_millis(200);

/// Results of background work, sent to the UI thread.
pub enum Msg {
    ImageOpened {
        path: PathBuf,
        result: Result<SourceMetadata>,
    },
    /// A `http(s)://`/`etcher://` image download finished (or failed);
    /// `generation` matches it to the pick that started it, so a stale
    /// download can't clobber a newer pick.
    ImageDownloaded {
        generation: u64,
        result: Box<Result<(etcher_image::StreamingDownload, SourceMetadata)>>,
    },
    BalenaRead {
        path: PathBuf,
        result: Result<Option<BalenaBoot>>,
    },
    Drives(Result<Vec<etcher_drives::Drive>>),
    /// The elevated helper connected: the flash is under way.
    FlashConnected,
    Flash(Event),
    /// A newer release was found by the background update check (see
    /// `crate::update`). Sent at most once per run.
    UpdateAvailable(crate::update::UpdateNotice),
    /// `App::begin_update_apply`'s background thread reached a new
    /// download/verify stage — just the label, for a status line.
    UpdateApplyStage(String),
    /// `App::begin_update_apply`'s background thread finished, either way.
    UpdateApplyDone(Result<crate::update::apply::Applied>),
}

pub type Tx = mpsc::Sender<Msg>;

/// Where the UI's logs go: the screen is the UI's, so not stderr.
///
/// Lives under the same per-user-private directory `settings::config_dir`
/// uses, not the shared OS temp directory: a fixed name there is
/// predictable, and another local user could plant a symlink at it ahead
/// of a victim's `etcher tui` run, making this process append log lines
/// (drive paths, image metadata) to an attacker-chosen file instead.
/// `safe_fs::open_append_no_follow` (used wherever this is opened, in
/// `main::init_logging`) refuses to follow one there anyway, as defense in
/// depth — but a private directory means there is no shared location for
/// another user to plant anything in to begin with.
pub fn log_path() -> Option<PathBuf> {
    Some(crate::settings::private_dir()?.join("etcher-tui.log"))
}

pub fn run(image: Option<PathBuf>, json: bool) -> Result<Exit> {
    // `etcher tui` from a script: say so rather than fail to set up a screen.
    if json || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err(EtcherError::new(
            ErrorCode::Precondition,
            "the terminal UI needs a terminal (and no --json); scripts should use the other commands",
        ));
    }
    // Same consent question the CLI asks, and the same shared function
    // (both read stdin/stdout directly, before ratatui ever touches the
    // terminal) — a no-op if a flag/env var/earlier run already decided.
    // Stdin is already confirmed to be a real terminal by the guard above.
    if !crate::telemetry::is_decided() {
        crate::telemetry::prompt_consent_interactively();
    }
    crate::telemetry::record(crate::telemetry::Event::AppStarted {
        frontend: crate::telemetry::Frontend::Tui,
    });
    let (tx, rx) = mpsc::channel();
    spawn_update_check(tx.clone());
    let mut app = app::App::new(tx);
    if let Some(path) = image {
        app.open_initial_image(path);
    }
    let mut terminal = ratatui::try_init().map_err(|e| {
        ratatui::restore();
        EtcherError::io("starting the terminal UI", e)
    })?;
    let result = event_loop(&mut terminal, &mut app, &rx);
    ratatui::restore();
    result.map(|()| Exit::Success)
}

/// Forwards `update::spawn_check`'s one-shot result onto the same `Msg`
/// channel everything else here uses, instead of giving the event loop a
/// second receiver to poll: `event_loop` already drains `rx` every tick, so
/// this is the smallest way to plug it in. A long-running TUI session needs
/// no bounded wait the way the CLI's one-shot commands do (see `main.rs`'s
/// `notify_update`) — whenever the background check finishes, this just
/// sends it along.
fn spawn_update_check(tx: Tx) {
    let rx = crate::update::spawn_check(env!("CARGO_PKG_VERSION"));
    std::thread::spawn(move || {
        if let Ok(Some(notice)) = rx.recv() {
            let _ = tx.send(Msg::UpdateAvailable(notice));
        }
    });
}

fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut app::App,
    rx: &mpsc::Receiver<Msg>,
) -> Result<()> {
    let io = |e| EtcherError::io("drawing the terminal UI", e);
    while !app.quit {
        terminal.draw(|frame| app.render(frame)).map_err(io)?;
        if event::poll(TICK).map_err(io)?
            && let event::Event::Key(key) = event::read().map_err(io)?
            && key.kind != KeyEventKind::Release
        {
            app.on_key(key);
        }
        while let Ok(msg) = rx.try_recv() {
            app.on_msg(msg);
        }
        if let Some(request) = app.pending_flash.take() {
            app.start_flash(terminal, request);
        }
    }
    Ok(())
}

/// Hands the terminal back to the shell while `f` runs (for sudo's password
/// prompt), then takes it back and redraws from scratch.
pub fn suspended<T>(terminal: &mut DefaultTerminal, f: impl FnOnce() -> T) -> T {
    let mut out = std::io::stdout();
    let _ = terminal::disable_raw_mode();
    let _ = execute!(out, terminal::LeaveAlternateScreen, cursor::Show);
    let result = f();
    let _ = out.flush();
    let _ = terminal::enable_raw_mode();
    let _ = execute!(out, terminal::EnterAlternateScreen);
    let _ = terminal.clear();
    result
}
