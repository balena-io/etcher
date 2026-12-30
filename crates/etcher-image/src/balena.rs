//! balenaOS images: what Etcher reads from the boot partition (`resin-boot`,
//! or `flash-boot` on flasher images) without writing the image anywhere.
//!
//! - `device-type.json` gives the device type slug and CPU architecture.
//! - `os-release` gives the balenaOS version.
//! - `config.json`, if the image was configured (for example downloaded
//!   from balenaCloud with a fleet selected), says which fleet the device
//!   will join. Images can also be configured later by supplying a
//!   `config.json` separately, which [`check_config`] validates against the
//!   image.
//!
//! `config.json` holds the fleet's provisioning key (`apiKey`) or a device
//! key (`deviceApiKey`). [`BalenaConfig`] never shows them: its `Debug`
//! output is redacted and [`ConfigSummary`] only says whether one is there.

use std::fmt;
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};

use etcher_core::{ErrorCode, EtcherError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::Image;
use crate::partition::Partition;
use crate::peek::read_full;

/// Boot partition labels: a normal image, and a flasher (installer) image.
const BOOT_LABEL: &str = "resin-boot";
const FLASHER_BOOT_LABEL: &str = "flash-boot";
/// balenaOS boot partitions are tens of MiB; anything bigger is not one.
/// This also bounds the memory used to read one from a compressed image.
const MAX_BOOT_PARTITION: u64 = 256 * 1024 * 1024;
/// Only the first few partitions are worth checking.
const MAX_CANDIDATES: usize = 4;
/// Upper bound for the small text files read from the boot partition.
const MAX_FILE: u64 = 1024 * 1024;
/// How far past the previous candidate's end `balena()` will decompress
/// and discard looking for the next one's declared offset, for a
/// compressed or growing image. A partition table's `offset` field is
/// attacker-controlled and otherwise unvalidated against the image's own
/// size; without a cap, pairing a small compressed "decompression bomb"
/// with a crafted huge offset makes this decompress (and discard) the
/// whole thing just to reach it. Generous enough for any real partition
/// layout (the boot partition is always near the start of a balenaOS
/// image) while still bounding the worst case.
const MAX_SKIP_TO_PARTITION: u64 = 8 * 1024 * 1024 * 1024;

/// What the boot partition says about a balenaOS image.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BalenaImage {
    /// `resin-boot`, or `flash-boot` for a flasher image.
    pub boot_partition: String,
    /// Flasher images install balenaOS onto a device's internal disk when
    /// booted from a USB stick, rather than being the system themselves.
    pub is_flasher: bool,
    /// Device type slug from `device-type.json`, e.g. `raspberrypi4-64`.
    pub device_type: Option<String>,
    /// CPU architecture from `device-type.json`, e.g. `aarch64`.
    pub arch: Option<String>,
    /// balenaOS version from the boot partition's `os-release`.
    pub os_version: Option<String>,
    /// The image's own `config.json`, if it has one.
    pub config: Option<ConfigSummary>,
}

/// How a device proves who it is to balenaCloud.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Provisioning {
    /// A fleet provisioning key (`apiKey`): the device registers itself on first boot.
    ProvisioningKey,
    /// A device key (`deviceApiKey` with `uuid`): the device was pre-registered.
    DeviceKey,
    /// No key: the device runs balenaOS but does not join a fleet.
    None,
}

/// The non-secret parts of a `config.json`, safe to show and log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSummary {
    pub device_type: Option<String>,
    /// `applicationId`: the fleet the device joins.
    pub fleet_id: Option<u64>,
    /// `applicationName`, which older `config.json` files include.
    pub fleet_name: Option<String>,
    /// The balena API the device talks to, e.g. `https://api.balena-cloud.com`.
    pub api_endpoint: Option<String>,
    /// Device UUID, present when the device was pre-registered.
    pub uuid: Option<String>,
    pub provisioning: Provisioning,
}

/// A `config.json` checked against the image it will go with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigCheck {
    pub summary: ConfigSummary,
    /// Reasons the migration must not go ahead with this file.
    pub errors: Vec<String>,
    /// Things the user should know but may accept.
    pub warnings: Vec<String>,
}

