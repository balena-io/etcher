//! The screen: three steps in a sidebar, the current step beside them, and
//! whatever dialog or file browser is open on top.

use std::path::PathBuf;
use std::sync::Arc;

use etcher_core::{Event, Result};
use etcher_drives::{ImageRequirements, Severity};
use etcher_image::{BalenaBoot, Image, SOURCE_EXTENSIONS, SourceMetadata};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Padding, Paragraph};
use ratatui::{DefaultTerminal, Frame};

use super::browse::{self, Browser};
use super::doc::Doc;
use super::flash::{self, FlashStep};
use super::targets::{self, Target, Targets};
use super::{Msg, Tx, fmt, theme};

/// Below this width the step list moves from a sidebar to a single line.
const SIDEBAR_MIN_WIDTH: u16 = 72;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Image,
    Target,
    Action,
}

impl Step {
    const ALL: [Step; 3] = [Step::Image, Step::Target, Step::Action];

    fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

/// The image picked in step 1, with what Etcher read from it.
struct Selected {
    path: PathBuf,
    metadata: SourceMetadata,
}

/// What the selected image's boot partition says.
enum BalenaState {
    NoImage,
    Reading,
    Other,
    Found(Box<BalenaBoot>),
}

/// Which panel has the keyboard: the step list (left) or the step (right).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Steps,
    Content,
}

enum Modal {
    ConfirmFlash {
        request: flash::Request,
        lines: Vec<Line<'static>>,
    },
    CancelFlash,
    ConfirmUpdate,
}

pub struct App {
    tx: Tx,
    pub quit: bool,
    /// A confirmed flash, started by the event loop (sudo needs the terminal).
    pub pending_flash: Option<flash::Request>,
    step: Step,
    panel: Panel,
    image: Option<Selected>,
    /// Keeps a downloaded image's temp file (and, while it's still
    /// streaming in, its background download thread) alive for as long as
    /// `image` points at it; `None` for a plain local file. Dropping this (a
    /// new pick, or quitting) deletes the file and, if the download hasn't
    /// finished yet, cancels it. Never moved out of here: `start_flash` only
    /// copies a cheap `(Arc<DownloadState>, u64)` snapshot into the flash
    /// `Request` (see `flash_client::Request::download`), so the download
    /// itself keeps running under `App`'s own ownership — a retry after a
    /// failed or cancelled flash (same image, still downloading) can reuse
    /// it instead of finding it already gone.
    image_temp: Option<etcher_image::StreamingDownload>,
    /// The image being opened.
    reading: Option<PathBuf>,
    /// A URL download in flight: `(generation, display_url)`. The
    /// generation lets a newer pick's result win even if an older download
    /// finishes later. `display_url` is already redacted (`UrlRequest::
    /// display`): a balenaCloud-style link's headers can carry a session
    /// token, which must never reach the screen.
    downloading: Option<(u64, String)>,
    download_generation: u64,
    image_error: Option<String>,
    balena: BalenaState,
    browser: Option<Browser>,
    /// Where the image browser opens next.
    image_dir: Option<PathBuf>,
    targets: Targets,
    target: Option<Target>,
    flash: FlashStep,
    modal: Option<Modal>,
    /// A one-off message in the footer, cleared by the next key.
    status: Option<String>,
    /// Set at most once per run, by `Msg::UpdateAvailable`. No toggle to
    /// turn this off lives here — the terminal UI has no settings screen to
    /// put one in (see `crate::update`'s module doc); `ETCHER_DISABLE_UPDATE_CHECK`
    /// and the GUI's persisted toggle (`update::is_check_enabled`) are both
    /// checked before this message is ever sent at all.
    update_notice: Option<crate::update::UpdateNotice>,
    /// State of a "press U to install" action, if one has happened this
    /// run. Separate from `flash.phase`: an update apply is its own
    /// background operation, not a flash.
    update_apply: UpdateApply,
}

/// Where a self-update-apply action is, mirroring `flash::Phase`'s shape
/// but kept separate since it tracks a different background operation.
enum UpdateApply {
    Idle,
    Applying { status: String },
    Failed(String),
}

impl App {
    pub fn new(tx: Tx) -> Self {
        Self {
            targets: Targets::new(&tx),
            tx,
            quit: false,
            pending_flash: None,
            step: Step::Image,
            panel: Panel::Content,
            image: None,
            image_temp: None,
            reading: None,
            downloading: None,
            download_generation: 0,
            image_error: None,
            balena: BalenaState::NoImage,
            browser: None,
            image_dir: None,
            target: None,
            flash: FlashStep::new(),
            modal: None,
            status: None,
            update_notice: None,
            update_apply: UpdateApply::Idle,
        }
    }

