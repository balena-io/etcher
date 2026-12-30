//! Applies an update in place: downloads the matching release asset,
//! verifies it, then either swaps itself in and reports a relaunch path
//! (AppImage, macOS `.app`) or launches the platform installer (Windows
//! `.msi`) for the caller to quit in front of.
//!
//! **Deliberately not built for `.deb`/`.rpm`** (the user's explicit call,
//! 2026-12-11): running an elevated `dpkg -i`/`rpm -U` against a file in a
//! user-writable temp directory is a real local-privilege-escalation
//! surface — the file can be swapped between the checksum check and the
//! elevated install — the same reason real Etcher left these to `apt`/
//! `dnf` instead of self-updating them. [`how_to_update`] reports these
//! (and any install this doesn't recognise — a plain `cargo build`, an
//! extracted tarball) as [`Method::ManualLink`]; front ends should keep
//! showing a plain link to the release page for that case, same as before
//! any of this existed.
//!
//! **Security model — read this before changing anything below:**
//! - The release is re-fetched fresh by tag (`releases/tags/{tag}`, never
//!   the cached `releases/latest`) at the moment of applying: `/latest`
//!   could have moved on since the notice was shown, or — during this
//!   repository's own transition — still point at an entirely different,
//!   differently-packaged release (the old Electron one).
//! - Every asset is matched by its *exact* expected filename, and its
//!   `browser_download_url` must start with this exact release's own
//!   `.../releases/download/{tag}/` path — never trusted from anywhere
//!   else in the API response.
//! - Every downloaded asset is checked against its published
//!   `SHA256SUMS.*` line before anything is done with it.
//! - macOS additionally runs `codesign --verify --deep --strict` on the
//!   downloaded bundle and compares its `TeamIdentifier` against the
//!   *running* bundle's own — refusing automatically if either is empty
//!   (an ad-hoc or unsigned dev build has no `TeamIdentifier`, so a local
//!   build can never "verify" against a downloaded release, or vice versa).
//! - **Known gap, not implemented, documented rather than pretended
//!   otherwise**: no `.msi` signature check (would need `WinVerifyTrust`,
//!   real FFI this sandbox cannot build *or* test against a real signed/
//!   unsigned MSI either way) and no AppImage signature at all (it has
//!   none to check upstream). Both rely on TLS + the checksum + GitHub's
//!   own release integrity only — the same trust level, just made
//!   explicit instead of assumed.
//! - Any failure anywhere falls back to "can't self-update" (an `Err`);
//!   never to "apply it anyway."
//!
//! **Testable here:** asset-name/URL-prefix matching, `SHA256SUMS`
//! parsing, and the macOS bundle-path detection, all as pure functions (see
//! `tests` below). **Not testable here**: an actual `hdiutil`/`codesign`/
//! `msiexec` run, or a real AppImage/`.app`/`.msi` to apply any of this
//! against — same limitation, and same "built, not run" honesty, as the
//! rest of this project's macOS/Windows packaging work.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use etcher_core::{
    CancelToken, ErrorCode, EtcherError, Event, EventSink, PROGRESS_INTERVAL, Result, Stage,
    StageState,
};
use sha2::{Digest, Sha256};

use super::UpdateNotice;

/// What this running install is, and so what [`apply_update`] can attempt.
/// Pure detection — never downloads or touches anything. Front ends should
/// call this before showing a "Restart to update" affordance instead of
/// the plain release-page link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// AppImage: in-process self-replace, no OS installer UI.
    AppImage,
    /// macOS `.app` (from the `.dmg`): in-process bundle swap, no OS
    /// installer UI.
    MacApp,
    /// Windows `.msi`: download, verify, launch the real Windows
    /// Installer, then quit — not a true in-place restart (MSI always
    /// needs its own installer step).
    WindowsMsi,
    /// `.deb`/`.rpm`, or an install this doesn't recognise: no self-update
    /// path here (see the module doc for why `.deb`/`.rpm` specifically
    /// are excluded on purpose, not just unimplemented).
    ManualLink,
}

pub fn how_to_update() -> Method {
    if cfg!(target_os = "macos") {
        return match macos_app_bundle() {
            Some(_) => Method::MacApp,
            None => Method::ManualLink,
        };
    }
    if cfg!(windows) {
        return Method::WindowsMsi;
    }
    if cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_some() {
        return Method::AppImage;
    }
    Method::ManualLink
}

