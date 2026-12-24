//! What the server has: the areas of the world and the file each one is in now.

use super::BlockId;
use serde_json::Value;

pub struct Index {
    areas: Vec<Area>,
}

/// A rectangle of blocks that share a file.
#[derive(Clone, PartialEq)]
pub struct Area {
    /// The first block and the one past the last.
    bounds: [u32; 4],
    pub file: String,
    /// When it was made, as yymmddhhmm. Before it was yyyymmdd, which is always less.
    pub date: u32,
    /// Bytes at the start of the file that say where each block is.
    pub table: u64,
}

impl Index {
    pub fn read(json: &[u8]) -> Option<Self> {
        let json: Value = serde_json::from_slice(json).ok()?;
        if json["format"] != 1 {
            return None;
        }
        let number = |value: &Value| u32::try_from(value.as_u64()?).ok();
        let area = |area: &Value| {
            let bounds = area["bounds"].as_array()?.iter().map(number);
            let file = area["file"].as_str()?;
            let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
            Some(Area {
                bounds: bounds.collect::<Option<Vec<_>>>()?.try_into().ok()?,
                file: file.chars().all(is_plain).then(|| file.to_owned())?,
                date: number(&area["date"])?,
                table: number(&area["table"])?.into(),
            })
        };
        let areas = json["areas"].as_array()?.iter().map(area);
        Some(Self {
            areas: areas.collect::<Option<_>>()?,
        })
    }

    /// `None` where there is no map: the sea, mostly.
    pub fn area(&self, id: BlockId) -> Option<&Area> {
        self.areas.iter().find(|area| {
            let [x0, y0, x1, y1] = area.bounds;
            (x0..x1).contains(&id.x) && (y0..y1).contains(&id.y)
        })
    }

    pub fn has_file(&self, name: &str) -> bool {
        self.areas.iter().any(|area| area.file == name)
    }
}

impl Area {
    pub fn first_block(&self) -> BlockId {
        let [x, y, ..] = self.bounds;
        BlockId { x, y }
    }
}