impl ConfigCheck {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// A parsed `config.json`. Keeps the original bytes, which are what gets
/// written to the device.
#[derive(Clone)]
pub struct BalenaConfig {
    bytes: Vec<u8>,
    fields: Map<String, Value>,
}

impl fmt::Debug for BalenaConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print the keys: show only the summary.
        f.debug_struct("BalenaConfig")
            .field("summary", &self.summary())
            .finish_non_exhaustive()
    }
}

impl BalenaConfig {
    /// Parses `config.json` contents. Errors never quote the file, since it
    /// holds secrets.
    pub fn parse(bytes: Vec<u8>) -> Result<Self> {
        let invalid = |why: String| EtcherError::new(ErrorCode::InvalidSource, why);
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|e| invalid(format!("config.json is not valid JSON ({e})")))?;
        let Value::Object(fields) = value else {
            return Err(invalid("config.json must be a JSON object".into()));
        };
        Ok(Self { bytes, fields })
    }

    /// Reads and parses a `config.json` file.
    pub fn read(path: &std::path::Path) -> Result<Self> {
        let file = std::fs::File::open(path)
            .map_err(|e| EtcherError::io(format!("opening {}", path.display()), e))?;
        let mut bytes = Vec::new();
        file.take(MAX_FILE + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| EtcherError::io(format!("reading {}", path.display()), e))?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(EtcherError::new(
                ErrorCode::InvalidSource,
                format!("{} is too big to be a config.json", path.display()),
            ));
        }
        Self::parse(bytes)
    }

    /// The file exactly as supplied.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn summary(&self) -> ConfigSummary {
        let text = |key: &str| {
            self.fields
                .get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let present = |key: &str| text(key).is_some();
        // balena-cli writes `applicationId` as a number; accept a string too.
        let fleet_id = match self.fields.get("applicationId") {
            Some(Value::Number(n)) => n.as_u64(),
            Some(Value::String(s)) => s.parse().ok(),
            _ => None,
        };
        let provisioning = if present("deviceApiKey") && present("uuid") {
            Provisioning::DeviceKey
        } else if present("apiKey") {
            Provisioning::ProvisioningKey
        } else {
            Provisioning::None
        };
        ConfigSummary {
            device_type: text("deviceType"),
            fleet_id,
            fleet_name: text("applicationName"),
            api_endpoint: text("apiEndpoint"),
            uuid: text("uuid"),
            provisioning,
        }
    }
}

/// Checks a `config.json` against the image it will be used with.
pub fn check_config(config: &BalenaConfig, image: &BalenaImage) -> ConfigCheck {
    let summary = config.summary();
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    match (&summary.device_type, &image.device_type) {
        (None, _) => errors.push("config.json has no deviceType".to_string()),
        (Some(config), Some(image)) if config != image => errors.push(format!(
            "config.json is for {config}, but the image is for {image}"
        )),
        _ => {}
    }
    if summary.provisioning == Provisioning::None || summary.fleet_id.is_none() {
        warnings.push(
            "config.json has no fleet and key: the device will run balenaOS but not join a fleet"
                .to_string(),
        );
    }
    ConfigCheck {
        summary,
        errors,
        warnings,
    }
}

/// What [`Image::balena`] found: the image's details and its own `config.json`.
#[derive(Clone, Debug)]
pub struct BalenaBoot {
    pub image: BalenaImage,
    pub config: Option<BalenaConfig>,
    /// Where the boot partition is in the image, for writing files into it
    /// once the image is on a disk.
    pub partition: Partition,
}

