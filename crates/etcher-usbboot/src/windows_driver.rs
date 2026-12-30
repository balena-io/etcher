//! Installing a WinUSB driver package for a Raspberry Pi Compute Module's
//! USB boot-ROM device, for when none is bound yet (the
//! `ErrorKind::Unsupported` — "incompatible driver is installed for this
//! device" — case in `transport.rs`'s `open_err`).
//!
//! Windows refuses to bind a driver package whose INF isn't covered by a
//! validly signed catalog. This crate builds that package (`inf_text`,
//! `cdf_text`, `build_catalog`) but does not sign it — [`write_unsigned_catalog`]
//! writes the unsigned `.inf`/`.cat` pair for our own release pipeline to
//! sign once, with the real DigiCert certificate `etcher.exe`/`.msi`
//! already ship signed with (`.github/actions/publish/action.yml`), timestamped
//! so it keeps working after that certificate itself expires. The signed
//! `.cat` this crate is actually built with is never checked into the
//! repository: `build.rs` copies it in from `ETCHER_USBBOOT_DRIVER_DIR` at
//! release-build time, and [`install_winusb_driver`] embeds it via
//! `include_bytes!`. A development build with that variable unset has no
//! driver to install at all — [`install_winusb_driver`] returns a clear
//! error rather than silently falling back to something unsigned.
//!
//! Earlier revisions of this module instead generated a fresh, per-machine,
//! self-signed certificate and trusted it locally (the technique `libwdi`
//! — what Zadig is built on — applies on every machine it runs on). That
//! worked (verified on real CM4 hardware, 2026-12-28) but left a new
//! trusted certificate behind on every machine it ran on, however narrowly
//! scoped; using the one certificate balena already controls and already
//! has a release pipeline to apply avoids that entirely. See
//! `docs/windows-usbboot-driver.md` for the full threat model.
//!
//! Deliberately not done here: nothing in this module adds anything to
//! `LocalMachine\TrustedPublisher` (or any other trust store). A real,
//! CA-issued certificate is not automatically in that store — it is a
//! separate allowlist Windows' own driver-signing documentation describes
//! for exactly this case — so installing a catalog signed with it, without
//! that allowlist entry, could plausibly have required a publisher-consent
//! dialog or failed outright. Confirmed on real CM4 hardware (2026-12-29)
//! that neither happens: `DiInstallDriverW` installs it silently from this
//! hidden elevated child, the same as any other Microsoft-trusted driver.
//! Writing our own certificate into a system-wide trust store used by more
//! than PnP (for example PowerShell's `AllSigned` policy) would have been
//! a broader, standing grant for a certificate that stays live and shared
//! across every balena-etcher install, unlike the old design's dead,
//! per-machine key — so it was never done, and turned out not to be
//! needed either.
//!
//! Must already run elevated (Administrator): writing to the driver store
//! and PnP installation both need it. Only ever triggered by an explicit
//! user action (the drive picker's "Boot" link, or the
//! `usbboot`/`flash`/`clone` CLI commands) when no driver is bound — never
//! from the GUI's background poller or `--auto-boot-usbboot`, so a UAC
//! prompt never appears unprompted.

use std::fs;
use std::path::Path;
use std::ptr::{null, null_mut};

use etcher_core::{ErrorCode, EtcherError, Result};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIIRFLAG_FORCE_INF, DiInstallDriverW,
};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Security::Cryptography::Catalog::{
    CRYPTCATMEMBER, CryptCATCDFClose, CryptCATCDFEnumMembersByCDFTagEx, CryptCATCDFOpen,
};

use crate::devices::VENDOR_ID;

/// Every known boot-ROM-mode Raspberry Pi product id (see
/// [`crate::devices::Soc::from_product_id`]) — the INF binds WinUSB to
/// all of them in one package, so whichever SoC is plugged in is covered
/// without reinstalling for another one later.
const PRODUCT_IDS: [u16; 4] = [0x2763, 0x2764, 0x2711, 0x2712];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn check(ok: i32, context: &'static str) -> Result<()> {
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        let code = err.raw_os_error().unwrap_or(0);
        Err(EtcherError::io(format!("{context} (0x{code:08x})"), err))
    } else {
        Ok(())
    }
}