/// What happened after [`apply_update`] returns `Ok`.
pub enum Applied {
    /// AppImage/macOS: the new version is already swapped in at this path.
    /// The caller should spawn a fresh, argument-less launch of it and
    /// exit — not `exec` here, since this crosses the GUI/TUI/CLI boundary
    /// and only the CLI command can safely replace its own process image.
    Relaunch { path: PathBuf },
    /// Windows: the real Windows Installer is already running. The caller
    /// should just exit; the installer owns the rest.
    LaunchedInstaller,
}

/// Downloads, verifies and applies `notice`. Only call this for an idle
/// front end — never mid-flash, mid-authorisation, or while any other
/// background operation holds files/devices this might touch.
pub fn apply_update(
    notice: &UpdateNotice,
    events: &dyn EventSink,
    cancel: &CancelToken,
) -> Result<Applied> {
    match how_to_update() {
        Method::AppImage => apply_appimage(notice, events, cancel),
        Method::MacApp => apply_macos(notice, events, cancel),
        Method::WindowsMsi => apply_windows(notice, events, cancel),
        Method::ManualLink => Err(EtcherError::new(
            ErrorCode::Unsupported,
            format!(
                "this install can't update itself; download the new version from {}",
                notice.url
            ),
        )),
    }
}

/// Spawns a fresh, detached, argument-less launch of the just-installed
/// binary/app. Not `exec`: a failed spawn here (an unusual environment, a
/// blocked process-spawn) should still leave the caller free to exit
/// cleanly having already reported success, not vanish mid-relaunch with
/// nothing left running at all. Shared by the CLI (`etcher update --yes`)
/// and the GUI's "Restart to update" button — both just call this and then
/// exit their own process.
pub fn relaunch(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        // `.app` bundles are launched via Launch Services, not by directly
        // executing a file inside them; `-n` opens a new instance even if
        // this one (about to exit) is technically still running.
        let _ = std::process::Command::new("open")
            .arg("-n")
            .arg(path)
            .spawn();
    }
    #[cfg(not(target_os = "macos"))]
    {
        // AppImage: `path` is the (now updated) executable file itself.
        let _ = std::process::Command::new(path).spawn();
    }
}

// --- AppImage -----------------------------------------------------------

fn apply_appimage(
    notice: &UpdateNotice,
    events: &dyn EventSink,
    cancel: &CancelToken,
) -> Result<Applied> {
    let appimage_path = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .ok_or_else(|| EtcherError::new(ErrorCode::Unsupported, "not running from an AppImage"))?;
    let dir = appimage_path
        .parent()
        .ok_or_else(|| EtcherError::new(ErrorCode::Io, "the AppImage has no parent directory"))?;

    let resolved = resolve_assets(notice)?;
    let sums = fetch_text_asset(&resolved.sums.browser_download_url)?;

    // Downloaded into the AppImage's own directory, not a plain tempdir
    // (which could be a different filesystem): the final `rename` over
    // `appimage_path` only stays atomic if both paths are on the same one.
    let tmp = download_same_dir(&resolved.asset.browser_download_url, dir, events, cancel)?;
    if let Err(e) = verify_checksum(&tmp, &resolved.asset.name, &sums) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    #[cfg(unix)]
    if let Err(e) = mark_executable(&tmp) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, &appimage_path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(EtcherError::io(
            format!("installing over {}", appimage_path.display()),
            e,
        ));
    }
    Ok(Applied::Relaunch {
        path: appimage_path,
    })
}

#[cfg(unix)]
fn mark_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(path)
        .map_err(|e| EtcherError::io(format!("reading permissions on {}", path.display()), e))?
        .permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms)
        .map_err(|e| EtcherError::io(format!("marking {} executable", path.display()), e))
}

// --- macOS `.app` bundle --------------------------------------------------