impl Image {
    /// Reads the balenaOS boot partition. `None` if this is not a balenaOS
    /// image. For a compressed image this decompresses up to the end of the
    /// boot partition, which is near the start of the image.
    pub fn balena(&self) -> Result<Option<BalenaBoot>> {
        let Some(table) = &self.metadata().partition_table else {
            return Ok(None);
        };
        let mut candidates: Vec<&Partition> = table
            .partitions
            .iter()
            .filter(|p| p.size > 0 && p.size <= MAX_BOOT_PARTITION)
            .collect();
        candidates.sort_by_key(|p| p.offset);
        candidates.truncate(MAX_CANDIDATES);

        let read_err = |e: io::Error| EtcherError::io("reading the image's boot partition", e);
        if !self.metadata().is_compressed && !self.is_growing() {
            let file = std::fs::File::open(self.path())
                .map_err(|e| EtcherError::io(format!("opening {}", self.path().display()), e))?;
            for p in candidates {
                let window = ReadOnly::new(&file, p.offset, p.size);
                if let Some(found) = read_boot(window, p).map_err(read_err)? {
                    return Ok(Some(found));
                }
            }
            return Ok(None);
        }

        // Compressed, or a growing (possibly still-incomplete) download:
        // stream forward through `self.reader()` instead of seeking straight
        // into the backing file, holding one candidate partition in memory
        // at a time. For a growing raw image this blocks (via
        // `GrowingReader`) until each partition's own bytes have actually
        // arrived, rather than reading whatever happens to be on disk so far.
        let mut stream = self.reader()?;
        let mut position = 0u64;
        for p in candidates {
            if p.offset < position {
                continue; // Overlaps the previous one: a malformed table.
            }
            if p.offset - position > MAX_SKIP_TO_PARTITION {
                continue; // Implausibly far for a real boot partition.
            }
            // A plain bounded `take`, not `copy_capped`: the gap is a
            // known, exact byte count (already capped just above), not an
            // unknown upper bound to probe for excess against — unlike
            // zip_stream.rs's skip of an entry with no declared size,
            // there is always more legitimate data right after this gap
            // (the partition itself), so `copy_capped`'s "+1 byte, error
            // if all of it was consumable" check would misfire on every
            // ordinary image.
            io::copy(
                &mut (&mut stream).take(p.offset - position),
                &mut io::sink(),
            )
            .map_err(read_err)?;
            let mut data = vec![0u8; p.size as usize];
            let n = read_full(&mut stream, &mut data).map_err(read_err)?;
            position = p.offset + n as u64;
            data.truncate(n);
            let len = data.len() as u64;
            if let Some(found) =
                read_boot(ReadOnly::new(Cursor::new(data), 0, len), p).map_err(read_err)?
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }
}

/// Mounts `disk` as FAT and reads the balenaOS files, if it is a balenaOS
/// boot partition.
fn read_boot<R: Read + Seek>(
    disk: ReadOnly<R>,
    partition: &Partition,
) -> io::Result<Option<BalenaBoot>> {
    // Not FAT (or damaged): not a boot partition.
    let Ok(fs) = fatfs::FileSystem::new(disk, fatfs::FsOptions::new()) else {
        return Ok(None);
    };
    let label = fs.volume_label().trim().to_ascii_lowercase();
    let name = partition.name.as_deref().unwrap_or("").to_ascii_lowercase();
    let boot_partition = [BOOT_LABEL, FLASHER_BOOT_LABEL]
        .into_iter()
        .find(|l| *l == label || *l == name);
    let Some(boot_partition) = boot_partition else {
        return Ok(None);
    };

    let root = fs.root_dir();
    let read = |name: &str| -> io::Result<Option<Vec<u8>>> {
        let file = match root.open_file(name) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        file.take(MAX_FILE).read_to_end(&mut out)?;
        Ok(Some(out))
    };

    let device_type: Option<Value> =
        read("device-type.json")?.and_then(|b| serde_json::from_slice(&b).ok());
    let field = |key: &str| {
        device_type
            .as_ref()
            .and_then(|v| v.get(key))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let os_version =
        read("os-release")?.and_then(|b| os_release_version(&String::from_utf8_lossy(&b)));
    // An unparseable config.json is reported as absent here; supplying one
    // separately gives the user a proper error.
    let config = read("config.json")?.and_then(|b| BalenaConfig::parse(b).ok());

    let image = BalenaImage {
        boot_partition: boot_partition.to_string(),
        is_flasher: boot_partition == FLASHER_BOOT_LABEL,
        device_type: field("slug"),
        arch: field("arch"),
        os_version,
        config: config.as_ref().map(BalenaConfig::summary),
    };
    Ok(Some(BalenaBoot {
        image,
        config,
        partition: partition.clone(),
    }))
}

/// The balenaOS release from `os-release`: `VERSION_ID`, falling back to
/// `VERSION`. `META_BALENA_VERSION` is the version of the meta-balena build
/// layer, not the release (a raspberrypi5 image released as 2026.7.2 says
/// 7.4.2 there), so it is only a last resort.
fn os_release_version(text: &str) -> Option<String> {
    let get = |key: &str| {
        text.lines().find_map(|line| {
            let value = line.strip_prefix(key)?.strip_prefix('=')?;
            let value = value.trim().trim_matches('"');
            (!value.is_empty()).then(|| value.to_string())
        })
    };
    get("VERSION_ID")
        .or_else(|| get("VERSION"))
        .or_else(|| get("META_BALENA_VERSION"))
}

/// A read-only view of `len` bytes of `inner` from `start`, so a partition
/// can be mounted in place. fatfs asks for `Write` too, but only writes when
/// files change or on unmount if something did; nothing does here.
struct ReadOnly<R> {
    inner: R,
    start: u64,
    len: u64,
    pos: u64,
}

impl<R> ReadOnly<R> {
    fn new(inner: R, start: u64, len: u64) -> Self {
        Self {
            inner,
            start,
            len,
            pos: 0,
        }
    }
}

impl<R: Read + Seek> Read for ReadOnly<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.len.saturating_sub(self.pos);
        if left == 0 {
            return Ok(0);
        }
        let n = (buf.len() as u64).min(left) as usize;
        self.inner.seek(SeekFrom::Start(self.start + self.pos))?;
        let n = self.inner.read(&mut buf[..n])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R> Seek for ReadOnly<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos =
            pos.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before start"))?;
        Ok(self.pos)
    }
}