/// For a Win32 call whose failure signal is a null return (rather than a
/// `BOOL`/`HRESULT`), formats `GetLastError()` the same way [`check`] does.
fn null_err(context: impl Into<String>) -> EtcherError {
    let err = std::io::Error::last_os_error();
    let code = err.raw_os_error().unwrap_or(0);
    EtcherError::io(format!("{} (0x{code:08x})", context.into()), err)
}

/// The `winusb.inf`-referencing driver package INF — see this module's
/// own doc comment for why it has no `CopyFiles` section at all: the
/// function driver (`winusb.sys`) and its device-interface registration
/// are both already present and already Microsoft-signed, so only this
/// text file itself needs a trusted signature.
fn inf_text(cat_name: &str) -> String {
    let hardware_ids: String = PRODUCT_IDS
        .iter()
        .map(|pid| format!("USB\\VID_{VENDOR_ID:04X}&PID_{pid:04X}"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "\
[Version]
Signature = \"$Windows NT$\"
Class = USBDevice
ClassGuid = {{88bae032-5a81-49f0-bc3d-a4ff138216d6}}
Provider = %ProviderName%
CatalogFile = {cat_name}
DriverVer = 01/01/2026,1.0.0.0

[Manufacturer]
%ManufacturerName% = Standard,NTamd64,NTx86

[Standard.NTamd64]
%DeviceName% = USB_Install,{hardware_ids}

[Standard.NTx86]
%DeviceName% = USB_Install,{hardware_ids}

[USB_Install]
Include = winusb.inf
Needs = WINUSB.NT

[USB_Install.Services]
Include = winusb.inf
Needs = WINUSB.NT.Services

[Strings]
ProviderName = \"balena\"
ManufacturerName = \"Raspberry Pi\"
DeviceName = \"Raspberry Pi USB boot ROM\"
"
    )
}

/// The catalog-definition file `CryptCATCDFOpen` reads: tells it which
/// files to hash into the catalog (just the one INF here) and the
/// `OSAttr` value Windows' own `Inf2Cat` emits for a package meant to
/// install on Vista through current Windows (confirmed against a real,
/// currently-`Started`, libwdi-installed catalog's own dump on 2026-12-25
/// hardware: `OSAttr:2:5.1,2:5.2,2:6.0,2:6.1` there, for XP64/Server2003
/// through Windows 7 only — broadened here through `2:10.0`, Windows
/// 10/11's own reported major.minor, since that's what's actually being
/// installed on).
fn cdf_text(inf_name: &str, cat_name: &str) -> String {
    format!(
        "\
[CatalogHeader]
Name={cat_name}
ResultDir=.
PublicVersion=0x00000001
CatalogVersion=2
HashAlgorithms=SHA256
PageHashes=false
EncodingType=0x00010001
CATATTR1=0x10010001:OSAttr:2:6.0,2:6.1,2:6.2,2:6.3,2:10.0

[CatalogFiles]
<HASH>{inf_name}={inf_name}
"
    )
}

/// Temporarily `chdir`s into `dir` for the lifetime of the guard, then
/// restores the previous working directory — the CDF format's relative
/// file references (the bare INF filename in `[CatalogFiles]`, and
/// `ResultDir = .` for where the built `.cat` lands) resolve against the
/// process's current directory, not the `.cdf` file's own location, so
/// this guarantees both land in `dir` regardless of whatever the caller's
/// own working directory happens to be.
struct CwdGuard {
    previous: Option<std::path::PathBuf>,
}

impl CwdGuard {
    fn enter(dir: &Path) -> Self {
        let previous = std::env::current_dir().ok();
        let _ = std::env::set_current_dir(dir);
        Self { previous }
    }
}

impl Drop for CwdGuard {
    fn drop(&mut self) {
        if let Some(previous) = &self.previous {
            let _ = std::env::set_current_dir(previous);
        }
    }
}

/// Builds `cat_path` from `cdf_path` (unsigned — the release pipeline signs
/// it after, via `signtool`). `CryptCATCDFOpen`/`EnumMembersByCDFTagEx`/
/// `Close` do the actual file hashing and catalog-member construction; this
/// just drives them to completion the way `makecat.exe` does internally.
fn build_catalog(cdf_path: &Path, cat_path: &Path) -> Result<()> {
    let dir = cdf_path.parent().unwrap_or_else(|| Path::new("."));
    let _cwd_guard = CwdGuard::enter(dir);

    let cdf_path_w = wide(&cdf_path.to_string_lossy());
    // SAFETY: `cdf_path_w` is a valid, NUL-terminated wide path; no parse-
    // error callback (`None` — i.e. a null function pointer — is valid
    // per `CryptCATCDFOpen`'s own contract, same as `makecat` with no
    // verbose flag).
    let cdf = unsafe { CryptCATCDFOpen(cdf_path_w.as_ptr(), None) };
    if cdf.is_null() {
        return Err(null_err("opening the catalog definition file"));
    }
    // SAFETY: `cdf` just opened above and still valid. Per
    // `CryptCATCDFEnumMembersByCDFTagEx`'s own documented contract: start
    // with a null previous-tag, pass the function's *return value* (the
    // next member's tag, a `PWSTR` it owns) back in as the next call's
    // previous-tag, and stop once it returns null. `ppMember` is a real
    // out-parameter despite `windows-sys` binding it as `*const *const`:
    // the API writes the member pointer through it unconditionally, so a
    // null `ppMember` crashed with `STATUS_ACCESS_VIOLATION` (0xC0000005).
    // Give it a valid local to write into, even though nothing reads it.
    let mut prev_tag: windows_sys::core::PWSTR = null_mut();
    let mut member: *const CRYPTCATMEMBER = null();
    loop {
        let next_tag = unsafe {
            CryptCATCDFEnumMembersByCDFTagEx(
                cdf as *const _,
                prev_tag,
                None,
                &mut member as *mut *const CRYPTCATMEMBER as *const *const CRYPTCATMEMBER,
                0,
                null(),
            )
        };
        if next_tag.is_null() {
            break;
        }
        prev_tag = next_tag;
    }
    // SAFETY: `cdf` valid; closing also persists the catalog store that
    // `CryptCATCDFEnumMembersByCDFTagEx` built up inside it — matching
    // `makecat`'s own call sequence (open, enumerate members to
    // completion, close), not `CryptCATPersistStore` directly on `cdf`
    // itself (that takes a *catalog* handle, which `CRYPTCATCDF` doesn't
    // expose here; `CryptCATCDFClose` does the persist-then-close itself).
    let closed = unsafe { CryptCATCDFClose(cdf) };
    check(closed, "closing the catalog definition file")?;

    match fs::metadata(cat_path) {
        Ok(meta) if meta.len() > 0 => Ok(()),
        Ok(_) => Err(EtcherError::new(
            ErrorCode::Io,
            format!("{} was created but is empty", cat_path.display()),
        )),
        Err(e) => Err(EtcherError::io(
            format!("{} was not created", cat_path.display()),
            e,
        )),
    }
}

/// Installs `inf_path` (already-signed catalog alongside it): stages it
/// into the driver store and, if a matching device is already present
/// (as the Compute Module waiting in boot ROM mode is, since this is only
/// ever called in response to that device's own "no driver bound"
/// error), binds it immediately — `DiInstallDriverW` does both in one
/// call, unlike `UpdateDriverForPlugAndPlayDevicesW` (which needs a
/// present device and fails outright, `ERROR_NO_SUCH_DEVINST`, without
/// one; we want staging to succeed either way, so a later re-plug still
/// finds the package).
///
/// Returns whether Windows says a reboot is needed to finish.
///
/// Only called from [`install_package`]'s `signed_usbboot_driver` caller
/// ([`install_winusb_driver`]) — still compiled and linted in every
/// Windows build, signed or not, so a non-release build (which has
/// nothing to call it with) doesn't hide a real compile error here;
/// `allow(dead_code)` is for exactly that case.
#[cfg_attr(not(signed_usbboot_driver), allow(dead_code))]
fn install_inf(inf_path: &Path) -> Result<bool> {
    let inf_path_w = wide(&inf_path.to_string_lossy());
    let mut need_reboot: windows_sys::core::BOOL = 0;
    // SAFETY: `inf_path_w` a valid NUL-terminated wide path; `need_reboot` a
    // valid out-pointer. No parent window is passed (`hwnd` null) — Windows
    // does not show its own publisher-consent dialog from this hidden
    // elevated child (`SW_HIDE`) for a certificate that merely chains to a
    // public root without being in `TrustedPublisher`: confirmed on real
    // CM4 hardware (2026-12-29), see this module's own doc comment.
    let ok = unsafe {
        DiInstallDriverW(
            0 as HWND,
            inf_path_w.as_ptr(),
            DIIRFLAG_FORCE_INF,
            &mut need_reboot,
        )
    };
    check(ok, "installing the driver package")?;
    Ok(need_reboot != 0)
}

/// Writes the *unsigned* driver package (`raspberrypi_usbboot.inf`,
/// `raspberrypi_usbboot.cat`) into `dir`, which must already exist — the
/// release pipeline's own build step calls this (see
/// `crates/etcher-usbboot/examples/build_usbboot_catalog.rs`), then signs
/// the `.cat` with the certificate `etcher.exe`/`.msi` already ship signed
/// with, before handing the signed pair back to `build.rs` via
/// `ETCHER_USBBOOT_DRIVER_DIR`. No certificate, no trust-store write, no
/// `DiInstallDriverW` call — just the two files a signing step needs.
/// Unlike [`install_winusb_driver`], this needs no elevation: nothing here
/// touches the system, only `dir`.
pub fn write_unsigned_catalog(dir: &Path) -> Result<()> {
    let inf_name = "raspberrypi_usbboot.inf";
    let cat_name = "raspberrypi_usbboot.cat";
    let inf_path = dir.join(inf_name);
    let cdf_path = dir.join("raspberrypi_usbboot.cdf");
    let cat_path = dir.join(cat_name);

    fs::write(&inf_path, inf_text(cat_name))
        .map_err(|e| EtcherError::io(format!("writing {}", inf_path.display()), e))?;
    fs::write(&cdf_path, cdf_text(inf_name, cat_name))
        .map_err(|e| EtcherError::io(format!("writing {}", cdf_path.display()), e))?;

    build_catalog(&cdf_path, &cat_path)
}

/// The INF and catalog this build was compiled with — present only when
/// `ETCHER_USBBOOT_DRIVER_DIR` pointed `build.rs` at a real, release-time
/// signed package (see `build.rs` and this module's own doc comment). The
/// INF's bytes must reach `DiInstallDriverW` exactly as signed: regenerating
/// it from [`inf_text`] at runtime would no longer match the catalog's hash.
#[cfg(signed_usbboot_driver)]
const SIGNED_INF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/raspberrypi_usbboot.inf"));
#[cfg(signed_usbboot_driver)]
const SIGNED_CAT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/raspberrypi_usbboot.cat"));

/// Writes `inf`/`cat` into a fresh directory under `%ProgramData%` — by
/// default writable only by Administrators/SYSTEM (confirm with `icacls
/// %ProgramData%` on any machine this runs on; if that ever turns out not
/// to hold, this needs a hand-set DACL instead of trusting inheritance),
/// unlike `%TEMP%`, which an unprivileged process of the same user can
/// also write into — the elevated-install TOCTOU this module's first
/// design left open. `create_dir` (not `create_dir_all`) plus
/// `create_new` on both files: if anything already occupies this
/// freshly-chosen, high-entropy path — including a symlink or junction a
/// lower-privileged process pre-planted, hoping to be elevated into — this
/// fails cleanly instead of writing through it or over it.
///
/// Compiled in every build, signed or not (unlike [`SIGNED_INF`]/
/// [`SIGNED_CAT`]), so clippy/tests/lints keep covering it everywhere, not
/// only in a release build with `ETCHER_USBBOOT_DRIVER_DIR` set — only
/// [`install_winusb_driver`]'s `signed_usbboot_driver` variant actually
/// calls it, so a non-release build has no caller for it;
/// `allow(dead_code)` covers that case rather than hiding this function
/// from the dev-build compile/lint pass entirely.
#[cfg_attr(not(signed_usbboot_driver), allow(dead_code))]
fn install_package(inf: &[u8], cat: &[u8]) -> Result<bool> {
    let base = std::env::var_os("ProgramData")
        .ok_or_else(|| EtcherError::new(ErrorCode::Io, "%ProgramData% is not set"))?;
    let dir = std::path::PathBuf::from(base).join(format!(
        "balena-etcher-usbboot-driver-{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir(&dir).map_err(|e| EtcherError::io(format!("creating {}", dir.display()), e))?;

    let inf_path = dir.join("raspberrypi_usbboot.inf");
    let cat_path = dir.join("raspberrypi_usbboot.cat");
    for (path, bytes) in [(&inf_path, inf), (&cat_path, cat)] {
        use std::io::Write as _;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|mut f| f.write_all(bytes))
            .map_err(|e| EtcherError::io(format!("writing {}", path.display()), e))?;
    }

    let result = install_inf(&inf_path);
    // `DiInstallDriverW` copies the package into the driver store, so the
    // working copy is no longer needed either way; best-effort only.
    let _ = fs::remove_dir_all(&dir);
    result
}

/// Whether this build was compiled with a real, release-time-signed driver
/// package to install (`ETCHER_USBBOOT_DRIVER_DIR` was set when `build.rs`
/// ran) — callers can check this before relaunching elevated, so a local
/// development build fails fast with a clear message instead of showing a
/// UAC prompt for an install that's going to fail anyway.
pub const fn bundled_driver_available() -> bool {
    cfg!(signed_usbboot_driver)
}

/// Installs the WinUSB driver package this build was shipped with, covering
/// every known Raspberry Pi boot-ROM product id — see this module's own doc
/// comment for the full picture and its security tradeoffs. Must already
/// run elevated. Returns whether Windows wants a reboot to finish (observed
/// as not actually required for this kind of package in testing, but still
/// checked and surfaced rather than assumed).
///
/// A build with `ETCHER_USBBOOT_DRIVER_DIR` unset at compile time (any
/// local development build) has no package to install at all, and returns
/// a plain error rather than silently falling back to something unsigned.
#[cfg(signed_usbboot_driver)]
pub fn install_winusb_driver() -> Result<bool> {
    install_package(SIGNED_INF, SIGNED_CAT)
}

/// See the `signed_usbboot_driver` variant's doc comment.
#[cfg(not(signed_usbboot_driver))]
pub fn install_winusb_driver() -> Result<bool> {
    Err(EtcherError::new(
        ErrorCode::Unsupported,
        "this build has no signed usbboot driver package (ETCHER_USBBOOT_DRIVER_DIR was not set \
         when it was compiled)",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inf_lists_every_known_product_id() {
        let text = inf_text("x.cat");
        for pid in PRODUCT_IDS {
            assert!(
                text.contains(&format!("PID_{pid:04X}")),
                "missing PID_{pid:04X} in:\n{text}"
            );
        }
        assert!(text.contains("Include = winusb.inf"));
        assert!(text.contains("CatalogFile = x.cat"));
    }

    #[test]
    fn cdf_references_the_inf_and_a_broad_os_attr() {
        let text = cdf_text("x.inf", "x.cat");
        assert!(text.contains("<HASH>x.inf=x.inf"));
        assert!(text.contains("2:10.0"));
    }
}