fn apply_macos(
    notice: &UpdateNotice,
    events: &dyn EventSink,
    cancel: &CancelToken,
) -> Result<Applied> {
    let bundle = macos_app_bundle().ok_or_else(|| {
        EtcherError::new(
            ErrorCode::Unsupported,
            "not running from an Etcher.app bundle",
        )
    })?;
    let bundle_str = bundle.to_string_lossy();
    if bundle_str.contains("/AppTranslocation/") || bundle_str.contains("/Volumes/") {
        return Err(EtcherError::new(
            ErrorCode::Unsupported,
            "Etcher is running from a mounted or translocated location; move it to /Applications first",
        ));
    }
    let running_team = codesign_team_identifier(&bundle)?;

    let resolved = resolve_assets(notice)?;
    let sums = fetch_text_asset(&resolved.sums.browser_download_url)?;

    let (temp_dir, dmg_path) = etcher_image::fetch_to_temp(
        &etcher_image::UrlRequest::get(resolved.asset.browser_download_url.as_str()),
        events,
        cancel,
    )?;
    verify_checksum(&dmg_path, &resolved.asset.name, &sums)?;

    let mount_point = temp_dir.path().join("mount");
    std::fs::create_dir_all(&mount_point)
        .map_err(|e| EtcherError::io("creating a mount point", e))?;
    run_command(
        "hdiutil",
        &[
            "attach",
            "-nobrowse",
            "-noautoopen",
            "-mountpoint",
            &mount_point.to_string_lossy(),
            &dmg_path.to_string_lossy(),
        ],
    )?;
    // Always detach, whether the rest below succeeds or not.
    let staged = stage_new_bundle(&mount_point, &running_team);
    let _ = std::process::Command::new("hdiutil")
        .args(["detach", &mount_point.to_string_lossy()])
        .output();
    let staged = staged?;

    let old_backup = bundle.with_extension("app.old");
    let _ = std::fs::remove_dir_all(&old_backup);
    std::fs::rename(&bundle, &old_backup)
        .map_err(|e| EtcherError::io(format!("backing up {}", bundle.display()), e))?;
    if let Err(e) = std::fs::rename(&staged, &bundle) {
        // Best-effort restore so the app isn't left missing entirely.
        let _ = std::fs::rename(&old_backup, &bundle);
        return Err(EtcherError::io(
            format!("installing the new {}", bundle.display()),
            e,
        ));
    }
    let _ = std::fs::remove_dir_all(&old_backup);
    Ok(Applied::Relaunch { path: bundle })
}

/// Copies `Etcher.app` out of the mounted dmg at `mount_point` into a
/// sibling of the mount point (so the later rename-into-place stays within
/// one filesystem), verifying its signature and `TeamIdentifier` first.
/// Separate from `apply_macos` so the `hdiutil detach` right after it in
/// that function runs unconditionally, success or failure.
fn stage_new_bundle(mount_point: &Path, running_team: &str) -> Result<PathBuf> {
    let new_bundle_src = mount_point.join("Etcher.app");
    if !new_bundle_src.exists() {
        return Err(EtcherError::new(
            ErrorCode::InvalidSource,
            "the disk image has no Etcher.app",
        ));
    }
    run_command(
        "codesign",
        &[
            "--verify",
            "--deep",
            "--strict",
            &new_bundle_src.to_string_lossy(),
        ],
    )?;
    let new_team = codesign_team_identifier(&new_bundle_src)?;
    if running_team.is_empty() || new_team.is_empty() || running_team != new_team {
        return Err(EtcherError::new(
            ErrorCode::Validation,
            "the downloaded app's code-signing identity does not match the running one",
        ));
    }
    let staged = mount_point
        .parent()
        .unwrap_or(mount_point)
        .join("Etcher.app.update");
    let _ = std::fs::remove_dir_all(&staged);
    run_command(
        "cp",
        &[
            "-R",
            &new_bundle_src.to_string_lossy(),
            &staged.to_string_lossy(),
        ],
    )?;
    Ok(staged)
}

/// `codesign -dv --verbose=4 <path>`'s `TeamIdentifier=` line (codesign
/// writes this to stderr, not stdout), or an empty string for an unsigned
/// bundle — never an error for that case, since "unsigned" is a valid,
/// meaningful answer here (it's what refuses a local dev build on either
/// side of the comparison in `stage_new_bundle`).
fn codesign_team_identifier(path: &Path) -> Result<String> {
    let output = std::process::Command::new("codesign")
        .args(["-dv", "--verbose=4"])
        .arg(path)
        .output()
        .map_err(|e| EtcherError::io("running codesign", e))?;
    let text = String::from_utf8_lossy(&output.stderr);
    Ok(text
        .lines()
        .find_map(|line| line.strip_prefix("TeamIdentifier="))
        .unwrap_or("")
        .to_string())
}

