//! `etcher gui`: a native window replicating Etcher's look with `egui`/
//! `eframe` instead of Electron/Tauri — no Etcher *code*, but, **by the
//! user's explicit call (2026-12-08, overriding this file's earlier
//! "design only, no assets" rule)**, real Etcher/FontAwesome icon and logo
//! SVGs and the real "Funnel Sans"/"Funnel Display" fonts, all embedded
//! under `assets/gui/` (see `NOTICE` for exact licensing/attribution). The
//! window/header wordmark and title say "Etcher" too, by the same call —
//! the project and binary stay named `etcher`.
//!
//! **Repainted against real balenaEtcher v2.1.12 (2026-12-08)**, not v2.1.9:
//! the design changed between those releases (dark charcoal shell instead of
//! blue, square corners instead of pills, a pale-yellow accent instead of
//! blue, a custom display font). Colors here are read straight from that
//! version's `lib/gui/app/theme.ts` (`colors.background`, `colors.primary`,
//! `colors.foreground.*`), not screenshot-eyeballed — a screenshot caught
//! "Clone drive" with a filled yellow background that turned out to be the
//! real mouse cursor hovering it (`colors.primary.hover`), not its resting
//! style (only "Flash from file" is ever `primary`, confirmed in
//! `source-selector.tsx`).
//!
//! Deliberately **not** ported, each because it would claim something
//! Etcher doesn't have:
//! - the analytics-consent banner (Etcher has no telemetry to disclose);
//! - the settings panel's toggles (error reporting goes to Sentry, which
//!   Etcher doesn't use; bmap/trim is always on in Etcher, not a setting).
//!
//! **"Clone drive" wired up (2026-12-11).** Real Etcher has no clone
//! feature at all, so there's no source to port the source/destination
//! pickers from — per the user's direct instruction, they instead reuse
//! Etcher's own real "Select target" screen (`render_drive_picker`,
//! `drive-selector.tsx`'s `DrivesTable`) outright, rather than inventing a
//! separate, simpler picker the way an earlier pass here did. One
//! `Modal::DrivePicker` now serves three [`DrivePickerPurpose`]s — flash's
//! own multi-select, and clone's single-select source/destination pickers
//! — differing only in: single- vs. multi-select (a checked row replaces
//! the pending selection instead of adding to it), which drives are
//! excluded (a destination picker drops whatever was just picked as the
//! source, and — per the user's direct instruction, 2026-12-11 — neither
//! picker ever lets a system drive be selected, for clone specifically),
//! and one addition for a clone destination specifically: "Save to a
//! file", a pseudo-row at the end of the same table (not a separate link
//! or screen — per the user's direct instruction, 2026-12-11, superseding
//! this file's own first attempt at it, a link below the table) that opens
//! a native save dialog when picked; once a path comes back, that row's
//! own name shows the path instead of "Save to a file…", and clicking the
//! row again resets it back to unselected (the file option's equivalent of
//! unchecking a drive) rather than reopening the dialog. The flow: pick a
//! source drive, pick a destination (another drive, or that row), confirm
//! (always — same as flash, not just for a dangerous destination), then it
//! reuses the exact same `Phase`/progress/finish machinery flash already
//! has (`self.operation` only changes the wording).
//! Platform split, same reasoning as flash:
//! - **macOS**: `begin_clone_in_process`, directly in a background thread,
//!   `authopen` making it work unprivileged there.
//! - **Linux/Windows** (`clone.rs`): a `etcher helper` subprocess, same
//!   `pkexec`/UAC elevation as flash. A clone-to-**drive** needs nothing
//!   streamed to or from this process at all (the helper reads and writes
//!   two already-privileged drives itself); a clone-to-**file** is the
//!   interesting case — the mirror image of "the helper never opens the
//!   image": the helper streams the source drive's bytes *back* over a
//!   second connection instead of writing the destination file itself, so
//!   the file the user picked is never opened by a possibly-root process.
//!   See `etcher_core::ipc::CloneDestination::File`'s doc for the full
//!   reasoning, and `helper.rs`'s `RemoteFileTarget` for the write side.
//! - **macOS in-process path confirmed (2026-12-11)**: `gui::
//!   e2e_macos_clone_tests` (not `tests/e2e_macos_flash.rs`, which can't
//!   reach `App`'s private methods — see that file's own doc comment)
//!   drives `begin_clone_in_process` directly against real
//!   `hdiutil`-attached virtual drives, clone-to-file and clone-to-drive,
//!   both run and passing. Still a *virtual* drive, not a real physical
//!   USB stick/SD card.
//! - **Elevated-helper path (Linux/Windows, both destination kinds): no
//!   real run at all yet**, only `cargo check`/`clippy` and the IPC
//!   round-trip unit tests in `etcher-core`.
//!
//! **The Settings panel (2026-12-08)** is built, matching real Etcher's own
//! two toggles exactly (`lib/gui/app/components/settings/settings.tsx`,
//! `i18n/en.ts`'s `settings.*` keys) for visual parity, but each toggle
//! means something different here than it does in real Etcher:
//! - "Anonymously report errors to balena.io" is a pure UI toggle with no
//!   backing effect — Etcher has no telemetry/error-reporting system at all
//!   yet (a lightweight one is a future TODO, not this), so there's nothing
//!   for it to turn on or off. Its state isn't persisted anywhere either.
//! - "Trim unallocated space on raw images (in ext-type partitions)" is
//!   rendered disabled and permanently on: Etcher's bmap-aware sparse write
//!   (`meta.rs`'s `mapped_byte_ranges`, see `CLAUDE.md`'s "bmap sparse
//!   writes" note) always skips unmapped bytes — it was never optional here,
//!   unlike real Etcher's `autoBlockmapping` setting.
//! - No Etcher-Pro section (a commercial variant, not applicable to Etcher)
//!   and no "Settings" title text (a real screenshot of this panel shows
//!   none, unlike `settings.tsx`'s own `titleElement`).
//!
//! **A third toggle, "Automatically check for updates" (2026-12-11), has no
//! real-Etcher counterpart and, unlike the two above, is real**: backed by
//! `crate::update::is_check_enabled`/`set_check_enabled` (a small persisted
//! config file — see that module's doc for where). Turning it off also
//! stops the header's own "Update available" link (see `header`'s doc)
//! from ever appearing, since the background check itself is skipped.
//!
//! **The Finish screen (2026-12-08, its own `Phase::Done`/`Phase::Failed`
//! branch above `steps_row`) is built**, as its own real two-pane layout
//! (`finish_screen`/`finish_left_pane`), not the three-column main screen
//! reused with its third column swapped. The right pane is a live
//! `efp.balena.io/success-banner` webview in real Etcher; this file has no
//! embedded web view, so `finish_right_pane` is a static, Etcher-specific
//! placeholder instead — flagged in its own doc comment as something to
//! approve or edit, not an attempt at parity.
//!
//! **Compute Module boot (2026-12-25).** A bare Raspberry Pi Compute
//! Module waiting in USB boot ROM mode (`crate::usbboot`, already wired
//! into the CLI's `drives list`/`usbboot` subcommands, and the TUI) now
//! shows up as an extra, display-only row in the flash target picker too
//! — never in clone's source/destination pickers, since it isn't a drive
//! yet. It's never itself selectable as a flash target (per the user's
//! direct instruction, 2026-12-25: booting and flashing are two separate
//! steps, not one bundled together) — the row's own "Boot" link
//! (`boot_usbboot_row`) is the only way to act on it, independent of
//! flashing anything. Once it reattaches as a real drive, it disappears
//! from this row and shows up as an ordinary, selectable one, same as any
//! drive plugged in fresh. `--auto-boot-usbboot` (`App::new`) does the
//! same boot automatically, with no click needed, the moment a supported
//! one is seen. An unsupported SoC (no boot profile yet — see
//! `etcher_usbboot::Soc::profile`'s doc) is shown with no "Boot" link at
//! all, same reasoning as a disabled real-drive row: visible so it's
//! clear *why* nothing can be done with it, not hidden outright.
//!
//! This version wires steps 1 and 2 (image metadata, drive list, including
//! Etcher's own multi-select drive picker) to the same library calls the
//! CLI and terminal UI use, and flashing too, two different ways depending
//! on platform:
//! - **macOS**: `crate::write::OpenDrives` + `etcher_flash::flash` directly
//!   in a background thread, exactly like `etcher flash` (the CLI command)
//!   does in-process — works unprivileged there, since `OpenDrives::open`
//!   already skips its elevation check and `open_device` gets the fd from
//!   `authopen` per device.
//! - **Linux and Windows** (`flash.rs`): a `etcher helper` subprocess over
//!   the same `crate::flash_client` IPC the terminal UI drives, started
//!   with `crate::elevate::spawn_graphical` — `pkexec` on Linux, the UAC
//!   dialog on Windows — instead of a terminal `sudo` prompt, since this
//!   GUI has no terminal to show one in. **Built, not yet run**: neither
//!   the real `pkexec` dialog nor the Windows UAC path from this GUI has
//!   been exercised against a real polkit agent / a real Windows session.
//!   Known gap on Windows: the UAC prompt isn't given this window's HWND to
//!   parent to (`spawn_graphical`'s Windows branch doesn't pass one), so it
//!   can appear behind the main window instead of in front of it — if that's
//!   ever reported, this is why.
//!
//! The real progress/finished screens are a different two-pane layout
//! entirely (confirmed from screenshots: a narrow progress sidebar plus a
//! static balena cross-sell panel). This wires the progress *data* but
//! keeps the existing three-column layout rather than reproducing that
//! second screen's exact shape — a visual-parity follow-up, not a
//! functional gap.

mod clone;
mod flash;
#[cfg(target_os = "macos")]
mod macos_url;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use eframe::egui;
use etcher_core::{CancelToken, Event, Result, Stage};
use etcher_drives::{AssessedDrive, Drive, ImageRequirements, Status};
use etcher_flash::{FlashOptions, Target};
use etcher_image::{Image, SourceInput, SourceMetadata};

use crate::Exit;
use crate::flash_client;
use crate::write::OpenDrives;

/// Etcher polls drivelist every second; two is plenty for a picker.
const DRIVE_POLL: Duration = Duration::from_secs(2);

/// Etcher's own palette, read directly from v2.1.12's `lib/gui/app/theme.ts`
/// `colors` object — not a Etcher invention, and not screenshot-eyeballed.
/// `LINE_MUTED` is kept only as a historical note of a since-corrected guess
/// (`MainPage.tsx`'s `StepBorder` turned out to use plain white/
/// `TEXT_ON_DARK_DISABLED`, not a separate muted tone) — nothing references
/// it anymore.
#[allow(dead_code)] // the rest of Etcher's palette, for when warnings/results land
mod palette {
    use eframe::egui::Color32;
    /// `colors.background`: the main window's own dark surface.
    pub const DARK_BG: Color32 = Color32::from_rgb(0x27, 0x21, 0x2a);
    /// `colors.backgroundHover`: hover for buttons/controls filled with
    /// `DARK_BG` (not yet used — egui has no cheap per-widget hover color).
    pub const DARK_BG_HOVER: Color32 = Color32::from_rgb(0x56, 0x4d, 0x5a);
    /// `colors.foreground.subtle` (`#FBF4EEE5`, ~90% opacity cream) *pre-blended*
    /// over `DARK_BG`: `Color32` is premultiplied-alpha, so constructing this
    /// straight from the CSS rgba would come out far too bright (close to
    /// white) once composited — these are only ever drawn directly on the
    /// dark canvas, never over anything else, so blending once here (instead
    /// of relying on real alpha blending) gets the right opaque color with
    /// no risk of egui's premultiplication tripping it up again.
    pub const TEXT_ON_DARK: Color32 = Color32::from_rgb(0xe5, 0xde, 0xda);
    /// `colors.foreground.subtlest` (`#FBF4EE80`, 50%), pre-blended the same way.
    pub const TEXT_ON_DARK_WEAK: Color32 = Color32::from_rgb(0x91, 0x8b, 0x8c);
    /// `colors.dark.disabled.foreground` (`#FBF4EE59`, 35%), pre-blended the
    /// same way. `apply_visuals` also sets `disabled_alpha` to 1.0 so egui's
    /// own disabled-widget dimming doesn't fade this a second time.
    pub const TEXT_ON_DARK_DISABLED: Color32 = Color32::from_rgb(0x71, 0x6b, 0x6e);
    /// `colors.foreground.link` / `linkHover`: blue, used for the "Cancel"/
    /// "Change" text links, not the accent/primary color anymore.
    pub const LINK: Color32 = Color32::from_rgb(0x06, 0xae, 0xef);
    pub const LINK_HOVER: Color32 = Color32::from_rgb(0x82, 0xd2, 0xf2);
    /// `colors.primary.background`: the filled step button's fill (only
    /// ever "Flash from file" — confirmed `primary={defaultFlowActive}` in
    /// `source-selector.tsx` — and "Select target"/"Flash!" once enabled).
    pub const PRIMARY_BG: Color32 = Color32::from_rgb(0xff, 0xff, 0xbc);
    /// `colors.primary.hover`.
    pub const PRIMARY_BG_HOVER: Color32 = Color32::from_rgb(0xf2, 0xe3, 0x76);
    /// `colors.primary.foreground`: dark text on `PRIMARY_BG`.
    pub const PRIMARY_FG: Color32 = Color32::from_rgb(0x27, 0x21, 0x2a);
    /// `colors.light.background`: modal/overlay panels are light, not dark.
    pub const PANEL_BG: Color32 = Color32::WHITE;
    /// `colors.text.main`: default text on a light panel.
    pub const TEXT_ON_LIGHT: Color32 = Color32::from_rgb(0x27, 0x21, 0x2a);
    pub const WARNING: Color32 = Color32::from_rgb(0xfc, 0xa3, 0x21);
    pub const DANGER: Color32 = Color32::from_rgb(0xd9, 0x53, 0x4f);
    pub const SUCCESS: Color32 = Color32::from_rgb(0x5f, 0xb8, 0x35);
    /// `colors.accent.secondary`: the progress bar's fill. One color for
    /// every phase — `Flash.tsx`/`progress-button.tsx` don't vary it by
    /// decompress/flash/verify, unlike this file's first pass assumed.
    pub const PROGRESS_FILL: Color32 = Color32::from_rgb(0xff, 0xcb, 0xe3);
    pub const LINE_MUTED: Color32 = Color32::from_rgb(0x64, 0x68, 0x6a);
    /// The literal (fully opaque) fill baked into the real
    /// `image.svg`/`drive.svg`/`flash.svg` icon assets themselves — not the
    /// same value as `TEXT_ON_DARK` (that one's pre-blended at 90% opacity
    /// for *text*; these icons are their own fully-opaque color).
    pub const ICON_CREAM: Color32 = Color32::from_rgb(0xfb, 0xf4, 0xee);
    /// `ModalButtonStyles`'s disabled submit button: same `colors.background`/
    /// `colors.warmWhite` as the enabled one, but CSS `opacity: 0.35` — this
    /// file hand-paints modal buttons (not real widgets egui can fade for
    /// us), so these are `DARK_BG`/`ICON_CREAM` pre-blended toward
    /// `PANEL_BG` (white) at 35%, the same pre-blending `TEXT_ON_DARK*`
    /// already uses for the dark canvas's own disabled text.
    pub const MODAL_DISABLED_BG: Color32 = Color32::from_rgb(0xb3, 0xb1, 0xb4);
    pub const MODAL_DISABLED_FG: Color32 = Color32::from_rgb(0xfe, 0xfb, 0xf9);
    /// The settings panel's toggle-switch track outline — not in
    /// `theme.ts` at all (`rendition`'s `Checkbox toggle` only themes the
    /// knob via `checkBox.toggle.color`; the track is the library's own
    /// default). Screenshot-eyeballed: the pill reads as near-white with a
    /// thin light-gray outline, the same in both the on and off switch —
    /// only the knob moves side — not a solid gray fill; flag if this reads
    /// off against a sharper reference.
    pub const TOGGLE_TRACK_OUTLINE: Color32 = Color32::from_rgb(0xc7, 0xc7, 0xcb);
}

struct SelectedImage {
    path: PathBuf,
    metadata: SourceMetadata,
}

enum Msg {
    ImageOpened(PathBuf, Box<Result<SourceMetadata>>),
    /// A `http(s)://`/`etcher://` image download finished (or failed);
    /// `generation` matches it to the pick that started it, so a stale
    /// download can't clobber a newer pick.
    ImageDownloaded {
        generation: u64,
        result: Box<Result<(etcher_image::StreamingDownload, SourceMetadata)>>,
    },
    Drives(Result<Vec<Drive>>),
    /// A bare Compute Module currently waiting in USB boot ROM mode, polled
    /// alongside `Drives` — see `crate::usbboot::list_entries`.
    UsbbootEntries(Vec<crate::usbboot::UsbbootEntry>),
    /// `boot_usbboot_row`'s own progress for one row's "Boot" link/spinner
    /// — keyed by usbboot id, since more than one Compute Module could be
    /// booting at once, each independent of whatever `self.phase` is
    /// doing (an unrelated flash of a different drive can run at the same
    /// time).
    UsbbootRowStage(String, Stage),
    /// `boot_usbboot_row`'s background thread finished: `Ok` means the
    /// Compute Module is now a real drive (the next `Drives`/
    /// `UsbbootEntries` poll already reflects that on its own) — if that
    /// id was already selected as a flash target, carries the selection
    /// over to the real device path so it isn't silently dropped once the
    /// usbboot entry disappears. `Err` surfaces as a dismissible
    /// `Modal::Alert`, not a fatal `Phase::Failed`: no flash was ever in
    /// progress.
    UsbbootRowDone(String, Result<String>),
    Flash(Event),
    /// The elevated-helper path only (Linux/Windows): the helper process
    /// has been started (graphically authorized), for the Cancel button.
    FlashHandle(flash_client::Handle),
    /// The elevated-helper path only: the helper has connected, so
    /// `Phase::Authorising` can become `Phase::Running`.
    FlashConnected,
    /// A newer release was found by the background update check (see
    /// `crate::update`). Sent at most once per run.
    UpdateAvailable(crate::update::UpdateNotice),
    /// `begin_update_apply`'s background thread reached a new download/
    /// verify stage — just the label, for a small status line.
    UpdateApplyStage(String),
    /// `begin_update_apply`'s background thread finished, either way.
    UpdateApplyDone(Result<crate::update::apply::Applied>),
}

/// The drive-picker overlay (its own screen in real Etcher, not an inline
/// list): `pending` is the in-progress checkbox selection, confirmed into
/// `App::selected_drives` only on "Select N".
enum Modal {
    None,
    /// Etcher's own "Use Image URL" screen. Authentication (username/
    /// password, collapsed by default) is built below; Recent is still left
    /// out — it needs a persistence mechanism Etcher doesn't have yet.
    UrlEntry {
        text: String,
        error: Option<String>,
        auth_expanded: bool,
        username: String,
        password: String,
    },
    /// The real "Select target" screen (`drive-selector.tsx`'s
    /// `DrivesTable`), reused as-is for picking a clone's source and
    /// destination drive too — see [`DrivePickerPurpose`]'s doc for how
    /// its behavior (single- vs. multi-select, which drives are excluded,
    /// the "Save to a file" pseudo-row) changes per purpose.
    DrivePicker {
        pending: Vec<String>,
        purpose: DrivePickerPurpose,
        /// `DrivePickerPurpose::CloneDestination` only: set once the "Save
        /// to a file" row's native dialog returns a path, which makes that
        /// row the selection instead of any real drive — `pending` and
        /// this are mutually exclusive, enforced wherever either is set,
        /// not by construction. Always `None` for the other two purposes.
        file: Option<PathBuf>,
    },
    /// Etcher always confirms before erasing, not just for unusually large
    /// drives; `drives` carries the assessed drives so warnings can be
    /// listed. A system drive is never selectable in the first place (see
    /// `Status::severity`'s doc), so there is nothing to confirm beyond
    /// the ordinary erase warning here.
    ConfirmFlash {
        drives: Vec<AssessedDrive>,
    },
    /// Clone: confirm before erasing/overwriting `destination` — always
    /// shown, same as `ConfirmFlash`, not just for a dangerous destination.
    /// Boxed: `AssessedDrive` is large enough on its own to make this the
    /// biggest `Modal` variant by far otherwise (clippy's
    /// `large_enum_variant`).
    ConfirmClone(Box<ConfirmCloneState>),
    /// The gear icon's panel (see the module doc's "Settings panel" note).
    /// No extra state here: the two real toggles live on `App` itself
    /// (`settings_error_reporting`, `settings_update_check`, so they
    /// survive this modal closing), and the trim toggle is a disabled
    /// constant with nothing to track.
    Settings,
    /// A dismissible error popup — per the user's direct instruction
    /// (2026-12-08): a failed URL download used to only set `image_error`,
    /// rendered as a small inline label squeezed into the 200px-wide image
    /// column, which could overflow or just read as broken for anything
    /// longer than a short message (a fetch failure's own text easily is).
    /// `UrlEntry`'s own `error` field is a different thing — synchronous
    /// validation feedback shown *while that modal is still open*, not
    /// this, which fires later, after it's already closed.
    Alert(String),
    /// First-run consent question, shown once (and once only, per the
    /// user's direct instruction, 2026-12-29: ask until a decision is
    /// actually taken, then never again, same as the CLI's and TUI's own
    /// prompt) — see `App::new`, which only ever sets this when
    /// `crate::telemetry::is_decided()` is still false. No "later"/dismiss
    /// option: the two buttons both call `crate::telemetry::decide`, which
    /// is what actually closes this.
    TelemetryConsent,
    /// A URL handed in from outside this process — the CLI's `--image`
    /// argument, or (on every platform) an OS-delivered `etcher://` deep
    /// link — resolved to a request, but not fetched yet: shown here with
    /// its exact destination first, so a web page or another app can't
    /// make Etcher silently issue an arbitrary GET/POST (SSRF against
    /// whatever the request's host and, for a request descriptor, method/
    /// headers/body actually are) just by getting the user to click a
    /// link. The in-app "Use Image URL" dialog does *not* go through this:
    /// the user already typed and confirmed that URL themselves there.
    ConfirmUrlFetch {
        request: etcher_image::UrlRequest,
    },
}

/// A clone's destination, once picked: either another drive (erased, same
/// as a flash target) or a file the unprivileged side writes to directly.
#[derive(Clone)]
enum CloneDestinationKind {
    Drive(AssessedDrive),
    File(PathBuf),
}

/// [`Modal::ConfirmClone`]'s fields, boxed there — see that variant's doc.
#[derive(Clone)]
struct ConfirmCloneState {
    source: AssessedDrive,
    destination: CloneDestinationKind,
}

/// What [`Modal::DrivePicker`] is being shown for — the real "Select
/// target" screen reused for clone too (per the user's direct instruction,
/// 2026-12-11), rather than the bespoke single-purpose pickers this file
/// had before. Only three things change per purpose: whether more than one
/// row can be checked at once, which drives are excluded from (or never
/// selectable in) the list, and whether the "Save to a file" pseudo-row
/// appears — see `render_drive_picker`'s own doc for exactly where each
/// applies.
#[derive(Clone)]
enum DrivePickerPurpose {
    /// Etcher's own flow: multi-select, no exclusions, no file row.
    FlashTarget,
    /// Clone: single-select, no file row — a source must always be a
    /// drive. A system drive is never selectable here either (unlike
    /// flash, which allows one behind a confirm step).
    CloneSource,
    /// Clone: single-select, `source` excluded from the list (and, same as
    /// `CloneSource`, no system drive is ever selectable), plus the
    /// "Save to a file" pseudo-row (clone's destination can be
    /// either).
    CloneDestination { source: String },
}

/// Which action `self.phase`'s `Running`/`Done`/`Failed` states refer to —
/// flash and clone share that whole state machine (progress, cancel,
/// finish screen), so this only changes what gets said about it, not how
/// it works.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Flash,
    Clone,
}

/// Where a flash attempt is, mirroring `tui::flash::Phase`.
enum Phase {
    Idle,
    /// The elevated-helper path only (Linux/Windows): waiting on the
    /// `pkexec`/UAC prompt, then on the helper to connect. macOS never
    /// shows this — its in-process path has no helper to authorize.
    Authorising,
    Running {
        progress: Option<etcher_core::FlashProgress>,
        failed: Vec<String>,
    },
    Done {
        successful: Vec<String>,
        failed: Vec<String>,
        /// MB/s: the last `Flashing`-phase `Event::Progress`'s own
        /// `average_speed` (bytes/s, see `last_write_speed`'s doc comment)
        /// divided by 1e6 — not a client-side `Instant` measurement. That
        /// field is already `position / (time since the phase started)`
        /// (`ProgressTracker::snapshot`), and `position` advances even for
        /// bmap-skipped chunks (`lib.rs`'s "Counted even when skipped"), so
        /// by the end of the phase it already equals real Etcher's own
        /// `effectiveSpeed`: the full uncompressed size divided by time
        /// spent on the *mapped* bytes only. `None` if no `Flashing`
        /// progress event ever arrived (shouldn't happen — the write loop
        /// always emits one right before returning — but this doesn't
        /// assume it).
        speed_mb_s: Option<f64>,
    },
    Failed(String),
}

pub struct App {
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    image: Option<SelectedImage>,
    /// Keeps a downloaded image's temp file (and, while it's still
    /// streaming in, its background download thread) alive for as long as
    /// `image` points at it; `None` for a plain local file. Dropping this (a
    /// new pick, or quitting) deletes the file and, if the download hasn't
    /// finished yet, cancels it. Never moved out of here: `begin_flash` only
    /// copies a cheap `(Arc<DownloadState>, u64)` snapshot into the flash
    /// request (see `flash_client::Request::download`), so a retry after a
    /// failed/cancelled flash (same image, still downloading) can reuse the
    /// same still-running download instead of finding it already gone.
    image_temp: Option<etcher_image::StreamingDownload>,
    image_error: Option<String>,
    reading: Option<PathBuf>,
    /// A URL download in flight: `(generation, display_url)`. The
    /// generation lets a newer pick's result win even if an older download
    /// finishes later. `display_url` is already redacted (`UrlRequest::
    /// display`): a balenaCloud-style link's headers can carry a session
    /// token, which must never reach the screen.
    downloading: Option<(u64, String)>,
    download_generation: u64,
    /// The in-flight download's own `CancelToken` — per the user's direct
    /// instruction (2026-12-08), a URL download needs a Cancel button same
    /// as a flash does. An earlier version of `open_image_url` created a
    /// `CancelToken` only *inside* the spawned thread, with no clone kept
    /// anywhere the UI could reach — so there was never actually a way to
    /// cancel one, despite `fetch_streaming` already accepting (and
    /// respecting) a token. Separate from `image_temp`'s own `cancel()`
    /// (added when flash-cancel started also needing to unblock a growing
    /// read): this one is only ever set up front, before `image_temp`
    /// exists, and cleared once the download's metadata arrives.
    download_cancel: Option<CancelToken>,
    drives: Option<Result<Vec<Drive>>>,
    /// Bare Compute Modules currently waiting in USB boot ROM mode —
    /// polled alongside `drives`, shown as extra rows in the flash target
    /// picker (`DrivePickerPurpose::FlashTarget` only; a Compute Module
    /// isn't a drive yet, so it's never a clone candidate). An entry's
    /// `id` (already `usbboot:`-prefixed by `crate::usbboot::target_id`)
    /// is what identifies one in `booting_usbboot` and `auto_boot_attempted`
    /// below — never in `selected_drives`/`pending`, unlike a real drive's
    /// `device` path: a bare Compute Module is never itself a flash target
    /// (see the module doc's "Compute Module boot" note).
    usbboot_entries: Vec<crate::usbboot::UsbbootEntry>,
    /// Compute Modules currently being booted (`boot_usbboot_row`, from
    /// the drive picker's own "Boot" link or `auto_boot_usbboot`): `(usbboot
    /// id, status label, SoC label)`. An id present here disables its
    /// row's "Boot" link and shows a spinner/status instead — and, per the
    /// user's direct instruction (2026-12-25), keeps that row on screen as
    /// a synthetic entry (the `soc` label) for as long as it's booting,
    /// even through the stretch where the real device has disconnected to
    /// reattach and so briefly isn't in `usbboot_entries` *or* any real
    /// drive list at all (see `render_drive_picker`'s own row-building for
    /// where the two are merged).
    booting_usbboot: Vec<(String, String, String)>,
    /// Ids `boot_usbboot_row` has already been triggered for, by
    /// `auto_boot_usbboot`, since they last disappeared from
    /// `usbboot_entries` — so a failed auto-boot doesn't retry in a tight
    /// poll-interval loop; pruned (allowing a retry) once the id is gone
    /// from `usbboot_entries` for at least one poll, i.e. actually
    /// unplugged (or booted successfully, which removes it the same way).
    auto_boot_attempted: Vec<String>,
    /// Set from the `--auto-boot-usbboot` CLI flag (`App::new`): boot a
    /// detected, supported Compute Module as soon as it's seen, with no
    /// "Boot" click needed. See the module doc's "Compute Module flash
    /// targets" note.
    auto_boot_usbboot: bool,
    assessed: Vec<AssessedDrive>,
    selected_drives: Vec<String>,
    modal: Modal,
    show_system_in_picker: bool,
    phase: Phase,
    /// What `phase` refers to — see [`Operation`]'s doc.
    operation: Operation,
    /// Set while `phase` is `Running` on macOS's in-process path, so the
    /// Cancel button has something to call.
    cancel: Option<CancelToken>,
    /// Set from `Authorising` onward on the elevated-helper path
    /// (Linux/Windows): cancelling there means telling the helper over IPC,
    /// not a local `CancelToken`, since the actual read/write isn't
    /// happening in this process.
    elevated: Option<flash_client::Handle>,
    /// The most recent `Flashing`-phase `Event::Progress`'s own
    /// `average_speed`, kept until `Event::Done` turns it into
    /// `Phase::Done::speed_mb_s` (see that field's doc comment for why this
    /// reads straight from the server-computed average instead of timing
    /// anything client-side). Reset to `None` by `begin_flash`.
    last_write_speed: Option<f64>,
    /// Whether "Flash from URL" or "Clone drive" was hovered *last* frame —
    /// read this frame to decide whether "Flash from file" keeps its
    /// primary look (real Etcher's `defaultFlowActive`, moved off "Flash
    /// from file" by the other two's onMouseEnter/onMouseLeave). One frame
    /// of lag, invisible in practice, and avoids predicting each button's
    /// rect by hand (which would silently go stale the next time spacing
    /// here changes, unlike each button's own `Response::hovered()`).
    other_source_hovered: bool,
    /// The settings panel's "Report crashes and usage to balena.io"
    /// toggle — real, unlike its old cosmetic-only state: backed by
    /// `crate::telemetry::is_enabled`/`set_enabled`, the same persisted
    /// config file `settings_update_check` already uses. Off by default
    /// (opt-in, not opt-out — see `telemetry`'s module doc for why).
    settings_error_reporting: bool,
    /// The settings panel's "Automatically check for updates" toggle —
    /// unlike the two above, this one is real: backed by
    /// `crate::update::is_check_enabled`/`set_check_enabled`, a small
    /// persisted config file (see that module's doc). Not a real-Etcher
    /// setting (it has no equivalent), so it has no `settings.tsx` source
    /// to match the wording or position of.
    settings_update_check: bool,
    /// Set at most once per run, by `Msg::UpdateAvailable`.
    update_notice: Option<crate::update::UpdateNotice>,
    /// State of a "Restart to update" click, if one has happened this run.
    /// Separate from `phase`: an update apply is its own background
    /// operation, not a flash/clone.
    update_apply: UpdateApply,
    /// Resolved once by `crate::i18n::detect_locale()` in `new()` — see
    /// `crate::i18n`'s own module doc for why this lives per-`App` rather
    /// than in a global: tests (this module's own snapshot fixtures, and
    /// `i18n`'s locale-switch test) need to pin or vary it without racing
    /// other tests that run in parallel.
    lang: crate::i18n::LanguageIdentifier,
}

