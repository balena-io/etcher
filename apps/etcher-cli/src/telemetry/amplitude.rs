//! Usage-count events, sent to balena's own Amplitude proxy — *not* Sentry
//! (see `telemetry`'s module doc for why: Sentry's per-project event quota
//! is sized for crash volume, not one event per flash/clone/boot attempt,
//! which is orders of magnitude more frequent). This is the same proxy the
//! old Electron app used, via its own `analytics-client` npm package: a
//! plain `POST {url}` with `{"api_key": <project>, "events": [...]}`, which
//! is Amplitude's own "HTTP API V2" batch-upload shape
//! (<https://amplitude.com/docs/apis/analytics/http-v2>) — the proxy only
//! rewrites the host in front of it, confirmed against the old app's
//! `lib/gui/app/modules/analytics.ts` and the `analytics-client` source.
//!
//! **Gated at compile time**, like the Sentry DSN: [`configured`] reads
//! `ETCHER_ANALYTICS_URL` (the full endpoint,
//! `https://data.balena-cloud.com/amplitude/2/httpapi`) and
//! `ETCHER_ANALYTICS_PROJECT` (`balena-etcher` — the `api_key`/`projectName`
//! the proxy maps to a real Amplitude project token server-side). Unlike
//! the Sentry DSN, neither of these is even a GitHub secret:
//! `.github/actions/publish/action.yml` hardcodes both literal values,
//! matching the old Electron app's own hardcoded `AMPLITUDE_TOKEN:
//! 'balena-etcher'` and its `analytics.ts`'s literal `endpoint:
//! 'data.balena-cloud.com'` — by the user's own instruction (2026-12-29:
//! use the same secrets as the old Etcher). Neither is set in a dev build.
//!
//! **`device_id` is mandatory in Amplitude's protocol** but this workspace's
//! "no install id" rule (see the module doc) means nothing persists one: a
//! fresh random id is generated once per process (never written to disk),
//! so Amplitude's notion of "device" is really "one run of Etcher", not a
//! stable identity that could be used to build a history of one machine.

use std::sync::OnceLock;
use std::time::Duration;

use super::{Event, Frontend, Outcome, Source};

fn url() -> Option<&'static str> {
    option_env!("ETCHER_ANALYTICS_URL")
}

fn project() -> Option<&'static str> {
    option_env!("ETCHER_ANALYTICS_PROJECT")
}

/// Whether this build even has somewhere to send usage events — mirrors
/// `telemetry::has_dsn` for the Amplitude side.
pub(super) fn configured() -> bool {
    url().is_some() && project().is_some()
}

fn random_hex_id() -> String {
    format!("{:016x}{:016x}", fastrand::u64(..), fastrand::u64(..))
}

/// One id per process, generated on first use and never persisted — see the
/// module doc for why this isn't a stable per-machine identifier.
fn device_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(random_hex_id)
}

fn epoch_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn outcome_value(outcome: Outcome) -> serde_json::Value {
    match outcome {
        Outcome::Success => serde_json::json!("success"),
        Outcome::Cancelled => serde_json::json!("cancelled"),
        Outcome::Failed(code) => serde_json::json!(format!("failed:{code}")),
    }
}

/// Builds one Amplitude event object — never an `ip`, `user_properties` or
/// location field (see the module doc): only `event_properties`' own
/// allowlisted fields, one per `Event` variant, ride along.
pub(super) fn build_event(event: Event) -> serde_json::Value {
    let (name, properties) = match event {
        Event::AppStarted { frontend } => (
            "AppStarted",
            serde_json::json!({ "frontend": match frontend {
                Frontend::Cli => "cli",
                Frontend::Tui => "tui",
                Frontend::Gui => "gui",
            } }),
        ),
        Event::FlashFinished {
            outcome,
            source,
            targets,
            verify,
        } => (
            "FlashFinished",
            serde_json::json!({
                "outcome": outcome_value(outcome),
                "source": match source {
                    Source::File => "file",
                    Source::Url => "url",
                },
                "targets": targets,
                "verify": verify,
            }),
        ),
        Event::CloneFinished { outcome } => (
            "CloneFinished",
            serde_json::json!({ "outcome": outcome_value(outcome) }),
        ),
        Event::UsbbootBoot { outcome } => (
            "UsbbootBoot",
            serde_json::json!({ "outcome": outcome_value(outcome) }),
        ),
    };
    serde_json::json!({
        "event_type": name,
        "device_id": device_id(),
        "time": epoch_millis(),
        "insert_id": random_hex_id(),
        "app_version": env!("CARGO_PKG_VERSION"),
        "platform": std::env::consts::OS,
        "event_properties": properties,
    })
}

/// POSTs one event (Amplitude's batch shape allows several, but nothing
/// here ever has more than one on hand at once) to the configured proxy.
/// Short timeouts, and only a literal `200` counts as success — anything
/// else (network failure, 4xx, 429, 5xx) is silently dropped, same
/// reasoning as the Sentry client: telemetry must never slow anything down
/// or need its own retry logic.
pub(super) fn send(event: serde_json::Value) -> Result<(), ()> {
    let (Some(url), Some(project)) = (url(), project()) else {
        return Err(());
    };
    let body = serde_json::json!({ "api_key": project, "events": [event] });
    let bytes = serde_json::to_vec(&body).map_err(|_| ())?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_recv_response(Some(Duration::from_secs(3)))
        .user_agent(concat!("etcher-telemetry/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let response = agent
        .post(url)
        .header("Content-Type", "application/json")
        .send(&bytes)
        .map_err(|_| ())?;
    if response.status().as_u16() == 200 {
        Ok(())
    } else {
        Err(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_carries_only_the_allowlisted_fields() {
        let event = build_event(Event::FlashFinished {
            outcome: Outcome::Failed("Unreachable".to_string()),
            source: Source::Url,
            targets: 2,
            verify: true,
        });
        assert_eq!(event["event_type"], "FlashFinished");
        assert_eq!(event["event_properties"]["outcome"], "failed:Unreachable");
        assert_eq!(event["event_properties"]["source"], "url");
        assert_eq!(event["event_properties"]["targets"], 2);
        assert_eq!(event["event_properties"]["verify"], true);
        assert!(event.get("ip").is_none());
        assert!(event.get("user_properties").is_none());
        assert!(event.get("location_lat").is_none());
    }

    #[test]
    fn device_id_is_stable_within_one_process() {
        assert_eq!(device_id(), device_id());
        assert_eq!(device_id().len(), 32);
    }

    #[test]
    fn every_event_has_a_fresh_insert_id() {
        let a = build_event(Event::AppStarted {
            frontend: Frontend::Cli,
        });
        let b = build_event(Event::AppStarted {
            frontend: Frontend::Cli,
        });
        assert_ne!(a["insert_id"], b["insert_id"]);
    }
}