fn run_command(program: &str, args: &[&str]) -> Result<()> {
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .map_err(|e| EtcherError::io(format!("running {program}"), e))?;
    if !output.status.success() {
        return Err(EtcherError::new(
            ErrorCode::Io,
            format!(
                "{program} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    Ok(())
}

/// The real `.app` bundle directory a running `etcher` binary lives inside,
/// if any — `exe`'s nearest ancestor with an `.app` extension. Split out
/// from [`macos_app_bundle`] so the path logic is testable without
/// `current_exe()` (which a test can't control).
fn bundle_from_exe_path(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|ext| ext == "app"))
        .map(Path::to_path_buf)
}

fn macos_app_bundle() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| bundle_from_exe_path(&exe))
}

// --- Windows `.msi` -------------------------------------------------------

fn apply_windows(
    notice: &UpdateNotice,
    events: &dyn EventSink,
    cancel: &CancelToken,
) -> Result<Applied> {
    let resolved = resolve_assets(notice)?;
    let sums = fetch_text_asset(&resolved.sums.browser_download_url)?;

    let (temp_dir, msi_tmp) = etcher_image::fetch_to_temp(
        &etcher_image::UrlRequest::get(resolved.asset.browser_download_url.as_str()),
        events,
        cancel,
    )?;
    verify_checksum(&msi_tmp, &resolved.asset.name, &sums)?;

    // Moved out of `temp_dir` before it drops (which deletes everything
    // still inside it): `msiexec` is only ever `spawn`ed, not waited on, so
    // the file must still exist on disk after this function returns, not
    // just for as long as `temp_dir` happens to stay alive.
    let stable_path = std::env::temp_dir().join(&resolved.asset.name);
    if std::fs::rename(&msi_tmp, &stable_path).is_err() {
        std::fs::copy(&msi_tmp, &stable_path)
            .map_err(|e| EtcherError::io(format!("staging {}", stable_path.display()), e))?;
    }
    drop(temp_dir);

    // No `WinVerifyTrust` signature check here — a known, documented gap
    // (see the module doc): checksum + TLS + GitHub's own release are the
    // only things standing behind this file, the same trust level as the
    // AppImage path. No `/quiet` either, so the user still sees — and can
    // inspect — the real Windows Installer UI before anything runs.
    std::process::Command::new("msiexec")
        .arg("/i")
        .arg(&stable_path)
        .spawn()
        .map_err(|e| EtcherError::io("launching msiexec", e))?;
    Ok(Applied::LaunchedInstaller)
}

// --- Asset selection and verification, shared by all three ---------------

#[derive(Clone, serde::Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

#[derive(serde::Deserialize)]
struct ReleaseAssets {
    assets: Vec<Asset>,
}

struct ResolvedAssets {
    asset: Asset,
    sums: Asset,
}

fn resolve_assets(notice: &UpdateNotice) -> Result<ResolvedAssets> {
    let asset_name = expected_asset_name(&notice.version).ok_or_else(|| {
        EtcherError::new(
            ErrorCode::Unsupported,
            "no matching release asset for this platform",
        )
    })?;
    let assets = fetch_release_assets(&notice.tag)?;
    let asset = find_asset(&assets, &asset_name, &notice.tag)?.clone();
    let sums = find_asset(&assets, sums_asset_name(), &notice.tag)?.clone();
    Ok(ResolvedAssets { asset, sums })
}

fn expected_asset_name(version: &str) -> Option<String> {
    if cfg!(target_os = "macos") {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        Some(format!("Etcher-{version}-{arch}.dmg"))
    } else if cfg!(windows) {
        Some(format!("Etcher-{version}-x64.msi"))
    } else if cfg!(target_os = "linux") {
        Some(format!("Etcher-{version}-x64.AppImage"))
    } else {
        None
    }
}

/// Matches `.github/actions/publish/action.yml`'s "Collect artifacts" step:
/// macOS has no arch suffix (one job now builds both arm64 and x64 dmgs),
/// Linux and Windows keep one.
fn sums_asset_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "SHA256SUMS.Darwin.txt"
    } else if cfg!(windows) {
        "SHA256SUMS.Windows.x64.txt"
    } else {
        "SHA256SUMS.Linux.x64.txt"
    }
}

/// Finds `name` among `assets`, refusing anything whose download URL isn't
/// under this exact release's own path. This — not just the name match —
/// is what makes fetching `releases/tags/{tag}` instead of `releases/latest`
/// actually matter: a name collision with a wrongly-trusted URL would
/// otherwise still get through.
fn find_asset<'a>(assets: &'a [Asset], name: &str, tag: &str) -> Result<&'a Asset> {
    let expected_prefix = format!("{}{tag}/", super::download_prefix());
    assets
        .iter()
        .find(|a| a.name == name && a.browser_download_url.starts_with(&expected_prefix))
        .ok_or_else(|| {
            EtcherError::new(
                ErrorCode::InvalidSource,
                format!("release {tag} has no asset named {name} under {expected_prefix}"),
            )
        })
}

