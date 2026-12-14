//! Etcher image metadata: `.meta/manifest.json` and `.meta/image.bmap`
//! inside zip archives (`etcher-sdk/lib/source-destination/zip.ts`).

use quick_xml::Reader;
use quick_xml::events::Event as XmlEvent;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Fields read from `.meta/manifest.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub name: Option<String>,
    pub bytes_to_zero_out_from_the_beginning: Option<u64>,
    pub checksum: Option<String>,
    pub checksum_type: Option<String>,
    pub recommended_drive_size: Option<u64>,
    pub release_notes_url: Option<String>,
    pub support_url: Option<String>,
    pub url: Option<String>,
    pub version: Option<String>,
}

/// One mapped range of blocks, inclusive, in units of `BlockMap::block_size`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlockRange {
    pub start: u64,
    pub end: u64,
    pub checksum: Option<String>,
}

/// A parsed bmap file (https://github.com/intel/bmap-tools).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BlockMap {
    pub version: String,
    pub image_size: u64,
    pub block_size: u64,
    pub blocks_count: u64,
    pub mapped_blocks_count: u64,
    pub checksum_type: Option<String>,
    pub ranges: Vec<BlockRange>,
}

impl BlockMap {
    /// Total bytes covered by mapped ranges, capped at the image size.
    pub fn mapped_bytes(&self) -> u64 {
        self.ranges
            .iter()
            .map(|r| {
                let start = r.start * self.block_size;
                let end = ((r.end + 1) * self.block_size).min(self.image_size);
                end.saturating_sub(start)
            })
            .sum()
    }

    /// Mapped ranges as sorted, merged, non-overlapping byte extents
    /// (`start..end`), for skipping unmapped regions while writing. Ranges
    /// are not guaranteed sorted or disjoint in the bmap file itself.
    pub fn mapped_byte_ranges(&self) -> Vec<(u64, u64)> {
        let mut byte_ranges: Vec<(u64, u64)> = self
            .ranges
            .iter()
            .map(|r| {
                let start = r.start * self.block_size;
                let end = ((r.end + 1) * self.block_size).min(self.image_size);
                (start, end)
            })
            .filter(|&(start, end)| end > start)
            .collect();
        byte_ranges.sort_unstable_by_key(|&(start, _)| start);

        let mut merged: Vec<(u64, u64)> = Vec::with_capacity(byte_ranges.len());
        for (start, end) in byte_ranges {
            if let Some(last) = merged.last_mut()
                && start <= last.1
            {
                last.1 = last.1.max(end);
            } else {
                merged.push((start, end));
            }
        }
        merged
    }

    pub fn parse(xml: &str) -> Result<Self, String> {
        let mut reader = Reader::from_str(xml);
        let mut path: Vec<String> = Vec::new();
        let mut map = BlockMap {
            version: String::new(),
            image_size: 0,
            block_size: 0,
            blocks_count: 0,
            mapped_blocks_count: 0,
            checksum_type: None,
            ranges: Vec::new(),
        };
        let mut range_checksum = None;
        loop {
            match reader.read_event().map_err(|e| e.to_string())? {
                XmlEvent::Start(e) => {
                    let tag = e.name().as_ref().to_string();
                    for attr in e.attributes().flatten() {
                        let key = attr.key.as_ref();
                        let value = attr.value.to_string();
                        match (tag.as_str(), key) {
                            ("bmap", "version") => map.version = value,
                            ("Range", "chksum" | "sha1") => range_checksum = Some(value),
                            _ => {}
                        }
                    }
                    path.push(tag);
                }
                XmlEvent::End(_) => {
                    path.pop();
                }
                XmlEvent::Text(t) => {
                    let text = t.as_ref().trim().to_string();
                    if text.is_empty() {
                        continue;
                    }
                    let num = || text.parse::<u64>().map_err(|e| format!("{text}: {e}"));
                    match path.last().map(String::as_str) {
                        Some("ImageSize") => map.image_size = num()?,
                        Some("BlockSize") => map.block_size = num()?,
                        Some("BlocksCount") => map.blocks_count = num()?,
                        Some("MappedBlocksCount") => map.mapped_blocks_count = num()?,
                        Some("ChecksumType") => map.checksum_type = Some(text),
                        Some("Range") => {
                            let (start, end) = match text.split_once('-') {
                                Some((a, b)) => (a.trim().parse(), b.trim().parse()),
                                None => (text.parse(), text.parse()),
                            };
                            map.ranges.push(BlockRange {
                                start: start.map_err(|e| format!("{text}: {e}"))?,
                                end: end.map_err(|e| format!("{text}: {e}"))?,
                                checksum: range_checksum.take(),
                            });
                        }
                        _ => {}
                    }
                }
                XmlEvent::Eof => break,
                _ => {}
            }
        }
        if map.block_size == 0 {
            return Err("bmap has no BlockSize".into());
        }
        Ok(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(block_size: u64, image_size: u64, ranges: &[(u64, u64)]) -> BlockMap {
        BlockMap {
            version: "2.0".into(),
            image_size,
            block_size,
            blocks_count: image_size / block_size,
            mapped_blocks_count: 0,
            checksum_type: None,
            ranges: ranges
                .iter()
                .map(|&(start, end)| BlockRange {
                    start,
                    end,
                    checksum: None,
                })
                .collect(),
        }
    }

    #[test]
    fn merges_adjacent_ranges_and_sorts_unordered_input() {
        // Blocks 0-1 and 2-2 are adjacent (no gap); block 4 is separate.
        let m = map(512, 10 * 512, &[(4, 4), (0, 1), (2, 2)]);
        assert_eq!(m.mapped_byte_ranges(), vec![(0, 1536), (2048, 2560)]);
    }

    #[test]
    fn caps_the_last_range_at_the_image_size() {
        let m = map(512, 1500, &[(0, 3)]); // blocks 0..=3 would be 2048 bytes
        assert_eq!(m.mapped_byte_ranges(), vec![(0, 1500)]);
    }

    #[test]
    fn mapped_byte_ranges_matches_mapped_bytes() {
        let m = map(512, 10 * 512, &[(0, 1), (3, 3)]);
        let total: u64 = m
            .mapped_byte_ranges()
            .iter()
            .map(|&(start, end)| end - start)
            .sum();
        assert_eq!(total, m.mapped_bytes());
    }
}
