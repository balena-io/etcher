//! Delivers a clicked `etcher://` link (or a plain `http(s)://` one) to the
//! already-running or cold-launching GUI on macOS.
//!
//! macOS hands a clicked link to an app as a Carbon-era `GURL` Apple Event,
//! not through anything `winit`/`eframe` understand: neither has any
//! `application:openURLs:`/`NSApplicationDelegate` support at all (checked
//! against this workspace's own pinned `winit` 0.30.13 source — it installs
//! its *own* `NSApplicationDelegate` in `platform_impl/macos/event_loop.rs`,
//! so a naive custom delegate here would replace it outright and break
//! every window/app lifecycle event `winit` relies on).
//!
//! Instead, this registers directly with `NSAppleEventManager` — a
//! mechanism independent of `NSApplicationDelegate` entirely, so it can't
//! collide with `winit`'s delegate. The one subtlety: `NSApplication`
//! installs its *own* default Apple Event handlers during
//! `-[NSApplication finishLaunching]` (deep inside `eframe::run_native`),
//! and `NSAppleEventManager` only ever keeps the *last* handler registered
//! for a given event class/id — so registering before `run_native` is
//! called would just get silently overwritten moments later, dropping a
//! cold-launch link on the floor. The standard fix (long-standing Cocoa
//! practice, not specific to this app): wait for
//! `NSApplicationWillFinishLaunchingNotification`, which fires after
//! AppKit's own registration but before the first Apple Event is ever
//! dispatched, and register there instead.
//!
//! Not yet verified on real hardware — the agent sandbox this was written
//! in has no way to run macOS Apple Events at all (`open`/`osascript` are
//! both blocked). Needs a real cold-launch-via-link test and an
//! already-running-via-link test before this is trusted; see
//! `docs/etcher-parity.md`.

use std::sync::{Mutex, OnceLock};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::NSApplicationWillFinishLaunchingNotification;
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager, NSNotificationCenter};

/// `'GURL'` as a four-character code (both the Apple Event's class and its
/// id — Apple's own "get URL" event reuses the same FourCC for both).
const GURL: u32 = 0x4755_524C;
/// `'----'`: the direct-object keyword every Apple Event uses for its one
/// unnamed parameter — here, the URL string itself.
const KEY_DIRECT_OBJECT: u32 = 0x2D2D_2D2D;

/// Every link received since the last [`take_pending`] call, not yet
/// resolved into an open image. A plain `Vec`, not a channel: there's at
/// most a handful of these over a process's whole life, and the GUI only
/// ever drains it once a frame.
static PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Set once from inside `eframe::run_native`'s creation closure (see
/// `gui::build_app`), so a link arriving while already running can wake an
/// idle window instead of waiting for the next frame it would have drawn
/// anyway.
static CONTEXT: OnceLock<egui::Context> = OnceLock::new();

define_class!(
    #[unsafe(super = objc2::runtime::NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    struct AppleEventHandler;

    unsafe impl NSObjectProtocol for AppleEventHandler {}

    impl AppleEventHandler {
        #[unsafe(method(handleGetURLEvent:withReplyEvent:))]
        fn handle_get_url_event(
            &self,
            event: &NSAppleEventDescriptor,
            _reply_event: &NSAppleEventDescriptor,
        ) {
            let Some(direct_object) = event.paramDescriptorForKeyword(KEY_DIRECT_OBJECT) else {
                return;
            };
            let Some(value) = direct_object.stringValue() else {
                return;
            };
            PENDING.lock().unwrap().push(value.to_string());
            // Wakes an already-open, otherwise-idle window; a cold launch
            // hasn't set `CONTEXT` yet at this point, so this is a no-op
            // there — `build_app` drains `PENDING` on its very first frame
            // regardless.
            if let Some(ctx) = CONTEXT.get() {
                ctx.request_repaint();
            }
        }
    }
);

impl AppleEventHandler {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

/// Registers this process to receive `etcher://`/`http(s)://` links via
/// macOS's `GURL` Apple Event. Call once, from [`super::run`], before
/// `eframe::run_native` — registration itself is deferred internally (see
/// this module's doc comment for why), so calling it any later risks
/// missing the notification this relies on.
pub fn install() {
    let Some(mtm) = MainThreadMarker::new() else {
        // Can't happen in practice (`run` is always called from `main` on
        // the main thread), but this is cheap insurance against silently
        // skipping link handling if that ever stops being true.
        return;
    };
    let handler = AppleEventHandler::new(mtm);
    // Captured by the block below and kept alive for the process's whole
    // life by `NSNotificationCenter`'s own internal retention of a
    // registered block observer — nothing else here needs to hold it.
    let block = block2::RcBlock::new(
        move |_note: std::ptr::NonNull<objc2_foundation::NSNotification>| {
            // SAFETY: `handler` is a plain `NSObject` subclass implementing the
            // selector named below; `GURL`/`GURL` are the real Carbon FourCCs
            // for "get URL" (checked against Apple's own `AEDataModel.h`
            // constants, `kInternetEventClass`/`kAEGetURL`, both `'GURL'`).
            unsafe {
                NSAppleEventManager::sharedAppleEventManager()
                    .setEventHandler_andSelector_forEventClass_andEventID(
                        AsRef::<AnyObject>::as_ref(&*handler),
                        sel!(handleGetURLEvent:withReplyEvent:),
                        GURL,
                        GURL,
                    );
            }
        },
    );
    unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationWillFinishLaunchingNotification),
            None,
            None,
            &block,
        );
    }
}

/// Stashes the running window's `egui::Context`, so a link arriving later
/// (the already-running case) can call `request_repaint` on it. Called once
/// from `build_app`.
pub fn set_context(ctx: egui::Context) {
    let _ = CONTEXT.set(ctx);
}

/// Every link received since the last call, if any — drained, not peeked.
/// Call once a frame; empty almost always.
pub fn take_pending() -> Vec<String> {
    std::mem::take(&mut *PENDING.lock().unwrap())
}