/// Where a "Restart to update" click is, mirroring `Phase`'s own shape but
/// kept separate since it tracks a different background operation.
enum UpdateApply {
    Idle,
    Applying { status: String },
    Failed(String),
}

impl App {
    /// The fields `new()` and (test-only) `new_without_poller()` share —
    /// everything except whether a real background thread gets spawned.
    fn bare(tx: mpsc::Sender<Msg>, rx: mpsc::Receiver<Msg>) -> Self {
        Self {
            tx,
            rx,
            image: None,
            image_temp: None,
            image_error: None,
            reading: None,
            downloading: None,
            download_cancel: None,
            download_generation: 0,
            drives: None,
            usbboot_entries: Vec::new(),
            booting_usbboot: Vec::new(),
            auto_boot_attempted: Vec::new(),
            auto_boot_usbboot: false,
            assessed: Vec::new(),
            selected_drives: Vec::new(),
            modal: Modal::None,
            show_system_in_picker: false,
            phase: Phase::Idle,
            operation: Operation::Flash,
            cancel: None,
            elevated: None,
            last_write_speed: None,
            other_source_hovered: false,
            settings_error_reporting: crate::telemetry::is_enabled(),
            settings_update_check: crate::update::is_check_enabled(),
            update_notice: None,
            update_apply: UpdateApply::Idle,
            lang: crate::i18n::detect_locale(),
        }
    }

    /// Shorthand for `crate::i18n::t(&self.lang, key)`.
    fn t(&self, key: &str) -> String {
        crate::i18n::t(&self.lang, key)
    }

    /// Shorthand for `crate::i18n::t_args(&self.lang, key, args)`.
    fn t_args(
        &self,
        key: &str,
        args: &[(&str, fluent_templates::fluent_bundle::FluentValue<'static>)],
    ) -> String {
        crate::i18n::t_args(&self.lang, key, args)
    }

    fn new(initial_image: Option<PathBuf>, auto_boot_usbboot: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let poll_tx = tx.clone();
        std::thread::spawn(move || {
            loop {
                if poll_tx.send(Msg::Drives(etcher_drives::list())).is_err() {
                    return;
                }
                if poll_tx
                    .send(Msg::UsbbootEntries(crate::usbboot::list_entries()))
                    .is_err()
                {
                    return;
                }
                std::thread::sleep(DRIVE_POLL);
            }
        });
        let update_tx = tx.clone();
        std::thread::spawn(move || {
            let rx = crate::update::spawn_check(env!("CARGO_PKG_VERSION"));
            if let Ok(Some(notice)) = rx.recv() {
                let _ = update_tx.send(Msg::UpdateAvailable(notice));
            }
        });
        let mut app = Self::bare(tx, rx);
        app.auto_boot_usbboot = auto_boot_usbboot;
        if let Some(path) = initial_image {
            app.open_initial_image(path);
        }
        if !crate::telemetry::is_decided() {
            app.modal = Modal::TelemetryConsent;
        }
        app
    }

    /// For `snapshot_tests`/`pixel_tests`/`layout_tests` fixtures: no real
    /// background thread, so a fixture's hand-set `drives`/`assessed`
    /// can't be clobbered mid-test by this *actual* machine's real drive
    /// list arriving through `self.drain()` (which every `app.ui()` call
    /// runs unconditionally, fixture or not). Found the hard way
    /// (2026-12-09): `App::new(None)` races its own poller thread, and
    /// more headless frames only made the race more likely to lose, not
    /// less — a `drive_picker_tree` snapshot's table came back empty
    /// because by the kept frame, `drain()` had already overwritten the
    /// fixture's two drives with whatever (if anything) this sandbox's
    /// `etcher_drives::list()` actually finds.
    /// Always `en`, regardless of this machine's own locale: every
    /// snapshot/pixel/layout fixture that uses this constructor pins its
    /// expected text, so a developer or CI box with a different `LANG`
    /// must not change what gets rendered. `i18n::tests` (plus the
    /// `locale_switch` test in this module) is what actually exercises
    /// `zh-CN`/`zh-TW`.
    #[cfg(test)]
    fn new_without_poller() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut app = Self::bare(tx, rx);
        app.lang = crate::i18n::langid!("en");
        app
    }

    /// Opens whatever was passed on the command line as `--image`, or
    /// handed in from an OS-level `etcher://` deep link: a plain path, a
    /// `http(s)://` URL, or an `etcher://` link wrapping one. Unlike
    /// `open_image`, this resolves the string first so a URL doesn't get
    /// treated as a (nonexistent) local file path — the same gate the
    /// "paste a URL" dialog and the plain `etcher flash <source>` CLI
    /// command already go through. An invalid `etcher://` link (one that
    /// isn't wrapping an `http(s)://` URL) is refused, shown as an image
    /// error, rather than crashing or silently falling through to a bogus
    /// path.
    fn open_initial_image(&mut self, path: PathBuf) {
        match etcher_image::resolve_source(&path.to_string_lossy()) {
            Ok(etcher_image::SourceInput::Path(path)) => self.open_image(path),
            // Never fetched straight away: this path is reached from the
            // CLI's own `--image` argument and from every OS's `etcher://`
            // deep-link delivery (macOS's Apple Event, Windows's registry
            // URL-protocol handler, Linux's x-scheme-handler .desktop
            // entry) alike, none of which the user confirmed *inside*
            // Etcher first. Show the exact destination and let them
            // confirm or cancel before anything is fetched.
            Ok(etcher_image::SourceInput::Url(request)) => {
                self.modal = Modal::ConfirmUrlFetch { request };
            }
            Err(e) => self.image_error = Some(e.message),
        }
    }

    fn open_image(&mut self, path: PathBuf) {
        self.image_temp = None; // switching away from any previous download
        self.reading = Some(path.clone());
        self.image_error = None;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = Image::open(&path).map(|image| image.metadata().clone());
            let _ = tx.send(Msg::ImageOpened(path, Box::new(result)));
        });
    }

    fn pick_image(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(
                self.t("picker-disk-images-filter"),
                etcher_image::SOURCE_EXTENSIONS,
            )
            .pick_file()
        {
            self.open_image(path);
        }
    }

    /// Starts a `http(s)://` URL (or an `etcher://` link already unwrapped
    /// to one) downloading in the background, then opens it exactly like a
    /// local pick as soon as enough of it has arrived to read metadata from
    /// — not waiting for the whole thing, via `fetch_streaming`/
    /// `Image::open_growing` (the same pipelining the CLI's `etcher flash
    /// <url>` already does). The download keeps running afterward: see
    /// `image_temp`'s doc for how flashing picks it back up.
    fn open_image_url(&mut self, request: etcher_image::UrlRequest) {
        self.image_error = None;
        self.download_generation += 1;
        let generation = self.download_generation;
        self.downloading = Some((generation, request.display()));
        let cancel = CancelToken::new();
        self.download_cancel = Some(cancel.clone());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result =
                etcher_image::fetch_streaming(&request, Arc::new(etcher_core::NullSink), &cancel)
                    .and_then(|download| {
                        let metadata = Image::open_growing(
                            &download.path,
                            download.state.clone(),
                            download.total,
                        )?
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

    /// Per the user's direct instruction (2026-12-08): a URL download
    /// needs to be cancellable, same as a flash. Cancelling the token
    /// makes `fetch_streaming` return promptly with a cancelled error, which
    /// `drain()` would otherwise still show as `image_error` — cleared
    /// here instead, upfront, same as `cancel_image()` does for a plain
    /// local pick, so the UI goes back to idle immediately rather than
    /// flashing an error message for something the user asked for.
    fn cancel_download(&mut self) {
        if let Some(cancel) = self.download_cancel.take() {
            cancel.cancel();
        }
        self.downloading = None;
        self.image_error = None;
        // Metadata may already have been read (and `self.image` set) by the
        // time this is reachable — see `image_column`'s doc comment on why
        // the download view stays up past that point. The file will never
        // finish now, so the pick goes back to unselected, same as
        // `cancel_image()`.
        self.image = None;
        self.image_temp = None;
        self.reassess();
    }

    fn reassess(&mut self) {
        let drives = match &self.drives {
            Some(Ok(d)) => d.clone(),
            _ => Vec::new(),
        };
        let requirements = self
            .image
            .as_ref()
            .map(|s| ImageRequirements::new(&s.path, &s.metadata));
        self.assessed = etcher_drives::assess(drives, requirements.as_ref());
        // Drop selections that are no longer there, or no longer suit the
        // image.
        self.selected_drives.retain(|device| {
            self.assessed
                .iter()
                .any(|d| d.drive.device == *device && d.selectable)
        });
    }

    /// Clears `downloading`/`download_cancel` once the download they refer
    /// to has actually finished (success, error, or cancellation) — not
    /// just once its metadata was read, which can happen well before the
    /// rest of the file arrives. Polled every frame (see `drain`'s only
    /// caller) rather than from a message, since the download thread itself
    /// has no further message to send after `Msg::ImageDownloaded`.
    fn reconcile_download(&mut self) {
        if self.downloading.is_some()
            && let Some(download) = &self.image_temp
            && download.state.is_finished()
        {
            self.downloading = None;
            self.download_cancel = None;
        }
    }

    fn drain(&mut self) {
        self.reconcile_download();
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            match msg {
                Msg::ImageOpened(path, result) => {
                    if self.reading.as_ref() == Some(&path) {
                        self.reading = None;
                        match *result {
                            Ok(metadata) => self.image = Some(SelectedImage { path, metadata }),
                            Err(e) => {
                                self.image = None;
                                self.image_error = Some(e.message);
                            }
                        }
                    }
                }
                Msg::ImageDownloaded { generation, result } => {
                    if self.downloading.as_ref().map(|(g, _)| *g) == Some(generation) {
                        match *result {
                            Ok((download, metadata)) => {
                                let path = download.path.clone();
                                self.image_temp = Some(download);
                                self.image = Some(SelectedImage { path, metadata });
                                // `self.downloading`/`download_cancel` stay
                                // set: metadata is known, but the download
                                // itself may still be running — the user
                                // asked to keep showing "Downloading…" and
                                // its Cancel button until it actually
                                // finishes (polled below, every frame) or a
                                // flash starts (which replaces this whole
                                // screen). `reconcile_download` is what
                                // eventually clears them.
                            }
                            Err(e) => {
                                self.downloading = None;
                                self.download_cancel = None;
                                self.image_temp = None;
                                self.image = None;
                                // A popup, not `image_error` (see `Modal::Alert`'s
                                // doc) — and only reachable here when the
                                // download wasn't cancelled: `cancel_download`
                                // clears `self.downloading` upfront, so by the
                                // time a cancelled fetch's own error arrives
                                // here, the generation check above has already
                                // failed and this whole branch never runs.
                                self.modal = Modal::Alert(e.message);
                            }
                        }
                    }
                }
                Msg::Drives(drives) => self.drives = Some(drives),
                Msg::UsbbootEntries(entries) => {
                    if self.auto_boot_usbboot {
                        self.auto_boot_attempted
                            .retain(|id| entries.iter().any(|e| e.id == *id));
                        for entry in &entries {
                            if entry.supported
                                && !self.auto_boot_attempted.contains(&entry.id)
                                && !self.booting_usbboot.iter().any(|(i, _, _)| *i == entry.id)
                            {
                                self.auto_boot_attempted.push(entry.id.clone());
                                self.boot_usbboot_row(entry.id.clone(), entry.soc.clone(), false);
                            }
                        }
                    }
                    self.usbboot_entries = entries;
                }
                Msg::UsbbootRowStage(id, stage) => {
                    if let Some(entry) = self.booting_usbboot.iter_mut().find(|(i, _, _)| *i == id)
                    {
                        entry.1 = usbboot_stage_label(&stage);
                    }
                }
                Msg::UsbbootRowDone(id, result) => {
                    self.booting_usbboot.retain(|(i, _, _)| *i != id);
                    if let Err(error) = result {
                        self.modal = Modal::Alert(error.message);
                    }
                }
                Msg::Flash(event) => self.on_flash_event(event),
                Msg::FlashHandle(handle) => self.elevated = Some(handle),
                Msg::FlashConnected => {
                    if matches!(self.phase, Phase::Authorising) {
                        self.phase = Phase::Running {
                            progress: None,
                            failed: Vec::new(),
                        };
                    }
                }
                Msg::UpdateAvailable(notice) => self.update_notice = Some(notice),
                Msg::UpdateApplyStage(status) => {
                    self.update_apply = UpdateApply::Applying { status };
                }
                Msg::UpdateApplyDone(result) => match result {
                    Ok(crate::update::apply::Applied::Relaunch { path }) => {
                        crate::update::apply::relaunch(&path);
                        std::process::exit(0);
                    }
                    Ok(crate::update::apply::Applied::LaunchedInstaller) => {
                        std::process::exit(0);
                    }
                    Err(error) => {
                        self.update_apply = UpdateApply::Failed(error.message);
                    }
                },
            }
        }
        #[cfg(target_os = "macos")]
        for url in macos_url::take_pending() {
            changed = true;
            // Never swap the active source mid-write: a link clicked while
            // a flash is running must not silently steal the window out
            // from under it. Dropped with a visible notice rather than
            // queued — by the time a flash finishes, a link from minutes
            // earlier is unlikely to still be what the user wants.
            if matches!(self.phase, Phase::Running { .. } | Phase::Authorising) {
                // Never the raw link: a balenaCloud-style one carries a
                // session token in its (otherwise invisible) JSON body, and
                // this is a modal the user sees on screen.
                let shown = match etcher_image::resolve_source(&url) {
                    Ok(etcher_image::SourceInput::Url(request)) => request.display(),
                    _ => "an unrecognized link".to_string(),
                };
                self.modal = Modal::Alert(format!(
                    "Got a link while flashing, so it was ignored: {shown}"
                ));
                continue;
            }
            self.open_initial_image(PathBuf::from(url));
        }
        if changed {
            self.reassess();
        }
    }

    fn on_flash_event(&mut self, event: Event) {
        match event {
            Event::Progress(progress) => {
                // Keep the latest write-phase average for `Phase::Done`
                // (see `last_write_speed`'s doc comment) — the write loop
                // always emits a final `Flashing`-phase progress event
                // right before it returns (`lib.rs`), so this ends up with
                // the true average over the whole write even for an image
                // too small or fast for the periodic (throttled) emits in
                // between to have said much.
                if progress.phase == etcher_core::FlashPhase::Flashing {
                    self.last_write_speed = Some(progress.average_speed);
                }
                let failed = match &self.phase {
                    Phase::Running { failed, .. } => failed.clone(),
                    _ => Vec::new(),
                };
                self.phase = Phase::Running {
                    progress: Some(progress),
                    failed,
                };
            }
            Event::DestinationFailed { destination, .. } => {
                if let Phase::Running { failed, .. } = &mut self.phase {
                    failed.push(destination);
                }
            }
            Event::Done {
                successful, failed, ..
            } => {
                self.cancel = None;
                self.elevated = None;
                let speed_mb_s = self
                    .last_write_speed
                    .take()
                    .filter(|bps| *bps > 0.0)
                    .map(|bps| bps / 1_000_000.0);
                self.phase = Phase::Done {
                    successful,
                    failed,
                    speed_mb_s,
                };
            }
            Event::Failed { error } => {
                self.cancel = None;
                self.elevated = None;
                self.last_write_speed = None;
                self.phase = Phase::Failed(error.message);
            }
            Event::Log { .. } | Event::StageChanged(_) => {}
        }
    }

    fn cancel_image(&mut self) {
        self.image = None;
        self.image_error = None;
        self.reassess();
    }

    /// Checks the current selection and either flashes immediately or opens
    /// the warning modal first. Real Etcher (`Flash.tsx`'s `tryFlash()`)
    /// only confirms when `hasDangerStatus` is true (a system drive or an
    /// unusually large one, `drive-status-warning-modal.tsx`) — a plain
    /// external USB with no warnings flashes at once, with no dialog at
    /// all. An earlier pass here assumed Etcher always confirms; it doesn't.
    fn start_flash(&mut self) {
        if self.image.is_none() || self.selected_drives.is_empty() {
            return;
        }
        let mut drives = Vec::new();
        for device in &self.selected_drives {
            match self.assessed.iter().find(|d| d.drive.device == *device) {
                Some(d) => drives.push(d.clone()),
                None => {
                    self.phase = Phase::Failed(format!("{device} is no longer connected."));
                    return;
                }
            }
        }
        if let Some(bad) = drives.iter().find(|d| !d.selectable) {
            self.phase = Phase::Failed(format!("{} can't be used.", bad.drive.device));
            return;
        }
        // `selectable` above already refused a system drive (it's an
        // error-severity status, same as `TooSmall`/`Locked`/`SourceDrive` —
        // see `Status::severity`'s doc), so the only thing left that can
        // still make this dangerous is an unusually large drive.
        let dangerous = drives
            .iter()
            .any(|d| d.statuses.iter().any(|s| s.status == Status::LargeDrive));
        if dangerous {
            self.modal = Modal::ConfirmFlash { drives };
        } else {
            let devices = drives.iter().map(|d| d.drive.device.clone()).collect();
            self.begin_flash(devices);
        }
    }

    /// Boots one Compute Module right away — the drive picker's own "Boot"
    /// link, and `auto_boot_usbboot`'s own trigger — entirely independent
    /// of flashing anything: a bare Compute Module is never itself a flash
    /// target (see the module doc's "Compute Module boot" note), so this
    /// has no `begin_flash` to hand off to once it finishes. Once it
    /// reattaches as a real drive, the next `Drives` poll already picks it
    /// up as an ordinary, selectable one — nothing further to do here. A
    /// no-op if `id` is already being booted, or isn't a `usbboot:` id.
    ///
    /// `user_initiated`: true for the "Boot" link, false for
    /// `auto_boot_usbboot`. Only a user-initiated boot may install a missing
    /// Windows WinUSB driver (a UAC prompt) — see
    /// `crate::usbboot::boot_and_resolve`.
    fn boot_usbboot_row(&mut self, id: String, soc: String, user_initiated: bool) {
        if self.booting_usbboot.iter().any(|(i, _, _)| *i == id) {
            return;
        }
        let Some(port_key) = crate::usbboot::parse_target(&id) else {
            return;
        };
        let port_key = port_key.to_string();
        self.booting_usbboot
            .push((id.clone(), self.t("phase-booting"), soc));
        let cancel = CancelToken::new();
        let tx = self.tx.clone();
        let result_id = id.clone();
        std::thread::spawn(move || {
            let sink: Arc<dyn etcher_core::EventSink> = {
                let tx = tx.clone();
                let id = id.clone();
                Arc::new(move |event: Event| {
                    if let Event::StageChanged(stage) = event {
                        let _ = tx.send(Msg::UsbbootRowStage(id.clone(), stage));
                    }
                })
            };
            let result =
                crate::usbboot::boot_and_resolve(&port_key, Some(&sink), &cancel, user_initiated)
                    .map(|path| path.display().to_string());
            let _ = tx.send(Msg::UsbbootRowDone(result_id, result));
        });
    }

    /// Spawns the write: `OpenDrives::open` + `etcher_flash::flash`, same
    /// in-process call the CLI's `etcher flash` makes — no helper, so this
    /// only works where the process itself doesn't need to be elevated
    /// (macOS, via `authopen`; see the module doc).
    fn begin_flash(&mut self, devices: Vec<String>) {
        let Some(image) = &self.image else { return };
        let path = image.path.clone();
        // A cheap copy, not a move: `image_temp` stays alive in `self` so a
        // retry after a failed/cancelled flash can pick the same
        // still-running download back up (see `image_temp`'s doc comment).
        let download = self.image_temp.as_ref().map(|d| (d.state.clone(), d.total));
        self.last_write_speed = None;
        self.operation = Operation::Flash;
        if cfg!(target_os = "macos") {
            self.begin_flash_in_process(path, devices, download);
        } else {
            self.phase = Phase::Authorising;
            flash::begin(
                path,
                image.metadata.clone(),
                devices,
                download,
                self.tx.clone(),
            );
        }
    }

    /// macOS only: `OpenDrives::open` + `etcher_flash::flash` directly in a
    /// background thread, exactly like the CLI's `etcher flash` does
    /// in-process — works unprivileged there via `authopen`. See
    /// `flash::begin` for Linux/Windows, which goes through a helper
    /// subprocess instead.
    fn begin_flash_in_process(
        &mut self,
        path: PathBuf,
        devices: Vec<String>,
        download: Option<(Arc<etcher_image::DownloadState>, u64)>,
    ) {
        let cancel = CancelToken::new();
        self.cancel = Some(cancel.clone());
        self.phase = Phase::Running {
            progress: None,
            failed: Vec::new(),
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<()> {
                let image = match &download {
                    Some((state, total)) => Image::open_growing(&path, state.clone(), *total)?,
                    None => Image::open(&path)?,
                };
                let requirements = ImageRequirements::new(&path, image.metadata());
                let (open_drives, targets) = OpenDrives::open(&requirements, &devices)?;
                let sink = {
                    let tx = tx.clone();
                    move |event: Event| {
                        let _ = tx.send(Msg::Flash(event));
                    }
                };
                let result =
                    etcher_flash::flash(&image, targets, &FlashOptions::default(), &sink, &cancel);
                open_drives.finish();
                result.map(|_| ())
            })();
            // `flash()` emits its own Done/Failed through the sink, but an
            // error from before it even starts (OpenDrives::open, opening
            // the image again) never reaches the sink — synthesize one.
            if let Err(error) = result {
                let _ = tx.send(Msg::Flash(Event::Failed { error }));
            }
        });
    }

    /// Starts the self-update download/install in a background thread.
    /// Only called when idle (never mid-flash/clone/authorising) — gated at
    /// the one call site in `header`, not here, since this function has no
    /// way to know what "busy" means for every caller.
    fn begin_update_apply(&mut self) {
        let Some(notice) = self.update_notice.clone() else {
            return;
        };
        self.update_apply = UpdateApply::Applying {
            status: self.t("phase-checking"),
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let cancel = CancelToken::new();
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

    /// Etcher's own `DriveStatusWarningModal` — only ever shown for an
    /// unusually-large drive (`start_flash` only opens this modal when
    /// `dangerous`; a system drive is never selectable, so it can't reach
    /// here — see `Status::severity`'s doc).
    fn render_confirm_flash(&mut self, ctx: &egui::Context) {
        let Modal::ConfirmFlash { drives } = &self.modal else {
            return;
        };
        let devices: Vec<String> = drives.iter().map(|d| d.drive.device.clone()).collect();
        let subtitle = self.t("confirm-large-drive-title");
        let cta = self.t("confirm-large-drive-cta");
        let change_target = self.t("confirm-change-target");
        let yes_sure = self.t("confirm-yes-sure");
        let rows: Vec<(String, u64, Option<String>)> = drives
            .iter()
            .map(|d| {
                let warning = d
                    .statuses
                    .iter()
                    .find(|s| s.severity == etcher_drives::Severity::Warning)
                    .map(|s| s.label.clone());
                (d.drive.description.clone(), d.drive.size, warning)
            })
            .collect();

        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("Confirm flash")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(modal_frame())
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                apply_modal_visuals(ui);
                ui.set_min_width(420.0);
                ui.vertical_centered(|ui| {
                    ui.add(
                        egui::Image::new(egui::include_image!(
                            "../../assets/gui/fontawesome/triangle-exclamation.svg"
                        ))
                        .tint(palette::WARNING)
                        .fit_to_exact_size(egui::vec2(32.0, 32.0)),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(self.t("confirm-warning"))
                            .size(24.0)
                            .strong()
                            .color(palette::WARNING),
                    );
                    ui.label(
                        egui::RichText::new(subtitle)
                            .size(24.0)
                            .color(palette::TEXT_ON_LIGHT),
                    );
                    ui.add_space(16.0);
                    // Real Etcher: a scrollable box (bg #fff5e6, max-height
                    // 100px) listing each flagged drive with an <hr> between
                    // rows. Approximated here as a filled panel with one
                    // line per drive — not literally scrollable, since at
                    // Etcher's usual drive-count this holds everything
                    // anyway.
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgb(0xff, 0xf5, 0xe6))
                        .inner_margin(egui::Margin::symmetric(24, 12))
                        .show(ui, |ui| {
                            ui.set_width(420.0);
                            for (name, size, warning) in &rows {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(middle_ellipsis(name, 28))
                                            .strong()
                                            .color(palette::TEXT_ON_LIGHT),
                                    );
                                    ui.label(
                                        egui::RichText::new(crate::fmt::bytes(*size))
                                            .color(palette::TEXT_ON_LIGHT),
                                    );
                                    if let Some(w) = warning {
                                        ui.colored_label(palette::WARNING, w);
                                    }
                                });
                            }
                        });
                    ui.add_space(16.0);
                    ui.label(
                        egui::RichText::new(cta)
                            .strong()
                            .color(palette::TEXT_ON_LIGHT),
                    );
                    ui.add_space(16.0);
                    // Per the user's direct instruction (2026-12-11): the
                    // accept button moves to the right edge, Cancel stays
                    // put — not the centered left/right pair the two
                    // shared before. `ui.horizontal` already claims this
                    // `vertical_centered` block's full available width for
                    // its own placement rect regardless of content (the
                    // same behavior the drive picker's own row-centering
                    // bug, documented elsewhere in this file, exploited the
                    // *fix* for — here it's exactly what's wanted), so a
                    // `right_to_left` layout nested inside pushes "Yes,
                    // I'm sure" flush to that row's own right edge.
                    ui.horizontal(|ui| {
                        if modal_button(ui, &change_target, false, true, 0.0).clicked() {
                            cancel = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if modal_button(ui, &yes_sure, true, true, 0.0).clicked() {
                                confirm = true;
                            }
                        });
                    });
                });
            });

        if confirm {
            self.modal = Modal::None;
            self.begin_flash(devices);
        } else if cancel {
            self.modal = Modal::None;
        }
    }

    /// Every known drive, assessed with no image in mind (clone has none) —
    /// optionally excluding one device, for the destination picker ruling
    /// out whatever was just picked as the source.
    ///
    /// A system drive is never selectable here, same as flash: it's an
    /// error-severity status (see `Status::severity`'s doc), so
    /// `etcher_drives::assess` itself already marks it `selectable: false`.
    /// Still shown (with its "System drive" badge) rather than filtered out
    /// entirely, so it's clear *why* it's missing, not just absent.
    fn clone_candidates(&self, exclude: Option<&str>) -> Vec<AssessedDrive> {
        let drives = match &self.drives {
            Some(Ok(d)) => d.clone(),
            _ => Vec::new(),
        };
        etcher_drives::assess(drives, None)
            .into_iter()
            .filter(|d| exclude != Some(d.drive.device.as_str()))
            .collect()
    }

    /// Looks up `source`'s own assessed drive and always shows a confirm
    /// modal before the destination is erased — same as flash, not just
    /// for a dangerous one (Etcher's own rule, extended to clone).
    fn begin_clone_confirm(&mut self, source: String, destination: CloneDestinationKind) {
        let candidates = self.clone_candidates(None);
        let Some(source) = candidates.into_iter().find(|d| d.drive.device == source) else {
            self.modal = Modal::None;
            self.phase = Phase::Failed(format!("{source} is no longer connected."));
            return;
        };
        self.modal = Modal::ConfirmClone(Box::new(ConfirmCloneState {
            source,
            destination,
        }));
    }

    /// This codebase's own confirmation screen for clone — same chrome as
    /// `render_confirm_flash`, simpler copy since clone has no
    /// system/large-drive-specific wording to choose between.
    fn render_confirm_clone(&mut self, ctx: &egui::Context) {
        let Modal::ConfirmClone(state) = &self.modal else {
            return;
        };
        let source = state.source.clone();
        let destination = state.destination.clone();
        let dest_label = match &destination {
            CloneDestinationKind::Drive(d) => {
                format!(
                    "{} ({})",
                    d.drive.description,
                    crate::fmt::bytes(d.drive.size)
                )
            }
            CloneDestinationKind::File(path) => path.display().to_string(),
        };
        let erases_body = self.t_args(
            "confirm-clone-erases-body",
            &[("dest", dest_label.clone().into())],
        );
        let clone_body = self.t_args(
            "confirm-clone-body",
            &[
                ("source", source.drive.description.clone().into()),
                ("size", crate::fmt::bytes(source.drive.size).into()),
                ("dest", dest_label.clone().into()),
            ],
        );
        let cancel_label = self.t("common-cancel");
        let yes_sure = self.t("confirm-yes-sure");
        let warning_label = self.t("confirm-warning");
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("Confirm clone")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(modal_frame())
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                apply_modal_visuals(ui);
                ui.set_min_width(420.0);
                ui.vertical_centered(|ui| {
                    ui.add(
                        egui::Image::new(egui::include_image!(
                            "../../assets/gui/fontawesome/triangle-exclamation.svg"
                        ))
                        .tint(palette::WARNING)
                        .fit_to_exact_size(egui::vec2(32.0, 32.0)),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(&warning_label)
                            .size(24.0)
                            .strong()
                            .color(palette::WARNING),
                    );
                    ui.label(egui::RichText::new(&erases_body).color(palette::TEXT_ON_LIGHT));
                    ui.add_space(16.0);
                    ui.label(
                        egui::RichText::new(&clone_body)
                            .strong()
                            .color(palette::TEXT_ON_LIGHT),
                    );
                    ui.add_space(16.0);
                    // Same right-aligned accept button as
                    // `render_confirm_flash`'s own confirm row — see its
                    // comment for why `right_to_left` works here.
                    ui.horizontal(|ui| {
                        if modal_button(ui, &cancel_label, false, true, 0.0).clicked() {
                            cancel = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if modal_button(ui, &yes_sure, true, true, 0.0).clicked() {
                                confirm = true;
                            }
                        });
                    });
                });
            });
        if confirm {
            self.modal = Modal::None;
            self.begin_clone(source, destination);
        } else if cancel {
            self.modal = Modal::None;
        }
    }

    /// Confirms a URL handed in from outside this process before fetching
    /// it at all — see [`Modal::ConfirmUrlFetch`]'s own doc for why. Shows
    /// the method and the exact destination `request.display()` gives
    /// (redacted of userinfo/query, same as everywhere else this is
    /// shown), never header values or the body.
    fn render_confirm_url_fetch(&mut self, ctx: &egui::Context) {
        let Modal::ConfirmUrlFetch { request } = &self.modal else {
            return;
        };
        let request = request.clone();
        let body = self.t_args(
            "confirm-url-fetch-body",
            &[
                (
                    "method",
                    format!("{:?}", request.method).to_uppercase().into(),
                ),
                ("url", request.display().into()),
            ],
        );
        let warning_label = self.t("confirm-warning");
        let cancel_label = self.t("common-cancel");
        let continue_label = self.t("confirm-url-fetch-continue");
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("Confirm URL")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(modal_frame())
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                apply_modal_visuals(ui);
                ui.set_min_width(420.0);
                ui.vertical_centered(|ui| {
                    ui.add(
                        egui::Image::new(egui::include_image!(
                            "../../assets/gui/fontawesome/triangle-exclamation.svg"
                        ))
                        .tint(palette::WARNING)
                        .fit_to_exact_size(egui::vec2(32.0, 32.0)),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(&warning_label)
                            .size(24.0)
                            .strong()
                            .color(palette::WARNING),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(&body)
                            .color(palette::TEXT_ON_LIGHT)
                            .strong(),
                    );
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        if modal_button(ui, &cancel_label, false, true, 0.0).clicked() {
                            cancel = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if modal_button(ui, &continue_label, true, true, 0.0).clicked() {
                                confirm = true;
                            }
                        });
                    });
                });
            });
        if confirm {
            self.modal = Modal::None;
            self.open_image_url(request);
        } else if cancel {
            self.modal = Modal::None;
        }
    }

    /// Dispatches to the in-process (macOS) or elevated-helper
    /// (Linux/Windows) clone path — same split as `begin_flash`.
    fn begin_clone(&mut self, source: AssessedDrive, destination: CloneDestinationKind) {
        self.last_write_speed = None;
        self.operation = Operation::Clone;
        if cfg!(target_os = "macos") {
            self.begin_clone_in_process(source.drive.device, destination);
        } else {
            self.phase = Phase::Authorising;
            clone::begin(source.drive.device, destination, self.tx.clone());
        }
    }

    /// macOS only: reads the source drive and writes it directly, exactly
    /// like `etcher clone` does in-process — works unprivileged there via
    /// `authopen` (for the source read, `etcher_drives::open_for_read`,
    /// same as the destination drive case `OpenDrives::open` already
    /// handles). See `clone::begin` for Linux/Windows.
    fn begin_clone_in_process(&mut self, source_device: String, destination: CloneDestinationKind) {
        let cancel = CancelToken::new();
        self.cancel = Some(cancel.clone());
        self.phase = Phase::Running {
            progress: None,
            failed: Vec::new(),
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<()> {
                let source_drive = etcher_drives::find(&source_device)?;
                let block_device = etcher_drives::open_for_read(&source_drive)?;
                let root_position = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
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
                let sink = {
                    let tx = tx.clone();
                    move |event: Event| {
                        let _ = tx.send(Msg::Flash(event));
                    }
                };
                let (targets, open_drives): (Vec<Box<dyn Target>>, Option<OpenDrives>) =
                    match destination {
                        CloneDestinationKind::Drive(dest) => {
                            let (open_drives, targets) =
                                OpenDrives::open(&requirements, &[dest.drive.device])?;
                            (targets, Some(open_drives))
                        }
                        CloneDestinationKind::File(path) => {
                            let target = etcher_flash::FileTarget::create(&path).map_err(|e| {
                                etcher_core::EtcherError::io(
                                    format!("opening {}", path.display()),
                                    e,
                                )
                            })?;
                            (vec![Box::new(target)], None)
                        }
                    };
                let result = etcher_flash::flash_source(
                    source,
                    targets,
                    &FlashOptions::default(),
                    &sink,
                    &cancel,
                );
                if let Some(open_drives) = open_drives {
                    open_drives.finish();
                }
                result.map(|_| ())
            })();
            if let Err(error) = result {
                let _ = tx.send(Msg::Flash(Event::Failed { error }));
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Tells `no_command`'s watchdog the window is real (see `STARTED`'s
        // doc comment) — cheap enough to store unconditionally every frame
        // rather than guard it behind a one-time check.
        STARTED.store(true, Ordering::Relaxed);
        self.drain();
        // Keep polling for drives even with no input (egui only redraws on
        // its own when something asks it to).
        ui.ctx().request_repaint_after(DRIVE_POLL);

        // Paint the background across the whole window without claiming
        // that height for layout: `ui.columns()` gives each column the
        // *entire remaining height* as its area, and centering inside that
        // (as this used to, via a `set_min_size` on the outer `ui`) scatters
        // content around the middle of the window instead of near the top.
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, palette::DARK_BG);
        // The header is its own full-width, ~40px-tall band (`theme.ts`'s
        // `header.height: '40px'`) — *not* inset by the margined content
        // Frame below it (that was the "header sits ~16px low, icons ~22px
        // too far from the edge" bug): real Etcher's header and its margined
        // content (`MainPage.tsx`'s `m="110px 55px 18px 55px"`) are separate
        // siblings, the header spanning the full window width.
        self.header(ui);
        // `finish.tsx`: once a flash finishes (or fails outright), Etcher
        // replaces the *whole* three-column main screen with its own
        // two-pane layout (`FlashResults` + "Flash another" in a narrow
        // left pane, a wide right pane) — it never reuses the main screen's
        // third column with just its content swapped, the way this file's
        // `Phase::Running`/`Authorising` still do. So this branches above
        // `steps_row` entirely, with its own (unmargined — the right pane
        // needs to reach the window edges) Frame, rather than inside it.
        if matches!(self.phase, Phase::Done { .. } | Phase::Failed(_)) {
            egui::Frame::new().show(ui, |ui| {
                self.finish_screen(ui);
            });
        } else {
            // Real Etcher's split view (`MainPage.tsx`, `isWebviewShowing`)
            // narrows the margin to 35px a side instead of 55 — its panes are
            // positioned from the window's own edges (`left:0`/`right:0`, vw
            // widths), not inset by the normal step margin at all, so this
            // goes further still (0 a side) and gives `steps_row`'s 36.2/63.8
            // split the (near-)full 800px window width a real screenshot
            // shows, not a step-column-confined approximation of it.
            let running = matches!(self.phase, Phase::Running { .. });
            egui::Frame::new()
                .inner_margin(if running {
                    // No extra top padding beyond wherever the cursor
                    // already is after `self.header(ui)` — matching
                    // `finish_screen`'s own (confirmed-correct,
                    // 2026-12-08) unmargined `Frame`, since both are the
                    // same two-pane split starting right after the
                    // header. A fixed `top: 60` here (an earlier version
                    // of this code) added *on top of* the header's own
                    // natural flow position instead of starting flush
                    // after it, pushing the running screen down further
                    // than the otherwise-identical finish screen.
                    egui::Margin {
                        left: 0,
                        right: 0,
                        top: 0,
                        bottom: 20,
                    }
                } else {
                    egui::Margin {
                        left: 55,
                        right: 55,
                        top: 110,
                        bottom: 18,
                    }
                })
                .show(ui, |ui| {
                    self.steps_row(ui);
                });
        }

        self.render_url_entry(ui.ctx());
        self.render_drive_picker(ui.ctx());
        self.render_confirm_flash(ui.ctx());
        self.render_confirm_clone(ui.ctx());
        self.render_confirm_url_fetch(ui.ctx());
        self.render_settings(ui.ctx());
        self.render_alert(ui.ctx());
        self.render_telemetry_consent(ui.ctx());
        // A running flash emits progress on its own schedule; repaint often
        // enough that the bar/percentage (or the Authorising spinner) look
        // live. `booting_usbboot`'s own spinner/status needs the same
        // treatment — it isn't tied to `self.phase` at all (see that
        // field's doc), so without this, its background thread's
        // `Msg::UsbbootRowStage`/`UsbbootRowDone` sat unseen until the next
        // *unrelated* repaint (a mouse move, say) — per the user's direct
        // instruction (2026-12-25): the spinner should visibly stay up the
        // whole time a Compute Module is booting, not just whenever the
        // window happens to redraw anyway.
        if matches!(self.phase, Phase::Running { .. } | Phase::Authorising)
            || !self.booting_usbboot.is_empty()
        {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }
}

