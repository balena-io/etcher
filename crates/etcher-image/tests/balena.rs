//! Reading a balenaOS boot partition from raw and compressed images, using a
//! small disk built here: an MBR with one FAT partition labelled like
//! balenaOS's.

use std::io::{Cursor, Write};
use std::path::Path;

use etcher_image::{Image, Provisioning};

const SECTOR: usize = 512;
const PART_START: usize = 2048 * SECTOR;
const PART_LEN: usize = 8 * 1024 * 1024;

fn fat_partition(label: &[u8; 11], files: &[(&str, &str)]) -> Vec<u8> {
    let mut part = Cursor::new(vec![0u8; PART_LEN]);
    fatfs::format_volume(
        &mut part,
        fatfs::FormatVolumeOptions::new().volume_label(*label),
    )
    .unwrap();
    {
        let fs = fatfs::FileSystem::new(&mut part, fatfs::FsOptions::new()).unwrap();
        for (name, body) in files {
            let mut file = fs.root_dir().create_file(name).unwrap();
            file.write_all(body.as_bytes()).unwrap();
        }
    }
    part.into_inner()
}

fn disk(partition: &[u8]) -> Vec<u8> {
    let mut disk = vec![0u8; PART_START + partition.len() + SECTOR];
    let entry = &mut disk[446..462];
    entry[4] = 0x0c; // FAT32 LBA, as balenaOS uses
    entry[8..12].copy_from_slice(&((PART_START / SECTOR) as u32).to_le_bytes());
    entry[12..16].copy_from_slice(&((partition.len() / SECTOR) as u32).to_le_bytes());
    disk[510] = 0x55;
    disk[511] = 0xaa;
    disk[PART_START..PART_START + partition.len()].copy_from_slice(partition);
    disk
}

fn write(dir: &Path, name: &str, data: &[u8]) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    path
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

const DEVICE_TYPE: &str =
    r#"{"slug":"raspberrypi4-64","arch":"aarch64","name":"Raspberry Pi 4 (64bit)"}"#;
const CONFIG: &str = r#"{"deviceType":"raspberrypi4-64","applicationId":42,"apiKey":"secret"}"#;
const OS_RELEASE: &str = "ID=balena-os\nVERSION_ID=\"2026.7.2\"\nMETA_BALENA_VERSION=\"7.4.2\"\n";

#[test]
fn reads_boot_partition_from_raw_and_gzip_images() {
    let dir = tempfile::tempdir().unwrap();
    let image = disk(&fat_partition(
        b"resin-boot ",
        &[
            ("device-type.json", DEVICE_TYPE),
            ("config.json", CONFIG),
            ("os-release", OS_RELEASE),
        ],
    ));
    for path in [
        write(dir.path(), "balena.img", &image),
        write(dir.path(), "balena.img.gz", &gzip(&image)),
    ] {
        let boot = Image::open(&path)
            .unwrap()
            .balena()
            .unwrap()
            .expect("balenaOS image");
        let info = &boot.image;
        assert_eq!(info.boot_partition, "resin-boot", "{}", path.display());
        assert!(!info.is_flasher);
        assert_eq!(info.device_type.as_deref(), Some("raspberrypi4-64"));
        assert_eq!(info.arch.as_deref(), Some("aarch64"));
        assert_eq!(info.os_version.as_deref(), Some("2026.7.2"));
        let config = info.config.as_ref().expect("config.json");
        assert_eq!(config.fleet_id, Some(42));
        assert_eq!(config.provisioning, Provisioning::ProvisioningKey);
        assert_eq!(boot.config.unwrap().bytes(), CONFIG.as_bytes());
    }
}

#[test]
fn unconfigured_and_flasher_images() {
    let dir = tempfile::tempdir().unwrap();
    let unconfigured = disk(&fat_partition(
        b"resin-boot ",
        &[("device-type.json", DEVICE_TYPE)],
    ));
    let boot = Image::open(write(dir.path(), "plain.img", &unconfigured))
        .unwrap()
        .balena()
        .unwrap()
        .unwrap();
    assert!(boot.config.is_none() && boot.image.config.is_none());

    let flasher = disk(&fat_partition(
        b"flash-boot ",
        &[("device-type.json", DEVICE_TYPE)],
    ));
    let boot = Image::open(write(dir.path(), "flasher.img", &flasher))
        .unwrap()
        .balena()
        .unwrap()
        .unwrap();
    assert!(boot.image.is_flasher);
    assert_eq!(boot.image.boot_partition, "flash-boot");
}

#[test]
fn other_images_are_not_balena() {
    let dir = tempfile::tempdir().unwrap();
    let other = disk(&fat_partition(
        b"bootfs     ",
        &[("cmdline.txt", "console=tty1")],
    ));
    let image = Image::open(write(dir.path(), "raspios.img", &other)).unwrap();
    assert!(image.balena().unwrap().is_none());
}
