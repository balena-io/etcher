//! Tier 2 of this crate's GUI visual regression testing: real pixel
//! snapshots via `egui_kittest`'s `wgpu` renderer, diffed against a
//! checked-in reference PNG with a small per-pixel color tolerance. This is
//! what catches the kind of bug `snapshot_tests.rs`'s AccessKit dump
//! structurally can't — wrong colors, a mistinted SVG, a hover fill, the
//! connector lines between steps, the progress bar, a few pixels of
//! misplaced padding. Everything this file's sibling screens have actually
//! needed more than one repaint pass to get right (see `CLAUDE.md`'s
//! "Pixel-checked against real side-by-side screenshots" notes) is
//! exactly the class of regression this tier exists to catch early.
//!
//! **Needs a real GPU adapter. Confirmed absent in the Claude Code sandbox**
//! (2026-12-09): `egui_kittest`'s `wgpu` backend fails there with
//! `CustomNativeAdapterSelectionError("No adapter found")`, the same
//! "no display server" limitation `CLAUDE.md` already documents for
//! actually opening this GUI's window. So every test here stays
//! `#[ignore]`d even once references are committed — a bare `cargo test`
//! must still pass with no GPU at all (this sandbox, the agent build).
//! Run them explicitly from a real desktop:
//! ```sh
//! cargo test -p etcher-cli --features gui --bin etcher -- --ignored gui::pixel_tests
//! ```
//! Scope every invocation to `gui::pixel_tests` specifically (and keep
//! `--bin etcher`, this crate's only target) — a bare `--ignored` also
//! picks up `apps/etcher-cli/tests/e2e_macos_flash.rs`'s real
//! `hdiutil`/`authopen` tests, which need a real disk and a Touch ID
//! prompt, not just a GPU. `scripts/update-gui-snapshots.sh` wraps this
//! (and the generation command below) for local, on-demand use. **Not
//! wired into CI yet** (2026-12-11, deliberately deferred — see that
//! script's own comment and `CLAUDE.md`'s "Next steps" item 4).
//!
//! **Reference PNGs, once generated, come from `wgpu` (this harness), not
//! `glow` (the real app's renderer — see `CLAUDE.md`'s "glow instead of
//! wgpu" note).** They catch a regression against *themselves*, not a
//! pixel-perfect promise that the real running app matches exactly;
//! `snapshot_tests.rs`'s AccessKit trees and an eyeballed comparison
//! against real Etcher screenshots are still what anchors "is this
//! actually right," same as before this tier existed.
//!
//! **First-pass references committed (2026-12-11):** all five —
//! idle/step1/running/done/failed — generated from a real desktop
//! (`scripts/update-gui-snapshots.sh`, no `UPDATE_SNAPSHOTS` needed: with
//! no prior reference, a plain run already writes `<name>.new.png` and
//! fails on purpose, which is what let each one get reviewed before
//! being renamed and committed), eyeballed by Claude against the real
//! Etcher screenshots this GUI was repainted against, then accepted.
//! `running_screen_pixels` needed its own fix along the way: it used
//! `harness.run()` (wait for the UI to settle) like the other four, but
//! the real running screen's own `request_repaint_after(100ms)` (so its
//! progress bar stays live) means it never settles — `run()` panicked on
//! `max_steps`. Fixed by `harness.run_steps(2)` instead, a fixed frame
//! count, same as a real screenshot captures one moment in time.
//!
//! To regenerate a reference after an intentional layout change, rerun
//! `scripts/update-gui-snapshots.sh` (the mismatch writes a fresh
//! `<name>.new.png` and `<name>.diff.png` next to the existing
//! `<name>.png`), review both by eye, then replace the committed PNG.
//! Never accept blind (`UPDATE_SNAPSHOTS=1` skips review entirely and
//! writes straight over the committed file — only reach for it if you've
//! already looked at a `.new.png` from a prior run and are just
//! re-confirming).
use std::path::PathBuf;

use egui_kittest::Harness;
use etcher_core::{FlashPhase, FlashProgress};

use super::*;

fn harness_for(phase: Phase, image: Option<SelectedImage>) -> Harness<'static, App> {
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(800.0, 480.0))
        .build_eframe(|cc| build_app(cc, None, false));
    // `build_app` calls the real `App::new`, which starts a background
    // thread polling this actual machine's drives — `Harness::run()` steps
    // several real frames, each draining that channel, so a fixture's own
    // `phase`/`image` could otherwise race against that thread's first
    // real result the same way `snapshot_tests.rs`'s `fixture_app` found
    // (see `App::new_without_poller`'s doc). Swapping in a fresh,
    // unconnected channel here is simpler than threading a "don't poll"
    // flag through `build_app`, which the real `run()` still needs to
    // poll with: the orphaned thread keeps sending into the old channel
    // nobody reads from, harmlessly, for the rest of the test process.
    let (tx, rx) = mpsc::channel();
    harness.state_mut().tx = tx;
    harness.state_mut().rx = rx;
    harness.state_mut().image = image;
    harness.state_mut().phase = phase;
    harness
}

fn fixture_image() -> SelectedImage {
    SelectedImage {
        path: PathBuf::from("etcher-test.img"),
        metadata: SourceMetadata {
            name: "etcher-test.img".to_string(),
            size: Some(5_000_000),
            ..Default::default()
        },
    }
}

#[test]
#[ignore = "needs a real GPU adapter (none in the Claude Code sandbox)"]
fn idle_screen_pixels() {
    let mut harness = harness_for(Phase::Idle, None);
    harness.run();
    harness.snapshot("gui_idle");
}

#[test]
#[ignore = "needs a real GPU adapter"]
fn step1_with_image_selected_pixels() {
    let mut harness = harness_for(Phase::Idle, Some(fixture_image()));
    harness.run();
    harness.snapshot("gui_step1_image_selected");
}

#[test]
#[ignore = "needs a real GPU adapter"]
fn running_screen_pixels() {
    let phase = Phase::Running {
        progress: Some(FlashProgress {
            phase: FlashPhase::Flashing,
            position: 2_500_000,
            root_position: 2_500_000,
            speed: 12_000_000.0,
            average_speed: 11_000_000.0,
            size: Some(5_000_000),
            compressed_size: None,
            active: 1,
            failed: 0,
            percentage: Some(50.0),
            eta: Some(0.2),
        }),
        failed: Vec::new(),
    };
    let mut harness = harness_for(phase, Some(fixture_image()));
    // Not `harness.run()`: the real running screen requests a repaint
    // every 100ms so its progress bar/percentage look live
    // (`App::ui`'s own `request_repaint_after`), which `run()` reads as
    // "never settles" and panics after `max_steps`. A fixed step count
    // captures one frame instead, same as a real screenshot would.
    harness.run_steps(2);
    harness.snapshot("gui_running");
}

#[test]
#[ignore = "needs a real GPU adapter"]
fn done_screen_pixels() {
    let phase = Phase::Done {
        successful: vec!["disk4".to_string()],
        failed: Vec::new(),
        speed_mb_s: Some(140.5),
    };
    let mut harness = harness_for(phase, Some(fixture_image()));
    harness.run();
    harness.snapshot("gui_done");
}

#[test]
#[ignore = "needs a real GPU adapter"]
fn failed_screen_pixels() {
    let phase = Phase::Failed("destination is a system drive".to_string());
    let mut harness = harness_for(phase, Some(fixture_image()));
    harness.run();
    harness.snapshot("gui_failed");
}