impl App {
    /// The title row: the real `etcher-logo-light.svg` wordmark (not plain
    /// text — confirmed it's a logo image, 72px wide, in `MainPage.tsx`),
    /// gear (opens `render_settings`) and help (still unwired — see
    /// `header_icon`'s doc) icons on the right. `MainPage.tsx`'s header
    /// `Flex` has `paddingTop: 16px`
    /// and no side margin — the icons sit near the raw window edge, 20px
    /// apart and 20px from it (`Icon`'s own `margin-right: 20px` in
    /// `MainPage.tsx`, applied to both).
    fn header(&mut self, ui: &mut egui::Ui) {
        ui.add_space(16.0);
        ui.columns(3, |columns| {
            // Not a real-Etcher element (no equivalent in `MainPage.tsx`'s
            // header): when `update_notice` is set, a small hyperlink to
            // the release page, left-aligned and vertically centered with
            // the logo/icons on the same row. Empty otherwise, so the logo
            // stays centered exactly as before on the (overwhelmingly
            // common) no-update-available frame.
            if let Some(notice) = self.update_notice.clone() {
                // Only offer the one-click "Restart to update" when idle
                // (never mid-flash/clone/authorising, per the advisor's
                // guidance) and when this install can actually self-update
                // (`.deb`/`.rpm` and anything unrecognised stay a plain
                // link — see `update::apply`'s module doc). Snapshotted as
                // owned data before the nested `ui` closure below, so the
                // click handler (which needs `&mut self`) never has to run
                // while something here still holds an immutable borrow of
                // `self.update_apply`.
                let idle = matches!(self.phase, Phase::Idle);
                let self_updatable = idle
                    && crate::update::apply::how_to_update()
                        != crate::update::apply::Method::ManualLink;
                enum Display {
                    Idle,
                    Applying(String),
                    Failed(String),
                }
                let display = match &self.update_apply {
                    UpdateApply::Idle => Display::Idle,
                    UpdateApply::Applying { status } => Display::Applying(status.clone()),
                    UpdateApply::Failed(message) => Display::Failed(message.clone()),
                };
                let mut clicked = false;
                columns[0].with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add_space(20.0);
                    match display {
                        Display::Applying(status) => {
                            ui.add(egui::Spinner::new().size(12.0));
                            ui.label(
                                egui::RichText::new(
                                    self.t_args("update-updating", &[("status", status.into())]),
                                )
                                .color(palette::WARNING)
                                .size(12.0),
                            );
                        }
                        Display::Failed(message) => {
                            ui.label(
                                egui::RichText::new(
                                    self.t_args("update-failed", &[("message", message.into())]),
                                )
                                .color(palette::WARNING)
                                .size(12.0),
                            );
                            ui.add(egui::Hyperlink::from_label_and_url(
                                egui::RichText::new(self.t("update-download-manually"))
                                    .color(palette::WARNING)
                                    .size(12.0),
                                notice.url.clone(),
                            ));
                        }
                        Display::Idle if self_updatable => {
                            clicked = ui
                                .link(
                                    egui::RichText::new(self.t_args(
                                        "update-restart",
                                        &[("version", notice.version.to_string().into())],
                                    ))
                                    .color(palette::WARNING)
                                    .size(12.0),
                                )
                                .clicked();
                        }
                        Display::Idle => {
                            ui.add(egui::Hyperlink::from_label_and_url(
                                egui::RichText::new(self.t_args(
                                    "update-available",
                                    &[("version", notice.version.to_string().into())],
                                ))
                                .color(palette::WARNING)
                                .size(12.0),
                                notice.url.clone(),
                            ));
                        }
                    }
                });
                if clicked {
                    self.begin_update_apply();
                }
            }
            columns[1].with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                // `header_icon`'s hit box is 32px tall with its 24px glyph
                // centered inside (visual center 16px down from the top);
                // this logo is only 18px tall and, top-aligned in the same
                // row as the icons, had its own visual center at just 9px
                // down — 7px too high. Per the user's direct instruction
                // (2026-12-08), nudged down by that difference so the logo
                // and the cog/question-mark icons share a vertical center.
                //
                // Painted at a translated rect, not preceded by
                // `ui.add_space(7.0)` (an earlier version of this fix did
                // that): `add_space` makes this column's own *measured*
                // content height 25px instead of 18, and since `columns()`
                // advances the shared row's cursor by the max height across
                // all three columns, that 25 could tip past whatever the
                // icon column (nominally 32px) actually measures at, moving
                // every screen's content down with it — confirmed from the
                // user's report that this shifted the running/finish
                // screens too, which don't touch this function's logic at
                // all otherwise. Allocating the image's own true 18px
                // height, then painting it into a rect shifted down by 7px,
                // keeps this column's measured height at 18 regardless —
                // purely visual, no layout effect.
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(72.0, 18.0), egui::Sense::hover());
                // 72×18, same as `MainPage.tsx:368`'s `width="72px"` (the
                // logo's own viewBox is 72×18, so height follows).
                egui::Image::new(egui::include_image!(
                    "../../assets/gui/etcher-logo-light.svg"
                ))
                .paint_at(ui, rect.translate(egui::vec2(0.0, (32.0 - 18.0) / 2.0)));
            });
            columns[2].with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                // `header_icon`'s own hit/hover box is 32px (bigger than the
                // 24px glyph, for a roomier hover backdrop), so 4px less
                // explicit space here keeps the real 20px glyph-to-glyph/
                // glyph-to-edge gap from `Icon`'s `margin-right: 20px`.
                ui.add_space(16.0);
                header_icon(ui, HeaderIcon::Help, egui::Sense::hover());
                ui.add_space(16.0);
                if header_icon(ui, HeaderIcon::Settings, egui::Sense::click()).clicked() {
                    self.modal = Modal::Settings;
                }
            });
        });
    }

    /// The three icon-and-button clusters, connected by lines that light up
    /// once that step is behind you. Each column is a fixed 200px
    /// (`MainPage.tsx`'s `STEP_WIDTH`), not an equal third of the window —
    /// the real layout is `200px column, flexible connector, 200px column,
    /// flexible connector, 200px column` inside the margined content area,
    /// so with this file's 690px-wide content (800 minus the 55px side
    /// margins) the connectors are ~45px each and the three column centers
    /// land at ~155/400/645 — confirmed against the real screenshot, not
    /// the ~170/400/630 equal-thirds math this used to do.
    fn steps_row(&mut self, ui: &mut egui::Ui) {
        if matches!(self.phase, Phase::Running { .. }) {
            // Real Etcher's split view (`MainPage.tsx`'s `notFlashingOrSplitView`
            // check) replaces the whole icon-row-plus-three-columns layout
            // below with two full-height panes instead of narrowing to the
            // usual step-3 column — so hand `flash_column` the entire row's
            // rect (not a 200px column slot) and skip the icon row/connecting
            // lines entirely, rather than looping over three fixed columns.
            let rect = egui::Rect::from_min_size(ui.cursor().left_top(), ui.available_size());
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                self.flash_column(ui);
            });
            return;
        }

        let content_w = ui.available_width();
        let col_w = 200.0_f32.min(content_w / 3.0); // degrade gracefully if ever narrower
        let gap = ((content_w - 3.0 * col_w) / 2.0).max(0.0);
        let left = ui.cursor().left();
        let col_left = |i: usize| left + i as f32 * (col_w + gap);

        // The icon row is exactly 40px tall (the icons' own height) — the
        // connecting line is a separately-positioned overlay in the real
        // CSS (`StepBorder`, `top: 19px` relative to the row), not part of
        // a taller strip the icons are then centered inside.
        let (rect, _) = ui.allocate_exact_size(egui::vec2(content_w, 40.0), egui::Sense::hover());
        let centers: Vec<egui::Pos2> = (0..3)
            .map(|i| egui::pos2(col_left(i) + col_w / 2.0, rect.center().y))
            .collect();
        let painter = ui.painter_at(rect);

        let line1_done = self.image.is_some();
        let line2_done = self.image.is_some() && !self.selected_drives.is_empty();
        // `StepBorder`'s real colors: enabled `colors.dark.foreground`
        // (plain white, not the ~90%-opacity `TEXT_ON_DARK` text color),
        // disabled `colors.dark.disabled.foreground` (`TEXT_ON_DARK_DISABLED`,
        // already pre-blended the same way) — not the `LINE_MUTED` guess
        // this used before real source values were read.
        let line_color = |done: bool| {
            if done {
                egui::Color32::WHITE
            } else {
                palette::TEXT_ON_DARK_DISABLED
            }
        };
        // `StepBorder`'s real `width: 120px`, centered in the gap between
        // each pair of columns — not spanning from icon-edge to icon-edge,
        // which (with 64px of icon padding subtracted) came out far longer
        // than the real ~120px line in a screenshot.
        let draw_connector = |done: bool, from: egui::Pos2, to: egui::Pos2| {
            let mid = from.lerp(to, 0.5);
            painter.line_segment(
                [mid - egui::vec2(60.0, 0.0), mid + egui::vec2(60.0, 0.0)],
                egui::Stroke::new(2.0, line_color(done)),
            );
        };
        draw_connector(line1_done, centers[0], centers[1]);
        draw_connector(line2_done, centers[1], centers[2]);
        drop(painter); // only needed for the two line_segment calls above
        // The source icon is a permanent filled badge (Etcher's own "add
        // content" affordance), not a done/not-done indicator like the
        // other two — it never changes with progress.
        icon_add(ui, centers[0]);
        icon_drive(ui, centers[1], line_color(line1_done));
        icon_bolt(ui, centers[2], line_color(line2_done));

        // Icon bottom → button top: `marginBottom: 30` on the icon
        // (`SVGIcon`/`DriveSvg`) and `margin-top: 30px` on the enabled
        // "Flash!" button (both confirmed from source/computed style) —
        // not the mis-derived ~40px gap this used before `MainPage.tsx`'s
        // exact header/margin numbers were read.
        ui.add_space(30.0);
        let row_top = ui.cursor().top();
        for (i, add_contents) in [
            App::image_column as fn(&mut Self, &mut egui::Ui),
            App::target_column,
            App::flash_column,
        ]
        .into_iter()
        .enumerate()
        {
            let col_rect = egui::Rect::from_min_size(
                egui::pos2(col_left(i), row_top),
                egui::vec2(col_w, ui.available_height()),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(col_rect), |ui| {
                add_contents(self, ui);
            });
        }
    }

    fn image_column(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            if let Some((_, url)) = &self.downloading {
                // Checked before `self.image`, even though metadata (and so
                // `self.image`) is usually already set by this point: per
                // the user's instruction (2026-12-12), this download view —
                // spinner, URL, Cancel — stays up until the download
                // actually finishes (`reconcile_download` clears
                // `self.downloading` only then) or a flash starts (which
                // replaces this whole screen), not just until metadata is
                // known.
                //
                // Per the user's direct instruction (2026-12-08): a plain
                // "Downloading…" label gave no sign of life for a slow
                // fetch — easy to mistake for a hang or a crash. A spinner
                // says "still working" on its own; the word is dropped
                // rather than paired with it, matching the request not to
                // name the stage. `middle_ellipsis` (already used for the
                // selected-image name, same limit) keeps a long URL from
                // overflowing this 200px-wide column.
                ui.add(egui::widgets::Spinner::new().color(palette::TEXT_ON_DARK));
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(middle_ellipsis(url, 20)).color(palette::TEXT_ON_DARK_WEAK),
                )
                .on_hover_text(url.as_str());
                if ui
                    .link(egui::RichText::new(self.t("common-cancel")).color(palette::LINK))
                    .clicked()
                {
                    self.cancel_download();
                }
            } else if let Some(image) = &self.image {
                // `source-selector.tsx`: `middleEllipsis(imageName, 20)`,
                // with the full name as a tooltip — one line, truncated
                // from the middle, not wrapped onto two lines.
                let truncated = middle_ellipsis(&image.metadata.name, 20);
                ui.label(egui::RichText::new(truncated).color(palette::TEXT_ON_DARK))
                    .on_hover_text(&image.metadata.name);
                if ui
                    .link(egui::RichText::new(self.t("common-cancel")).color(palette::LINK))
                    .clicked()
                {
                    self.cancel_image();
                    return;
                }
                if let Some(size) = image.metadata.size {
                    ui.label(
                        egui::RichText::new(crate::fmt::bytes(size))
                            .color(palette::TEXT_ON_DARK_WEAK),
                    );
                }
            } else if self.reading.is_some() {
                ui.label(egui::RichText::new(self.t("phase-reading")).color(palette::TEXT_ON_DARK));
            } else {
                // Real buttons stack with no gap between them (confirmed
                // against a real screenshot's button-to-button spacing).
                //
                // Only one of the three ever shows the filled/primary look
                // at a time: real Etcher moves `defaultFlowActive` off
                // "Flash from file" onto whichever of the other two is
                // hovered (`source-selector.tsx`'s onMouseEnter/
                // onMouseLeave), so hovering "Flash from URL"/"Clone drive"
                // must turn "Flash from file" into a plain ghost button too
                // — not leave its own highlight showing at the same time as
                // the hovered one's. `other_source_hovered` is last frame's
                // answer (see its doc); each button's own hover-to-
                // `PRIMARY_BG_HOVER` swap (in `icon_step_button`) still
                // covers highlighting whichever one is actually hovered.
                let file_style = if self.other_source_hovered {
                    ButtonStyle::Ghost
                } else {
                    ButtonStyle::Primary
                };
                let flash_from_file = self.t("step-flash-from-file");
                let flash_from_url = self.t("step-flash-from-url");
                let clone_drive = self.t("step-clone-drive");
                if icon_step_button(ui, Icon::File, &flash_from_file, file_style, true).clicked() {
                    self.pick_image();
                }
                let url_response =
                    icon_step_button(ui, Icon::Link, &flash_from_url, ButtonStyle::Ghost, true);
                if url_response.clicked() {
                    self.modal = Modal::UrlEntry {
                        text: String::new(),
                        error: None,
                        auth_expanded: false,
                        username: String::new(),
                        password: String::new(),
                    };
                }
                let clone_response =
                    icon_step_button(ui, Icon::Copy, &clone_drive, ButtonStyle::Ghost, true);
                if clone_response.clicked() {
                    self.modal = Modal::DrivePicker {
                        pending: Vec::new(),
                        purpose: DrivePickerPurpose::CloneSource,
                        file: None,
                    };
                }
                self.other_source_hovered = url_response.hovered() || clone_response.hovered();
            }
            if let Some(e) = &self.image_error {
                ui.colored_label(palette::DANGER, e);
            }
        });
    }

    fn target_column(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| match self
            .selected_drives
            .as_slice()
        {
            [] => {
                let enabled = self.image.is_some();
                let select_target = self.t("step-select-target");
                if step_button(ui, &select_target, ButtonStyle::Primary, enabled).clicked() {
                    self.modal = Modal::DrivePicker {
                        pending: Vec::new(),
                        purpose: DrivePickerPurpose::FlashTarget,
                        file: None,
                    };
                }
            }
            devices => {
                let label = match devices {
                    [device] => self
                        .assessed
                        .iter()
                        .find(|d| d.drive.device == *device)
                        .map(|d| d.drive.description.clone())
                        .unwrap_or_else(|| device.clone()),
                    _ => self.t_args(
                        "step-drives-count",
                        &[("count", (devices.len() as i64).into())],
                    ),
                };
                ui.label(egui::RichText::new(label).color(palette::TEXT_ON_DARK));
                if ui
                    .link(egui::RichText::new(self.t("step-change")).color(palette::LINK))
                    .clicked()
                {
                    self.modal = Modal::DrivePicker {
                        pending: self.selected_drives.clone(),
                        purpose: DrivePickerPurpose::FlashTarget,
                        file: None,
                    };
                }
                let total: u64 = devices
                    .iter()
                    .filter_map(|device| self.assessed.iter().find(|d| d.drive.device == *device))
                    .map(|d| d.drive.size)
                    .sum();
                ui.label(
                    egui::RichText::new(crate::fmt::bytes(total)).color(palette::TEXT_ON_DARK_WEAK),
                );
            }
        });
    }

    fn flash_column(&mut self, ui: &mut egui::Ui) {
        // `Phase::Running` is handled *before* the centered column layout
        // below, not as one of its match arms: `steps_row` already gives
        // this `ui` the whole row's rect for that phase (not a 200px
        // column), and the real two-pane split it renders is left-aligned
        // content in two explicit side-by-side rects, not something that
        // wants to be centered as a single block the way every other phase
        // here does.
        if matches!(self.phase, Phase::Running { .. }) {
            self.render_running_split(ui);
            return;
        }
        ui.with_layout(
            egui::Layout::top_down(egui::Align::Center),
            |ui| match &self.phase {
                Phase::Idle => {
                    let ready = self.image.is_some() && !self.selected_drives.is_empty();
                    let flash_now = self.t("step-flash-now");
                    if step_button(ui, &flash_now, ButtonStyle::Primary, ready).clicked() {
                        self.start_flash();
                    }
                }
                Phase::Authorising => {
                    // An empty progress bar here would look like a hang: the
                    // pkexec/UAC dialog can't be interrupted from this window
                    // anyway (it owns its own, separate prompt), so this is
                    // purely "something is happening," not a cancellable wait.
                    ui.label(
                        egui::RichText::new(self.t("step-waiting-admin-approval"))
                            .color(palette::TEXT_ON_DARK),
                    );
                    ui.add(egui::widgets::Spinner::new());
                }
                Phase::Running { .. } => unreachable!("handled above, before this centered layout"),
                // `ui()` never reaches `steps_row`/`flash_column` while the
                // phase is `Done`/`Failed` — it renders `finish_screen`'s own
                // two-pane layout instead (see `ui()`'s doc comment on that
                // branch). These arms stay only so the match is exhaustive; a
                // no-op rather than `unreachable!()`, since a panic on the
                // render path would kill the whole window, and this file is
                // being edited in parallel elsewhere (`ui()`/`steps_row`) where
                // a merge could plausibly route a frame through here anyway.
                Phase::Done { .. } | Phase::Failed(_) => {}
            },
        );
    }

    /// Real Etcher's split view during a flash (`MainPage.tsx`'s
    /// `isFlashing && isWebviewShowing`, confirmed from two real screenshots
    /// of the real app — see the two 13.43.5[89] screenshots): a narrow left
    /// pane with the image/drive summary and the progress UI (real Etcher's
    /// `ReducedFlashingInfos` + `ProgressButton`, folded into one pane here
    /// since Etcher's simplified layout doesn't need them as two separately
    /// z-ordered absolutely-positioned elements), and a wide right pane with
    /// the static "efp" promo panel (see `efp_panel`'s doc for why it's
    /// static, not a live webview).
    fn render_running_split(&mut self, ui: &mut egui::Ui) {
        // Pull the progress snapshot out of `self.phase` as owned data up
        // front: `self.cancel`/`self.elevated` are read below, after this
        // match ends, so nothing here needs to stay borrowed from `self`.
        let (progress, failed) = match &self.phase {
            Phase::Running { progress, failed } => (progress.clone(), failed.clone()),
            _ => return,
        };
        // Real Etcher only ever has one target drive; Etcher's own
        // multi-select (2026-11-30, `tui`'s own decision) needs its own
        // wording for more than one, mirroring `target_column`'s label.
        let drive_label = match self.selected_drives.as_slice() {
            [] => String::new(),
            [device] => self
                .assessed
                .iter()
                .find(|d| d.drive.device == *device)
                .map(|d| d.drive.description.clone())
                .unwrap_or_else(|| device.clone()),
            devices => format!("{} drives", devices.len()),
        };

        let total = ui.available_rect_before_wrap();
        // ~36.2/63.8vw in the real app (`MainPage.tsx`'s own literal
        // percentages) — computed here against this row's own width, which
        // `App::ui`'s near-zero split-view margin keeps close to the full
        // 800px window, so this lands close to the real ~290/~510px panes a
        // screenshot shows.
        let left_w = (total.width() * 0.362).round();
        let left_rect = egui::Rect::from_min_size(total.min, egui::vec2(left_w, total.height()));
        let right_rect = egui::Rect::from_min_size(
            egui::pos2(total.min.x + left_w, total.min.y),
            egui::vec2(total.width() - left_w, total.height()),
        );

        let (cancel_clicked, _content_rect) = ui
            .scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                render_left_pane(
                    ui,
                    &self.lang,
                    self.image.as_ref(),
                    &drive_label,
                    &progress,
                    &failed,
                )
            })
            .inner;
        pane_divider(ui, left_rect.right());
        ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            efp_panel(ui, &EFP_CONTENT, false, None);
        });

        if cancel_clicked {
            if let Some(cancel) = &self.cancel {
                cancel.cancel();
            } else if let Some(elevated) = &self.elevated {
                elevated.cancel();
            }
            // A flash reading a still-growing download can be blocked
            // inside `GrowingReader`, waiting for more bytes — which
            // `cancel`/`elevated.cancel()` above can't unblock on their own
            // (they're a separate `CancelToken` from the download's). Also
            // cancel the download itself so that read unblocks; `image_temp`
            // stays in place (not dropped) so a retry still has the file,
            // just no longer growing.
            if let Some(download) = &self.image_temp {
                download.cancel();
            }
        }
    }

    /// Real Etcher's finish screen (`finish.tsx`): a two-pane layout that
    /// replaces the whole main screen, not just this column — left pane
    /// `FlashResults` + "Flash another" (36.2% of the content width here;
    /// real Etcher's is 36.2vw, a *viewport* fraction, but this file has no
    /// separate viewport to measure against so the available content area
    /// stands in). The right pane is the *same* `efp_panel` the running
    /// screen uses, not a different panel: a real screenshot of this screen
    /// (2026-12-08) shows byte-identical Task/Solution content to the
    /// running screen's own `efp.balena.io` webview — both load the same
    /// endpoint in real Etcher (`finish.tsx`'s `getSuccessBannerURL` vs.
    /// `MainPage.tsx`'s `featuredProjectURL`), just with different query
    /// params that evidently don't change what's shown. An earlier pass
    /// here invented different "What's next?" placeholder copy for this
    /// screen specifically, before that screenshot existed to disprove it.
    /// Returns `(icon_rect, flash_another_rect, find_out_more_rect)` —
    /// used by `layout_tests` below to check these screens' layout
    /// without a human having to rebuild and eyeball a screenshot each
    /// time (the back-and-forth that took the button alignment three
    /// tries to get right, 2026-12-08/09). Not read anywhere else.
    fn finish_screen(&mut self, ui: &mut egui::Ui) -> (egui::Rect, egui::Rect, egui::Rect) {
        let full = ui.available_rect_before_wrap();
        let left_w = full.width() * 0.362;
        let left_rect = egui::Rect::from_min_size(full.min, egui::vec2(left_w, full.height()));
        let right_rect = egui::Rect::from_min_size(
            egui::pos2(left_rect.right(), full.min.y),
            egui::vec2(full.width() - left_w, full.height()),
        );
        // Same `Frame` margin as `render_left_pane`'s own, inset 35px,
        // starting right under the pane's own 20px top margin. Per the
        // user's direct instruction (2026-12-09, from a real screenshot):
        // every line is centered horizontally and the whole block is
        // centered vertically in the pane — `finish_left_pane` does both
        // itself now (see its own doc comment), so this call site no
        // longer needs to impose a layout of its own.
        // `finish_left_pane` hands back "Flash another"'s own rect so the
        // right pane's "Find out more" (whose block — heading, paragraph,
        // button — is otherwise laid out independently) can be pushed down
        // to land its button at the exact same y — see `efp_panel`'s
        // `align_cta_top` param for how, per the user's direct instruction
        // (2026-12-08: "move everything from the [heading] to the button,
        // so it aligns correctly" — not just nudging the button alone,
        // which would break the heading/paragraph/button spacing rhythm).
        let (icon_rect, flash_another_rect) = ui
            .scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin {
                        left: 35,
                        right: 12,
                        top: 20,
                        bottom: 12,
                    })
                    .show(ui, |ui| self.finish_left_pane(ui))
                    .inner
            })
            .inner;
        pane_divider(ui, left_rect.right());
        let find_out_more_rect = ui
            .scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                efp_panel(ui, &EFP_CONTENT, true, Some(flash_another_rect.top()))
            })
            .inner;
        (icon_rect, flash_another_rect, find_out_more_rect)
    }

    /// `flash-results.tsx`'s `FlashResults` plus `flash-another.tsx`'s
    /// button, read top to bottom from that component. Returns
    /// `(bolt_icon_rect, flash_another_rect)` — see `finish_screen`'s own
    /// doc comment on why `flash_another_rect` is exposed; `bolt_icon_rect`
    /// the same way, for
    /// `layout_tests::finish_screen_icon_is_centered_on_the_left_pane`.
    ///
    /// Per the user's direct instruction (2026-12-09, from a real
    /// screenshot): the whole block is centered horizontally (every line,
    /// not just the icon) and vertically as a block within the pane —
    /// superseding the left-aligned/top-anchored layout the 2026-12-08
    /// "sudden shift" fix gave this function (see `finish_left_pane_content`
    /// for what's left of that). Vertical centering uses the same
    /// measure-then-pad idiom `render_left_pane`/`efp_panel`'s
    /// `align_cta_top` use: an invisible pass draws the real content once
    /// just to find its height, then the real pass pads the top by half
    /// the leftover space.
    fn finish_left_pane(&mut self, ui: &mut egui::Ui) -> (egui::Rect, egui::Rect) {
        let avail = ui.available_rect_before_wrap();
        let probe_rect =
            egui::Rect::from_min_size(avail.min, egui::vec2(avail.width(), f32::INFINITY));
        let mut probe_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(probe_rect)
                .invisible()
                .sizing_pass(),
        );
        let (_, probe_content_rect) = self.finish_left_pane_content(&mut probe_ui);
        let content_h = probe_content_rect.height();
        let top_pad = ((avail.height() - content_h) / 2.0).max(0.0);
        ui.add_space(top_pad);
        self.finish_left_pane_content(ui).0
    }

    /// The actual content of [`Self::finish_left_pane`] — factored out so
    /// it can be measured (an invisible pass) before being drawn for real;
    /// see that function's own doc comment. Returns `((icon_rect,
    /// flash_another_rect), content_rect)`: `content_rect` is the whole
    /// block's own measured rect, from the `with_layout` call this body
    /// runs inside — not the caller's own `Ui::min_rect()`, which would be
    /// polluted by a zero-size "seed" rect that `Ui` left at its
    /// pre-padding cursor position (see `left_pane_content`'s own doc
    /// comment for the full explanation of why that distinction matters).
    fn finish_left_pane_content(
        &mut self,
        ui: &mut egui::Ui,
    ) -> ((egui::Rect, egui::Rect), egui::Rect) {
        let resp = ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            self.finish_left_pane_body(ui)
        });
        (resp.inner, resp.response.rect)
    }

    /// `icon_rect` is the bolt's own rect; the second rect in the return is
    /// "Flash another"'s own, for `finish_screen` to align the right
    /// pane's "Find out more" button to the same y (see that call site).
    fn finish_left_pane_body(&mut self, ui: &mut egui::Ui) -> (egui::Rect, egui::Rect) {
        // `Phase::Failed(String)` is Etcher's own case, not one
        // `FlashResults` has an equivalent of: a fatal error before any
        // per-device result exists at all (the elevated helper never
        // connected, say), so there's no successful/failed *count* to show,
        // only the one message. It reuses the same icon/title shape
        // (`allFailed` → the gray X, "Flash Failed.") with the message
        // standing in for the dot-and-count stats row.
        let (successful, failed, speed_mb_s, fatal): (usize, usize, Option<f64>, Option<&str>) =
            match &self.phase {
                Phase::Done {
                    successful,
                    failed,
                    speed_mb_s,
                } => (successful.len(), failed.len(), *speed_mb_s, None),
                Phase::Failed(message) => (0, 0, None, Some(message.as_str())),
                // `finish_screen` only runs for Done/Failed; these rects are
                // never read in that case.
                _ => return (egui::Rect::NOTHING, egui::Rect::NOTHING),
            };
        // `allFailed` in `flash-results.tsx`: zero successes (and, there,
        // "validation wasn't skipped" — Etcher has no validation-skip
        // concept in this event, so it's left out of the condition).
        let all_failed = successful == 0;
        // Source line 163: `color={allFailed || someFailed ? '#c6c8c9' : '#1ac135'}`
        // (`someFailed = results.devices.failed !== 0 || errors.length !== 0`)
        // — gray on *any* failure, not just a total one; green only when
        // every destination succeeded. Only the icon shape (check vs. X)
        // depends on `allFailed` specifically.
        let any_failed = all_failed || failed != 0;

        // The bolt (muted — `className="disabled"` is `opacity: 0.35` in
        // `main.css`, which on the icon's own `#FBF4EE` fill is exactly
        // `colors.dark.disabled.foreground`/`TEXT_ON_DARK_DISABLED`) with
        // the done/failed badge overlapping its bottom-right corner — see
        // `badge_center`'s own doc comment for exactly how.
        let bolt_size = egui::vec2(27.0, 40.0);
        // The enclosing `with_layout(Align::Center)` (`finish_left_pane_content`)
        // already centers this; the nested `with_layout` here is now just
        // for its own local `allocate_exact_size`/paint sequence, not for
        // alignment (everything in this pane is centered alike now — see
        // this function's own doc comment).
        let icon_rect = ui
            .with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                // Reserved height: the bolt's own 40px, plus however far the
                // badge (28px, shifted up 25px) extends past the bolt's bottom
                // edge — 28 - 25 = 3px — so 43px total, not the bolt's height
                // alone.
                let (bolt_rect, _) =
                    ui.allocate_exact_size(bolt_size + egui::vec2(0.0, 3.0), egui::Sense::hover());
                let bolt_center =
                    egui::pos2(bolt_rect.center().x, bolt_rect.top() + bolt_size.y / 2.0);
                // Same asset/sizing as `steps_row`'s own bolt icon (`icon_bolt`),
                // just muted (disabled) instead of white/dimmed-by-progress.
                icon_bolt(ui, bolt_center, palette::TEXT_ON_DARK_DISABLED);
                // `DoneIcon`'s own 28px box, `marginTop: -25px; marginLeft: 13px`,
                // `fill` always a literal hex (`#1ac135`/`#c6c8c9`), never a
                // `theme.ts` token — called out here since every other color in
                // this file cites one. Without the margins, the badge would sit
                // directly below the bolt, centered under it (both are ~27-28px
                // wide, so their default centerlines already roughly coincide):
                // - `marginTop: -25px` moves the badge's own center up by 25px,
                //   then its own half-height (14px) down again — net
                //   `bolt_bottom - 25 + 14` below the bolt's center;
                // - `marginLeft: 13px`, under `align-items: center`, shifts the
                //   badge's *margin box*, so its actual center moves right by only
                //   half that (6.5px), not the full 13 — confirmed against the
                //   reference screenshot, where the overlap reads as ~13px at the
                //   screenshot's 2x scale (6.5 logical px).
                let badge_center = bolt_center + egui::vec2(6.5, bolt_size.y / 2.0 - 25.0 + 14.0);
                // Icon shape: X only when *every* destination failed. Color: gray
                // whenever any did (`any_failed`, source line 163) — a green check
                // is reserved for a clean sweep, not just "not all failed".
                let badge_source = if all_failed {
                    egui::include_image!("../../assets/gui/fontawesome/circle-xmark.svg")
                } else {
                    egui::include_image!("../../assets/gui/fontawesome/circle-check.svg")
                };
                let badge_color = if any_failed {
                    egui::Color32::from_rgb(0xc6, 0xc8, 0xc9)
                } else {
                    egui::Color32::from_rgb(0x1a, 0xc1, 0x35)
                };
                draw_step_icon(
                    ui,
                    badge_source,
                    badge_center,
                    egui::vec2(28.0, 28.0),
                    badge_color,
                );
                bolt_rect
            })
            .inner;

        if let Some(image) = &self.image {
            ui.label(
                egui::RichText::new(middle_ellipsis(&image.metadata.name, 24))
                    .color(palette::TEXT_ON_DARK),
            );
        }

        // `mb="32px"` on the icon block, between it and the title.
        ui.add_space(32.0);
        // Wording only, not Etcher's own — real Etcher has no clone feature
        // for `finish.tsx` to have copy for.
        let title = match (self.operation, all_failed) {
            (Operation::Flash, true) => self.t("result-flash-failed"),
            (Operation::Flash, false) => self.t("result-flash-completed"),
            (Operation::Clone, true) => self.t("result-clone-failed"),
            (Operation::Clone, false) => self.t("result-clone-completed"),
        };
        ui.label(
            egui::RichText::new(title)
                .size(24.0)
                .color(egui::Color32::WHITE), // literal `#fff`, not `TEXT_ON_DARK`
        );
        // `mb="17px"` on the title, between it and the stats block.
        ui.add_space(17.0);

        if let Some(message) = fatal {
            ui.colored_label(palette::DANGER, message);
        } else {
            // The stats `Flex` is `color={colors.foreground.subtle}`
            // (`TEXT_ON_DARK`, the ~90%-opacity cream text color — *not*
            // `TEXT_ON_DARK_WEAK`, which is a different, fainter token);
            // it applies to the row labels and the speed line, same as
            // every other un-colored `Txt` in this component.
            //
            // Real Etcher's rows are left-aligned within a block whose own
            // width is set by its widest line and centered as a whole —
            // left to itself, this pane's own `Align::Center` would do
            // exactly that (each row is its own independent block, so
            // every row centers on its own axis rather than all sharing
            // one left edge) if not for `item_spacing`'s default gap
            // landing unevenly between a 2-item row (dot + count+label, if
            // the count/label were one `ui.label`) and a 3-item one — the
            // same bug `efp_task_solution_grid` hit, fixed the same way:
            // zero it and let the explicit `add_space` calls be the only
            // spacing, per the user's direct instruction (2026-12-09, from
            // a real screenshot) that every line here should be centered,
            // not just share the title's left edge the way the
            // 2026-12-08 "sudden shift" fix below left them.
            // `centered_row` (its own doc comment has the full story): a
            // bare `ui.horizontal` always claims its parent's full
            // available width for its own placement, so nesting it in
            // another `with_layout(Align::Center)` — tried first — does
            // nothing, confirmed directly with the test harness
            // (2026-12-09): still flush against the pane's left margin,
            // not centered.
            if successful != 0 {
                centered_row(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // `stat_dot` already adds its own 10px gap after the
                    // dot (`Txt ml="10px"`) — no extra space needed here.
                    stat_dot(ui, egui::Color32::from_rgb(0x1a, 0xc1, 0x35));
                    ui.label(
                        egui::RichText::new(successful.to_string()).color(egui::Color32::WHITE),
                    );
                    ui.add_space(10.0); // `Txt ml="10px"` between the count and its label
                    // `message.flashSucceed_one`/`_other` in `en.ts`.
                    ui.label(
                        egui::RichText::new(self.t_args(
                            "result-successful-target",
                            &[("count", (successful as i64).into())],
                        ))
                        .color(palette::TEXT_ON_DARK),
                    );
                });
            }
            if failed != 0 {
                centered_row(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    stat_dot(ui, egui::Color32::from_rgb(0xff, 0x44, 0x44));
                    ui.label(egui::RichText::new(failed.to_string()).color(egui::Color32::WHITE));
                    ui.add_space(10.0); // `Txt ml="10px"` between the count and its label
                    // `message.flashFail_one`/`_other` in `en.ts`. Real
                    // Etcher's row also has a "more info" link opening an
                    // error-detail modal — out of scope here, so this just
                    // shows the count.
                    ui.label(
                        egui::RichText::new(
                            self.t_args(
                                "result-failed-target",
                                &[("count", (failed as i64).into())],
                            ),
                        )
                        .color(palette::TEXT_ON_DARK),
                    );
                });
            }
            if !all_failed {
                let speed_label = match speed_mb_s {
                    Some(mb_s) => self.t_args(
                        "result-effective-speed",
                        &[("speed", format!("{mb_s:.1}").into())],
                    ),
                    None => self.t("result-effective-speed-unknown"),
                };
                ui.label(
                    egui::RichText::new(speed_label)
                        .size(10.0)
                        .color(palette::TEXT_ON_DARK),
                );
            }
        }

        ui.add_space(32.0);
        // `flash-another.tsx`'s `StepButton primary` — a main-canvas step
        // button, so `ButtonStyle::Primary` (yellow) is correct as-is here,
        // unlike a modal's buttons. "Clone another" has no Etcher source to
        // match, since clone is this codebase's own addition.
        let label = match self.operation {
            Operation::Flash => self.t("result-flash-another"),
            Operation::Clone => self.t("result-clone-another"),
        };
        let response = step_button(ui, &label, ButtonStyle::Primary, true);
        if response.clicked() {
            // `flash-another.tsx`'s `restart()` calls `deselectAllDrives()`
            // too — a fresh run doesn't keep the old target(s) selected.
            // Harmless no-op after a clone, which never touched these.
            self.selected_drives.clear();
            self.phase = Phase::Idle;
            self.last_write_speed = None;
        }
        (icon_rect, response.rect)
    }

    /// Etcher's own "Use Image URL" screen (a `http(s)://` URL, or an
    /// `etcher://` link already unwrapped to one), including its collapsible
    /// Authentication section (`source-selector.tsx`'s `URLSelector`:
    /// `showBasicAuth`/username/password state, a `ChevronRightSvg`/
    /// `ChevronDownSvg` toggle link). Unlike Etcher's, no Recent section —
    /// that needs a persistence mechanism Etcher doesn't have yet.
    fn render_url_entry(&mut self, ctx: &egui::Context) {
        let Modal::UrlEntry {
            text,
            error,
            auth_expanded,
            username,
            password,
        } = &self.modal
        else {
            return;
        };
        let mut text = text.clone();
        let mut error = error.clone();
        let mut auth_expanded = *auth_expanded;
        let mut username = username.clone();
        let mut password = password.clone();
        let mut confirm = false;
        let mut cancel = false;

        egui::Window::new("Use Image URL")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fixed_size(modal_size(ctx))
            .frame(modal_frame())
            .anchor(
                egui::Align2::CENTER_TOP,
                egui::vec2(0.0, modal_top_offset()),
            )
            .show(ctx, |ui| {
                apply_modal_visuals(ui);
                hold_modal_size(ui);
                ui.label(
                    egui::RichText::new(self.t("url-modal-title"))
                        .size(24.0)
                        .color(palette::TEXT_ON_LIGHT),
                );
                ui.add_space(12.0);
                let hint = self.t("url-hint-enter-valid-url");
                let response = ui.add(egui::TextEdit::singleline(&mut text).hint_text(hint));
                if response.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && !text.trim().is_empty()
                {
                    confirm = true;
                }
                if let Some(e) = &error {
                    ui.colored_label(palette::DANGER, e);
                }
                // `Link mt={15} mb={15}` in the real component: this 15px
                // gap is there whether or not the section is expanded, so
                // it's painted once here, not folded into the `if
                // auth_expanded` block below.
                ui.add_space(15.0);
                // The toggle link (`Link`/`Txt` in the real component):
                // chevron + "Authentication" in link-blue, collapsing the
                // fields and clearing them on close (matches `onClick`'s own
                // `setUsername('')`/`setPassword('')` when collapsing). Built
                // by hand with `allocate_exact_size`/`Painter` rather than
                // `ui.horizontal(...).response.interact(...)`, the same
                // reason `icon_step_button` does: an inner `ui.label` is
                // selectable by default and can otherwise steal the click
                // before it reaches a wrapping `interact`.
                let icon = if auth_expanded {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                };
                // `ChevronRightSvg height="1em"` at the link's own 14px
                // `fontSize` — same glyph height `icon_step_button` uses.
                let icon_height = 14.0;
                let icon_size = egui::vec2(icon_height * icon.aspect(), icon_height);
                let gap = 8.0;
                let font_id = egui::FontId::new(14.0, button_font_family());
                let galley = ui.painter().layout_no_wrap(
                    self.t("url-authentication"),
                    font_id,
                    egui::Color32::PLACEHOLDER,
                );
                let row_size = egui::vec2(
                    icon_size.x + gap + galley.size().x,
                    icon_height.max(galley.size().y),
                );
                let (row_rect, toggle) = ui.allocate_exact_size(row_size, egui::Sense::click());
                let toggle = toggle.on_hover_cursor(egui::CursorIcon::PointingHand);
                if ui.is_rect_visible(row_rect) {
                    let text_color = if toggle.hovered() {
                        palette::LINK_HOVER
                    } else {
                        palette::LINK
                    };
                    let icon_rect = egui::Rect::from_center_size(
                        egui::pos2(row_rect.left() + icon_size.x / 2.0, row_rect.center().y),
                        icon_size,
                    );
                    egui::Image::new(icon.source())
                        .tint(text_color)
                        .paint_at(ui, icon_rect);
                    let text_pos = egui::pos2(
                        row_rect.left() + icon_size.x + gap,
                        row_rect.center().y - galley.size().y / 2.0,
                    );
                    ui.painter().galley(text_pos, galley, text_color);
                }
                if toggle.clicked() {
                    if auth_expanded {
                        username.clear();
                        password.clear();
                    }
                    auth_expanded = !auth_expanded;
                }
                if auth_expanded {
                    let username_hint = self.t("url-hint-username");
                    ui.add(egui::TextEdit::singleline(&mut username).hint_text(username_hint));
                    ui.add_space(15.0);
                    let password_hint = self.t("url-hint-password");
                    ui.add(
                        egui::TextEdit::singleline(&mut password)
                            .hint_text(password_hint)
                            .password(true),
                    );
                }
                ui.add_space(12.0);
                let cancel_label = self.t("common-cancel");
                let ok_label = self.t("common-ok");
                ui.horizontal(|ui| {
                    if modal_button(ui, &cancel_label, false, true, 0.0).clicked() {
                        cancel = true;
                    }
                    if modal_button(ui, &ok_label, true, !text.trim().is_empty(), 0.0).clicked() {
                        confirm = true;
                    }
                });
            });

        if cancel {
            self.modal = Modal::None;
            return;
        }
        if confirm {
            match etcher_image::resolve_source(text.trim()) {
                Ok(SourceInput::Url(mut url)) => {
                    self.modal = Modal::None;
                    // `username`/`password` are collected above (matching
                    // real Etcher's `URLSelector`): threaded through as an
                    // HTTP Basic `Authorization` header on the very request
                    // that's about to be sent, rather than silently
                    // dropped — a user who filled these in expects the
                    // fetch to use them, not to fail (or worse, quietly
                    // download an unauthenticated error/login page) with
                    // no indication why.
                    if !username.is_empty() {
                        use base64::Engine as _;
                        let encoded = base64::engine::general_purpose::STANDARD
                            .encode(format!("{username}:{password}"));
                        url.headers
                            .push(("Authorization".to_string(), format!("Basic {encoded}")));
                    }
                    self.open_image_url(url);
                    return;
                }
                Ok(SourceInput::Path(_)) => {
                    error = Some(self.t("url-invalid"));
                }
                Err(e) => error = Some(e.message),
            }
        }
        self.modal = Modal::UrlEntry {
            text,
            error,
            auth_expanded,
            username,
            password,
        };
    }

    /// Etcher's own separate "Select target" screen: a checkbox table, not
    /// an inline list, and multi-select (confirmed from a real screenshot).
    /// Ported against `drive-selector.tsx`'s `render()`/`tableColumns`
    /// (v2.1.12), not guessed: the empty state, the badge slice, the
    /// warning-triangle condition and the hidden-drives link all mirror that
    /// file line for line (cited at each spot below).
    fn render_drive_picker(&mut self, ctx: &egui::Context) {
        let Modal::DrivePicker {
            pending,
            purpose,
            file,
        } = &self.modal
        else {
            return;
        };
        let mut pending = pending.clone();
        let mut file: Option<PathBuf> = file.clone();
        let purpose = purpose.clone();
        // Clone's destination only: an extra pseudo-row at the end of the
        // table, "an item in the list" rather than a separate link/screen —
        // per the user's direct instruction (2026-12-11). Selecting it
        // (opening the native save dialog) and a real drive row are
        // mutually exclusive; see the row loop and the pseudo-row below for
        // how each direction clears the other.
        let show_file_option = matches!(purpose, DrivePickerPurpose::CloneDestination { .. });
        // Etcher's own flow assesses against the selected image
        // (`self.assessed`, kept up to date by `reassess()`); clone has no
        // image, so it gets its own assessment with no requirements, via
        // `clone_candidates` — and, for a destination, excludes whatever
        // was just picked as the source.
        let (assessed, multi_select, title, empty_label) = match &purpose {
            DrivePickerPurpose::FlashTarget => (
                self.assessed.clone(),
                true,
                self.t("picker-select-target-title"),
                self.t("picker-plug-target"),
            ),
            DrivePickerPurpose::CloneSource => (
                self.clone_candidates(None),
                false,
                self.t("picker-select-source-title"),
                self.t("picker-plug-source"),
            ),
            DrivePickerPurpose::CloneDestination { source } => (
                self.clone_candidates(Some(source)),
                false,
                self.t("picker-select-destination-title"),
                self.t("picker-plug-destination"),
            ),
        };
        let column_name = self.t("picker-column-name");
        let column_size = self.t("picker-column-size");
        let column_location = self.t("picker-column-location");
        let usbboot_mode_label = self.t("picker-usbboot-mode");
        let usbboot_unsupported = self.t("picker-usbboot-unsupported");
        let usbboot_boot = self.t("picker-usbboot-boot");
        let save_to_file = self.t("picker-save-to-file");
        let hide_system_drives = self.t("picker-hide-system-drives");
        let system_drive_warning = self.t("picker-system-drive-warning");
        let cancel_label = self.t("common-cancel");
        let select_all_label = self.t("picker-select-all");
        let select_drive_label = self.t("picker-select-drive");
        let next_label = self.t("picker-next");
        let mut show_system = self.show_system_in_picker;
        let mut confirm = false;
        let mut cancel = false;
        // Set when a usbboot row's own "Boot" link is clicked — applied to
        // `self` after the whole modal closure below ends, same reason
        // `confirm`/`cancel` are plain local flags rather than touching
        // `self` directly from inside it (the closure doesn't capture
        // `self` at all otherwise).
        let mut clicked_boot: Option<String> = None;

        // A bare Compute Module isn't a drive yet (no `AssessedDrive`), so
        // it's never a clone candidate — only flash's own multi-select
        // picker shows it, as extra display-only rows below the ordinary
        // drive table (never selectable — see the module doc's "Compute
        // Module boot" note). `usbboot_entries` alone would drop a row the
        // moment the real device briefly vanishes from USB enumeration
        // mid-boot (disconnecting to reattach, possibly more than once —
        // see `etcher_usbboot::boot`'s own doc); per the user's direct
        // instruction (2026-12-25), the spinner needs to stay up through
        // that whole stretch, so a `booting_usbboot` id not currently in
        // `usbboot_entries` still gets a synthetic row here, built from
        // its own remembered SoC label.
        let usbboot_rows: Vec<(String, String, bool, Option<String>)> =
            if matches!(purpose, DrivePickerPurpose::FlashTarget) {
                let mut rows: Vec<(String, String, bool, Option<String>)> = self
                    .usbboot_entries
                    .iter()
                    .map(|e| {
                        let booting = self
                            .booting_usbboot
                            .iter()
                            .find(|(i, _, _)| *i == e.id)
                            .map(|(_, label, _)| label.clone());
                        (e.id.clone(), e.soc.clone(), e.supported, booting)
                    })
                    .collect();
                for (id, label, soc) in &self.booting_usbboot {
                    if !rows.iter().any(|(i, ..)| i == id) {
                        rows.push((id.clone(), soc.clone(), true, Some(label.clone())));
                    }
                }
                rows
            } else {
                Vec::new()
            };

        // `!hasAvailableDrives()` (`drive-selector.tsx`): the *true* empty
        // state is zero drives detected at all, not zero currently
        // displayed — a real screenshot has every drive hidden behind "Show
        // N hidden" and still renders the ordinary table/header, not this.
        // Never true for a clone destination: the "Save to a file" row
        // means there's always at least one valid item in the list, even
        // with zero real drives.
        let truly_empty = assessed.is_empty() && !show_file_option && usbboot_rows.is_empty();

        // Near-fullscreen, same as every other modal here: a real
        // screenshot (2026-12-08) shows this one filling the window edge to
        // edge below the header, with a large gap of plain white between
        // the table/"Show N hidden" link and the Cancel/Select buttons
        // pinned near the bottom — not a box that shrinks to its content
        // (an earlier pass here wrongly concluded that from a screenshot
        // that turned out not to be this screen).
        egui::Window::new(title)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fixed_size(modal_size(ctx))
            .frame(modal_frame())
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, modal_top_offset()))
            .show(ctx, |ui| {
                apply_modal_visuals(ui);
                hold_modal_size(ui);
                // Cancel/Select are pinned near the bottom of this
                // near-fullscreen modal, as a centered pair — not flush
                // against the content above them — so the content and the
                // button row are measured and laid out as two separate
                // fixed rects, not one top-down flow. Both rects are
                // computed from `full` up front: a `scope_builder` with an
                // explicit `max_rect` does *not* advance the parent `ui`'s
                // own cursor, so calling `ui.available_height()` again
                // after the content's `scope_builder` ends (an earlier
                // version of this code did exactly that) sees roughly the
                // *original* full height, not what the content actually
                // used — pushing the button row far past where the content
                // ends, possibly clipped below the modal entirely.
                let full = ui.available_rect_before_wrap();
                let button_h = 52.0;
                let content_rect = egui::Rect::from_min_size(
                    full.min,
                    egui::vec2(full.width(), (full.height() - button_h - 12.0).max(0.0)),
                );
                let button_rect = egui::Rect::from_min_size(
                    egui::pos2(full.min.x, full.max.y - button_h),
                    egui::vec2(full.width(), button_h),
                );

                ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
                if truly_empty {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                        ui.add_space(ui.available_height() / 3.0);
                        // `emptyListIcon={<TgtSvg width="40px" />}`: intrinsic
                        // 39×90 viewBox, width fixed at 40px, so height
                        // follows at 40×(90/39) — an earlier pass here had
                        // this backwards (width following height instead),
                        // rendering a short, narrow icon instead of the
                        // real tall one a screenshot shows.
                        ui.add(
                            egui::Image::new(egui::include_image!("../../assets/gui/tgt.svg"))
                                .fit_to_exact_size(egui::vec2(40.0, 40.0 * 90.0 / 39.0)),
                        );
                        ui.add_space(12.0);
                        // `target.plugTarget` (i18n/en.ts).
                        ui.label(
                            egui::RichText::new(empty_label)
                                .strong()
                                .color(palette::TEXT_ON_LIGHT),
                        );
                    });
                } else {
                    // A little clearance above the table itself, per the
                    // user's direct instruction (2026-12-08) — the table
                    // shouldn't start flush against the modal's own
                    // `inner_margin`.
                    ui.add_space(8.0);
                    // `getDisplayedDrives` (`drive-selector.tsx`): a hidden
                    // system drive the user already selected stays visible —
                    // otherwise toggling "Hide system drives" could strand a
                    // checked row (and the danger banner/hidden count) behind
                    // a view with no way back to it.
                    let displayed: Vec<&AssessedDrive> = assessed
                        .iter()
                        .filter(|d| show_system || !d.drive.is_system || pending.contains(&d.drive.device))
                        .collect();
                    let hidden = assessed.iter().filter(|d| d.drive.is_system).count()
                        - displayed.iter().filter(|d| d.drive.is_system).count();
                    let selectable_displayed: Vec<&str> = displayed
                        .iter()
                        .filter(|d| d.selectable)
                        .map(|d| d.drive.device.as_str())
                        .collect();
                    // The header glyph tracks *all* displayed rows, disabled
                    // ones included — rendition's own Table header checkbox
                    // compares against every row, not just selectable ones
                    // (confirmed against two screenshots: 13.41.42 has 3
                    // disabled + 1 checked selectable row and shows "−", not
                    // "✓"; 13.20.40 has zero displayed rows and shows "✓",
                    // i.e. 0 of 0). Clicking it still only ever
                    // selects/deselects `selectable_displayed`, since a
                    // disabled row can't be selected at all.
                    let checked_in_view =
                        displayed.iter().filter(|d| pending.contains(&d.drive.device)).count();

                    // Danger banner, shown above the table per this screen's
                    // spec (real Etcher renders its `Alert` below the table/
                    // link instead — `drives.systemDriveDanger`, i18n/en.ts).
                    let pending_has_system =
                        assessed.iter().any(|d| d.drive.is_system && pending.contains(&d.drive.device));
                    if pending_has_system {
                        egui::Frame::new().fill(palette::WARNING).inner_margin(egui::Margin::symmetric(
                            12,
                            8,
                        )).show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(&system_drive_warning)
                                    .color(egui::Color32::WHITE),
                            );
                        });
                        ui.add_space(8.0);
                    }

                    // 5 columns: the checkbox, Name, Size, Location, then the
                    // badges (Etcher's own 4th data column, after the
                    // checkbox — see `DrivesTable`'s `nth-child` widths in
                    // `drive-selector.tsx`, originally 32%/15%/15%/32% of
                    // the *table's* own width, which itself stretches to
                    // its container's full width — `width: 100%` on
                    // `DrivesTable`). Widened Name's own share per the
                    // user's direct instruction (2026-12-08, "the name
                    // column can be bigger and push all three other to the
                    // right"), Size/Location kept at their original share,
                    // the remainder (now smaller) going to the badge
                    // column — which is itself now right-aligned within
                    // that remainder (see the badge cell below), rather
                    // than left-aligned right after Location, so it reads
                    // as flush with the table's own right edge regardless
                    // of how wide that remainder actually is.
                    //
                    // Each cell below is wrapped in a fixed min==max width
                    // scope so `Grid`'s own per-column auto-sizing (the
                    // max cell width seen in that column) lands on exactly
                    // these numbers, with no other change to how `Grid` or
                    // `with_row_color` work.
                    let table_width = ui.available_width();
                    let checkbox_w = 36.0;
                    let rest_w = (table_width - checkbox_w).max(0.0);
                    let name_w = rest_w * 0.46;
                    let size_w = rest_w * 0.15;
                    let location_w = rest_w * 0.15;
                    let badge_w = (rest_w - name_w - size_w - location_w).max(0.0);

                    // No reference screenshot shows striped body rows
                    // (every one is plain white), so only the header row
                    // (0) gets a background band, painted as one
                    // `with_row_color` band rather than a `Frame` per
                    // header cell — a per-cell `Frame` only fills that
                    // cell's own tight content size, leaving patchy gaps
                    // instead of one continuous band across the row.
                    egui::Grid::new("drive_picker_grid")
                        .with_row_color(|row, _style| {
                            (row == 0).then_some(egui::Color32::from_rgb(0xf8, 0xf9, 0xfd))
                        })
                        // Real rows are visibly taller than this file's
                        // first pass gave them (confirmed from the same
                        // screenshot) — more like a comfortable 16px of
                        // breathing room between rows than egui's own
                        // tight default spacing.
                        .spacing(egui::vec2(8.0, 16.0))
                        .num_columns(5)
                        .show(ui, |ui| {
                            // Header row: a tri-state select-all checkbox,
                            // tracked against every *displayed* row
                            // (disabled ones included) — confirmed against
                            // two screenshots: 13.41.42 has 3 disabled rows
                            // plus 1 checked selectable row and shows "−",
                            // not "✓" (which a selectable-only count would
                            // give, since the lone selectable row is fully
                            // checked); 13.20.40 has zero displayed rows and
                            // shows "✓" (0 of 0 counts as "all"). Clicking it
                            // still only ever touches `selectable_displayed`
                            // — a disabled row can't be selected at all.
                            let header_state = if displayed.is_empty() || checked_in_view == displayed.len() {
                                TriState::On
                            } else if checked_in_view == 0 {
                                TriState::Off
                            } else {
                                TriState::Indeterminate
                            };
                            grid_cell_fixed(ui, checkbox_w, "drive_picker_header_checkbox", |ui| {
                                // "Select all" only makes sense for a
                                // multi-select (flash's own picker); a
                                // clone source/destination always wants
                                // exactly one, so this cell stays blank
                                // there — still allocated, so the column
                                // widths line up the same either way.
                                if !multi_select {
                                    return;
                                }
                                if tri_state_checkbox(ui, header_state, &select_all_label).clicked() {
                                    if header_state == TriState::On {
                                        pending.retain(|device| {
                                            !selectable_displayed.contains(&device.as_str())
                                        });
                                    } else {
                                        for device in &selectable_displayed {
                                            if !pending.iter().any(|d| d == device) {
                                                pending.push((*device).to_string());
                                            }
                                        }
                                    }
                                }
                            });
                            grid_cell_fixed(ui, name_w, "drive_picker_header_name", |ui| header_cell(ui, &column_name));
                            grid_cell_fixed(ui, size_w, "drive_picker_header_size", |ui| header_cell(ui, &column_size));
                            grid_cell_fixed(ui, location_w, "drive_picker_header_location", |ui| {
                                header_cell(ui, &column_location)
                            });
                            grid_cell_fixed(ui, badge_w, "drive_picker_header_badge", |ui| header_cell(ui, ""));
                            ui.end_row();

                            for d in &displayed {
                                let checked = pending.contains(&d.drive.device);
                                // Hand-painted, matching the header's own
                                // `tri_state_checkbox`: a bordered box with
                                // no fill, not egui's default `Checkbox`
                                // (whose unchecked state has a flat grey
                                // background in this modal's light theme) —
                                // a selectable drive's box should look clean
                                // white-with-outline, same as the header,
                                // not grey as if it were disabled. Purely
                                // visual now (`drive_checkbox`'s own doc) —
                                // its click handling folds into the row's
                                // unified check below, same as every other
                                // cell, so the *whole* cell is clickable,
                                // not just the small glyph itself (per the
                                // user's direct instruction, 2026-12-11).
                                let checkbox_resp = grid_cell_fixed(
                                    ui,
                                    checkbox_w,
                                    &format!("drive_checkbox:{}", d.drive.device),
                                    |ui| {
                                        drive_checkbox(ui, checked, d.selectable, &select_drive_label);
                                    },
                                );

                                // Clicking anywhere on the row (any of these
                                // five cells, checkbox included) toggles
                                // selection — per the user's direct
                                // instruction (2026-12-09, extended to the
                                // checkbox cell itself 2026-12-11). Only
                                // when the drive is actually selectable.
                                let name_resp = grid_cell_fixed(
                                    ui,
                                    name_w,
                                    &format!("drive_name:{}", d.drive.device),
                                    |ui| {
                                    ui.horizontal(|ui| {
                                        ui.style_mut().spacing.item_spacing.x = 8.0;
                                        // `hasWarnings = showWarnings &&
                                        // (isLargeDrive || drive.isSystem)`
                                        // (`tableColumns`'s `description`
                                        // render) reads straight off the drive,
                                        // not off its computed `statuses` —
                                        // deliberately *not* `Status::SystemDrive
                                        // | Status::LargeDrive` from `d.statuses`:
                                        // `TooSmall` returns early in
                                        // `etcher_drives::statuses` and would
                                        // suppress `SystemDrive` from that list
                                        // for a drive that's both, wrongly
                                        // hiding the triangle. Not every warning
                                        // status gets one — a locked or
                                        // too-small drive gets no triangle,
                                        // confirmed against the real screenshots.
                                        let has_warning_icon = d.drive.is_system
                                            || d.drive.size > etcher_drives::LARGE_DRIVE_SIZE;
                                        if has_warning_icon {
                                            // `fill={drive.isSystem ? '#fca321' : '#8f9297'}`
                                            // (`tableColumns`) — the non-system
                                            // color is a literal, not
                                            // `palette::TEXT_ON_DARK_WEAK` (that
                                            // one's pre-blended for the dark
                                            // canvas, not this light modal).
                                            let icon_color = if d.drive.is_system {
                                                palette::WARNING
                                            } else {
                                                egui::Color32::from_rgb(0x8f, 0x92, 0x97)
                                            };
                                            ui.add(
                                                egui::Image::new(egui::include_image!(
                                                    "../../assets/gui/fontawesome/triangle-exclamation.svg"
                                                ))
                                                .tint(icon_color)
                                                .fit_to_exact_size(egui::vec2(14.0, 14.0)),
                                            );
                                        }
                                        ui.colored_label(
                                            DRIVE_TABLE_TEXT,
                                            middle_ellipsis(&d.drive.description, 32),
                                        );
                                    });
                                    },
                                );
                                let size_resp = grid_cell_fixed(
                                    ui,
                                    size_w,
                                    &format!("drive_size:{}", d.drive.device),
                                    |ui| {
                                        ui.colored_label(DRIVE_TABLE_TEXT, crate::fmt::bytes(d.drive.size));
                                    },
                                );
                                let location_resp = grid_cell_fixed(
                                    ui,
                                    location_w,
                                    &format!("drive_location:{}", d.drive.device),
                                    |ui| {
                                        ui.colored_label(DRIVE_TABLE_TEXT, &d.drive.device);
                                    },
                                );
                                let badge_resp = grid_cell_fixed(
                                    ui,
                                    badge_w,
                                    &format!("drive_badge:{}", d.drive.device),
                                    |ui| {
                                    // Right-aligned within this now-variable-
                                    // width remainder (see the column-width
                                    // comment above), not left-aligned right
                                    // after Location — flush with the
                                    // table's own right edge instead.
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        // `.slice(0, 2)` (`renderStatuses`): at
                                        // most two badges per row. Pushed in
                                        // right-to-left order so the *first*
                                        // status still ends up rightmost-but-
                                        // one, reading left-to-right as before.
                                        for status in d.statuses.iter().take(2).collect::<Vec<_>>().into_iter().rev() {
                                            draw_badge(ui, status.status, &status.label);
                                        }
                                    });
                                    },
                                );
                                hand_cursor_if(
                                    ui,
                                    d.selectable
                                        && (checkbox_resp.hovered()
                                            || name_resp.hovered()
                                            || size_resp.hovered()
                                            || location_resp.hovered()
                                            || badge_resp.hovered()),
                                );
                                if d.selectable
                                    && (checkbox_resp.clicked()
                                        || name_resp.clicked()
                                        || size_resp.clicked()
                                        || location_resp.clicked()
                                        || badge_resp.clicked())
                                {
                                    if !multi_select {
                                        if pending.contains(&d.drive.device) {
                                            pending.clear();
                                        } else {
                                            pending = vec![d.drive.device.clone()];
                                            // Picking a real drive and the
                                            // "Save to a file" row are
                                            // mutually exclusive.
                                            file = None;
                                        }
                                    } else if pending.contains(&d.drive.device) {
                                        pending.retain(|device| *device != d.drive.device);
                                    } else {
                                        pending.push(d.drive.device.clone());
                                    }
                                }
                                ui.end_row();
                            }

                            // A bare Compute Module waiting in USB boot ROM
                            // mode: no `AssessedDrive`, so its own small
                            // row shape (same `Grid`), but — per the
                            // user's direct instruction (2026-12-25) —
                            // never selectable, unlike every other row
                            // here: booting and flashing are two separate
                            // steps, not one bundled together, so there's
                            // no checkbox/row-click toggle at all, only
                            // the badge cell's own "Boot" link. An
                            // unsupported SoC (`etcher_usbboot` has no
                            // boot profile for it yet — see
                            // `Soc::profile`'s doc) gets no "Boot" link
                            // either, same reasoning as a disabled real
                            // drive: visible so it's clear *why*, not
                            // hidden outright.
                            for (id, soc, supported, booting_label) in &usbboot_rows {
                                grid_cell_fixed(ui, checkbox_w, &format!("usbboot_checkbox:{id}"), |ui| {
                                    drive_checkbox(ui, false, false, &select_drive_label);
                                });
                                grid_cell_fixed(ui, name_w, &format!("usbboot_name:{id}"), |ui| {
                                    ui.colored_label(DRIVE_TABLE_TEXT, format!("Compute Module ({soc})"));
                                });
                                grid_cell_fixed(ui, size_w, &format!("usbboot_size:{id}"), |_ui| {});
                                grid_cell_fixed(ui, location_w, &format!("usbboot_location:{id}"), |ui| {
                                    ui.colored_label(DRIVE_TABLE_TEXT, &usbboot_mode_label);
                                });
                                let can_boot = *supported && booting_label.is_none();
                                // Same reason every other cell here reads
                                // `grid_cell_fixed`'s own returned response
                                // rather than an inner widget's: its
                                // trailing whole-cell `ui.interact` is drawn
                                // *after* `add_contents`, so it — not the
                                // "Boot" text itself — is what actually
                                // receives the click; reading `ui.link(...)
                                // .clicked()` directly inside never fires.
                                let badge_resp =
                                    grid_cell_fixed(ui, badge_w, &format!("usbboot_badge:{id}"), |ui| {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if !supported {
                                                    ui.colored_label(
                                                        egui::Color32::from_rgb(0x8f, 0x92, 0x97),
                                                        &usbboot_unsupported,
                                                    );
                                                } else if let Some(label) = booting_label {
                                                    ui.colored_label(palette::WARNING, label);
                                                    ui.add(egui::widgets::Spinner::new().size(14.0));
                                                } else {
                                                    ui.colored_label(palette::LINK, &usbboot_boot);
                                                }
                                            },
                                        );
                                    });
                                hand_cursor_if(ui, can_boot && badge_resp.hovered());
                                if can_boot && badge_resp.clicked() {
                                    clicked_boot = Some(id.clone());
                                }
                                ui.end_row();
                            }

                            // The "Save to a file" pseudo-row: Etcher has no
                            // real drive this could be, so it isn't an
                            // `AssessedDrive` at all — just one more row in
                            // the same `Grid`, so it looks and behaves like
                            // every other one (checkbox, name, same click-
                            // anywhere-on-the-row toggle) rather than a
                            // separate screen or link.
                            if show_file_option {
                                let file_selected = file.is_some();
                                let checkbox_resp = grid_cell_fixed(
                                    ui,
                                    checkbox_w,
                                    "drive_picker_file_checkbox",
                                    |ui| drive_checkbox(ui, file_selected, true, &select_drive_label),
                                );
                                let label = match &file {
                                    Some(path) => middle_ellipsis(&path.display().to_string(), 32),
                                    None => save_to_file.clone(),
                                };
                                let name_resp = grid_cell_fixed(ui, name_w, "drive_picker_file_name", |ui| {
                                    ui.colored_label(DRIVE_TABLE_TEXT, &label);
                                });
                                let name_resp = match &file {
                                    Some(path) => name_resp.on_hover_text(path.display().to_string()),
                                    None => name_resp,
                                };
                                grid_cell_fixed(ui, size_w, "drive_picker_file_size", |_ui| {});
                                grid_cell_fixed(ui, location_w, "drive_picker_file_location", |_ui| {});
                                grid_cell_fixed(ui, badge_w, "drive_picker_file_badge", |_ui| {});
                                hand_cursor_if(ui, checkbox_resp.hovered() || name_resp.hovered());
                                if checkbox_resp.clicked() || name_resp.clicked() {
                                    if file_selected {
                                        // Already selected: reset back to
                                        // unselected rather than reopening
                                        // the dialog — per the user's
                                        // direct instruction (2026-12-11),
                                        // this is the row's own "undo".
                                        file = None;
                                    } else if let Some(path) = rfd::FileDialog::new().save_file() {
                                        file = Some(path);
                                        // Mutually exclusive with any drive
                                        // selection, the other direction.
                                        pending.clear();
                                    }
                                }
                                ui.end_row();
                            }
                        });

                    if hidden > 0 {
                        // Same vertical gap as between the table's own rows
                        // (the Grid's own `spacing.y`, 16px) — per the
                        // user's direct instruction (2026-12-08), this link
                        // was sitting too close under the table.
                        ui.add_space(16.0);
                        ui.horizontal(|ui| {
                            ui.style_mut().spacing.item_spacing.x = 8.0;
                            ui.add(
                                egui::Image::new(egui::include_image!(
                                    "../../assets/gui/fontawesome/chevron-down.svg"
                                ))
                                .tint(palette::LINK)
                                .fit_to_exact_size(egui::vec2(12.0, 12.0)),
                            );
                            // `drives.showHidden` (i18n/en.ts) — real Etcher
                            // never re-hides them (no "Hide system drives"
                            // wording exists upstream); this file only adds
                            // that for a usable toggle, same as before.
                            let text = if show_system {
                                hide_system_drives.clone()
                            } else {
                                self.t_args("picker-show-hidden", &[("count", (hidden as i64).into())])
                            };
                            if ui.link(text).clicked() {
                                show_system = !show_system;
                            }
                        });
                    }
                }
                }); // content_rect scope

                // Cancel/Select are a centered pair near the bottom of the
                // modal (not flush-left under the content), both the same
                // width (~190px, measured from a real screenshot — "Select
                // 0" and "Cancel" are visibly equal-width there, not sized
                // to their own text). Placed via two explicit rects, not
                // `Layout::top_down(Align::Center)` wrapping a `horizontal`
                // (an earlier version of this code did that): a real
                // screenshot showed that centering the pair within only
                // the *left half* of the modal, not its full width, for a
                // reason that didn't turn up in the source — explicit rect
                // math is the same reliable approach already used for this
                // file's left/right pane splits, with no dependency on how
                // `Layout` centers a nested `horizontal`'s measured width.
                let btn_w = 190.0;
                let gap = 24.0;
                let group_w = btn_w * 2.0 + gap;
                let group_left = button_rect.center().x - group_w / 2.0;
                let cancel_rect = egui::Rect::from_min_size(
                    egui::pos2(group_left, button_rect.min.y),
                    egui::vec2(btn_w, button_h),
                );
                let select_rect = egui::Rect::from_min_size(
                    egui::pos2(group_left + btn_w + gap, button_rect.min.y),
                    egui::vec2(btn_w, button_h),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(cancel_rect), |ui| {
                    if modal_button(ui, &cancel_label, false, true, btn_w).clicked() {
                        cancel = true;
                    }
                });
                ui.scope_builder(egui::UiBuilder::new().max_rect(select_rect), |ui| {
                    // Etcher's own "Select N" only makes sense for a
                    // multi-select; a clone source/destination always
                    // wants exactly one, so it reads "Next" instead, and is
                    // enabled only once something is actually picked —
                    // `!truly_empty` (zero drives detected at all) is the
                    // right gate for "Select N" but would leave "Next"
                    // enabled with nothing picked whenever any drive exists.
                    let (label, enabled) = if multi_select {
                        (
                            self.t_args("picker-select-n", &[("count", (pending.len() as i64).into())]),
                            !truly_empty,
                        )
                    } else {
                        // A clone destination is "picked" either as a
                        // drive in `pending` or as the file pseudo-row's
                        // own `file` — the two are kept mutually exclusive
                        // everywhere either is set, so at most one is ever
                        // true at once.
                        (next_label.clone(), pending.len() == 1 || file.is_some())
                    };
                    if modal_button(ui, &label, true, enabled, btn_w).clicked() {
                        confirm = true;
                    }
                });
            });

        self.show_system_in_picker = show_system;
        if let Some(id) = clicked_boot
            && let Some((_, soc, ..)) = usbboot_rows.iter().find(|(i, ..)| *i == id)
        {
            self.boot_usbboot_row(id, soc.clone(), true);
        }
        if confirm {
            match purpose {
                DrivePickerPurpose::FlashTarget => {
                    self.selected_drives = pending;
                    self.modal = Modal::None;
                }
                DrivePickerPurpose::CloneSource => {
                    let source = pending
                        .into_iter()
                        .next()
                        .expect("Next is only enabled with exactly one drive selected");
                    self.modal = Modal::DrivePicker {
                        pending: Vec::new(),
                        purpose: DrivePickerPurpose::CloneDestination { source },
                        file: None,
                    };
                }
                DrivePickerPurpose::CloneDestination { source } => {
                    self.modal = Modal::None;
                    if let Some(path) = file {
                        self.begin_clone_confirm(source, CloneDestinationKind::File(path));
                    } else if let Some(device) = pending.into_iter().next()
                        && let Some(dest) =
                            assessed.iter().find(|d| d.drive.device == device).cloned()
                    {
                        self.begin_clone_confirm(source, CloneDestinationKind::Drive(dest));
                    }
                }
            }
        } else if cancel {
            self.modal = Modal::None;
        } else {
            self.modal = Modal::DrivePicker {
                pending,
                purpose,
                file,
            };
        }
    }

    /// The gear icon's panel (`settings.tsx`'s `SettingsModal`): two toggle
    /// rows, then a GitHub icon + version link, then "OK" pinned near the
    /// bottom of the same near-fullscreen modal every other screen here
    /// uses. Unlike real Etcher's (opt-out, on by default), the reporting
    /// toggle here is opt-in and off by default — see
    /// `crate::telemetry`'s module doc for why and for exactly what it
    /// sends.
    fn render_settings(&mut self, ctx: &egui::Context) {
        if !matches!(self.modal, Modal::Settings) {
            return;
        }
        let mut close = false;
        let mut error_reporting = self.settings_error_reporting;
        let mut update_check = self.settings_update_check;
        let error_reporting_label = self.t("settings-error-reporting");
        let privacy_policy_label = self.t("common-privacy-policy");
        let trim_label = self.t("settings-trim-ext-partitions");
        let trim_hover = self.t("settings-trim-hover");
        let auto_update_label = self.t("settings-auto-update");
        let ok_label = self.t("common-ok");

        egui::Window::new("Settings")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fixed_size(modal_size(ctx))
            .frame(modal_frame())
            .anchor(
                egui::Align2::CENTER_TOP,
                egui::vec2(0.0, modal_top_offset()),
            )
            .show(ctx, |ui| {
                apply_modal_visuals(ui);
                hold_modal_size(ui);
                // Real `crate::telemetry` toggle (see this fn's own doc):
                // off by default, unlike real Etcher's `settings.
                // errorReporting`.
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.horizontal(|ui| {
                    toggle_switch(ui, &mut error_reporting);
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(&error_reporting_label).color(palette::TEXT_ON_LIGHT),
                    );
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(12.0 + 12.0); // lines up under the label above, not the toggle
                    ui.add(egui::Hyperlink::from_label_and_url(
                        egui::RichText::new(&privacy_policy_label)
                            .color(palette::LINK)
                            .underline()
                            .size(12.0),
                        "https://www.balena.io/privacy-policy",
                    ));
                });
                // `settings.tsx`'s own `mb={14}` on each toggle row.
                ui.add_space(14.0);
                // `settings.trimExtPartitions` — disabled and permanently on:
                // Etcher's bmap sparse-write path always trims unallocated
                // space, it was never a setting here (unlike real Etcher's
                // `autoBlockmapping`).
                ui.horizontal(|ui| {
                    let mut trim_always_on = true;
                    let response = ui
                        .add_enabled_ui(false, |ui| toggle_switch(ui, &mut trim_always_on))
                        .inner;
                    response.on_disabled_hover_text(trim_hover.clone());
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new(trim_label.clone()).color(palette::TEXT_ON_LIGHT));
                });
                ui.add_space(14.0);
                // Not a real-Etcher setting (no `settings.tsx` equivalent):
                // unlike the two rows above, this one is real —
                // `crate::update::set_check_enabled` persists it to a small
                // config file, read back by `is_check_enabled` at the start
                // of every future update check (see that module's doc).
                ui.horizontal(|ui| {
                    toggle_switch(ui, &mut update_check);
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new(&auto_update_label).color(palette::TEXT_ON_LIGHT));
                });
                // `settings.tsx`'s own `mt={18}` on the GitHub/version row.
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    // `GithubSvg height="1em"` at the row's `fontSize: 14`.
                    ui.add(
                        egui::Image::new(egui::include_image!(
                            "../../assets/gui/fontawesome/brands/github.svg"
                        ))
                        .tint(palette::LINK)
                        .fit_to_exact_size(egui::vec2(14.0, 14.0)),
                    );
                    ui.add_space(8.0); // `style={{ marginRight: 8 }}` on the icon
                    // Plain `ui.hyperlink_to` would take egui's default blue
                    // and only underline on hover — neither matches
                    // `settings.tsx`'s `color: colors.foreground.link` with
                    // a permanent `borderBottom`, so this is built the same
                    // way the "Cancel"/"Change" links elsewhere in this file
                    // are, wrapped in `ui.hyperlink_to`'s widget just for the
                    // click-opens-URL behavior (`webbrowser`, an
                    // `egui-winit` dependency already pulled in, confirmed
                    // in `Cargo.lock`). Real Etcher links to its own
                    // CHANGELOG.md on GitHub; Etcher has none yet, so this
                    // links to the repo itself (confirmed from
                    // `git remote -v`, not invented).
                    ui.add(egui::Hyperlink::from_label_and_url(
                        egui::RichText::new(env!("CARGO_PKG_VERSION"))
                            .color(palette::LINK)
                            .underline()
                            .size(14.0),
                        "https://github.com/balena-io/etcher",
                    ));
                });

                // Pin "OK" near the bottom of this near-fullscreen modal,
                // matching the real screenshot — everything above is a
                // plain top-down flow, so push the rest of the available
                // height before the button instead of centering the whole
                // panel's content vertically.
                let button_h = 51.0;
                ui.add_space((ui.available_height() - button_h).max(0.0));
                ui.vertical_centered(|ui| {
                    if modal_button(ui, &ok_label, true, true, 0.0).clicked() {
                        close = true;
                    }
                });
            });

        if error_reporting != self.settings_error_reporting {
            self.settings_error_reporting = error_reporting;
            crate::telemetry::set_enabled(error_reporting);
        }
        if update_check != self.settings_update_check {
            self.settings_update_check = update_check;
            crate::update::set_check_enabled(update_check);
        }
        if close {
            self.modal = Modal::None;
        }
    }

    /// A dismissible error popup (see `Modal::Alert`'s doc comment for why
    /// this exists) — same auto-sized, centered light-panel style as
    /// `render_confirm_flash`'s warning dialog, just with a plain "!"
    /// circle instead of the triangle (nothing here is a *danger*
    /// warning, just a failure to report) and a single "OK" to dismiss.
    fn render_alert(&mut self, ctx: &egui::Context) {
        let Modal::Alert(message) = &self.modal else {
            return;
        };
        let message = message.clone();
        let error_title = self.t("error-generic");
        let ok_label = self.t("common-ok");
        let mut close = false;
        egui::Window::new("Error")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(modal_frame())
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                apply_modal_visuals(ui);
                ui.set_max_width(420.0);
                ui.vertical_centered(|ui| {
                    ui.add(
                        egui::Image::new(egui::include_image!(
                            "../../assets/gui/fontawesome/circle-xmark.svg"
                        ))
                        .tint(palette::DANGER)
                        .fit_to_exact_size(egui::vec2(32.0, 32.0)),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(&error_title)
                            .size(20.0)
                            .strong()
                            .color(palette::TEXT_ON_LIGHT),
                    );
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(&message).color(palette::TEXT_ON_LIGHT));
                    ui.add_space(16.0);
                    if modal_button(ui, &ok_label, true, true, 0.0).clicked() {
                        close = true;
                    }
                });
            });

        if close {
            self.modal = Modal::None;
        }
    }

    /// First-run consent question (see [`Modal::TelemetryConsent`]'s own
    /// doc) — same two destinations/opt-in framing as `render_settings`'s
    /// toggle, just asked once up front instead of left to be found in the
    /// Settings panel. Deliberately no dismiss/"ask me later": either
    /// button decides, and nothing else closes this modal.
    fn render_telemetry_consent(&mut self, ctx: &egui::Context) {
        if !matches!(self.modal, Modal::TelemetryConsent) {
            return;
        }
        let mut decision = None;
        let heading = self.t("telemetry-heading");
        let body = self.t("telemetry-body");
        let privacy_policy_label = self.t("common-privacy-policy");
        let no_thanks_label = self.t("telemetry-no-thanks");
        let enable_label = self.t("telemetry-enable");
        egui::Window::new("Telemetry")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(modal_frame())
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                apply_modal_visuals(ui);
                ui.set_max_width(420.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new(&heading)
                            .size(20.0)
                            .strong()
                            .color(palette::TEXT_ON_LIGHT),
                    );
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(&body).color(palette::TEXT_ON_LIGHT));
                    ui.add_space(4.0);
                    ui.add(egui::Hyperlink::from_label_and_url(
                        egui::RichText::new(&privacy_policy_label)
                            .color(palette::LINK)
                            .underline()
                            .size(12.0),
                        "https://www.balena.io/privacy-policy",
                    ));
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        if modal_button(ui, &no_thanks_label, false, true, 0.0).clicked() {
                            decision = Some(false);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if modal_button(ui, &enable_label, true, true, 0.0).clicked() {
                                decision = Some(true);
                            }
                        });
                    });
                });
            });

        if let Some(enabled) = decision {
            crate::telemetry::decide(enabled);
            self.settings_error_reporting = enabled;
            self.modal = Modal::None;
        }
    }
}

