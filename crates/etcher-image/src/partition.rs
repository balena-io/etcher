//! Minimal MBR/GPT parser, enough to list partitions and estimate the size
//! of compressed images (the role `partitioninfo` plays for etcher-sdk).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Reads exactly `buf.len()` bytes at a byte offset of the disk image.
pub type ReadAt<'a> = dyn FnMut(u64, &mut [u8]) -> std::io::Result<()> + 'a;

const SECTOR: u64 = 512;
const MBR_EXTENDED_TYPES: &[u8] = &[0x05, 0x0f, 0x85];
const GPT_PROTECTIVE: u8 = 0xee;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PartitionTableKind {
    Mbr,
    Gpt,
}

/// MBR partitions have a numeric type, GPT partitions a type GUID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum PartitionType {
    Mbr(u8),
    Gpt(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Partition {
    pub index: u32,
    pub offset: u64,
    pub size: u64,
    #[serde(rename = "type")]
    pub kind: PartitionType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartitionTable {
    #[serde(rename = "type")]
    pub kind: PartitionTableKind,
    pub partitions: Vec<Partition>,
}

impl PartitionTable {
    /// The end of the last partition, which is the minimum image size.
    pub fn last_byte(&self) -> Option<u64> {
        self.partitions.iter().map(|p| p.offset + p.size).max()
    }

    /// Parses a partition table from the first bytes of a disk image.
    /// `read_at` is used to follow extended (logical) MBR partitions, which
    /// can live anywhere on the disk; pass `None` for non-seekable streams.
    pub fn parse(head: &[u8], read_at: Option<&mut ReadAt<'_>>) -> Option<Self> {
        if head.len() < 512 || head[510] != 0x55 || head[511] != 0xaa {
            return None;
        }
        let entries = mbr_entries(&head[..512]);
        if entries.iter().any(|e| e.kind == GPT_PROTECTIVE) {
            return parse_gpt(head);
        }
        let mut partitions = Vec::new();
        let mut extended = None;
        for (i, e) in entries.iter().enumerate() {
            if e.kind == 0 || e.sectors == 0 {
                continue;
            }
            partitions.push(Partition {
                index: i as u32 + 1,
                offset: e.lba * SECTOR,
                size: e.sectors * SECTOR,
                kind: PartitionType::Mbr(e.kind),
                guid: None,
                name: None,
            });
            if MBR_EXTENDED_TYPES.contains(&e.kind) {
                extended = Some(e.lba);
            }
        }
        if let (Some(ext_lba), Some(read_at)) = (extended, read_at) {
            partitions.extend(logical_partitions(ext_lba, read_at));
        }
        Some(Self {
            kind: PartitionTableKind::Mbr,
            partitions,
        })
    }
}

struct MbrEntry {
    kind: u8,
    lba: u64,
    sectors: u64,
}

fn mbr_entries(sector: &[u8]) -> Vec<MbrEntry> {
    (0..4)
        .map(|i| {
            let e = &sector[446 + i * 16..446 + (i + 1) * 16];
            MbrEntry {
                kind: e[4],
                lba: u32::from_le_bytes(e[8..12].try_into().unwrap()) as u64,
                sectors: u32::from_le_bytes(e[12..16].try_into().unwrap()) as u64,
            }
        })
        .collect()
}

/// Walks the EBR chain of an extended partition. Logical partitions are
/// numbered from 5, as Linux and `partitioninfo` do.
fn logical_partitions(ext_lba: u64, read_at: &mut ReadAt<'_>) -> Vec<Partition> {
    let mut out = Vec::new();
    let mut ebr_lba = ext_lba;
    let mut buf = [0u8; 512];
    // Bound the walk so a corrupt chain cannot loop forever.
    for index in 5..133 {
        if read_at(ebr_lba * SECTOR, &mut buf).is_err() || buf[510] != 0x55 || buf[511] != 0xaa {
            break;
        }
        let entries = mbr_entries(&buf);
        let (this, next) = (&entries[0], &entries[1]);
        if this.kind != 0 && this.sectors != 0 {
            out.push(Partition {
                index,
                offset: (ebr_lba + this.lba) * SECTOR,
                size: this.sectors * SECTOR,
                kind: PartitionType::Mbr(this.kind),
                guid: None,
                name: None,
            });
        }
        if next.kind == 0 || next.lba == 0 {
            break;
        }
        ebr_lba = ext_lba + next.lba;
    }
    out
}

fn parse_gpt(head: &[u8]) -> Option<PartitionTable> {
    // Try 512-byte sectors first, then 4K-native disks.
    for sector in [512u64, 4096] {
        let hdr_start = sector as usize;
        let Some(hdr) = head.get(hdr_start..hdr_start + 92) else {
            continue;
        };
        if &hdr[0..8] != b"EFI PART" {
            continue;
        }
        let entries_lba = u64::from_le_bytes(hdr[72..80].try_into().unwrap());
        let count = u32::from_le_bytes(hdr[80..84].try_into().unwrap()) as usize;
        let entry_size = u32::from_le_bytes(hdr[84..88].try_into().unwrap()) as usize;
        if entry_size < 128 {
            return None;
        }
        let mut partitions = Vec::new();
        for i in 0..count.min(256) {
            let start = (entries_lba * sector) as usize + i * entry_size;
            let Some(e) = head.get(start..start + 128) else {
                break;
            };
            if e[0..16].iter().all(|b| *b == 0) {
                continue;
            }
            let first = u64::from_le_bytes(e[32..40].try_into().unwrap());
            let last = u64::from_le_bytes(e[40..48].try_into().unwrap());
            let name_utf16: Vec<u16> = e[56..128]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .take_while(|c| *c != 0)
                .collect();
            partitions.push(Partition {
                index: i as u32 + 1,
                offset: first * sector,
                size: (last + 1 - first) * sector,
                kind: PartitionType::Gpt(format_guid(&e[0..16])),
                guid: Some(format_guid(&e[16..32])),
                name: Some(String::from_utf16_lossy(&name_utf16)),
            });
        }
        return Some(PartitionTable {
            kind: PartitionTableKind::Gpt,
            partitions,
        });
    }
    None
}

/// Formats a GPT GUID (mixed-endian on disk) as an upper-case string.
fn format_guid(b: &[u8]) -> String {
    format!(
        "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{}",
        u32::from_le_bytes(b[0..4].try_into().unwrap()),
        u16::from_le_bytes(b[4..6].try_into().unwrap()),
        u16::from_le_bytes(b[6..8].try_into().unwrap()),
        b[8],
        b[9],
        b[10..16]
            .iter()
            .map(|x| format!("{x:02X}"))
            .collect::<String>()
    )
}