fn api_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_recv_response(Some(Duration::from_secs(10)))
        .user_agent(concat!("etcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn fetch_release_assets(tag: &str) -> Result<Vec<Asset>> {
    let url = format!("{}/releases/tags/{tag}", super::api_base());
    let response = api_agent().get(&url).call().map_err(|e| {
        EtcherError::new(ErrorCode::Unreachable, format!("checking the release: {e}"))
    })?;
    if !response.status().is_success() {
        return Err(EtcherError::new(
            ErrorCode::Unreachable,
            format!("the release page returned {}", response.status()),
        ));
    }
    let mut body = String::new();
    response
        .into_body()
        .into_reader()
        .read_to_string(&mut body)
        .map_err(|e| EtcherError::io("reading the release response", e))?;
    let parsed: ReleaseAssets = serde_json::from_str(&body).map_err(|e| {
        EtcherError::new(
            ErrorCode::InvalidSource,
            format!("malformed release response: {e}"),
        )
    })?;
    Ok(parsed.assets)
}

fn fetch_text_asset(url: &str) -> Result<String> {
    let response = api_agent()
        .get(url)
        .call()
        .map_err(|e| EtcherError::new(ErrorCode::Unreachable, format!("downloading {url}: {e}")))?;
    if !response.status().is_success() {
        return Err(EtcherError::new(
            ErrorCode::Unreachable,
            format!("{url} returned {}", response.status()),
        ));
    }
    let mut body = String::new();
    response
        .into_body()
        .into_reader()
        .read_to_string(&mut body)
        .map_err(|e| EtcherError::io("reading the checksums file", e))?;
    Ok(body)
}

/// Downloads `url` into a fixed file inside `dest_dir` (not a fresh
/// tempdir elsewhere) so a caller that needs the result on the same
/// filesystem as something else in `dest_dir` (an atomic `rename`) can
/// rely on that. Mirrors `etcher_image::fetch_to_temp`'s agent/stage/
/// cancellation conventions.
fn download_same_dir(
    url: &str,
    dest_dir: &Path,
    events: &dyn EventSink,
    cancel: &CancelToken,
) -> Result<PathBuf> {
    let mut stage = Stage::new("update-download", "Downloading the update");
    stage.state = StageState::Active;
    events.emit(Event::StageChanged(stage.clone()));

    let response = api_agent()
        .get(url)
        .call()
        .map_err(|e| EtcherError::new(ErrorCode::Unreachable, format!("downloading {url}: {e}")))?;
    if !response.status().is_success() {
        return Err(EtcherError::new(
            ErrorCode::Unreachable,
            format!("{url} returned {}", response.status()),
        ));
    }
    let size = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());

    let tmp_path = dest_dir.join(".etcher-update.partial");
    let mut file = std::fs::File::create(&tmp_path)
        .map_err(|e| EtcherError::io(format!("creating {}", tmp_path.display()), e))?;
    let mut body = response.into_body().into_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    let started = Instant::now();
    let mut last_emit = Instant::now();
    loop {
        cancel.check()?;
        let n = body
            .read(&mut buf)
            .map_err(|e| EtcherError::io("downloading the update", e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| EtcherError::io(format!("writing {}", tmp_path.display()), e))?;
        done += n as u64;
        if last_emit.elapsed() >= PROGRESS_INTERVAL {
            last_emit = Instant::now();
            stage.bytes_done = Some(done);
            stage.bytes_total = size;
            let secs = started.elapsed().as_secs_f64();
            stage.rate = (secs > 0.0).then_some(done as f64 / secs);
            events.emit(Event::StageChanged(stage.clone()));
        }
    }
    if let Some(expected) = size
        && done != expected
    {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(EtcherError::new(
            ErrorCode::InvalidSource,
            format!("{url} closed after {done} of {expected} bytes"),
        ));
    }
    stage.state = StageState::Done;
    stage.bytes_done = Some(done);
    stage.bytes_total = size.or(Some(done));
    events.emit(Event::StageChanged(stage));
    Ok(tmp_path)
}

/// Parses a `sha256sum`/`shasum -a 256`-style listing (`<hex>  <name>` per
/// line, an optional leading `*` on the name for binary mode) and returns
/// the hex digest for `filename`, lowercased.
fn parse_sha256sums(text: &str, filename: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let (hash, rest) = line.split_once(char::is_whitespace)?;
        if rest.trim_start().trim_start_matches('*') == filename {
            Some(hash.to_lowercase())
        } else {
            None
        }
    })
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)
        .map_err(|e| EtcherError::io(format!("opening {}", path.display()), e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| EtcherError::io(format!("reading {}", path.display()), e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn verify_checksum(path: &Path, asset_name: &str, sums_text: &str) -> Result<()> {
    let expected = parse_sha256sums(sums_text, asset_name).ok_or_else(|| {
        EtcherError::new(
            ErrorCode::Validation,
            format!("no checksum listed for {asset_name}"),
        )
    })?;
    let actual = sha256_file(path)?;
    if actual != expected {
        return Err(EtcherError::new(
            ErrorCode::Validation,
            format!("{asset_name} does not match its published checksum"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_plain_sha256sums_listing() {
        let text = "\
aaaa111100000000000000000000000000000000000000000000000000000a  Etcher-2.1.13-x64.dmg
bbbb222200000000000000000000000000000000000000000000000000000b  Etcher-2.1.13-arm64.dmg
";
        assert_eq!(
            parse_sha256sums(text, "Etcher-2.1.13-arm64.dmg").as_deref(),
            Some("bbbb222200000000000000000000000000000000000000000000000000000b")
        );
        assert!(parse_sha256sums(text, "Etcher-2.1.13-x64.msi").is_none());
    }

    #[test]
    fn parses_binary_mode_asterisk_and_uppercase_hex() {
        let text = "ABCDEF0000000000000000000000000000000000000000000000000000001 *Etcher-2.1.13-x64.AppImage\n";
        assert_eq!(
            parse_sha256sums(text, "Etcher-2.1.13-x64.AppImage").as_deref(),
            Some("abcdef0000000000000000000000000000000000000000000000000000001")
        );
    }

    #[test]
    fn find_asset_matches_the_exact_name_and_url_prefix() {
        let assets = vec![
            Asset {
                name: "Etcher-2.1.13-x64.dmg".into(),
                browser_download_url:
                    "https://github.com/balena-io/etcher/releases/download/v2.1.13/Etcher-2.1.13-x64.dmg"
                        .into(),
            },
        ];
        assert!(find_asset(&assets, "Etcher-2.1.13-x64.dmg", "v2.1.13").is_ok());
        // Wrong tag in the expected prefix: same name, but this isn't the
        // release the caller asked about.
        assert!(find_asset(&assets, "Etcher-2.1.13-x64.dmg", "v2.1.12").is_err());
    }

    #[test]
    fn find_asset_rejects_a_name_match_whose_url_points_elsewhere() {
        // A same-named asset whose URL doesn't sit under this tag's own
        // download path must never be trusted, even if the name matches
        // exactly — the whole point of pinning the URL prefix.
        let assets = vec![Asset {
            name: "Etcher-2.1.13-x64.dmg".into(),
            browser_download_url: "https://evil.example/Etcher-2.1.13-x64.dmg".into(),
        }];
        assert!(find_asset(&assets, "Etcher-2.1.13-x64.dmg", "v2.1.13").is_err());
    }

    #[test]
    fn find_asset_rejects_a_differently_named_release_entirely() {
        // Stands in for this repository's own real-world gap: an older
        // `releases/latest` response can have Electron-era asset names
        // (e.g. a plain `.exe`) that must never satisfy today's expected
        // filename just because something in the list loosely resembles it.
        let assets = vec![Asset {
            name: "balenaEtcher-Setup-2.1.12.exe".into(),
            browser_download_url:
                "https://github.com/balena-io/etcher/releases/download/v2.1.12/balenaEtcher-Setup-2.1.12.exe"
                    .into(),
        }];
        assert!(find_asset(&assets, "Etcher-2.1.13-x64.msi", "v2.1.12").is_err());
    }

    #[test]
    fn bundle_path_is_found_from_a_real_looking_exe_path() {
        assert_eq!(
            bundle_from_exe_path(Path::new("/Applications/Etcher.app/Contents/MacOS/etcher")),
            Some(PathBuf::from("/Applications/Etcher.app"))
        );
    }

    #[test]
    fn bundle_path_is_none_for_a_plain_dev_build() {
        assert_eq!(
            bundle_from_exe_path(Path::new("/Users/dev/etcher/target/release/etcher")),
            None
        );
    }
}