/// The drive table's header cell: `#f8f9fd` background (eyeballed from a
/// real screenshot, not a `theme.ts` token — this table's chrome doesn't
/// use the shared palette at all). Per the user's direct instruction
/// (2026-12-08), darker than the body's `DRIVE_TABLE_TEXT` and genuinely
/// bold — `.strong()` alone (the previous version) only changes an
/// `egui::Visuals`-driven color, which this cell was then immediately
/// overriding with an explicit `.color()` anyway, so it had no visible
/// effect; `button_font_family()` is this file's existing weight-600
/// display font, already used for every other heading.
fn header_cell(ui: &mut egui::Ui, label: &str) {
    ui.label(
        egui::RichText::new(label)
            .color(DRIVE_TABLE_HEADER_TEXT)
            .family(button_font_family()),
    );
}

/// Forces one `Grid` cell to an exact width (min == max), so the column it
/// belongs to — which `Grid` otherwise auto-sizes to the widest cell it
/// sees in that column — lands on that number every time, regardless of
/// its own content's natural size. Used to replicate `DrivesTable`'s own
/// percentage-of-table-width column widths (`drive-selector.tsx`) in a
/// `Grid`, which has no percentage-width concept of its own.
///
/// Returns the cell's own `Response`, sensing clicks — per the user's
/// direct instruction (2026-12-09): a drive row should toggle its
/// checkbox when clicked anywhere on the row, not just on the checkbox
/// itself. Callers that don't care just ignore it, same as every other
/// `Response`-returning call in this file that's drawn for its side
/// effects alone.
/// Turns one `usbboot::boot_and_resolve` progress callback into a short
/// status line: the stage's own title, plus a step fraction once file
/// serving starts (`bytes_done`/`bytes_total` double as the step count —
/// see `boot_and_resolve`'s doc). Before that (pushing the second-stage
/// loader, waiting for reattach) neither is set yet, so it's just the title.
fn usbboot_stage_label(stage: &Stage) -> String {
    match (stage.bytes_done, stage.bytes_total) {
        (Some(done), Some(total)) => format!("{} ({done}/{total})", stage.title),
        _ => format!("{}…", stage.title),
    }
}