impl<R> Write for ReadOnly<R> {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the image is opened read-only",
        ))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(json: &str) -> BalenaConfig {
        BalenaConfig::parse(json.as_bytes().to_vec()).unwrap()
    }

    fn image(device_type: &str) -> BalenaImage {
        BalenaImage {
            boot_partition: BOOT_LABEL.into(),
            device_type: Some(device_type.into()),
            ..Default::default()
        }
    }

    #[test]
    fn summary_hides_keys_and_reads_fleet() {
        let c = config(
            r#"{"deviceType":"raspberrypi4-64","applicationId":"1234","apiKey":"secret-key","apiEndpoint":"https://api.balena-cloud.com"}"#,
        );
        let s = c.summary();
        assert_eq!(s.fleet_id, Some(1234));
        assert_eq!(s.provisioning, Provisioning::ProvisioningKey);
        assert!(!format!("{c:?}").contains("secret-key"));
        assert!(!serde_json::to_string(&s).unwrap().contains("secret-key"));
    }

    #[test]
    fn device_key_needs_uuid() {
        let pre = config(r#"{"deviceApiKey":"k","uuid":"abc"}"#);
        assert_eq!(pre.summary().provisioning, Provisioning::DeviceKey);
        let half = config(r#"{"deviceApiKey":"k"}"#);
        assert_eq!(half.summary().provisioning, Provisioning::None);
    }

    #[test]
    fn checks_device_type_and_fleet() {
        let ok = check_config(
            &config(r#"{"deviceType":"raspberrypi4-64","applicationId":1,"apiKey":"k"}"#),
            &image("raspberrypi4-64"),
        );
        assert!(ok.is_ok() && ok.warnings.is_empty(), "{ok:?}");

        let wrong = check_config(
            &config(r#"{"deviceType":"raspberrypi3","applicationId":1,"apiKey":"k"}"#),
            &image("raspberrypi4-64"),
        );
        assert_eq!(wrong.errors.len(), 1);

        let unmanaged = check_config(
            &config(r#"{"deviceType":"raspberrypi4-64"}"#),
            &image("raspberrypi4-64"),
        );
        assert!(unmanaged.is_ok());
        assert_eq!(unmanaged.warnings.len(), 1);
    }

    #[test]
    fn rejects_non_objects_without_quoting_them() {
        let err = BalenaConfig::parse(br#"["apiKey-secret"]"#.to_vec()).unwrap_err();
        assert!(!err.message.contains("secret"));
        assert!(BalenaConfig::parse(b"{nope".to_vec()).is_err());
    }

    #[test]
    fn os_release() {
        let text = "ID=balena-os\nVERSION_ID=\"2026.7.2\"\nMETA_BALENA_VERSION=\"7.4.2\"\n";
        assert_eq!(os_release_version(text).as_deref(), Some("2026.7.2"));
        assert_eq!(
            os_release_version("META_BALENA_VERSION=7.4.2").as_deref(),
            Some("7.4.2")
        );
        assert_eq!(
            os_release_version("VERSION=\"2.1\"").as_deref(),
            Some("2.1")
        );
        assert_eq!(os_release_version("ID=x"), None);
    }
}
