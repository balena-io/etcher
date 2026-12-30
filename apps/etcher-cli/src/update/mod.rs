//! Checks GitHub Releases for a newer version than this binary, on a
//! background thread, fail-silent: any network error, timeout, cache I/O
//! failure or malformed response is swallowed — never surfaced as an error,
//! never delays anything. One check serves all three front ends (CLI, TUI,
//! GUI); see their own call sites for how each consumes the receiver this
//! returns.
//!
//! **Notify only** (the user's explicit call, 2026-12-11): no silent
//! download or install on any platform, just a link to the release page.
//! Two ways to opt out, checked together (either one disables it):
//! `ETCHER_DISABLE_UPDATE_CHECK` (any value, for scripts/CI), and a
//! persisted toggle ([`is_check_enabled`]/[`set_check_enabled`]) wired into
//! the GUI's existing Settings panel (2026-12-11) — the terminal UI has no
//! settings screen to put an equivalent in, so it has no toggle of its own,
//! just the env var and the notice itself.

pub mod apply;

use std::io::Read;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DISABLE_ENV: &str = "ETCHER_DISABLE_UPDATE_CHECK";
const CACHE_TTL: Duration = Duration::from_secs(24 * 60 * 60);

/// The GitHub API base for this repo's releases — overridable in a debug
/// build only, so a test or a developer can point this whole module at a
/// local mock server instead of touching the real network. `find_asset`
/// pins a release asset's URL against [`download_prefix`], which this same
/// override controls: a release build honoring it unconditionally would
/// let anything able to set this process's environment (not full code
/// execution, just an env var) redirect both the release-metadata source
/// and the trust anchor the installer's URL is checked against, for an
/// installer that then runs with the user's own privileges. A real build
/// always gets the real default.
pub(crate) fn api_base() -> String {
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("ETCHER_UPDATE_API_BASE") {
        return base;
    }
    "https://api.github.com/repos/balena-io/etcher".to_string()
}

/// Same idea as [`api_base`], for the asset-download URL prefix `apply`'s
/// `find_asset` pins against — a real release's assets always live under
/// GitHub's own `releases/download/{tag}/` path; a debug build can
/// substitute a mock server's own path instead, consistently with
/// `api_base`.
pub(crate) fn download_prefix() -> String {
    #[cfg(debug_assertions)]
    if let Ok(prefix) = std::env::var("ETCHER_UPDATE_DOWNLOAD_PREFIX") {
        return prefix;
    }
    "https://github.com/balena-io/etcher/releases/download/".to_string()
}

/// A newer release than the one running, if the check found one.
#[derive(Debug, Clone)]
pub struct UpdateNotice {
    /// Without the leading `v` (e.g. `"2.1.13"`), for display.
    pub version: String,
    /// The release page to link to.
    pub url: String,
    /// The raw tag (with its leading `v`, e.g. `"v2.1.13"`) — what
    /// `apply::apply_update` needs to fetch that exact release's assets by
    /// tag, rather than `releases/latest` again (which could have moved on
    /// between the notice and the user acting on it).
    pub tag: String,
}

/// Starts the check on a background thread and returns at once. The
/// receiver yields exactly one `Option<UpdateNotice>` (`None` for "no
/// update, disabled, or the check failed") and then closes.
pub fn spawn_check(current_version: &str) -> Receiver<Option<UpdateNotice>> {
    let (tx, rx) = mpsc::channel();
    let current_version = current_version.to_string();
    std::thread::spawn(move || {
        let _ = tx.send(check(&current_version));
    });
    rx
}

/// Fetches the latest release tag right now, bypassing the cache and the
/// `ETCHER_DISABLE_UPDATE_CHECK`/persisted-toggle opt-outs — both of those
/// only gate the *automatic* background check; `etcher update` (an
/// explicit, user-initiated action) always actually checks, the same way
/// running `brew update` works regardless of whether auto-update is on.
pub fn fetch_latest_release_tag() -> Option<String> {
    fetch_latest_tag()
}

/// Whether `tag` is newer than `current_version` — `etcher update`'s own
/// entry point into the same comparison `check()` uses internally.
pub fn notice_for(current_version: &str, tag: &str) -> Option<UpdateNotice> {
    notice_if_newer(current_version, tag)
}

fn check(current_version: &str) -> Option<UpdateNotice> {
    if std::env::var_os(DISABLE_ENV).is_some() || !is_check_enabled() {
        return None;
    }
    let tag = match read_fresh_cache() {
        Some(tag) => tag,
        None => {
            let tag = fetch_latest_tag()?;
            write_cache(&tag);
            tag
        }
    };
    notice_if_newer(current_version, &tag)
}