fn grid_cell_fixed(
    ui: &mut egui::Ui,
    width: f32,
    id_salt: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    ui.scope(|ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        add_contents(ui);
        // A fully explicit `Id`, built only from the caller's own salt —
        // not combined with `ui.scope_id()`/`ui.id()` (an earlier version
        // of this used `ui.scope_id()` alone): confirmed from a real
        // screenshot (2026-12-09) that it collides across different
        // rows/columns of this same `Grid` (egui's own "ID clashes" debug
        // overlay, flame emoji and all, lit up the whole table) —
        // `Grid`'s own per-cell child `Ui`s don't give `scope_id()` enough
        // to stay unique across this file's own nested `scope()` call on
        // top of that. Every call site below passes a salt that's already
        // unique on its own (the drive's device path, or the column name
        // for the one header row), so there's nothing to gain from mixing
        // in a non-unique base id, only risk.
        ui.interact(
            ui.max_rect(),
            ui.make_persistent_id(id_salt),
            egui::Sense::click(),
        )
    })
    .inner
}

/// This table's one-off cell text color (`#2a506f`, eyeballed from a real
/// screenshot) — distinct from both `palette::TEXT_ON_LIGHT` (the rest of a
/// modal's text) and `palette::TEXT_ON_DARK`; nothing else in this file uses
/// it, so it isn't in `palette`.
const DRIVE_TABLE_TEXT: egui::Color32 = egui::Color32::from_rgb(0x2a, 0x50, 0x6f);

