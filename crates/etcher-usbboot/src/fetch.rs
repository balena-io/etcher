//! Lazy download of the two legacy kernel images (`kernel.img`,
//! `kernel7.img`, ~27 MiB together) — the rest of `blobs/` stays embedded
//! (a little over 1 MiB), but these two alone would roughly double this
//! project's own binary size for a feature that's on by default. Fetched
//! once, on first actual use, verified by SHA-256 against the exact bytes
//! this crate shipped with before this change, and cached on disk so
//! it's a one-time cost per machine, not per boot.
//!
//! **Fetched from this project's own GitHub Release assets, not
//! upstream directly (2026-12-11, the user's call):** the primary URL is
//! `https://github.com/balena-io/etcher/releases/download/v<CARGO_PKG_VERSION>/<filename>`
//! — the exact same release as the running binary's own version, built
//! by `.github/actions/publish/action.yml`'s "Stage usbboot's legacy
//! kernel images" step (see that file). Every `etcher` build fetches
//! from infrastructure this project controls, not a third-party repo's
//! raw-content server, and the files served are pinned to a release the
//! same way every other asset on it is.
//!
//! **Fallback: this project's own latest public release, not upstream
//! (2026-12-11, the user's refinement of an earlier "no fallback"
//! decision)** — covers a locally-built binary whose own version hasn't
//! been tagged/released yet (a dev build): [`latest_release_tag`] asks
//! GitHub for `releases/latest` and retries against that tag's assets
//! instead. Still never reaches outside `balena-io/etcher`'s own
//! releases — no third party is ever trusted for boot-ROM firmware.
//!
//! **Usage tracking, not a second build target, for now (2026-12-11, the
//! user's call):** a second "offline, blobs bundled" binary/feature was
//! considered and deliberately deferred — build it only if real usage
//! shows this network dependency is actually a problem, rather than
//! paying double the packaging cost upfront for a guess.

use std::io::Read;
use std::path::PathBuf;

use etcher_core::{ErrorCode, EtcherError, Result};
use sha2::{Digest, Sha256};

/// One file this crate fetches lazily instead of embedding.
pub struct LazyBlob {
    pub folder: &'static str,
    pub filename: &'static str,
    /// Lowercase hex SHA-256, computed from the exact files this crate
    /// used to embed directly (verified against upstream's own reported
    /// size before that).
    pub sha256: &'static str,
}

pub const LAZY_BLOBS: &[LazyBlob] = &[
    LazyBlob {
        folder: "raspberrypi",
        filename: "kernel.img",
        sha256: "92231fa048f3159924ef103ab98f08257229022ccea8825267268a89cef6b4dd",
    },
    LazyBlob {
        folder: "raspberrypi",
        filename: "kernel7.img",
        sha256: "df1821a56ac76cb2f196a3e0c94a8ffe755e86c1d6b7e0963cf79201deb0ba65",
    },
];

/// This running binary's own release tag, e.g. `"v2.1.12"` — the primary
/// source, tried before [`latest_release_tag`].
fn own_release_tag() -> String {
    format!("v{}", env!("CARGO_PKG_VERSION"))
}

/// Asks GitHub for `balena-io/etcher`'s latest published release tag —
/// the fallback source when [`own_release_tag`]'s release doesn't have
/// this asset (most likely because it doesn't exist yet: a dev build).
fn latest_release_tag() -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let url = "https://api.github.com/repos/balena-io/etcher/releases/latest";
    let response = agent
        .get(url)
        // GitHub's API refuses requests with no User-Agent at all.
        .header("User-Agent", concat!("etcher/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|err| EtcherError::new(ErrorCode::Unreachable, format!("{url}: {err}")))?;
    if !response.status().is_success() {
        return Err(EtcherError::new(
            ErrorCode::Unreachable,
            format!("{url}: HTTP {}", response.status()),
        ));
    }
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .read_to_end(&mut body)
        .map_err(|err| EtcherError::io(url, err))?;

    #[derive(serde::Deserialize)]
    struct Release {
        tag_name: String,
    }
    let release: Release = serde_json::from_slice(&body)
        .map_err(|err| EtcherError::new(ErrorCode::InvalidSource, format!("{url}: {err}")))?;
    Ok(release.tag_name)
}

fn blob_url(tag: &str, blob: &LazyBlob) -> String {
    format!(
        "https://github.com/balena-io/etcher/releases/download/{tag}/{}",
        blob.filename
    )
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    format!("{:x}", hasher.finalize())
}

/// A real, persisted-across-reboots cache directory for downloaded blobs
/// — hand-rolled per platform rather than pulling in a `dirs`-style
/// crate for one path, same convention `etcher-cli`'s own update-check
/// module uses for its config directory (not reused directly: that one
/// lives in a binary crate this library crate can't depend on).
fn cache_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library/Caches/Etcher/usbboot-blobs");
        }
    } else if cfg!(windows) {
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local_appdata).join("Etcher/usbboot-blobs");
        }
    } else {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
            return PathBuf::from(xdg).join("etcher/usbboot-blobs");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".cache/etcher/usbboot-blobs");
        }
    }
    std::env::temp_dir().join("etcher").join("usbboot-blobs")
}

fn download(url: &str) -> Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let response = agent.get(url).call().map_err(|err| {
        EtcherError::new(ErrorCode::Unreachable, format!("downloading {url}: {err}"))
    })?;
    if !response.status().is_success() {
        return Err(EtcherError::new(
            ErrorCode::Unreachable,
            format!("downloading {url}: HTTP {}", response.status()),
        ));
    }
    let mut data = Vec::new();
    response
        .into_body()
        .into_reader()
        .read_to_end(&mut data)
        .map_err(|err| EtcherError::io(format!("downloading {url}"), err))?;
    Ok(data)
}