    /// Shared tail of handling an opened image, whether it came from a
    /// local pick or a download that may still be streaming in — `download`
    /// is that download's `(Arc<DownloadState>, u64)` snapshot (see
    /// `image_temp`'s doc), so the balena read below opens it the same
    /// growing-aware way (`open_growing`), rather than assuming the file is
    /// already complete.
    fn apply_image_result(
        &mut self,
        path: PathBuf,
        result: Result<SourceMetadata>,
        download: Option<(Arc<etcher_image::DownloadState>, u64)>,
    ) {
        match result {
            Ok(metadata) => {
                self.targets
                    .set_image(Some(ImageRequirements::new(&path, &metadata)));
                self.image = Some(Selected {
                    path: path.clone(),
                    metadata,
                });
                self.balena = BalenaState::Reading;
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let image = match download {
                        Some((state, total)) => Image::open_growing(&path, state, total),
                        None => Image::open(&path),
                    };
                    let result = image.and_then(|i| i.balena());
                    let _ = tx.send(Msg::BalenaRead { path, result });
                });
            }
            Err(e) => {
                self.image = None;
                self.image_error = Some(e.message);
                self.balena = BalenaState::NoImage;
                self.targets.set_image(None);
            }
        }
        self.reconcile_target();
    }

    fn busy(&self) -> bool {
        self.flash.busy()
    }

    /// Opens whatever was passed on the command line as `--image`: a plain
    /// path, a `http(s)://` URL, or an `etcher://` deep link wrapping one.
    /// Unlike `open_image`, this resolves the string first so a URL doesn't
    /// get treated as a (nonexistent) local file path — the same gate the
    /// "paste a URL" flow and the plain `etcher flash <source>` CLI command
    /// already go through. An invalid `etcher://` link (one that isn't
    /// wrapping an `http(s)://` URL) is refused, shown as an image error,
    /// rather than crashing or silently falling through to a bogus path.
    pub fn open_initial_image(&mut self, path: PathBuf) {
        match etcher_image::resolve_source(&path.to_string_lossy()) {
            Ok(etcher_image::SourceInput::Path(path)) => self.open_image(path),
            Ok(etcher_image::SourceInput::Url(request)) => self.open_image_url(request),
            Err(e) => self.image_error = Some(e.message),
        }
    }

    /// Opens an image in the background; opening may decompress its start.
    pub fn open_image(&mut self, path: PathBuf) {
        self.image_dir = path.parent().map(PathBuf::from);
        self.image_temp = None; // switching away from any previous download
        self.reading = Some(path.clone());
        self.image_error = None;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = Image::open(&path).map(|image| image.metadata().clone());
            let _ = tx.send(Msg::ImageOpened { path, result });
        });
    }

    /// Starts a `http(s)://` URL (or an `etcher://` link already unwrapped
    /// to one) downloading in the background, then opens it exactly like a
    /// local pick as soon as enough of it has arrived to read metadata from
    /// — not waiting for the whole thing, via `fetch_streaming`/
    /// `Image::open_growing` (the same pipelining the CLI's `etcher flash
    /// <url>` already does). The download keeps running afterward: see
    /// `image_temp`'s doc for how flashing picks it back up.
    pub fn open_image_url(&mut self, request: etcher_image::UrlRequest) {
        self.image_error = None;
        self.download_generation += 1;
        let generation = self.download_generation;
        self.downloading = Some((generation, request.display()));
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let cancel = etcher_core::CancelToken::new();
            let result = etcher_image::fetch_streaming(
                &request,
                std::sync::Arc::new(etcher_core::NullSink),
                &cancel,
            )
            .and_then(|download| {
                let metadata =
                    Image::open_growing(&download.path, download.state.clone(), download.total)?
                        .metadata()
                        .clone();
                Ok((download, metadata))
            });
            let _ = tx.send(Msg::ImageDownloaded {
                generation,
                result: Box::new(result),
            });
        });
    }

    pub fn start_flash(&mut self, terminal: &mut DefaultTerminal, mut request: flash::Request) {
        // A cheap copy, not a move: `image_temp` stays alive in `App` so a
        // retry after a failed or cancelled flash can pick the same
        // still-running download back up (see `image_temp`'s doc comment).
        request.download = self.image_temp.as_ref().map(|d| (d.state.clone(), d.total));
        self.flash.start(terminal, request, self.tx.clone());
    }

    /// Starts the self-update download/install in a background thread.
    /// Only called from `Modal::ConfirmUpdate`'s "yes", itself only
    /// reachable when `can_self_update()` was true at the moment `u` was
    /// pressed.
    fn begin_update_apply(&mut self) {
        let Some(notice) = self.update_notice.clone() else {
            return;
        };
        self.update_apply = UpdateApply::Applying {
            status: "Checking…".to_string(),
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let cancel = etcher_core::CancelToken::new();
            let stage_tx = tx.clone();
            let sink = move |event: Event| {
                if let Event::StageChanged(stage) = event {
                    let _ = stage_tx.send(Msg::UpdateApplyStage(stage.title));
                }
            };
            let result = crate::update::apply::apply_update(&notice, &sink, &cancel);
            let _ = tx.send(Msg::UpdateApplyDone(result));
        });
    }

    pub fn on_msg(&mut self, msg: Msg) {
        match msg {
            Msg::ImageOpened { path, result } => {
                if self.reading.as_ref() != Some(&path) {
                    return; // A newer pick is being read.
                }
                self.reading = None;
                self.apply_image_result(path, result, None);
            }
            Msg::ImageDownloaded { generation, result } => {
                if self.downloading.as_ref().map(|(g, _)| *g) != Some(generation) {
                    return; // A newer pick is being read.
                }
                match *result {
                    Ok((download, metadata)) => {
                        let path = download.path.clone();
                        let snapshot = (download.state.clone(), download.total);
                        self.image_temp = Some(download);
                        // `self.downloading` stays set: metadata is known,
                        // but the download itself may still be running —
                        // kept visible until it actually finishes
                        // (`reconcile_download`, polled every render) or a
                        // flash starts (which replaces this whole screen).
                        self.apply_image_result(path, Ok(metadata), Some(snapshot));
                    }
                    Err(e) => {
                        self.downloading = None;
                        self.image_temp = None;
                        self.apply_image_result(PathBuf::new(), Err(e), None);
                    }
                }
            }
            Msg::BalenaRead { path, result } => {
                if self.image.as_ref().map(|s| &s.path) != Some(&path) {
                    return;
                }
                self.balena = match result {
                    Ok(Some(boot)) => BalenaState::Found(Box::new(boot)),
                    Ok(None) | Err(_) => BalenaState::Other,
                };
            }
            Msg::Drives(drives) => {
                self.targets.on_drives(drives);
                self.reconcile_target();
            }
            Msg::FlashConnected => self.flash.on_connected(),
            Msg::Flash(event) => self.flash.on_event(event),
            Msg::UpdateAvailable(notice) => self.update_notice = Some(notice),
            Msg::UpdateApplyStage(status) => {
                self.update_apply = UpdateApply::Applying { status };
            }
            Msg::UpdateApplyDone(result) => match result {
                // `self.quit = true` (not `std::process::exit`): lets
                // `event_loop` exit its own loop normally so `mod.rs`'s
                // `run()` still restores the terminal before this process
                // goes away.
                Ok(crate::update::apply::Applied::Relaunch { path }) => {
                    crate::update::apply::relaunch(&path);
                    self.quit = true;
                }
                Ok(crate::update::apply::Applied::LaunchedInstaller) => {
                    self.quit = true;
                }
                Err(error) => {
                    self.update_apply = UpdateApply::Failed(error.message);
                }
            },
        }
    }

    /// Drops a drive that went away (not while it is being written).
    fn reconcile_target(&mut self) {
        if self.busy() {
            return;
        }
        let before = self.target.clone();
        self.targets.reconcile(&mut self.target);
        if self.target != before {
            self.on_target_changed();
        }
    }

    fn set_target(&mut self, target: Target) {
        self.set_target_opt(Some(target));
    }

    fn set_target_opt(&mut self, target: Option<Target>) {
        if self.target != target {
            self.target = target;
            self.on_target_changed();
        }
    }

    /// A new target was picked: put away a finished flash.
    fn on_target_changed(&mut self) {
        if !self.flash.busy() {
            self.flash = FlashStep::new();
        }
    }

    fn on_target_action(&mut self, action: targets::Action) {
        match action {
            targets::Action::None => {}
            targets::Action::Select(target) => {
                self.set_target(target);
                self.goto(Step::Action);
            }
            targets::Action::ToggleDrive(device) => {
                let mut devices = match &self.target {
                    Some(Target::Drives(devices)) => devices.clone(),
                    _ => Vec::new(),
                };
                match devices.iter().position(|d| *d == device) {
                    Some(i) => {
                        devices.remove(i);
                    }
                    None => devices.push(device),
                }
                self.set_target_opt((!devices.is_empty()).then_some(Target::Drives(devices)));
            }
            targets::Action::Status(message) => self.status = Some(message),
        }
    }

    fn goto(&mut self, step: Step) {
        if step != self.step && step != Step::Action && self.busy() {
            self.status = Some("Steps 1 and 2 are locked while this runs.".into());
            return;
        }
        if step == Step::Target {
            self.targets.start_scan(&self.tx);
        }
        self.step = step;
    }

    fn request_quit(&mut self) {
        if self.flash.busy() {
            self.status = Some("A flash is running: press Esc to cancel it first.".into());
        } else {
            self.quit = true;
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        self.status = None;
        if let Some(modal) = self.modal.take() {
            let yes = key.code == KeyCode::Char('y');
            let no = matches!(key.code, KeyCode::Char('n') | KeyCode::Esc);
            match modal {
                Modal::ConfirmFlash { request, .. } if yes => self.pending_flash = Some(request),
                Modal::CancelFlash if yes => {
                    self.flash.cancel();
                    // A flash reading a still-growing download can be
                    // blocked inside `GrowingReader`, waiting for more
                    // bytes — which `flash.cancel()`'s own `CancelToken`
                    // can't unblock on its own (it's separate from the
                    // download's). Also cancel the download itself so that
                    // read unblocks; `image_temp` stays in place (not
                    // dropped) so a retry still has the file, just no
                    // longer growing.
                    if let Some(download) = &self.image_temp {
                        download.cancel();
                    }
                }
                Modal::ConfirmUpdate if yes => self.begin_update_apply(),
                modal if !no => self.modal = Some(modal),
                _ => {}
            }
            return;
        }
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.request_quit();
            return;
        }
        if let Some(browser) = &mut self.browser {
            match browser.on_key(key) {
                browse::Outcome::Open => {}
                browse::Outcome::Cancelled => self.browser = None,
                browse::Outcome::Picked(path) => {
                    self.browser = None;
                    self.open_image(path);
                }
                browse::Outcome::PickedUrl(url) => {
                    self.browser = None;
                    self.open_image_url(url);
                }
            }
            return;
        }
        if self.panel == Panel::Steps {
            self.steps_key(key);
            return;
        }
        let handled = match self.step {
            Step::Image => self.image_key(key),
            Step::Target => self.target_key(key),
            Step::Action => self.action_key(key),
        };
        if handled {
            return;
        }
        if key.code == KeyCode::Left {
            self.panel = Panel::Steps;
            return;
        }
        self.global_key(key);
    }

    /// The step list has the keyboard: ↑↓ change step, → or Enter go into it.
    fn steps_key(&mut self, key: KeyEvent) {
        let index = self.step.index();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') if index > 0 => self.goto(Step::ALL[index - 1]),
            KeyCode::Down | KeyCode::Char('j') if index < 2 => self.goto(Step::ALL[index + 1]),
            KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ' | 'l') => {
                self.panel = Panel::Content
            }
            _ => self.global_key(key),
        }
    }

    /// Keys that work in either panel.
    fn global_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Tab => self.goto(Step::ALL[(self.step.index() + 1) % 3]),
            KeyCode::BackTab => self.goto(Step::ALL[(self.step.index() + 2) % 3]),
            KeyCode::Char(c @ '1'..='3') => self.goto(Step::ALL[c as usize - '1' as usize]),
            KeyCode::Char('q') => self.request_quit(),
            KeyCode::Char('u') if self.can_self_update() => {
                self.modal = Some(Modal::ConfirmUpdate);
            }
            _ => {}
        }
    }

    /// Whether "press U to install" should do anything right now: a notice
    /// is in, nothing else is already applying, this install can actually
    /// self-update (`.deb`/`.rpm` and anything unrecognised stay a plain
    /// link — see `update::apply`'s module doc), and — per the advisor's
    /// guidance — the UI is idle, never mid-flash/authorising.
    fn can_self_update(&self) -> bool {
        self.update_notice.is_some()
            && matches!(self.update_apply, UpdateApply::Idle)
            && matches!(self.flash.phase, flash::Phase::Idle { .. })
            && crate::update::apply::how_to_update() != crate::update::apply::Method::ManualLink
    }

    fn image_key(&mut self, key: KeyEvent) -> bool {
        if !matches!(key.code, KeyCode::Enter | KeyCode::Char(' ' | 'o')) {
            return false;
        }
        let dir = self
            .image_dir
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        self.browser = Some(Browser::new(
            "Select image",
            dir,
            Some(SOURCE_EXTENSIONS),
            true,
        ));
        true
    }

    fn target_key(&mut self, key: KeyEvent) -> bool {
        let (consumed, action) = self.targets.on_key(key, self.target.as_ref(), &self.tx);
        self.on_target_action(action);
        consumed
    }

    fn action_key(&mut self, key: KeyEvent) -> bool {
        self.flash_key(key)
    }

    fn flash_key(&mut self, key: KeyEvent) -> bool {
        match (&self.flash.phase, key.code) {
            (flash::Phase::Idle { .. }, KeyCode::Enter | KeyCode::Char('f')) => {
                self.confirm_flash();
                true
            }
            (
                flash::Phase::Authorising { .. } | flash::Phase::Running { .. },
                KeyCode::Esc | KeyCode::Char('c'),
            ) => {
                self.modal = Some(Modal::CancelFlash);
                true
            }
            (flash::Phase::Done { .. } | flash::Phase::Failed { .. }, KeyCode::Enter) => {
                self.flash = FlashStep::new();
                true
            }
            _ => false,
        }
    }

    /// Re-checks the drives (they may have changed since they were selected)
    /// and asks before erasing them.
    fn confirm_flash(&mut self) {
        let Some(selected) = &self.image else {
            self.status = Some("Select an image in step 1 first.".into());
            return;
        };
        let Some(Target::Drives(devices)) = &self.target else {
            self.status = Some("Select a target drive in step 2 first.".into());
            return;
        };
        let devices = devices.clone();
        let requirements = ImageRequirements::new(&selected.path, &selected.metadata);
        let assessed = match etcher_drives::list()
            .map(|drives| etcher_drives::assess(drives, Some(&requirements)))
        {
            Ok(assessed) => assessed,
            Err(e) => {
                self.flash.phase = flash::Phase::Failed { message: e.message };
                return;
            }
        };
        let mut drives = Vec::new();
        for device in &devices {
            match assessed.iter().find(|d| d.drive.device == *device) {
                Some(d) => drives.push(d.clone()),
                None => {
                    self.flash.phase = flash::Phase::Failed {
                        message: format!("{device} is no longer connected."),
                    };
                    return;
                }
            }
        }
        for drive in &drives {
            if !drive.selectable {
                let why: Vec<&str> = drive
                    .statuses
                    .iter()
                    .filter(|s| s.severity == Severity::Error)
                    .map(|s| s.label.as_str())
                    .collect();
                self.flash.phase = flash::Phase::Failed {
                    message: format!("{} can't be used: {}.", drive.drive.device, why.join(", ")),
                };
                return;
            }
        }
        let summary = if let [only] = drives.as_slice() {
            format!(
                "Everything on {} ({}, {}) will be lost, and {} written to it.",
                only.drive.device,
                crate::sanitize::sanitize(&only.drive.description),
                fmt::bytes(only.drive.size),
                crate::sanitize::sanitize(&selected.metadata.name)
            )
        } else {
            format!(
                "Everything on {} drives ({}) will be lost, and {} written to all of them.",
                drives.len(),
                drives
                    .iter()
                    .map(|d| d.drive.device.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                crate::sanitize::sanitize(&selected.metadata.name)
            )
        };
        let mut lines = vec![Line::from(summary), Line::default()];
        for drive in &drives {
            for warning in drive
                .statuses
                .iter()
                .filter(|s| s.severity == Severity::Warning)
            {
                let text = if drives.len() == 1 {
                    format!("⚠ {}", flash::warning_text(warning))
                } else {
                    format!("⚠ {}: {}", drive.drive.device, flash::warning_text(warning))
                };
                lines.push(Line::styled(text, theme::WARN));
            }
        }
        self.modal = Some(Modal::ConfirmFlash {
            request: flash::Request {
                image: requirements,
                devices,
                // Filled in by `start_flash` once this is actually
                // confirmed, not here (see `image_temp`'s doc comment).
                download: None,
            },
            lines,
        });
    }

    /// Clears `downloading` once the download it refers to has actually
    /// finished (success, error, or cancellation) — not just once its
    /// metadata was read, which can happen well before the rest of the file
    /// arrives. Polled every render (there's no further message the
    /// download thread sends after `Msg::ImageDownloaded`).
    fn reconcile_download(&mut self) {
        if self.downloading.is_some()
            && let Some(download) = &self.image_temp
            && download.state.is_finished()
        {
            self.downloading = None;
        }
    }

    pub fn render(&mut self, frame: &mut Frame) {
        self.reconcile_download();
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        match &self.update_notice {
            Some(notice) => {
                let right_text = match &self.update_apply {
                    UpdateApply::Applying { status } => format!("updating… {status} "),
                    UpdateApply::Failed(message) => format!("update failed: {message} "),
                    UpdateApply::Idle if self.can_self_update() => {
                        format!(
                            "update available: v{} (press u to install) ",
                            notice.version
                        )
                    }
                    UpdateApply::Idle => format!("update available: v{} ", notice.version),
                };
                let [left, right] = Layout::horizontal([
                    Constraint::Fill(1),
                    Constraint::Length(right_text.len() as u16),
                ])
                .areas(header);
                frame.render_widget(
                    Paragraph::new(Line::from(vec![
                        " Etcher".bold(),
                        Span::styled(" · flash and clone disk images", theme::MUTED),
                    ])),
                    left,
                );
                frame.render_widget(
                    Paragraph::new(Line::styled(right_text, theme::WARN))
                        .alignment(ratatui::layout::Alignment::Right),
                    right,
                );
            }
            None => frame.render_widget(
                Paragraph::new(Line::from(vec![
                    " Etcher".bold(),
                    Span::styled(" · flash and clone disk images", theme::MUTED),
                ])),
                header,
            ),
        }

        let main = if body.width >= SIDEBAR_MIN_WIDTH {
            let [sidebar, main] =
                Layout::horizontal([Constraint::Length(30), Constraint::Fill(1)]).areas(body);
            self.render_sidebar(frame, sidebar);
            main
        } else {
            let [tabs, main] =
                Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(body);
            let spans: Vec<Span> = Step::ALL
                .iter()
                .map(|s| {
                    let text = format!(" {} ", self.step_title(*s));
                    if *s == self.step && self.panel == Panel::Steps {
                        Span::styled(text, theme::SELECTED)
                    } else if *s == self.step {
                        Span::styled(text, theme::ACCENT.bold())
                    } else {
                        Span::styled(text, theme::MUTED)
                    }
                })
                .collect();
            frame.render_widget(Paragraph::new(Line::from(spans)), tabs);
            main
        };

        let focused = self.panel == Panel::Content;
        let block = Block::bordered()
            .border_style(if focused { theme::ACCENT } else { theme::MUTED })
            .title(format!(" {} ", self.step_title(self.step)).bold())
            .padding(Padding::horizontal(1));
        let inner = block.inner(main);
        frame.render_widget(block, main);
        match self.step {
            Step::Image => {
                let mut doc = Doc::new(inner.width);
                self.render_image(&mut doc);
                doc.render(frame, inner);
            }
            Step::Target => self
                .targets
                .render(frame, inner, self.target.as_ref(), focused),
            Step::Action => self.render_action(frame, inner),
        }

        frame.render_widget(
            Paragraph::new(match &self.status {
                Some(s) => Line::styled(format!(" {s}"), theme::WARN),
                None => Line::styled(format!(" {}", self.hints()), theme::MUTED),
            }),
            footer,
        );

        if let Some(browser) = &mut self.browser {
            browser.render(frame, body);
        }
        match &self.modal {
            Some(Modal::ConfirmFlash { lines, request }) => theme::dialog(
                frame,
                &format!("Erase {}?", request.devices.join(", ")),
                lines.clone(),
                "y erase it · n cancel",
                true,
            ),
            Some(Modal::CancelFlash) => theme::dialog(
                frame,
                "Cancel flashing?",
                vec![Line::from(
                    "The drive will probably be unusable until you flash it again.",
                )],
                "y cancel the flash · n keep going",
                false,
            ),
            Some(Modal::ConfirmUpdate) => {
                let version = self
                    .update_notice
                    .as_ref()
                    .map(|n| n.version.as_str())
                    .unwrap_or("?");
                theme::dialog(
                    frame,
                    &format!("Install v{version} and restart?"),
                    vec![Line::from(
                        "Etcher will download, verify, and restart into the new version.",
                    )],
                    "y install it · n cancel",
                    false,
                )
            }
            None => {}
        }
    }

    fn step_title(&self, step: Step) -> &'static str {
        match step {
            Step::Image => "1. Image",
            Step::Target => "2. Target",
            Step::Action => "3. Flash",
        }
    }

    fn step_summary(&self, step: Step) -> String {
        match step {
            Step::Image => match (&self.reading, &self.downloading, &self.image) {
                (Some(_), _, _) => "Reading…".into(),
                (None, Some(_), _) => "Downloading…".into(),
                (None, None, Some(s)) => crate::sanitize::sanitize(&s.metadata.name).into_owned(),
                (None, None, None) => "Not selected".into(),
            },
            Step::Target => match &self.target {
                Some(Target::Drives(devices)) => match devices.as_slice() {
                    [device] => match self.targets.drive(device) {
                        Some(d) => format!(
                            "{} ({})",
                            crate::sanitize::sanitize(&d.drive.description),
                            d.drive.device
                        ),
                        None => device.clone(),
                    },
                    devices => format!("{} drives selected", devices.len()),
                },
                None => "Not selected".into(),
            },
            Step::Action => self.flash.summary(),
        }
    }

    fn render_sidebar(&self, frame: &mut Frame, area: Rect) {
        let mut lines = Vec::new();
        for step in Step::ALL {
            let current = step == self.step;
            let title = format!(
                "{} {}",
                if current { "▸" } else { " " },
                self.step_title(step)
            );
            lines.push(if current && self.panel == Panel::Steps {
                Line::styled(title, theme::SELECTED.bold())
            } else if current {
                Line::styled(title, theme::ACCENT.bold())
            } else {
                Line::from(title)
            });
            let summary = self.step_summary(step);
            for row in super::doc::wrap(&summary, usize::from(area.width.saturating_sub(6)).max(10))
                .into_iter()
                .take(2)
            {
                lines.push(Line::styled(format!("    {row}"), theme::MUTED));
            }
            lines.push(Line::default());
        }
        frame.render_widget(
            Paragraph::new(lines).block(Block::bordered().border_style(
                if self.panel == Panel::Steps {
                    theme::ACCENT
                } else {
                    theme::MUTED
                },
            )),
            area,
        );
    }

    fn render_image(&self, doc: &mut Doc) {
        if let Some(path) = &self.reading {
            doc.text(&format!("Reading {}…", path.display()), theme::MUTED);
            doc.blank();
        }
        if let Some((_, url)) = &self.downloading {
            doc.text(&format!("Downloading {url}…"), theme::MUTED);
            doc.blank();
        }
        if let Some(e) = &self.image_error {
            doc.wrapped("✘ ", e, theme::ERROR);
            doc.blank();
        }
        if let Some(s) = &self.image {
            let m = &s.metadata;
            doc.detail("File", s.path.display().to_string());
            doc.detail("Name", m.name.clone());
            doc.detail(
                "Size",
                match m.size {
                    Some(size) => format!(
                        "{}{}",
                        fmt::bytes(size),
                        if m.is_size_estimated {
                            " (estimated)"
                        } else {
                            ""
                        }
                    ),
                    None => "unknown".into(),
                },
            );
            let formats: Vec<String> = m
                .formats
                .iter()
                .map(|f| format!("{f:?}").to_lowercase())
                .collect();
            doc.detail(
                "Format",
                if formats.is_empty() {
                    "raw".into()
                } else {
                    formats.join(" › ")
                },
            );
            if let Some(table) = &m.partition_table {
                doc.detail(
                    "Partitions",
                    format!(
                        "{} ({})",
                        table.partitions.len(),
                        format!("{:?}", table.kind).to_uppercase()
                    ),
                );
            }
            match &self.balena {
                BalenaState::Reading => doc.detail("balenaOS", "Reading…"),
                BalenaState::Found(boot) => {
                    doc.detail("balenaOS", fmt::balena(&boot.image));
                    doc.detail("config.json", fmt::config(boot.image.config.as_ref()));
                }
                BalenaState::NoImage | BalenaState::Other => {}
            }
            doc.blank();
        }
        doc.button(
            if self.image.is_some() {
                "Change image…"
            } else {
                "Flash from file…"
            },
            true,
            true,
            false,
        );
        doc.blank();
        doc.text(
            "Raw images (.img, .iso) or compressed ones (.zip, .gz, .xz, .bz2, .zst).",
            theme::MUTED,
        );
    }

    fn render_action(&self, frame: &mut Frame, area: Rect) {
        let mut doc = Doc::new(area.width);
        let drives: Vec<String> = match &self.target {
            Some(Target::Drives(devices)) => devices
                .iter()
                .map(|device| match self.targets.drive(device) {
                    Some(d) => format!(
                        "{} ({}, {})",
                        d.drive.device,
                        crate::sanitize::sanitize(&d.drive.description),
                        fmt::bytes(d.drive.size)
                    ),
                    None => device.clone(),
                })
                .collect(),
            None => Vec::new(),
        };
        let summary = (!drives.is_empty()).then(|| drives.join("; "));
        if let Some(s) = &self.image {
            doc.detail(
                "Image",
                crate::sanitize::sanitize(&s.metadata.name).into_owned(),
            );
        }
        if let Some(s) = &summary {
            doc.detail(
                if drives.len() == 1 { "Drive" } else { "Drives" },
                s.clone(),
            );
        }
        if self.image.is_some() || summary.is_some() {
            doc.blank();
        }
        let ready = match (&self.image, &summary) {
            (None, _) => Err("Select an image in step 1."),
            (_, None) => Err("Select a target drive in step 2."),
            (Some(_), Some(s)) => Ok(s.as_str()),
        };
        self.flash.render(&mut doc, ready);
        if self.panel == Panel::Steps {
            doc.hide_cursor();
        }
        doc.render(frame, area);
    }

    fn hints(&self) -> &'static str {
        if self.browser.is_some() {
            return "";
        }
        if self.panel == Panel::Steps {
            return "↑↓ choose a step · → or Enter open it · q quit";
        }
        match self.step {
            Step::Image => "Enter choose an image · ← steps · q quit",
            Step::Target if self.targets.editing() => "Enter save · Esc cancel",
            Step::Target => "↑↓ move · Space select drives · Enter continue · ← steps · q quit",
            Step::Action if self.flash.busy() => "Esc cancel · ← steps",
            Step::Action => "Enter flash · ← steps · q quit",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn screen(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| app.render(f)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol().to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn fixture(rel: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(rel)
    }

    #[test]
    fn walks_through_the_steps() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::new(tx);
        let text = screen(&mut app, 100, 30);
        assert!(text.contains("1. Image"), "{text}");
        assert!(text.contains("Flash from file"), "{text}");

        app.open_image(fixture("gz/etcher-test.img.gz"));
        // Wait for the image (and its balenaOS check) to be read. Skip this
        // machine's real drives: one plugged-in USB stick would be picked
        // automatically and change step 3.
        while app.reading.is_some() || matches!(app.balena, BalenaState::Reading) {
            let msg = rx.recv().unwrap();
            if !matches!(msg, Msg::Drives(_)) {
                app.on_msg(msg);
            }
        }
        let text = screen(&mut app, 100, 30);
        assert!(text.contains("etcher-test.img"), "{text}");
        assert!(text.contains("5.2 MB"), "{text}");

        // Set the step directly: `goto` would start a real network scan.
        app.step = Step::Target;
        assert!(screen(&mut app, 100, 30).contains("Drives"));
        app.step = Step::Action;
        let text = screen(&mut app, 100, 30);
        assert!(text.contains("3. Flash"), "{text}");
        assert!(text.contains("Select a target drive in step 2."), "{text}");

        // Narrow terminals get a tab line instead of the sidebar.
        let text = screen(&mut app, 60, 30);
        assert!(text.lines().nth(1).unwrap().contains("1. Image"), "{text}");

        app.on_key(key(KeyCode::Char('q')));
        assert!(app.quit);
    }

    fn test_drive(device: &str) -> etcher_drives::Drive {
        etcher_drives::Drive {
            device: device.to_string(),
            raw: device.to_string(),
            description: "Test USB".into(),
            size: 8_000_000_000,
            block_size: 512,
            bus_type: Some("USB".into()),
            mountpoints: vec![],
            is_system: false,
            is_read_only: false,
            is_removable: true,
            is_usb: true,
            is_card: false,
            is_virtual: false,
            usb_port: None,
        }
    }

    #[test]
    fn space_selects_several_drives_without_leaving_step_2() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut app = App::new(tx);
        app.on_msg(Msg::Drives(Ok(vec![
            test_drive("/dev/sda"),
            test_drive("/dev/sdb"),
        ])));
        app.step = Step::Target;

        app.on_key(key(KeyCode::Char(' ')));
        assert!(app.step == Step::Target, "space stays on step 2");
        assert_eq!(app.target, Some(Target::Drives(vec!["/dev/sda".into()])));

        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Char(' ')));
        assert_eq!(
            app.target,
            Some(Target::Drives(vec!["/dev/sda".into(), "/dev/sdb".into()]))
        );
        let text = screen(&mut app, 100, 30);
        assert_eq!(text.matches("[x]").count(), 2, "{text}");

        // Toggling the first one off again leaves only the second checked.
        app.on_key(key(KeyCode::Up));
        app.on_key(key(KeyCode::Char(' ')));
        assert_eq!(app.target, Some(Target::Drives(vec!["/dev/sdb".into()])));

        app.on_key(key(KeyCode::Enter));
        assert!(app.step == Step::Action, "enter advances");
        assert_eq!(app.target, Some(Target::Drives(vec!["/dev/sdb".into()])));
    }

    #[test]
    fn arrows_move_between_the_panels() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut app = App::new(tx);
        // Nothing selected yet: ← still reaches the step list.
        app.on_key(key(KeyCode::Left));
        assert!(app.panel == Panel::Steps);
        assert!(screen(&mut app, 100, 30).contains("→ or Enter open it"));
        // ↓ moves through the steps without opening them (step 2 would scan).
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Down));
        assert!(app.step == Step::Action);
        app.on_key(key(KeyCode::Down));
        assert!(app.step == Step::Action, "no wrap-around");
        app.on_key(key(KeyCode::Right));
        assert!(app.panel == Panel::Content);
        app.on_key(key(KeyCode::Up));
        assert!(app.step == Step::Action, "↑ belongs to the step now");
    }
}
