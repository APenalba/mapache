//! The list at the start of an area: a file with the blocks of a part of the world, one pack
//! after another. With it the phone asks the server for the bytes of one block.
//!
//! ```text
//! "MAPBLK", u16 version, u32 build date as in the index, u32 number of blocks
//! blocks   8 bytes each: u16 x, u16 y, u32 length; in the order of their packs, row by row
//! packs
//! ```

use super::{BlockId, bytes::Reader};
use std::{collections::HashMap, ops::Range};

const MAGIC: &[u8; 6] = b"MAPBLK";
const VERSION: u16 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// As in the index.
    pub build_date: u32,
    blocks: HashMap<BlockId, Range<u64>>,
}

impl Table {
    /// `None` if the bytes are not a whole table. Whatever follows it is ignored.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let mut reader = Reader(bytes);
        if reader.take(MAGIC.len())? != MAGIC || reader.u16()? != VERSION {
            return None;
        }
        let build_date = reader.u32()?;
        let count = reader.u32()? as usize;
        let entries = reader.take(count.checked_mul(8)?)?;
        let mut at = (bytes.len() - reader.0.len()) as u64;
        let mut blocks = HashMap::new();
        for entry in entries.as_chunks::<8>().0 {
            let mut entry = Reader(entry);
            let (x, y) = (entry.u16()?.into(), entry.u16()?.into());
            let end = at + u64::from(entry.u32()?);
            blocks.insert(BlockId { x, y }, at..end);
            at = end;
        }
        Some(Self { build_date, blocks })
    }

    /// The table of packs with these lengths.
    pub fn write(build_date: u32, blocks: &[(BlockId, u32)]) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend(VERSION.to_le_bytes());
        bytes.extend(build_date.to_le_bytes());
        bytes.extend((blocks.len() as u32).to_le_bytes());
        for (id, length) in blocks {
            bytes.extend((id.x as u16).to_le_bytes());
            bytes.extend((id.y as u16).to_le_bytes());
            bytes.extend(length.to_le_bytes());
        }
        bytes
    }

    /// Where the pack of a block is in the file, if it has one.
    pub fn find(&self, id: BlockId) -> Option<Range<u64>> {
        self.blocks.get(&id).cloned()
    }

    pub fn blocks(&self) -> impl Iterator<Item = (BlockId, Range<u64>)> {
        self.blocks.iter().map(|(id, range)| (*id, range.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_each_pack_and_refuses_half_a_table() {
        let [a, b] = [(1, 2), (511, 2)].map(|(x, y)| BlockId { x, y });
        let bytes = Table::write(20260102, &[(a, 10), (b, 5)]);
        let start = bytes.len() as u64;
        let table = Table::read(&[&bytes[..], &[0; 15]].concat()).unwrap();
        assert_eq!(table.build_date, 20260102);
        assert_eq!(table.find(a), Some(start..start + 10));
        assert_eq!(table.find(b), Some(start + 10..start + 15));
        assert_eq!(table.find(BlockId { x: 2, y: 2 }), None);
        for length in 0..bytes.len() {
            assert_eq!(Table::read(&bytes[..length]), None);
        }
        let mut endless = bytes;
        endless[12..16].fill(0xff);
        assert_eq!(Table::read(&endless), None);
    }
}