/// The table header's own text color — darker than the body's
/// `DRIVE_TABLE_TEXT`, per the user's direct instruction (2026-12-08).
const DRIVE_TABLE_HEADER_TEXT: egui::Color32 = egui::Color32::from_rgb(0x14, 0x2c, 0x40);

#[derive(Clone, Copy, PartialEq)]
enum TriState {
    Off,
    On,
    Indeterminate,
}

/// egui's `Checkbox` has no tri-state look, so the header's select-all box
/// (confirmed showing "−" once some, but not all, selectable rows are
/// checked, in a real screenshot) is painted by hand — same
/// `allocate_exact_size`/`Painter` approach as `icon_step_button`.
fn tri_state_checkbox(ui: &mut egui::Ui, state: TriState, label: &str) -> egui::Response {
    let size = 18.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::CheckBox, true, label);
        info.selected = Some(state != TriState::Off);
        info
    });
    hand_cursor_if(ui, response.hovered());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_stroke(
            rect,
            2.0,
            egui::Stroke::new(1.5, DRIVE_TABLE_TEXT),
            egui::StrokeKind::Inside,
        );
        match state {
            TriState::Off => {}
            TriState::On => {
                let a = rect.center() + egui::vec2(-size * 0.28, 0.0);
                let b = rect.center() + egui::vec2(-size * 0.06, size * 0.2);
                let c = rect.center() + egui::vec2(size * 0.3, -size * 0.22);
                ui.painter()
                    .line_segment([a, b], egui::Stroke::new(2.0, DRIVE_TABLE_TEXT));
                ui.painter()
                    .line_segment([b, c], egui::Stroke::new(2.0, DRIVE_TABLE_TEXT));
            }
            TriState::Indeterminate => {
                let half = size * 0.28;
                ui.painter().line_segment(
                    [
                        rect.center() + egui::vec2(-half, 0.0),
                        rect.center() + egui::vec2(half, 0.0),
                    ],
                    egui::Stroke::new(2.0, DRIVE_TABLE_TEXT),
                );
            }
        }
    }
    response
}

/// A single drive row's checkbox: the same hand-painted, bordered-box look
/// as `tri_state_checkbox` (not egui's default `Checkbox`, whose unchecked
/// state has a flat grey fill in this modal's light theme — wrong for a
/// *selectable* row, which a real screenshot shows as a clean white box
/// with a thin outline, no fill at all). A non-selectable (`Locked`) row
/// gets a lighter, muted border instead and ignores clicks, rather than
/// looking identical to a selectable one. Toggles `*checked` itself on a
/// click, rather than returning a `Response` for the caller to interpret —
/// there is no tri-state here, just checked/unchecked/disabled.
/// Paints the checkbox glyph only — purely visual, no click sensing of its
/// own. Clicking anywhere in its cell (not just the small 18×18 glyph) now
/// toggles the row, same as the rest of it: this cell's own `grid_cell_fixed`
/// response is folded into the row's unified click check at the call site,
/// instead of this function separately sensing clicks on just the glyph
/// (which used to leave the rest of the 36px-wide cell dead, unlike every
/// other cell in the row — per the user's direct instruction, 2026-12-11).
fn drive_checkbox(ui: &mut egui::Ui, checked: bool, selectable: bool, label: &str) {
    let size = 18.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::CheckBox, selectable, label);
        info.selected = Some(checked);
        info
    });
    if ui.is_rect_visible(rect) {
        let border_color = if selectable {
            DRIVE_TABLE_TEXT
        } else {
            egui::Color32::from_gray(0xc8)
        };
        ui.painter().rect_stroke(
            rect,
            2.0,
            egui::Stroke::new(1.5, border_color),
            egui::StrokeKind::Inside,
        );
        if checked {
            let a = rect.center() + egui::vec2(-size * 0.28, 0.0);
            let b = rect.center() + egui::vec2(-size * 0.06, size * 0.2);
            let c = rect.center() + egui::vec2(size * 0.3, -size * 0.22);
            ui.painter()
                .line_segment([a, b], egui::Stroke::new(2.0, border_color));
            ui.painter()
                .line_segment([b, c], egui::Stroke::new(2.0, border_color));
        }
    }
}

/// `(background, text)` for a status pill, eyeballed from real screenshots
/// (13.20.45, 13.40.07) — **not** `theme.ts` tokens: `badgeShadeFromStatus`
/// picks a numeric `rendition` theme shade per status, and tracing those
/// shades back to hex wasn't done here, so these are approximate, flag if
/// they drift from a future real screenshot. `LargeDrive`/
/// `SizeNotRecommended` never appear in any of the four reference
/// screenshots, so their colors are a guess (grouped with the nearest
/// real one by severity) rather than a traced value.
fn badge_colors(status: Status) -> (egui::Color32, egui::Color32) {
    match status {
        Status::SystemDrive | Status::TooSmall => (
            egui::Color32::from_rgb(0xfb, 0xdb, 0xd9),
            egui::Color32::from_rgb(0xc0, 0x39, 0x2b),
        ),
        Status::SourceDrive => (
            egui::Color32::from_rgb(0xd7, 0xef, 0xfc),
            egui::Color32::from_rgb(0x1e, 0x6f, 0xa8),
        ),
        Status::Locked => (
            egui::Color32::from_rgb(0xfb, 0xef, 0xcb),
            egui::Color32::from_rgb(0x8a, 0x6d, 0x1f),
        ),
        Status::LargeDrive | Status::SizeNotRecommended => (
            egui::Color32::from_rgb(0xfb, 0xef, 0xcb),
            egui::Color32::from_rgb(0x8a, 0x6d, 0x1f),
        ),
    }
}

/// One status pill: a capsule (corner radius = half the row height), colored
/// per `badge_colors`. Real Etcher's `Badge` (`rendition`) is pill-shaped
/// with small padding — confirmed from the real screenshots, not traced from
/// `rendition`'s own source.
fn draw_badge(ui: &mut egui::Ui, status: Status, label: &str) {
    let (bg, text_color) = badge_colors(status);
    let font_id = egui::FontId::new(12.0, egui::FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id, text_color);
    let size = galley.size() + egui::vec2(16.0, 8.0);
    let (rect, _response) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, size.y / 2.0, bg);
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, text_color);
    }
    ui.add_space(4.0);
}

/// `utils/middle-ellipsis.ts`'s `middleEllipsis`, ported exactly (same
/// split: `(limit - 1) / 2` characters from each side) — used at the same
/// `limit: 20` call site (`source-selector.tsx`'s selected-image name).
/// Operates on `char`s, not UTF-16 code units like the original; the
/// difference only shows up on characters outside the Basic Multilingual
/// Plane, which a filename is vanishingly unlikely to contain.
fn middle_ellipsis(input: &str, limit: usize) -> String {
    debug_assert!(limit >= 3, "middle_ellipsis: limit should be at least 3");
    let chars: Vec<char> = input.chars().collect();
    if chars.len() <= limit {
        return input.to_string();
    }
    let side_len = (limit - 1) / 2;
    let left: String = chars[..side_len].iter().collect();
    let right: String = chars[chars.len() - side_len..].iter().collect();
    format!("{left}…{right}")
}

/// Etcher's own wording per phase (`i18n/en.ts`'s `progress.*` keys,
/// confirmed against v2.1.12). Unlike this file's first pass assumed, the
/// progress bar's color does *not* vary by phase in current Etcher
/// (`progress-button.tsx` always fills it with `colors.accent.secondary`);
/// see `palette::PROGRESS_FILL`.
fn phase_caption(lang: &crate::i18n::LanguageIdentifier, phase: etcher_core::FlashPhase) -> String {
    use etcher_core::FlashPhase;
    let key = match phase {
        FlashPhase::Decompressing => "phase-decompressing",
        FlashPhase::Flashing => "phase-flashing",
        FlashPhase::Verifying => "phase-verifying",
        FlashPhase::Finished => "phase-finishing",
    };
    crate::i18n::t(lang, key)
}

/// `Flash.tsx`'s `formatSeconds`, ported exactly: `{minutes}m{seconds}s`
/// (e.g. "3m12s"), no padding, truncating towards zero. Empty for a
/// non-finite/negative input, same as the real one returning `''`.
fn format_eta(total_seconds: f64) -> String {
    if !total_seconds.is_finite() || total_seconds < 0.0 {
        return String::new();
    }
    let total = total_seconds.floor() as u64;
    format!("{}m{}s", total / 60, total % 60)
}

/// `progress-button.tsx`'s `FlashProgressBar`: 12px tall, pill ends
/// (`border-radius: 14px`), a semi-transparent black track
/// (`background: #00000080`), filled with `colors.accent.secondary`
/// (`palette::PROGRESS_FILL`). Hand-painted rather than `egui::ProgressBar`,
/// which has no way to set the *track* color separately from the fill and
/// defaults to a taller bar with square-ish corners.
fn progress_bar(ui: &mut egui::Ui, fraction: f32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 12.0), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let track = egui::Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 0x80);
    ui.painter().rect_filled(rect, 14.0, track);
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction <= 0.0 {
        return;
    }
    // Same minimum-width-for-the-rounding trick as egui's own `ProgressBar`:
    // a sliver narrower than the corner radius would look like two
    // unjoined half-circles rather than a short rounded bar.
    let min_w = (2.0_f32 * 14.0).min(rect.height());
    let fill_w = (rect.width() * fraction).max(min_w).min(rect.width());
    let fill_rect = egui::Rect::from_min_size(rect.min, egui::vec2(fill_w, rect.height()));
    ui.painter()
        .rect_filled(fill_rect, 14.0, palette::PROGRESS_FILL);
}

/// A subtle shadow between the two panes of the running/finish split
/// screens, flagged from a real screenshot (2026-12-08): the right pane
/// reads as very slightly lighter near its left edge, falling off within
/// about a dozen pixels — a drop shadow cast by the left pane, not a hard
/// rule line (neither screenshot shows one). `x` is where the left pane
/// ends (its rect's own right edge); this paints into the row's full
/// height, to its right, so it has to run *before* the right pane's own
/// `scope_builder` carves out that space (painting after would draw over
/// the right pane's own content instead of under it).
fn pane_divider(ui: &mut egui::Ui, x: f32) {
    let rect = ui.max_rect();
    let painter = ui.painter();
    const SHADOW_WIDTH: i32 = 10;
    for i in 0..SHADOW_WIDTH {
        let alpha = (50.0 * (1.0 - i as f32 / SHADOW_WIDTH as f32)) as u8;
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(x + i as f32, rect.top()),
                egui::pos2(x + i as f32 + 1.0, rect.bottom()),
            ),
            0.0,
            egui::Color32::from_black_alpha(alpha),
        );
    }
}

/// The left pane of the split flashing view: Etcher's own
/// `ReducedFlashingInfos` (image/drive summary) stacked above
/// `ProgressButton`'s content (caption, pink percentage, progress bar,
/// speed/eta, Cancel/Skip) — two separate, absolutely-positioned/z-ordered
/// real components folded into one pane here, since Etcher's simplified
/// split (see `render_running_split`'s doc) doesn't need them kept apart.
///
/// Real Etcher's own version of this is left-anchored at a fixed top
/// margin (`reduced-flashing-infos.tsx`/`progress-button.tsx`). Per the
/// user's direct instruction (2026-12-09), this instead centers the whole
/// block vertically in the pane and every line of text horizontally — a
/// deliberate Etcher-specific deviation, not a parity bug. Returns whether
/// the Cancel/Skip link was clicked.
/// Returns `(cancel_clicked, content_rect)` — `content_rect` for
/// `layout_tests::running_left_pane_content_is_centered_in_its_pane` to
/// check the vertical/horizontal centering against; not read anywhere else.
fn render_left_pane(
    ui: &mut egui::Ui,
    lang: &crate::i18n::LanguageIdentifier,
    image: Option<&SelectedImage>,
    drive_label: &str,
    progress: &Option<etcher_core::FlashProgress>,
    failed: &[String],
) -> (bool, egui::Rect) {
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 35,
            right: 12,
            top: 20,
            bottom: 12,
        })
        .show(ui, |ui| {
            // The content's height varies (whether there's an image and/or
            // a drive line, speed/ETA, a failed count), so it can't be
            // centered without knowing it first. Run the real content once
            // invisibly (the same `sizing_pass` idiom `efp_panel`'s
            // `align_cta_top` uses) purely to measure it, then pad the top
            // by half the leftover space before drawing it for real.
            let avail = ui.available_rect_before_wrap();
            let probe_rect =
                egui::Rect::from_min_size(avail.min, egui::vec2(avail.width(), f32::INFINITY));
            let mut probe_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(probe_rect)
                    .invisible()
                    .sizing_pass(),
            );
            let (_, probe_rect) =
                left_pane_content(&mut probe_ui, lang, image, drive_label, progress, failed);
            let content_h = probe_rect.height();
            let top_pad = ((avail.height() - content_h) / 2.0).max(0.0);
            ui.add_space(top_pad);
            left_pane_content(ui, lang, image, drive_label, progress, failed)
        })
        .inner
}

/// The actual image/drive/progress content of the left pane — factored out
/// of [`render_left_pane`] so it can be measured (an invisible pass, to
/// find its height for vertical centering) before being drawn for real; see
/// that function's own doc comment.
///
/// Returns `(cancel_clicked, content_rect)`. `content_rect` comes from the
/// `with_layout` call this whole body runs inside, not from the caller's
/// own `Ui::min_rect()` — that one is polluted by a zero-size "seed" rect
/// `Ui`s start with at their *own* creation point (egui's
/// `Placer::region_from_max_rect`), which stays put through any `add_space`
/// that happens on that same `Ui` *before* this function is called (an
/// `add_space` moves the cursor, not `min_rect`). Since `render_left_pane`
/// adds the vertical-centering top padding on its own `Ui` before calling
/// this, reading *that* `Ui`'s `min_rect()` afterward would report content
/// starting back at the pre-padding position — confirmed empirically
/// (2026-12-09) while writing this function's own test, not guessed: a
/// fresh child `Ui`, like the one `with_layout` creates right here, seeds
/// its stub at wherever the cursor already is, so its own measured rect is
/// accurate regardless of what padding came before it.
fn left_pane_content(
    ui: &mut egui::Ui,
    lang: &crate::i18n::LanguageIdentifier,
    image: Option<&SelectedImage>,
    drive_label: &str,
    progress: &Option<etcher_core::FlashProgress>,
    failed: &[String],
) -> (bool, egui::Rect) {
    let resp = ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
        // `SVGIcon`'s real usage here pins both width *and* height to
        // 21px (`reduced-flashing-infos.tsx`), distorting `image.svg`/
        // `drive.svg`'s own aspect ratio slightly — unlike
        // `icon_add`/`icon_drive` elsewhere in this file, which
        // preserve it for the bigger step-1/2 badges. Matches the
        // real component, not a bug.
        // `centered_row` (its own doc comment has the full story): a bare
        // `ui.horizontal` always claims its parent's full available width
        // for its own placement, so nesting it in another
        // `with_layout(Align::Center)` — tried first — does nothing,
        // confirmed directly with the test harness (2026-12-09): still
        // flush against the pane's left margin, not centered.
        // Same bolt asset/sizing as `steps_row`'s `icon_bolt` and
        // `finish_left_pane_body`'s (there, muted and badged once the
        // flash is done) — here, full `ICON_CREAM` since flashing is
        // actively in progress, with no badge yet to overlap.
        let bolt_size = egui::vec2(27.0, 40.0);
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            let (bolt_rect, _) = ui.allocate_exact_size(bolt_size, egui::Sense::hover());
            icon_bolt(ui, bolt_rect.center(), palette::ICON_CREAM);
        });
        ui.add_space(16.0);

        if let Some(image) = image {
            centered_row(ui, |ui| {
                ui.add(
                    egui::Image::new(egui::include_image!("../../assets/gui/image.svg"))
                        .tint(palette::ICON_CREAM)
                        .fit_to_exact_size(egui::vec2(21.0, 21.0)),
                );
                ui.add_space(9.0);
                let truncated = middle_ellipsis(&image.metadata.name, 16);
                ui.label(egui::RichText::new(truncated).color(palette::TEXT_ON_DARK))
                    .on_hover_text(&image.metadata.name);
                if let Some(size) = image.metadata.size {
                    ui.add_space(9.0);
                    ui.label(
                        egui::RichText::new(crate::fmt::bytes(size))
                            .color(palette::TEXT_ON_DARK_WEAK),
                    );
                }
            });
            ui.add_space(16.0);
        }
        if !drive_label.is_empty() {
            centered_row(ui, |ui| {
                ui.add(
                    egui::Image::new(egui::include_image!("../../assets/gui/drive.svg"))
                        .tint(palette::ICON_CREAM)
                        .fit_to_exact_size(egui::vec2(21.0, 21.0)),
                );
                ui.add_space(9.0);
                ui.label(
                    egui::RichText::new(middle_ellipsis(drive_label, 16))
                        .color(palette::TEXT_ON_DARK),
                )
                .on_hover_text(drive_label);
            });
        }

        // `ProgressButton`'s own `marginTop: 42`.
        ui.add_space(42.0);
        let caption = match progress {
            Some(p) => phase_caption(lang, p.phase),
            None => crate::i18n::t(lang, "phase-starting"),
        };
        // Hide the position/percentage once there's nothing useful
        // left to say (`Finished`, matching `progress-status.ts`'s
        // "finishing" case, which drops it too) — otherwise show it
        // whenever the tracker has one, in `colors.accent.secondary`
        // pink, *not* the caption's own cream color (confirmed in
        // `progress-button.tsx`: the position `Txt` is a sibling with
        // its own color, not styled like the status text next to it).
        let show_position = progress
            .as_ref()
            .is_some_and(|p| p.phase != etcher_core::FlashPhase::Finished);
        let verifying = progress
            .as_ref()
            .is_some_and(|p| p.phase == etcher_core::FlashPhase::Verifying);

        // One centered row for status + percentage + the Cancel/Skip link,
        // instead of real Etcher's space-between layout (`egui::Sides`,
        // caption/percentage pinned to the left edge, the link pinned to
        // the right) — a space-between row can't be centered as a block by
        // construction, so per the user's instruction above it collapses
        // into a single centered line instead.
        let mut cancel_clicked = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(caption).color(palette::TEXT_ON_DARK));
            if show_position
                && let Some(p) = progress
                && let Some(pct) = p.percentage
            {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!("{}%", pct.floor()))
                        .strong()
                        .color(palette::PROGRESS_FILL),
                );
            }
            ui.add_space(12.0);
            let label = if verifying {
                crate::i18n::t(lang, "common-skip")
            } else {
                crate::i18n::t(lang, "common-cancel")
            };
            if ui
                .link(egui::RichText::new(label).color(palette::LINK))
                .clicked()
            {
                cancel_clicked = true;
            }
        });
        ui.add_space(8.0);

        let fraction = progress.as_ref().and_then(|p| p.percentage).unwrap_or(0.0) / 100.0;
        progress_bar(ui, fraction as f32);

        // `!_.isNil(speed) && percentage !== COMPLETED_PERCENTAGE`.
        if let Some(p) = progress
            && p.speed > 0.0
            && p.percentage.unwrap_or(0.0) < 100.0
        {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{:.2} MB/s", p.speed / 1_000_000.0))
                        .color(palette::TEXT_ON_DARK_WEAK),
                );
                if let Some(eta) = p.eta {
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(crate::i18n::t_args(
                            lang,
                            "result-eta",
                            &[("eta", format_eta(eta).into())],
                        ))
                        .color(palette::TEXT_ON_DARK_WEAK),
                    );
                }
            });
        }

        if !failed.is_empty() {
            ui.add_space(8.0);
            ui.colored_label(palette::DANGER, format!("{} failed", failed.len()));
        }

        cancel_clicked
    });
    (resp.inner, resp.response.rect)
}