/// Downloads `blob` from `tag`'s release and checks it against
/// [`LazyBlob::sha256`] — a checksum mismatch is an error here too, not
/// just a network failure, so a corrupt or tampered asset on the
/// fallback release can't slip through either.
fn download_and_verify(tag: &str, blob: &LazyBlob) -> Result<Vec<u8>> {
    let url = blob_url(tag, blob);
    let data = download(&url)?;
    let actual_sha256 = sha256_hex(&data);
    if actual_sha256 != blob.sha256 {
        return Err(EtcherError::new(
            ErrorCode::InvalidSource,
            format!(
                "{url} did not match its expected checksum (got {actual_sha256}, expected {}) — refusing to push it to a device's boot ROM",
                blob.sha256
            ),
        ));
    }
    Ok(data)
}

/// Returns `blob`'s bytes, from the on-disk cache if present and valid,
/// otherwise downloaded fresh (this version's own release, then the
/// latest public release as a fallback — see the module doc) and cached
/// for next time. The cache is keyed by filename alone, so a future
/// content change needs its `sha256` in [`LAZY_BLOBS`] bumped too — an
/// old cached file with a stale hash is treated as invalid and
/// re-downloaded, never silently kept.
pub fn fetch(blob: &LazyBlob) -> Result<Vec<u8>> {
    let cache_path = cache_dir().join(blob.folder).join(blob.filename);

    if let Ok(cached) = std::fs::read(&cache_path)
        && sha256_hex(&cached) == blob.sha256
    {
        return Ok(cached);
    }

    let own_tag = own_release_tag();
    let data = match download_and_verify(&own_tag, blob) {
        Ok(data) => data,
        Err(primary_err) => {
            let fallback_tag = latest_release_tag().map_err(|tag_err| {
                EtcherError::new(
                    primary_err.code,
                    format!(
                        "{} (its own release); finding the latest release to try instead also failed: {}",
                        primary_err.message, tag_err.message
                    ),
                )
            })?;
            if fallback_tag == own_tag {
                // No point retrying the exact same release.
                return Err(primary_err);
            }
            download_and_verify(&fallback_tag, blob).map_err(|fallback_err| {
                EtcherError::new(
                    fallback_err.code,
                    format!(
                        "{} (its own release {own_tag}), and {} (the latest release, {fallback_tag})",
                        primary_err.message, fallback_err.message
                    ),
                )
            })?
        }
    };

    if let Some(parent) = cache_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&cache_path, &data);

    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_dir_is_scoped_to_usbboot_blobs() {
        assert!(cache_dir().ends_with("usbboot-blobs"));
    }

    #[test]
    fn sha256_hex_matches_a_known_vector() {
        // SHA-256 of the empty string, a standard test vector.
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn every_lazy_blob_has_a_64_character_lowercase_hex_sha256() {
        for blob in LAZY_BLOBS {
            assert_eq!(blob.sha256.len(), 64, "{}", blob.filename);
            assert!(
                blob.sha256
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{}",
                blob.filename
            );
        }
    }

    #[test]
    fn blob_url_is_scoped_to_this_projects_own_releases() {
        let url = blob_url("v9.9.9", &LAZY_BLOBS[0]);
        assert_eq!(
            url,
            "https://github.com/balena-io/etcher/releases/download/v9.9.9/kernel.img"
        );
    }

    /// Real network access, run manually: `cargo test -p etcher-usbboot
    /// --lib -- --ignored fetch_fails_clearly_when_no_release_has_the_asset_yet`.
    ///
    /// **What this actually proves right now (2026-12-11):** this
    /// crate's own `CARGO_PKG_VERSION` (2.1.12) and `balena-io/etcher`'s
    /// real latest release (also `v2.1.12` — the old Electron-era
    /// release, which predates usbboot entirely) happen to be the same
    /// tag today, so `fetch` tries exactly one URL (the
    /// "no point retrying the exact same release" short-circuit in
    /// `fetch`), gets a 404, and fails with that one real HTTP status —
    /// it does not fabricate a 404 or mock anything. Confirmed
    /// (2026-12-11, this sandbox): fails with `ErrorCode::Unreachable`
    /// and the real "HTTP 404 Not Found" from GitHub. Once a release
    /// with these assets exists and this crate's version diverges from
    /// the latest tag again (a dev build ahead of the last release),
    /// this same test will start exercising the *other* branch (two
    /// different URLs tried) — re-run it after that happens rather than
    /// assuming this result still means the same thing.
    #[test]
    #[ignore = "makes real network requests"]
    fn fetch_fails_clearly_when_no_release_has_the_asset_yet() {
        let blob = &LAZY_BLOBS[1]; // kernel7.img, the smaller of the two.
        let err = fetch(blob).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unreachable);
        assert!(err.message.contains(blob.filename), "{}", err.message);
    }

    /// Real network access, run manually: `cargo test -p etcher-usbboot
    /// --lib -- --ignored latest_release_tag_looks_like_a_tag`.
    #[test]
    #[ignore = "makes a real network request"]
    fn latest_release_tag_looks_like_a_tag() {
        let tag = latest_release_tag().unwrap();
        assert!(tag.starts_with('v'), "{tag}");
    }
}
