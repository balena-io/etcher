//! Installs a panic hook that reports a crash (if telemetry is on) before
//! chaining to whatever hook was already there — this never replaces the
//! default "thread panicked at ..." printed to stderr, only adds a report
//! alongside it.
//!
//! Sent **synchronously**, unlike [`super::record`]'s background thread:
//! this workspace's release profile doesn't set `panic = "abort"`, so a
//! panic on the main thread unwinds rather than aborting outright — but
//! nothing guarantees a freshly spawned thread a timeslice before the
//! process actually exits once that unwind reaches the top. Blocking here,
//! with the client's own short timeout, is slower in the panic case but
//! actually gets sent.

use std::panic::PanicHookInfo;

pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(info);
        previous(info);
    }));
}

fn report(info: &PanicHookInfo<'_>) {
    let message = panic_message(info);
    let location = info
        .location()
        .map(|l| format!("{}:{}", l.file(), l.line()))
        .unwrap_or_else(|| "unknown".to_string());
    super::report_panic(&message, &location);
}

/// `PanicHookInfo::payload()` is almost always a `&str` or `String` (from
/// `panic!("...")`/`.unwrap()`/`.expect("...")`); anything else (a custom
/// `panic_any` payload) has no useful `Display`, so it's reported as a
/// fixed placeholder rather than guessed at.
fn panic_message(info: &PanicHookInfo<'_>) -> String {
    if let Some(s) = info.payload().downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_string()
    }
}