/// Content for [`efp_panel`]'s heading/body/button — kept separate from the
/// panel's fixed Task/Solution table so the Finish screen's own, visually
/// similar right-hand panel (a different parallel agent's work; both are
/// real Etcher's live `efp.balena.io` webview, brought in here as a static
/// asset instead) can reuse `efp_panel` with its own copy, instead of
/// duplicating this whole function for what should only be a text change.
struct EfpContent {
    heading: &'static str,
    body: &'static str,
    cta: &'static str,
}

/// Captured from two real screenshots of the real app's running flash
/// screen (2026-12-08) — both showed identical copy, which is why this is a
/// single constant rather than something that varies by flash state.
const EFP_CONTENT: EfpContent = EfpContent {
    heading: "Etcher is just one tool in your kit",
    body: "We also build tools to deploy, manage, and remotely update fleets of small devices at any scale. Provision, deploy, manage, update and maintain with Balena.",
    cta: "Find out more",
};

/// Real Etcher's progress and finish screens both load
/// `https://efp.balena.io/index.html` into a live webview for this content
/// (`MainPage.tsx`'s `featuredProjectURL`) — by the user's explicit call
/// (2026-12-08), Etcher bakes in a static copy instead of an actual webview
/// (no network dependency, no "did it load" state to track). Dark
/// background, white/cream text — unlike every *other* overlay in this file
/// (the drive picker, URL entry, confirm-flash modals), which are real
/// Etcher's light panels; this one isn't a modal at all, just the right
/// half of the split view, so it reuses the main dark canvas's own text
/// colors instead.
///
/// The Task/Solution table's exact content (icons included) isn't from any
/// React source in this repo — `efp.balena.io` is a separate, external
/// page with no source here to port — so it's transcribed from the real
/// screenshots instead: a spinner for the in-progress "Flash device" row
/// while running, a green checkmark once the flash is done (`flash_done`;
/// the finish screen's own call passes `true`), and a plain unchecked
/// checkbox outline for "Update and manage devices" either way.
///
/// `align_cta_top`: when `Some(y)` (only the finish screen's call passes
/// this), the whole heading/paragraph/"Find out more" block — not just the
/// button alone, which would break the spacing between them — is pushed
/// down so the button's own top lands at `y` in screen space, matching
/// "Flash another"'s position in the left pane (per the user's direct
/// instruction, 2026-12-08). Needs the heading/paragraph's wrapped heights
/// measured ahead of drawing them (`ui.painter().layout`, with the exact
/// same font/size/wrap-width used below), since how much space to add
/// *before* the heading depends on how tall they'll turn out once wrapped.
fn efp_panel(
    ui: &mut egui::Ui,
    content: &EfpContent,
    flash_done: bool,
    align_cta_top: Option<f32>,
) -> egui::Rect {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(40, 0))
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.add_space(70.0);

                // The grid's own natural width (its two columns plus the gap
                // between them) is narrower than the pane, and `Grid::show`
                // always starts at the current cursor's left edge regardless
                // of this `Ui`'s centered alignment — so left to itself it sat
                // flush against the panel's inner margin instead of centered
                // under the heading/paragraph below it. Per the user's direct
                // instruction (2026-12-09), measure its real width with the
                // same invisible-sizing-pass idiom `align_cta_top` uses further
                // down, then indent by half the leftover space so the table
                // reads as centered with the rest of the panel's text.
                let probe_rect = egui::Rect::from_min_size(
                    ui.cursor().left_top(),
                    egui::vec2(ui.available_width(), f32::INFINITY),
                );
                let mut probe_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(probe_rect)
                        .invisible()
                        .sizing_pass(),
                );
                efp_task_solution_grid(&mut probe_ui, flash_done);
                let grid_w = probe_ui.min_rect().width();
                let pad = ((ui.available_width() - grid_w) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    efp_task_solution_grid(ui, flash_done);
                });

                if let Some(target_top) = align_cta_top {
                    // A manual text-height estimate (the first attempt at this
                    // fix) put the button well below target; switching to a
                    // real `scope_builder` measuring pass (the second attempt)
                    // made it *worse* — overshooting even further, confirmed
                    // from a second screenshot (2026-12-09). Root cause, found
                    // by reading `Ui::scope_dyn`'s own source rather than
                    // guessing again: `scope_builder` *always* advances the
                    // parent's cursor by the child's measured rect afterward
                    // (`self.advance_cursor_after_rect(child_ui.min_rect())`),
                    // even for an `invisible` child — so that "measuring" pass
                    // was *also* consuming real vertical space on `ui` itself,
                    // on top of the `add_space(gap)` that followed. `new_child`
                    // is the lower-level call `scope_builder` itself is built
                    // on; it does the same real layout/wrapping, but leaves it
                    // up to the caller whether to advance the parent's cursor
                    // — which this never wants to for a pure measurement.
                    let probe_rect = egui::Rect::from_min_size(
                        ui.cursor().left_top(),
                        egui::vec2(ui.available_width(), f32::INFINITY),
                    );
                    let mut probe_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(probe_rect)
                            .invisible()
                            .sizing_pass(),
                    );
                    efp_cta_block(&mut probe_ui, content);
                    let block_h = probe_ui.min_rect().height();
                    // Floored at the same 48px the unaligned (`None`) case
                    // uses below, not 0: measured directly with this test's
                    // own harness (2026-12-09), a short enough left pane (a
                    // single successful target, no failures) can leave less
                    // room above its own button than this block's fixed
                    // content (the table plus the heading/paragraph) actually
                    // needs — the two panes' content lengths are independent,
                    // so perfect alignment isn't always geometrically
                    // possible. Falling back to the normal default spacing
                    // instead of letting the computed gap go to 0 (flush
                    // against the table) keeps that case looking merely
                    // unaligned, not visibly broken.
                    let gap = (target_top - block_h - ui.cursor().top()).max(48.0);
                    ui.add_space(gap);
                } else {
                    ui.add_space(48.0);
                }
                efp_cta_block(ui, content)
            })
            .inner
        })
        .inner
}

/// The Task/Solution table itself — factored out of [`efp_panel`] so it can
/// be measured (an invisible pass, to find its width for centering) before
/// being drawn for real; see that function's own doc comment.
///
/// Checkbox/spinner width (14) + its own gap to the text (6) — the same two
/// numbers each row below uses — so "Task" lines up with "Flash device"/
/// "Update and manage devices" text, leaving the checkbox column unlabeled
/// above it, per the user's direct instruction (2026-12-08: "leave the
/// checks on their own column"). A real 3-column `Grid` would need a
/// non-uniform column gap (tight icon-to-text, wide text-to-solution) that
/// `Grid::spacing` can't express, so this is a plain indent on the header
/// cell instead of restructuring the grid itself.
///
/// Every row's `ui.horizontal` zeroes `item_spacing.x` first (2026-12-09,
/// from a real screenshot: "Task" sat visibly left of "Flash device"'s own
/// text, not aligned with it as intended). Cause: `item_spacing` is
/// inserted *between* every pair of items in a horizontal layout, and the
/// header row has two items (a space, then the label) while the data rows
/// have three (the checkbox/spinner, a space, then the label) — one more
/// gap in the data rows than the header row, so egui's default spacing
/// silently added itself on top of the explicit `add_space` calls,
/// unevenly. Zeroing it makes the explicit spacing the only spacing, so
/// the indent is identical regardless of how many items a row has.
fn efp_task_solution_grid(ui: &mut egui::Ui, flash_done: bool) {
    egui::Grid::new("efp_task_solution")
        .num_columns(2)
        .spacing(egui::vec2(60.0, 14.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(14.0 + 6.0);
                ui.label(egui::RichText::new("Task").color(palette::TEXT_ON_DARK_WEAK));
            });
            ui.label(egui::RichText::new("Solution").color(palette::TEXT_ON_DARK_WEAK));
            ui.end_row();

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if flash_done {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    ui.painter().rect_stroke(
                        rect,
                        2.0,
                        egui::Stroke::new(1.0, palette::SUCCESS),
                        egui::StrokeKind::Inside,
                    );
                    let a = rect.center() + egui::vec2(-4.0, 0.0);
                    let b = rect.center() + egui::vec2(-1.0, 3.0);
                    let c = rect.center() + egui::vec2(4.5, -3.5);
                    ui.painter()
                        .line_segment([a, b], egui::Stroke::new(1.5, palette::SUCCESS));
                    ui.painter()
                        .line_segment([b, c], egui::Stroke::new(1.5, palette::SUCCESS));
                } else {
                    ui.add(
                        egui::widgets::Spinner::new()
                            .size(14.0)
                            .color(palette::LINK),
                    );
                }
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Flash device").color(palette::TEXT_ON_DARK));
            });
            ui.label(
                egui::RichText::new("Etcher")
                    .strong()
                    .size(18.0)
                    .family(button_font_family())
                    .color(palette::TEXT_ON_DARK),
            );
            ui.end_row();

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                ui.painter().rect_stroke(
                    rect,
                    2.0,
                    egui::Stroke::new(1.0, palette::TEXT_ON_DARK_WEAK),
                    egui::StrokeKind::Inside,
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("Update and manage devices").color(palette::TEXT_ON_DARK),
                );
            });
            ui.label(
                egui::RichText::new("balena")
                    .strong()
                    .size(18.0)
                    .family(button_font_family())
                    .color(palette::TEXT_ON_DARK),
            );
            ui.end_row();
        });
}

/// The heading, paragraph and "Find out more" button, read top to bottom —
/// factored out of `efp_panel` so `align_cta_top`'s alignment pass (see its
/// own doc comment) can draw this exact sequence twice: once invisibly, to
/// measure its real height, once for real. Returns the button's own rect.
fn efp_cta_block(ui: &mut egui::Ui, content: &EfpContent) -> egui::Rect {
    ui.label(
        egui::RichText::new(content.heading)
            .size(22.0)
            .strong()
            .family(button_font_family())
            .color(palette::TEXT_ON_DARK),
    );
    ui.add_space(14.0);
    ui.label(
        egui::RichText::new(content.body)
            .color(palette::TEXT_ON_DARK_WEAK)
            .size(14.0),
    );
    ui.add_space(20.0);
    // Opens balena.io on click (the user's own call, 2026-12-08) — the
    // real `efp.balena.io` panel's "Find out more" presumably links
    // somewhere on balena.io too, though the exact URL was never
    // captured; balena's own homepage is the reasonable stand-in.
    // `egui::OpenUrl` needs no extra dependency (egui's own output
    // channel, same mechanism `egui::Hyperlink` uses internally) rather
    // than a direct `webbrowser::open` call.
    let font_id = egui::FontId::new(14.0, button_font_family());
    let galley =
        ui.painter()
            .layout_no_wrap(content.cta.to_string(), font_id, palette::TEXT_ON_DARK);
    let size = galley.size() + egui::vec2(56.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        ui.ctx()
            .open_url(egui::OpenUrl::same_tab("https://balena.io"));
    }
    hand_cursor_if(ui, response.hovered());
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let color = if hovered {
            egui::Color32::WHITE
        } else {
            palette::TEXT_ON_DARK
        };
        if hovered {
            ui.painter().rect_filled(rect, 2.0, palette::DARK_BG_HOVER);
        }
        ui.painter().rect_stroke(
            rect,
            2.0,
            egui::Stroke::new(1.0, color),
            egui::StrokeKind::Inside,
        );
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, color);
    }
    rect
}

/// Etcher's step buttons: square corners, 199×51 minimum, 14px/600-weight
/// text (`theme.ts`'s `button` block) — egui has no bundled font at that
/// exact weight, so this uses the default font at that size rather than
/// embedding Etcher's licensed "Funnel Display" webfont.
#[derive(Clone, Copy, PartialEq)]
enum ButtonStyle {
    /// `colors.primary.background`/`foreground` — only ever the one
    /// "default" action in a given cluster (`defaultFlowActive` in
    /// `source-selector.tsx`), never more than one filled button at once.
    Primary,
    /// `colors.dark.disabled` — transparent fill, dimmed text. Distinct from
    /// `Ghost` (also transparent) only in text opacity; kept as its own
    /// variant so a disabled primary button doesn't silently read as Ghost.
    Disabled,
    /// The plain/transparent step buttons ("Flash from URL", "Clone drive"):
    /// `StepButton` with `plain={!primary}` in `source-selector.tsx`.
    Ghost,
}

/// `(fill, text color)` for a step button in the given style — shared by
/// the plain, text-only `step_button` and `icon_step_button`.
fn style_colors(style: ButtonStyle) -> (egui::Color32, egui::Color32) {
    match style {
        ButtonStyle::Primary => (palette::PRIMARY_BG, palette::PRIMARY_FG),
        ButtonStyle::Disabled => (egui::Color32::TRANSPARENT, palette::TEXT_ON_DARK_DISABLED),
        ButtonStyle::Ghost => (egui::Color32::TRANSPARENT, palette::TEXT_ON_DARK),
    }
}

/// A plain (no-icon) step button — "Select target", "Flash!", "OK", etc.
/// Built the same hand-drawn way as `icon_step_button` (hover-aware,
/// centered text), not `egui::Button`: `Button::fill`'s own docs say an
/// explicit fill "will override any on-hover effects", so building it that
/// way would need the same manual hover handling anyway.
fn step_button(ui: &mut egui::Ui, text: &str, style: ButtonStyle, enabled: bool) -> egui::Response {
    let base_style = if enabled {
        style
    } else {
        ButtonStyle::Disabled
    };
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(199.0, 51.0), sense);
    // Built by hand with `Painter`, not `egui::Button`, so it has no
    // AccessKit node at all unless told — found by `snapshot_tests.rs`'s
    // headless smoke test (2026-12-09), which also means a real screen
    // reader saw nothing clickable here either, not just this test.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    let hovered = enabled && response.hovered();
    hand_cursor_if(ui, hovered);
    let (fill, text_color) = if hovered {
        (palette::PRIMARY_BG_HOVER, palette::PRIMARY_FG)
    } else {
        style_colors(base_style)
    };
    if ui.is_rect_visible(rect) {
        if fill != egui::Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, 0.0, fill);
        }
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::new(14.0, button_font_family()),
            text_color,
        );
    }
    response
}

/// The three source-selector icons: real Font Awesome Free SVGs (`file`,
/// `link`, `copy`, all "solid" style), exactly what `source-selector.tsx`
/// uses (`<FileSvg .../>` etc., `fill="currentColor"` — recolored here with
/// `.tint()` the same way, following `text_color`). See `NOTICE`.
#[derive(Clone, Copy)]
enum Icon {
    File,
    Link,
    Copy,
    /// The "Use Image URL" modal's Authentication toggle, collapsed/expanded
    /// (`ChevronRightSvg`/`ChevronDownSvg` in `source-selector.tsx`).
    ChevronRight,
    ChevronDown,
}

impl Icon {
    fn source(self) -> egui::ImageSource<'static> {
        match self {
            Icon::File => egui::include_image!("../../assets/gui/fontawesome/file.svg"),
            Icon::Link => egui::include_image!("../../assets/gui/fontawesome/link.svg"),
            Icon::Copy => egui::include_image!("../../assets/gui/fontawesome/copy.svg"),
            Icon::ChevronRight => {
                egui::include_image!("../../assets/gui/fontawesome/chevron-right.svg")
            }
            Icon::ChevronDown => {
                egui::include_image!("../../assets/gui/fontawesome/chevron-down.svg")
            }
        }
    }

    /// width:height, from each SVG's own `viewBox` — `height="1em"` in the
    /// real app leaves width to follow this ratio, not a square.
    fn aspect(self) -> f32 {
        match self {
            Icon::File => 384.0 / 512.0,
            Icon::Link => 640.0 / 512.0,
            Icon::Copy => 448.0 / 512.0,
            Icon::ChevronRight => 320.0 / 512.0,
            Icon::ChevronDown => 1.0, // square viewBox (512x512)
        }
    }
}

/// A step button with a small leading icon (the source-selector's three
/// options) — built by hand with `allocate_exact_size`/`Painter`/`Image`
/// rather than `egui::Button`, since a `Button` only ever lays out one
/// `RichText`/image, and real Etcher's icon and label are one clickable
/// unit, not an icon beside a separate button.
fn icon_step_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    style: ButtonStyle,
    enabled: bool,
) -> egui::Response {
    let base_style = if enabled {
        style
    } else {
        ButtonStyle::Disabled
    };
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(199.0, 51.0), sense);
    // See `step_button`'s own comment: same hand-painted button, same fix.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    // `subtleButtonStyles`/`BaseButton`'s `&&&:enabled:hover` in
    // styled-components.tsx: on hover, *both* the primary and the plain/ghost
    // step buttons converge to the same look (`colors.primary.hover` fill,
    // `colors.foreground.inverse` text) — only one button shows this at a
    // time since real Etcher also moves its `defaultFlowActive` flag to
    // whichever one the mouse is actually over.
    let hovered = enabled && response.hovered();
    hand_cursor_if(ui, hovered);
    let (fill, text_color) = if hovered {
        (palette::PRIMARY_BG_HOVER, palette::PRIMARY_FG)
    } else {
        style_colors(base_style)
    };
    if ui.is_rect_visible(rect) {
        if fill != egui::Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, 0.0, fill);
        }
        // "height: 1em" in the real app, roughly the button's own font size;
        // width follows the icon's own aspect ratio (not a square).
        let icon_height = 14.0;
        let icon_size = egui::vec2(icon_height * icon.aspect(), icon_height);
        let gap = 10.0;
        let font_id = egui::FontId::new(14.0, button_font_family());
        // `StepNameButton`/rendition's own icon+label layout centers its
        // content as a group, not pinned to the button's left edge.
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), font_id, text_color);
        let content_w = icon_size.x + gap + galley.size().x;
        let start_x = rect.center().x - content_w / 2.0;
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(start_x + icon_size.x / 2.0, rect.center().y),
            icon_size,
        );
        egui::Image::new(icon.source())
            .tint(text_color)
            .paint_at(ui, icon_rect);
        let text_pos = egui::pos2(
            start_x + icon_size.x + gap,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(text_pos, galley, text_color);
    }
    response
}

/// Paints one of the big step icons (Etcher's own `image.svg`/`drive.svg`/
/// `flash.svg` — real assets, not hand-drawn shapes; see `NOTICE`) at
/// `center`, tinted `color` (their native fill is already `ICON_CREAM`, so
/// tinting with that is a no-op; `steps_row`'s `line_color` passes the same
/// white/`TEXT_ON_DARK_DISABLED` choice it uses for the connecting lines).
/// `size` must match the asset's own aspect ratio — `paint_at` stretches to
/// fill whatever rect it's given, and `flash.svg` in particular is far from
/// square (27×40 in `FlashSvg`'s real `height="40px"` usage).
fn draw_step_icon(
    ui: &mut egui::Ui,
    source: egui::ImageSource<'static>,
    center: egui::Pos2,
    size: egui::Vec2,
    color: egui::Color32,
) {
    let rect = egui::Rect::from_center_size(center, size);
    egui::Image::new(source).tint(color).paint_at(ui, rect);
}

/// Centers a `ui.horizontal(...)` row horizontally within its parent, and
/// returns its final rect (for `layout_tests::centered_row_actually_centers_narrower_content`
/// to check directly — reading the *caller's* `Ui::min_rect()` instead
/// would be wrong here, same "zero-size seed rect" gotcha
/// `left_pane_content`'s own doc comment explains).
///
/// `ui.horizontal` always claims its parent's *full remaining width* for
/// its own placement rect, no matter how little of that width its content
/// actually uses (`Ui::horizontal_with_main_wrap_dyn`'s own
/// `available_size_before_wrap().x` — read directly in egui's source,
/// 2026-12-09, after this same bug survived nesting the row in its own
/// `with_layout(Align::Center)`, which does nothing here: that only
/// changes how the *parent* would place an already-correctly-sized block,
/// and a `ui.horizontal`'s own reported rect is that full width, not its
/// content's — and after `ui.scope` + `set_width` *also* didn't fix it:
/// `ui.scope`'s own default `UiBuilder` claims the parent's entire
/// available rect too, and `set_width`, called from inside after the
/// fact, doesn't retroactively change that for the purposes of how the
/// *parent* positions it). So centering it needs the row's *content*
/// width measured first (the same measure-then-constrain idiom this file
/// already uses for vertical centering, just on the other axis): an
/// invisible probe pass draws the same row to find how wide it actually
/// is, then the already-centered rect is built explicitly and handed to
/// `scope_builder` directly — the same technique already proven reliable
/// in this file for the pane split and the drive-picker's modal buttons —
/// rather than relying on any of egui's own auto-centering for this.
fn centered_row(ui: &mut egui::Ui, add_contents: impl Fn(&mut egui::Ui)) -> egui::Rect {
    let avail = ui.available_rect_before_wrap();
    let probe_rect = egui::Rect::from_min_size(avail.min, egui::vec2(avail.width(), f32::INFINITY));
    let mut probe_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(probe_rect)
            .invisible()
            .sizing_pass(),
    );
    let row_width = probe_ui
        .horizontal(|ui| add_contents(ui))
        .response
        .rect
        .width();
    let left = avail.min.x + ((avail.width() - row_width).max(0.0) / 2.0);
    let row_rect = egui::Rect::from_min_size(
        egui::pos2(left, avail.min.y),
        egui::vec2(row_width, avail.height()),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(row_rect), |ui| {
        ui.horizontal(|ui| add_contents(ui));
    })
    .response
    .rect
}

/// `finish_left_pane`'s stats rows: `CircleSvg width="14px"` in
/// `flash-results.tsx`, colored per-row (green for successful, red for
/// failed — literal hex either way, not `theme.ts` tokens, same as the
/// done/failed badge). Unlike `draw_step_icon`'s callers elsewhere in this
/// file, this allocates its own 14px-square space first (`paint_at` alone
/// never advances the surrounding `ui.horizontal`'s cursor), so the label
/// that follows lands to its right instead of on top of it.
fn stat_dot(ui: &mut egui::Ui, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
    draw_step_icon(
        ui,
        egui::include_image!("../../assets/gui/fontawesome/circle.svg"),
        rect.center(),
        egui::vec2(14.0, 14.0),
        color,
    );
    ui.add_space(10.0); // `Txt ml="10px"` between the dot and the count
}

/// Etcher's permanent "add image" badge (step 1's icon doesn't track
/// progress the way steps 2/3's do — it's the same icon whether or not an
/// image is picked yet). An inline `<svg>` sized by CSS width/height keeps
/// its own aspect ratio (`preserveAspectRatio`'s default), unlike an `<img>`
/// with both dimensions pinned — so at `SVGIcon`'s 40px height, width
/// follows `image.svg`'s own 21:23 viewBox: 36.5×40, not a 40×40 square.
fn icon_add(ui: &mut egui::Ui, center: egui::Pos2) {
    draw_step_icon(
        ui,
        egui::include_image!("../../assets/gui/image.svg"),
        center,
        egui::vec2(40.0 * 21.0 / 23.0, 40.0),
        palette::ICON_CREAM,
    );
}

/// Step 2. `drive.svg`'s own viewBox is square (134.229×134.229), matching
/// `DriveSvg`'s real `width="40px"` (height follows, so no distortion).
fn icon_drive(ui: &mut egui::Ui, center: egui::Pos2, color: egui::Color32) {
    draw_step_icon(
        ui,
        egui::include_image!("../../assets/gui/drive.svg"),
        center,
        egui::vec2(40.0, 40.0),
        color,
    );
}

/// Step 3. `flash.svg`'s viewBox is 27×40 (not square) and `FlashSvg`'s real
/// usage only pins `height="40px"`, letting width follow — 27×40, not 40×40.
fn icon_bolt(ui: &mut egui::Ui, center: egui::Pos2, color: egui::Color32) {
    draw_step_icon(
        ui,
        egui::include_image!("../../assets/gui/flash.svg"),
        center,
        egui::vec2(27.0, 40.0),
        color,
    );
}

/// `Settings` opens `render_settings`. `Help` is still a placeholder with no
/// handler — real Etcher's own help icon opens the selected image's
/// `supportUrl`, or else `docs/SUPPORT.md` on GitHub (`MainPage.tsx`'s
/// `QuestionCircleSvg onClick`), not wired here yet. These are
/// `IconButton`/`Icon` in `styled-components.tsx`/`MainPage.tsx`: a plain
/// 24×24 click target with no background, glyph colored
/// `colors.foreground.subtle` (`TEXT_ON_DARK`).
/// A real side-by-side screenshot comparison confirmed there's no circular
/// badge — this file's first pass guessed one from a blurrier look.
/// Real Font Awesome Free icons (`gear`, `circle-question`, both "solid"),
/// same as `MainPage.tsx`'s `CogSvg`/`QuestionCircleSvg`.
#[derive(Clone, Copy)]
enum HeaderIcon {
    Help,
    Settings,
}

impl HeaderIcon {
    fn source(self) -> egui::ImageSource<'static> {
        match self {
            HeaderIcon::Help => {
                egui::include_image!("../../assets/gui/fontawesome/circle-question.svg")
            }
            HeaderIcon::Settings => egui::include_image!("../../assets/gui/fontawesome/gear.svg"),
        }
    }
}

/// Both Font Awesome icons here are square (512×512), so a square box is
/// the right aspect, unlike the step icons. `sense` is `Sense::click()` for
/// `Settings` (so its caller can react to `.clicked()`) and still just
/// `Sense::hover()` for the still-unwired `Help`.
fn header_icon(ui: &mut egui::Ui, icon: HeaderIcon, sense: egui::Sense) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), sense);
    // Per the user's direct instruction (2026-12-09): the icon itself
    // tints grey on hover, not a backdrop square behind it (an earlier
    // pass here read `colors.backgroundHover` as a filled rect, which
    // looked like a stray grey square around the glyph rather than a
    // hover state on the glyph).
    let tint = if response.hovered() {
        palette::TEXT_ON_DARK_WEAK
    } else {
        palette::TEXT_ON_DARK
    };
    // Only for the clickable one (`Settings`, `Sense::click()`) — the
    // help icon is `Sense::hover()` only (no help screen exists yet), and
    // a hand cursor on it would wrongly suggest it does something.
    if response.hovered() && response.sense.contains(egui::Sense::click()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let glyph_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(24.0, 24.0));
    egui::Image::new(icon.source())
        .tint(tint)
        .paint_at(ui, glyph_rect);
    response
}