fn notice_if_newer(current_version: &str, tag: &str) -> Option<UpdateNotice> {
    let stripped = tag.strip_prefix('v').unwrap_or(tag);
    let current = semver::Version::parse(current_version).ok()?;
    let latest = semver::Version::parse(stripped).ok()?;
    (latest > current).then(|| UpdateNotice {
        version: stripped.to_string(),
        url: format!("https://github.com/balena-io/etcher/releases/tag/{tag}"),
        tag: tag.to_string(),
    })
}

#[derive(serde::Deserialize)]
struct Release {
    tag_name: String,
}

fn fetch_latest_tag() -> Option<String> {
    // Same agent setup as etcher-image's download client: rustls with
    // bundled webpki roots, a short connect/response budget so a slow or
    // unreachable network never holds up whatever command is actually
    // running.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_recv_response(Some(Duration::from_secs(3)))
        .user_agent(concat!("etcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let url = format!("{}/releases/latest", api_base());
    let response = agent.get(&url).call().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut body = String::new();
    response
        .into_body()
        .into_reader()
        .read_to_string(&mut body)
        .ok()?;
    let release: Release = serde_json::from_str(&body).ok()?;
    Some(release.tag_name)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Cache {
    checked_at: u64,
    latest_tag: String,
}

/// Lives under the same per-user-private directory `settings::private_dir`
/// uses, not the shared OS temp directory: a fixed name there is
/// predictable, and another local user on a multi-user machine could plant
/// a symlink at it (making this process overwrite an arbitrary file the
/// victim can write) or a crafted file at it (spoofing or suppressing the
/// "newer version available" notice). `None` only in the same unusual,
/// locked-down environment `private_dir` itself returns `None` for; the
/// cache is then simply skipped (every call site already treats a missing
/// cache as "check the network instead"), not written somewhere shared.
fn cache_path() -> Option<std::path::PathBuf> {
    Some(crate::settings::private_dir()?.join("update-check.json"))
}

fn read_fresh_cache() -> Option<String> {
    let data = etcher_core::safe_fs::read_to_string_no_follow(&cache_path()?).ok()?;
    let cache: Cache = serde_json::from_str(&data).ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    (now.saturating_sub(cache.checked_at) < CACHE_TTL.as_secs()).then_some(cache.latest_tag)
}

fn write_cache(latest_tag: &str) {
    let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else {
        return;
    };
    let Some(path) = cache_path() else { return };
    let cache = Cache {
        checked_at: now.as_secs(),
        latest_tag: latest_tag.to_string(),
    };
    if let Ok(json) = serde_json::to_string(&cache) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = etcher_core::safe_fs::write_atomic_no_follow(&path, json.as_bytes());
    }
}

/// Whether the persisted toggle has update checking on — see
/// `crate::settings`'s own doc for the fail-open-per-field stance (this one
/// defaults to `true`: checking is the existing behavior, keep it unless
/// the user turns it off). Doesn't look at `ETCHER_DISABLE_UPDATE_CHECK` —
/// that's a separate, env-only override `check()` applies on top of this.
pub fn is_check_enabled() -> bool {
    crate::settings::read().update_check_enabled
}

/// Persists the toggle. Read back by [`is_check_enabled`] (and so by every
/// later `spawn_check`, in this process or a future one) and by the GUI's
/// Settings panel the next time it opens.
///
/// Only the GUI's Settings panel calls this (no settings screen exists in
/// the terminal UI or the one-shot CLI commands — see the module doc); a
/// plain CLI/TUI-only build never calls it, hence the `cfg_attr` below.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn set_check_enabled(enabled: bool) {
    crate::settings::write(|s| s.update_check_enabled = enabled);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_notice_when_current_is_the_latest() {
        assert!(notice_if_newer("2.1.12", "v2.1.12").is_none());
    }

    #[test]
    fn no_notice_when_current_is_newer() {
        assert!(notice_if_newer("2.1.12", "v2.1.0").is_none());
    }

    #[test]
    fn notices_a_newer_tag_and_strips_the_leading_v() {
        let notice = notice_if_newer("2.1.12", "v2.1.13").expect("newer");
        assert_eq!(notice.version, "2.1.13");
        assert_eq!(notice.tag, "v2.1.13");
        assert_eq!(
            notice.url,
            "https://github.com/balena-io/etcher/releases/tag/v2.1.13"
        );
    }

    #[test]
    fn a_malformed_version_is_ignored_not_an_error() {
        assert!(notice_if_newer("not-a-version", "v2.1.13").is_none());
        assert!(notice_if_newer("2.1.12", "not-a-tag").is_none());
    }
}
