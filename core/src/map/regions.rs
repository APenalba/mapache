//! What the rider can download before leaving: countries and their regions.

use super::BlockId;
use serde_json::Value;

pub struct Region {
    pub id: String,
    /// Two letters.
    pub country: String,
    pub name: String,
    pub blocks: Vec<BlockId>,
    pub bytes: u64,
}

/// What the app shows of a region.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionState {
    pub id: String,
    pub country: String,
    pub name: String,
    pub bytes: u64,
    /// Blocks on the phone and in all.
    pub kept: usize,
    pub count: usize,
    pub is_downloading: bool,
}

/// Reads the list `tools/mapper` makes.
pub fn read(json: &[u8]) -> Option<Vec<Region>> {
    let json: Value = serde_json::from_slice(json).ok()?;
    let text = |value: &Value| Some(value.as_str()?.to_owned());
    let region = |region: &Value| {
        let mut bytes = 0;
        let mut blocks = vec![];
        for block in region["blocks"].as_array()? {
            blocks.push(BlockId {
                x: block[0].as_u64()? as u32,
                y: block[1].as_u64()? as u32,
            });
            bytes += block[2].as_u64()?;
        }
        Some(Region {
            id: text(&region["id"])?,
            country: text(&region["country"])?,
            name: text(&region["name"])?,
            blocks,
            bytes,
        })
    };
    json["regions"].as_array()?.iter().map(region).collect()
}