/// Every modal in real Etcher is a plain white panel (`colors.light.background`)
/// with square corners (`theme.ts`'s global `border.radius: 0`) and no title
/// bar of its own — confirmed from the settings-panel screenshot.
fn modal_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(palette::PANEL_BG)
        // Real Etcher's `ModalBase` rounds its corners (its footer's own
        // `border-radius: 0 0 7px 7px` implies the same radius up top,
        // just not independently overridden there); this file's earlier
        // square corners (2026-12-08's "no double dimming" pass, done for
        // the *button* styling, not this) never matched that for the
        // modal shell itself — corrected per the user's direct
        // instruction, not a screenshot measurement this time.
        .corner_radius(8.0)
        .inner_margin(egui::Margin::same(20))
}

/// Named margins for `modal_size`/`modal_top_offset`, so the geometry is
/// explicit and easy to retune, rather than two independent magic numbers
/// — per the user's direct instruction (2026-12-08): a bit more room than
/// the first pass at this, specifically on the *bottom* (grown by shrinking
/// `MODAL_TOP_OFFSET`, not by eating into the side/bottom margins), with
/// the side and bottom margins kept equal to each other.
const MODAL_SIDE_MARGIN: f32 = 40.0;
const MODAL_BOTTOM_MARGIN: f32 = 40.0;
/// ~40px header (`theme.ts`'s `header.height`) plus a visible gap below
/// it, not flush against or overlapping it.
const MODAL_TOP_OFFSET: f32 = 56.0;

/// Near-fullscreen, but not edge-to-edge and not starting under the
/// header — the window itself is fixed at 800×480 (see `run`), so this
/// can just be a constant derived from the margins above rather than
/// querying the viewport.
fn modal_size(_ctx: &egui::Context) -> egui::Vec2 {
    egui::vec2(
        800.0 - 2.0 * MODAL_SIDE_MARGIN,
        480.0 - MODAL_TOP_OFFSET - MODAL_BOTTOM_MARGIN,
    )
}

/// How far below the window's own top edge a `modal_size`-sized window's
/// *top* should sit (paired with `.anchor(Align2::CENTER_TOP, ...)`, not
/// `CENTER_CENTER` — centering vertically risked landing the modal's own
/// top edge above or right against the header band, depending on the
/// modal's height, instead of consistently clearing it).
fn modal_top_offset() -> f32 {
    MODAL_TOP_OFFSET
}

/// Modal action buttons (Cancel/OK/"Select N"/"Yes, I'm sure") use a
/// different style from the main-canvas step buttons: `ModalButtonStyles`'s
/// `.etcher-modal-submit`/`.etcher-modal-cancel` (`styled-components.tsx`)
/// — dark `colors.background`/cream text for the submit action, a bordered
/// transparent button for cancel. Confirmed from a real screenshot: these
/// are dark, not the yellow `colors.primary` the step buttons use — an
/// earlier pass here wrongly reused `ButtonStyle::Primary` (yellow) for
/// modal buttons too.
fn modal_button(
    ui: &mut egui::Ui,
    text: &str,
    primary: bool,
    enabled: bool,
    min_width: f32,
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let font_id = egui::FontId::new(14.0, button_font_family());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font_id, egui::Color32::PLACEHOLDER);
    let natural = galley.size() + egui::vec2(48.0, 24.0);
    let size = egui::vec2(natural.x.max(min_width), natural.y);
    let (rect, response) = ui.allocate_exact_size(size, sense);
    // Hand-painted, same gap as `step_button`/`icon_step_button` — found
    // by `snapshot_tests.rs`'s `drive_picker_tree` dump showing the
    // modal's own Cancel/Select buttons as unlabeled `Unknown` nodes.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    let hovered = enabled && response.hovered();
    hand_cursor_if(ui, hovered);
    let (fill, text_color, border) = match (primary, enabled, hovered) {
        (true, true, hovered) => (
            if hovered {
                palette::DARK_BG_HOVER
            } else {
                palette::DARK_BG
            },
            palette::ICON_CREAM,
            None,
        ),
        (true, false, _) => (palette::MODAL_DISABLED_BG, palette::MODAL_DISABLED_FG, None),
        (false, _, hovered) => (
            egui::Color32::TRANSPARENT,
            palette::TEXT_ON_LIGHT,
            Some(if hovered {
                palette::TEXT_ON_LIGHT
            } else {
                egui::Color32::from_rgba_unmultiplied(0x27, 0x21, 0x2a, 0x80)
            }),
        ),
    };
    if ui.is_rect_visible(rect) {
        if fill != egui::Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, 0.0, fill);
        }
        if let Some(border_color) = border {
            ui.painter().rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(1.0, border_color),
                egui::StrokeKind::Inside,
            );
        }
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, text_color);
    }
    response
}

/// The settings panel's iOS-style toggle switch — egui has no bundled
/// widget for this (`egui::Checkbox` only ever renders a square box), so
/// it's hand-drawn: a pill-shaped track and a circular knob that sits at
/// one end or the other, a static two-position render (no slide animation).
/// Returns the switch's own click target (not a wrapping row with the
/// label — callers that need a disabled-hover tooltip, like the trim
/// toggle, attach it to this directly). See
/// `palette::TOGGLE_TRACK_OUTLINE`'s doc for where the track's look came
/// from; the knob is nearly the full track height, not a small dot inset
/// well inside it (confirmed against the real screenshot).
fn toggle_switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let desired_size = egui::vec2(40.0, 20.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, egui::Sense::click());
    hand_cursor_if(ui, ui.is_enabled() && response.hovered());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let radius = rect.height() / 2.0;
        ui.painter().rect_filled(rect, radius, palette::PANEL_BG);
        ui.painter().rect_stroke(
            rect,
            radius,
            egui::Stroke::new(1.0, palette::TOGGLE_TRACK_OUTLINE),
            egui::StrokeKind::Inside,
        );
        let knob_x = if *on {
            rect.right() - radius
        } else {
            rect.left() + radius
        };
        ui.painter().circle_filled(
            egui::pos2(knob_x, rect.center().y),
            radius,
            palette::DARK_BG,
        );
    }
    response
}

/// Zeroes corner radii and disables egui's own disabled-widget dimming
/// (`disabled_alpha`) on whichever `Visuals` it's given — shared by the
/// dark, app-wide default (`apply_visuals`) and the light one each modal
/// switches to locally (`apply_modal_visuals`), since this file's own
/// explicit colors already account for the dimmed/disabled look, and a
/// second multiply on top of a color already pre-blended toward `DARK_BG`
/// would fade `ButtonStyle::Disabled` text to near-invisible.
fn square_corners_and_no_double_dimming(visuals: &mut egui::Visuals) {
    visuals.window_corner_radius = 0.0.into();
    visuals.widgets.noninteractive.corner_radius = 0.0.into();
    visuals.widgets.inactive.corner_radius = 0.0.into();
    visuals.widgets.hovered.corner_radius = 0.0.into();
    visuals.widgets.active.corner_radius = 0.0.into();
    visuals.disabled_alpha = 1.0;
}

/// The app-wide default: dark, matching the main canvas, so anything drawn
/// without an explicit color (the `Authorising` spinner, the progress bar's
/// track) still reads correctly on `DARK_BG`. The main canvas itself paints
/// its own background directly and colors its own text explicitly (see
/// `App::ui`) rather than relying on this; it only matters for widgets this
/// file doesn't color itself.
fn apply_visuals(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    square_corners_and_no_double_dimming(&mut visuals);
    ctx.set_visuals(visuals);
    // `theme.ts`'s `global.font.size: 16` — the body default egui ships
    // with is smaller than that.
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::new(16.0, egui::FontFamily::Proportional),
        );
    });
}

/// Embeds the real "Funnel Sans"/"Funnel Display" variable font files
/// (`theme.ts`'s `font`/`buttonFont`) instead of egui's bundled default —
/// SIL OFL 1.1, see `NOTICE`. Both are variable fonts (one file covers
/// weights 300–800); "Funnel Display" is pinned to weight 600 (`wght`) via
/// `FontTweak::coords`, matching `button.extend`'s `font-weight: 600` —
/// egui/skrifa can select a variable-font instance this way, but can't
/// synthesize a weight a font doesn't have, so this would be a no-op on a
/// non-variable font.
fn install_fonts(ctx: &egui::Context) {
    ctx.add_font(egui::FontInsert::new(
        "FunnelSans",
        egui::FontData::from_static(include_bytes!(
            "../../assets/gui/fonts/FunnelSans-VariableFont_wght.ttf"
        )),
        vec![egui::InsertFontFamily {
            family: egui::FontFamily::Proportional,
            priority: egui::FontPriority::Highest,
        }],
    ));
    let mut display = egui::FontData::from_static(include_bytes!(
        "../../assets/gui/fonts/FunnelDisplay-VariableFont_wght.ttf"
    ));
    display.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 600.0)]);
    ctx.add_font(egui::FontInsert::new(
        "FunnelDisplay",
        display,
        vec![egui::InsertFontFamily {
            family: egui::FontFamily::Name("FunnelDisplay".into()),
            priority: egui::FontPriority::Highest,
        }],
    ));
}

/// Pointing-hand cursor on hover, for a clickable, hand-painted widget —
/// per the user's direct instruction (2026-12-09): every button in this
/// file should do this. None of them use egui's built-in `Button` (which
/// shows a hand cursor automatically); they're all hand-painted via
/// `allocate_exact_size`/`Sense::click()`, so none of them got one without
/// this. Callers pass whatever their own "is this actually clickable right
/// now" condition already is (usually `enabled && response.hovered()`),
/// not just `response.hovered()` alone — a disabled button shouldn't get a
/// hand cursor either.
fn hand_cursor_if(ui: &egui::Ui, hovered_and_enabled: bool) {
    if hovered_and_enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// The button/step-label font family (`theme.ts`'s `buttonFont`) — pass to
/// `RichText::family`/`FontId` wherever this file draws button-style text.
fn button_font_family() -> egui::FontFamily {
    egui::FontFamily::Name("FunnelDisplay".into())
}

/// Switches to a light theme for one modal's content `Ui` only (scoped —
/// doesn't leak back to the rest of the app): every overlay in real Etcher
/// is a white panel with dark text (`colors.text.main`), confirmed from the
/// settings-panel screenshot, unlike the dark main canvas.
fn apply_modal_visuals(ui: &mut egui::Ui) {
    let mut visuals = egui::Visuals::light();
    square_corners_and_no_double_dimming(&mut visuals);
    ui.style_mut().visuals = visuals;
}

/// Forces a `modal_size`-sized window to actually render at that size,
/// regardless of how little its content fills it. Root cause (found by
/// reading `egui::containers::resize::Resize::end`, not guessed): with
/// `.resizable(false)` and no stroke — true of every modal in this file —
/// the *final* rendered size is `last_content_size` (the content ui's own
/// measured `min_size()`), not `fixed_size`'s offered bounds; `fixed_size`
/// only governs how much room content is *laid out against*, not what the
/// window ends up being reported and drawn as once content doesn't use all
/// of it. A smaller fixed floor (`ui.set_min_width(480.0)`, this function's
/// predecessor) wasn't wrong in kind, just too small a number — it let the
/// drive picker visibly narrow to whatever its table/buttons happened to
/// measure, well under the modal's real near-fullscreen width. `set_min_*`
/// only grows a ui's reported size, never shrinks it, so calling it with
/// the *exact* full available size (captured before any content runs)
/// locks the final size at exactly that, every frame.
fn hold_modal_size(ui: &mut egui::Ui) {
    let full = ui.available_rect_before_wrap();
    ui.set_min_width(full.width());
    ui.set_min_height(full.height());
}

/// Set (every frame, from [`App::ui`]) once the window has actually started
/// rendering — the signal `no_command`'s watchdog in `main.rs` polls to tell
/// a genuinely-opened window apart from `eframe::run_native` hanging while
/// it waits on a display server that was never there (no X11/Wayland
/// socket, or no window server session at all on macOS/Windows), since that
/// call blocks the calling thread with no built-in way to time it out.
static STARTED: AtomicBool = AtomicBool::new(false);

/// Whether the window has started rendering yet (see [`STARTED`]).
pub fn has_started() -> bool {
    STARTED.load(Ordering::Relaxed)
}

/// Opens the GUI window. `image`: start with this file already selected.
/// 800×480, not resizable — Etcher's own fixed size (`settings.ts`'s
/// `DEFAULT_WIDTH`/`DEFAULT_HEIGHT`), confirmed from a real build.
pub fn run(image: Option<PathBuf>, auto_boot_usbboot: bool) -> Result<Exit> {
    crate::telemetry::record(crate::telemetry::Event::AppStarted {
        frontend: crate::telemetry::Frontend::Gui,
    });
    #[cfg(windows)]
    free_own_console();
    // Must happen before `eframe::run_native` (see `macos_url`'s module
    // doc comment for why registration is deferred internally anyway).
    #[cfg(target_os = "macos")]
    macos_url::install();
    STARTED.store(false, Ordering::Relaxed);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([800.0, 480.0])
            .with_resizable(false)
            // `etcher.ts`'s `titleBarStyle: 'hiddenInset'`: traffic lights
            // stay, but no title bar/text — this is why the real header has
            // its own `app-region: drag` div instead. The traffic lights sit
            // over the header's own left third (left empty, same as real
            // Etcher's), so no extra clearance is needed beyond the
            // header's real `paddingTop: 16px` (see `App::header`).
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            // Without this, eframe falls back to its own default icon
            // (`eframe::icon_data::from_png_bytes` on its bundled
            // `data/icon.png`) — the egui logo, not Etcher's, shown
            // wherever the OS represents the window (the Windows taskbar,
            // the macOS Dock, a Linux window switcher).
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!(
                    "../../../../assets/iconset/256x256.png"
                ))
                .expect("the app icon is a valid PNG"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "Etcher",
        options,
        Box::new(move |cc| Ok(Box::new(build_app(cc, image, auto_boot_usbboot)))),
    )
    .map_err(|e| etcher_core::EtcherError::new(etcher_core::ErrorCode::Io, e.to_string()))?;
    Ok(Exit::Success)
}

/// `etcher.exe` is a console-subsystem binary (needed so `etcher flash`
/// etc. behave like an ordinary program from a terminal), so the Start Menu
/// shortcut (`etcher.exe gui`, see `wix/main.wxs`) makes Windows allocate it
/// a brand-new console, which flashes up as an empty window behind the GUI.
/// Detach and hide it, but only when it is ours alone: if `gui` was run
/// from an actual terminal, [`GetConsoleProcessList`] also lists that
/// shell, and freeing a console out from under the person's own terminal
/// would be the wrong trade for the much rarer case of someone typing
/// `etcher gui` themselves.
#[cfg(windows)]
fn free_own_console() {
    use windows_sys::Win32::System::Console::{
        FreeConsole, GetConsoleProcessList, GetConsoleWindow,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};

    let mut pids = [0u32; 2];
    // SAFETY: valid buffer and length.
    let attached = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) };
    if attached == 1 {
        // SAFETY: no arguments.
        let window = unsafe { GetConsoleWindow() };
        if !window.is_null() {
            // SAFETY: a valid window handle.
            unsafe { ShowWindow(window, SW_HIDE) };
        }
        // SAFETY: no arguments.
        unsafe { FreeConsole() };
    }
}

/// The real app's creation-context setup (visuals, fonts, the SVG loader),
/// shared with `pixel_tests.rs`'s `egui_kittest::Harness::build_eframe` so a
/// pixel snapshot measures text/colors exactly as the real window would —
/// `cargo test`'s own harness never calls `run`'s closure otherwise.
fn build_app(
    cc: &eframe::CreationContext<'_>,
    image: Option<PathBuf>,
    auto_boot_usbboot: bool,
) -> App {
    #[cfg(target_os = "macos")]
    macos_url::set_context(cc.egui_ctx.clone());
    apply_visuals(&cc.egui_ctx);
    install_fonts(&cc.egui_ctx);
    // The SVG loader behind every `egui::include_image!(...svg)` call in
    // this module (real Etcher/FontAwesome assets) — without it they'd
    // fail to rasterize at all.
    egui_extras::install_image_loaders(&cc.egui_ctx);
    App::new(image, auto_boot_usbboot)
}

#[cfg(test)]
mod e2e_macos_clone_tests;
#[cfg(test)]
mod pixel_tests;
/// A headless `egui::Context` can run a full layout pass with no display
/// server, GPU, or window at all — only the real `eframe`/`glow` backend
/// needs one of those, and this never reaches it. That makes it possible
/// to check pixel-level layout bugs (like "do these two buttons land on
/// the same y") in an ordinary `cargo test`, instead of the
/// screenshot-and-report round trip that took three tries to land
/// `finish_screen`'s button alignment (2026-12-08/09) — this file's own
/// case for writing one, not a general policy about this codebase.
// Visual regression testing, two tiers — see each module's own doc comment
// for what it catches and what it can't, and why they're split this way.
#[cfg(test)]
mod snapshot_tests;

#[cfg(test)]
mod layout_tests {
    use super::*;

    /// Runs one frame of `body` inside a bare 800×480 `CentralPanel`, with
    /// the real custom fonts installed (`install_fonts`) so text measures
    /// out the same as the real app — nothing else from `run`'s own setup
    /// (image loaders, visuals) is needed for plain layout math.
    fn run_frame(mut body: impl FnMut(&mut egui::Ui)) {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 480.0),
            )),
            ..Default::default()
        };
        // `body` as `FnMut`, called directly (an earlier version wrapped
        // it in `Option`/`take`/`expect`, assuming `ctx.run_ui`'s closure
        // only ever runs once per call): a widget new to this exact `Id`
        // on its first frame can trigger egui's own internal multi-pass
        // retry (`request_discard`, e.g. `Grid::show`'s "new Grid" —
        // confirmed from a full backtrace, 2026-12-09, not guessed; the
        // `Option::take().expect(...)` panic on the second call masqueraded
        // as a `TexturesDelta` destructor panic since it fired while an
        // earlier pass's `FullOutput` was already unwinding). Re-running
        // `body` on every pass and keeping whatever its *last* call wrote
        // out is correct either way: later passes are strictly more
        // accurate than earlier ones, never different in kind.
        let output = ctx.run_ui(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    body(ui);
                });
        });
        output.drop_without_applying_deltas();
    }

    fn done_app() -> App {
        let mut app = App::new(None, false);
        app.image = Some(SelectedImage {
            path: PathBuf::from("etcher-test.img"),
            metadata: SourceMetadata {
                name: "etcher-test.img".to_string(),
                size: Some(5_000_000),
                ..Default::default()
            },
        });
        app.phase = Phase::Done {
            successful: vec!["disk4".to_string()],
            failed: vec![],
            speed_mb_s: Some(140.5),
        };
        app
    }

    /// This exact fixture (one successful target, no failures — a short
    /// left pane) doesn't actually have enough room for the right pane's
    /// fixed content (the table, plus the heading/paragraph/button block)
    /// to land its button flush with "Flash another"'s: measured directly
    /// with this test (2026-12-09), the block alone needs more height
    /// than the gap between the table and the target y leaves. That's a
    /// real geometric limit (the two panes' content lengths are
    /// independent), not a bug — so this doesn't assert exact alignment.
    /// What it does check, and what *is* a real regression if it fails:
    /// the button never renders below the visible window — the dramatic
    /// form of this bug a screenshot actually caught (2026-12-09): content
    /// pushed so far down that "Find out more" was entirely off-screen,
    /// from a version of `align_cta_top` with an unclamped (or wrongly
    /// clamped) gap.
    #[test]
    fn finish_screen_cta_never_runs_off_screen() {
        let mut app = done_app();
        let mut rects = None;
        run_frame(|ui| rects = Some(app.finish_screen(ui)));
        let (_icon, _flash_another, find_out_more) =
            rects.expect("run_frame calls body at least once");
        assert!(
            find_out_more.bottom() <= 480.5,
            "find_out_more={find_out_more:?} runs off the bottom of the 480px-tall window"
        );
    }

    /// Per the user's direct instruction (2026-12-09): the bolt/done icon
    /// at the top of the left pane should be centered on that pane, unlike
    /// the text below it (name, title, stats, button — all left-aligned,
    /// the "sudden shift" fix). Left pane only occupies the left 36.2% of
    /// the full screen, so this checks the icon's own center against
    /// *that* pane's center, not the whole window's.
    #[test]
    fn finish_screen_icon_is_centered_on_the_left_pane() {
        let mut app = done_app();
        let mut rects = None;
        run_frame(|ui| rects = Some(app.finish_screen(ui)));
        let (icon, _flash_another, _find_out_more) =
            rects.expect("run_frame calls body at least once");
        // The pane's own *content* area, inset by finish_screen's Frame
        // margin (left: 35, right: 12) — not the raw 0..(800*0.362) outer
        // rect, which is ~12px off-center from what the icon is actually
        // centered within.
        let left_w = 800.0 * 0.362;
        let pane_center_x = (35.0 + (left_w - 12.0)) / 2.0;
        assert!(
            (icon.center().x - pane_center_x).abs() < 1.0,
            "icon={icon:?} pane_center_x={pane_center_x}"
        );
    }

    /// Per the user's direct instruction (2026-12-09): unlike the finish
    /// screen's left pane (left-aligned, checked above), the *running*
    /// screen's left pane should have its whole content block centered
    /// vertically in the pane, with every line of text centered
    /// horizontally. Goes through `render_left_pane` itself, not
    /// `left_pane_content` directly — the vertical-centering `add_space`
    /// lives in the wrapper, not the content closure it measures and then
    /// draws — using the same `new_child`+`min_rect()` measuring idiom
    /// `efp_panel`'s `align_cta_top` and the grid-centering fix both use.
    #[test]
    fn running_left_pane_content_is_centered_in_its_pane() {
        let image = SelectedImage {
            path: PathBuf::from("etcher-test.img"),
            metadata: SourceMetadata {
                name: "etcher-test.img".to_string(),
                size: Some(5_000_000),
                ..Default::default()
            },
        };
        let progress = Some(etcher_core::FlashProgress {
            phase: etcher_core::FlashPhase::Flashing,
            position: 0,
            root_position: 0,
            speed: 2_000_000.0,
            average_speed: 2_000_000.0,
            size: Some(5_000_000),
            compressed_size: None,
            active: 1,
            failed: 0,
            percentage: Some(42.0),
            eta: Some(30.0),
        });
        let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(290.0, 400.0));
        // `render_left_pane`'s own `Frame` margin — fixed and asymmetric
        // (left 35/right 12/top 20/bottom 12), so centering is checked
        // against the space *inside* it, not the raw pane.
        let inner = egui::Rect::from_min_size(
            pane.min + egui::vec2(35.0, 20.0),
            egui::vec2(pane.width() - 35.0 - 12.0, pane.height() - 20.0 - 12.0),
        );

        let mut content_rect = None;
        run_frame(|ui| {
            let mut content_ui = ui.new_child(egui::UiBuilder::new().max_rect(pane));
            // `render_left_pane`'s own returned `content_rect` (see its doc
            // comment on why) — not `content_ui.min_rect()` here, which
            // would report the `Frame`'s own pre-padding seed position
            // instead of where the vertically-centered content actually
            // landed.
            let (_, rect) = render_left_pane(
                &mut content_ui,
                &crate::i18n::langid!("en"),
                Some(&image),
                "My Drive",
                &progress,
                &[],
            );
            content_rect = Some(rect);
        });
        let content_rect = content_rect.expect("run_frame calls body at least once");

        let top_gap = content_rect.top() - inner.top();
        let bottom_gap = inner.bottom() - content_rect.bottom();
        // A measure-then-pad idiom like this one draws the real content
        // twice in one frame (once invisibly to find its height, once for
        // real, now shifted down by that height's own half-leftover) — and
        // since egui snaps every rect to the pixel grid (`round_ui()`), the
        // same content measured at two different absolute y-positions can
        // land a few px apart after rounding, not because anything is
        // actually off-center. Measured directly here (2026-12-09): an 8px
        // gap between the probe's height and the real one, for this exact
        // fixture. A tolerance wide enough to absorb that, not 0, is the
        // correct bar — this test exists to catch a gross regression
        // (content pinned to the top, say), not to chase sub-pixel parity.
        assert!(
            (top_gap - bottom_gap).abs() < 10.0,
            "content_rect={content_rect:?} inner={inner:?} — top_gap={top_gap} bottom_gap={bottom_gap}, not vertically centered"
        );
        assert!(
            (content_rect.center().x - inner.center().x).abs() < 1.0,
            "content_rect={content_rect:?} inner={inner:?} — not horizontally centered"
        );
    }

    /// `centered_row`'s own doc comment has the full story: `ui.horizontal`
    /// always claims its parent's full available width for its own
    /// placement, so a bare `ui.horizontal` nested in `Align::Center`
    /// doesn't actually get centered — confirmed directly with this exact
    /// test (2026-12-09), which is how the "x Successful target" row's
    /// misalignment the user reported was traced to its root cause rather
    /// than guessed at. `running_left_pane_content_is_centered_in_its_pane`
    /// above didn't catch it: it only checks the *aggregate* bounding box
    /// of everything in the pane, which can coincidentally still center
    /// correctly even when an individual flush-left row is narrower than
    /// whatever else sets that bounding box's own width.
    #[test]
    fn centered_row_actually_centers_narrower_content() {
        let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 100.0));
        let mut row_rect = None;
        run_frame(|ui| {
            let mut content_ui = ui.new_child(egui::UiBuilder::new().max_rect(pane));
            row_rect = Some(centered_row(&mut content_ui, |ui| {
                ui.label("short");
            }));
        });
        let row_rect = row_rect.expect("run_frame calls body at least once");
        assert!(
            (row_rect.center().x - pane.center().x).abs() < 1.0,
            "row_rect={row_rect:?} pane={pane:?} — not centered"
        );
        assert!(
            row_rect.width() < pane.width() - 10.0,
            "row_rect={row_rect:?} claims the pane's full width instead of shrinking to its content"
        );
    }
}

/// Proves the i18n wiring actually changes what gets rendered, end to end
/// through `App`'s own `t`/`t_args` — `i18n::tests` already checks
/// `crate::i18n` in isolation (locale mapping, plural selection, fallback),
/// but not that `App` picks it up at all.
#[cfg(test)]
mod i18n_wiring_tests {
    use super::*;

    #[test]
    fn switching_app_lang_changes_rendered_text() {
        let mut app = App::new_without_poller();
        assert_eq!(app.t("common-cancel"), "Cancel");
        app.lang = crate::i18n::langid!("zh-CN");
        assert_eq!(app.t("common-cancel"), "取消");
    }

    #[test]
    fn t_args_interpolates_into_app_owned_strings() {
        let mut app = App::new_without_poller();
        let one = app.t_args("result-successful-target", &[("count", 1.into())]);
        app.lang = crate::i18n::langid!("zh-TW");
        let one_tw = app.t_args("result-successful-target", &[("count", 1.into())]);
        assert_eq!(one, "Successful target");
        assert_eq!(one_tw, "燒錄成功");
    }
}

/// Covers findings #2/#16/#19/#20 of the security audit: a URL handed in
/// from outside Etcher (the CLI's `--image`, or any OS's `etcher://`
/// deep-link delivery) must be confirmed by the user before it is
/// fetched, never fetched straight away.
#[cfg(test)]
mod url_fetch_confirmation_tests {
    use super::*;

    #[test]
    fn a_url_handed_in_from_outside_is_held_for_confirmation_not_fetched() {
        let mut app = App::new_without_poller();
        app.open_initial_image(PathBuf::from("https://example.com/image.img"));
        assert!(
            matches!(app.modal, Modal::ConfirmUrlFetch { .. }),
            "expected a confirmation modal"
        );
        assert!(app.downloading.is_none(), "must not start fetching yet");
        assert!(app.reading.is_none());
    }

    #[test]
    fn an_etcher_deep_link_wrapping_a_url_is_also_held_for_confirmation() {
        let mut app = App::new_without_poller();
        app.open_initial_image(PathBuf::from("etcher://https://example.com/image.img"));
        assert!(matches!(app.modal, Modal::ConfirmUrlFetch { .. }));
        assert!(app.downloading.is_none());
    }

    #[test]
    fn a_plain_local_path_is_opened_directly_with_no_confirmation() {
        let mut app = App::new_without_poller();
        app.open_initial_image(PathBuf::from("/tmp/does-not-matter.img"));
        assert!(matches!(app.modal, Modal::None));
        assert!(
            app.reading.is_some(),
            "a plain path should start opening right away"
        );
    }
}
