//! What the rider can download before leaving: countries and their regions.

use super::BlockId;
use serde_json::Value;

pub struct Region {
    pub id: String,
    /// Two letters each. Some neighbours come together, and a few islands have none.
    pub countries: Vec<String>,
    /// Not a part of another one in the list.
    pub is_whole: bool,
    pub name: String,
    pub blocks: Vec<BlockId>,
    pub bytes: u64,
}

/// What the app shows of a region.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionState {
    pub id: String,
    pub countries: Vec<String>,
    pub is_whole: bool,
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
        let mut blocks = vec![];
        for run in region["blocks"].as_array()? {
            let number = |index: usize| {
                let number = run[index]
                    .as_u64()
                    .filter(|n| *n <= u64::from(BlockId::ACROSS));
                Some(number? as u32)
            };
            let (x, y, count) = (number(0)?, number(1)?, number(2)?);
            blocks.extend((x..x + count).map(|x| BlockId { x, y }));
        }
        let countries = region["countries"].as_array()?.iter().map(text);
        Some(Region {
            id: text(&region["id"])?,
            countries: countries.collect::<Option<_>>()?,
            is_whole: region["parent"].is_null(),
            name: text(&region["name"])?,
            blocks,
            bytes: region["bytes"].as_u64()?,
        })
    };
    json["regions"].as_array()?.iter().map(region).collect()
}
