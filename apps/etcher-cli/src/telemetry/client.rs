//! A hand-rolled Sentry envelope client: no SDK. Every byte this sends is
//! built right here, so the allowlist in `telemetry`'s own module doc is
//! actually auditable — nothing gets attached the way an SDK's own default
//! integrations (breadcrumbs, the connecting IP, environment variables,
//! the hostname) would.
//!
//! The envelope format and `X-Sentry-Auth` header were confirmed against
//! Sentry's own current developer docs (<https://develop.sentry.dev/sdk/>,
//! checked 2026-12-29), not written from memory — getting this wrong would
//! either silently drop every event or send more than this module's doc
//! promises.
//!
//! **Crash reports only.** Usage counts go through `super::amplitude`
//! instead, not this module — Sentry's per-project event quota is sized for
//! crash volume, not one event per flash/clone/boot attempt (see
//! `telemetry`'s module doc).

use std::time::Duration;

/// A DSN's three parts: `{scheme}://{public_key}[:secret]@{host}{path}/
/// {project_id}`. The secret segment, if present, is the deprecated form
/// and is dropped — only `public_key` is ever used for auth.
struct Dsn<'a> {
    public_key: &'a str,
    /// `{scheme}://{host}{path}` (path is empty unless the DSN has an
    /// org/self-hosted path prefix before the project id).
    base: String,
    project_id: &'a str,
}

fn parse_dsn(dsn: &str) -> Option<Dsn<'_>> {
    let (scheme, rest) = dsn.split_once("://")?;
    let (creds, rest) = rest.split_once('@')?;
    let public_key = creds.split(':').next()?;
    let (host_and_path, project_id) = rest.rsplit_once('/')?;
    if host_and_path.is_empty() || project_id.is_empty() {
        return None;
    }
    Some(Dsn {
        public_key,
        base: format!("{scheme}://{host_and_path}"),
        project_id,
    })
}

fn endpoint(dsn: &Dsn) -> String {
    format!("{}/api/{}/envelope/", dsn.base, dsn.project_id)
}

fn event_id() -> String {
    format!("{:016x}{:016x}", fastrand::u64(..), fastrand::u64(..))
}

fn unix_timestamp() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// `tags` every event carries — never anything that could identify the
/// machine (no hostname, no IP; see the module doc).
fn base_event(level: &str, message: &str) -> serde_json::Value {
    serde_json::json!({
        "event_id": event_id(),
        "timestamp": unix_timestamp(),
        "platform": "native",
        "level": level,
        "logger": "etcher",
        "message": message,
        "release": concat!("etcher@", env!("CARGO_PKG_VERSION")),
        "environment": if cfg!(debug_assertions) { "development" } else { "production" },
        "tags": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "app_version": env!("CARGO_PKG_VERSION"),
        },
    })
}

pub(super) fn build_panic_envelope(message: &str, location: &str) -> Vec<u8> {
    let event = base_event("fatal", &format!("panic at {location}: {message}"));
    build_envelope(&event)
}

/// Serializes `event` and wraps it in the two-line-header envelope grammar
/// Sentry's ingest endpoint expects (`Envelope = Headers "\n" Item`,
/// `Item = Headers "\n" Payload`): an envelope header naming the event id,
/// then one item header naming its type/length, then the event JSON
/// itself.
fn build_envelope(event: &serde_json::Value) -> Vec<u8> {
    let event_id = event
        .get("event_id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let payload = serde_json::to_vec(event).unwrap_or_default();
    let envelope_header = serde_json::json!({ "event_id": event_id }).to_string();
    let item_header = serde_json::json!({
        "type": "event",
        "length": payload.len(),
        "content_type": "application/json",
    })
    .to_string();

    let mut out = Vec::with_capacity(envelope_header.len() + item_header.len() + payload.len() + 3);
    out.extend_from_slice(envelope_header.as_bytes());
    out.push(b'\n');
    out.extend_from_slice(item_header.as_bytes());
    out.push(b'\n');
    out.extend_from_slice(&payload);
    out
}

/// POSTs `envelope` to `dsn`'s ingest endpoint. Short timeouts on both
/// connect and response (telemetry must never be the reason anything looks
/// slow), `http_status_as_error(false)` so a non-2xx response is just
/// returned rather than turned into an error path this module would have
/// to handle specially — either way the caller drops the result.
pub(super) fn send(dsn: &str, envelope: &[u8]) -> Result<(), ()> {
    let Some(parsed) = parse_dsn(dsn) else {
        return Err(());
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_recv_response(Some(Duration::from_secs(3)))
        .user_agent(concat!("etcher-telemetry/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let auth = format!(
        "Sentry sentry_version=7, sentry_client=etcher-telemetry/{}, sentry_key={}",
        env!("CARGO_PKG_VERSION"),
        parsed.public_key
    );
    agent
        .post(endpoint(&parsed))
        .header("X-Sentry-Auth", auth)
        .header("Content-Type", "application/x-sentry-envelope")
        .send(envelope)
        .map(|_| ())
        .map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_plain_dsn() {
        let dsn = parse_dsn("https://public@o123.ingest.sentry.io/456").unwrap();
        assert_eq!(dsn.public_key, "public");
        assert_eq!(dsn.base, "https://o123.ingest.sentry.io");
        assert_eq!(dsn.project_id, "456");
        assert_eq!(
            endpoint(&dsn),
            "https://o123.ingest.sentry.io/api/456/envelope/"
        );
    }

    #[test]
    fn parses_a_dsn_with_the_deprecated_secret_and_a_path_prefix() {
        let dsn = parse_dsn("https://public:secret@sentry.example.com/prefix/1").unwrap();
        assert_eq!(dsn.public_key, "public");
        assert_eq!(
            endpoint(&dsn),
            "https://sentry.example.com/prefix/api/1/envelope/"
        );
    }

    #[test]
    fn rejects_malformed_dsns() {
        assert!(parse_dsn("not-a-dsn").is_none());
        assert!(parse_dsn("https://public@onlyhost").is_none());
    }

    #[test]
    fn panic_envelope_never_contains_server_identity_fields() {
        let envelope = build_panic_envelope("boom", "src/main.rs:1");
        let text = String::from_utf8(envelope).unwrap();
        assert!(!text.contains("server_name"));
        assert!(!text.contains("\"user\""));
    }

    #[test]
    fn panic_envelope_carries_the_scrubbed_message_and_location() {
        let envelope = build_panic_envelope("boom at [HOME]", "src/main.rs:1");
        let text = String::from_utf8(envelope).unwrap();
        assert!(text.contains("boom at [HOME]"));
        assert!(text.contains("src/main.rs:1"));
    }

    #[test]
    fn every_envelope_is_two_header_lines_then_a_json_payload() {
        let envelope = build_panic_envelope("boom", "src/main.rs:1");
        let text = String::from_utf8(envelope).unwrap();
        let mut lines = text.splitn(3, '\n');
        let envelope_header: serde_json::Value =
            serde_json::from_str(lines.next().unwrap()).unwrap();
        let item_header: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
        let payload_text = lines.next().unwrap();
        let payload: serde_json::Value = serde_json::from_str(payload_text).unwrap();
        assert_eq!(envelope_header["event_id"], payload["event_id"]);
        assert_eq!(item_header["type"], "event");
        assert_eq!(item_header["length"], payload_text.len());
    }
}
