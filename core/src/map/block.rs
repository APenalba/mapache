use super::{CellId, Level};
use crate::geo::World;

const ZOOM: u32 = 9;

/// A square of the map in a file of its own, a [`Pack`](super::Pack), small enough to download on
/// the way: some 50 km a side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockId {
    pub x: u32,
    pub y: u32,
}

impl BlockId {
    pub fn at(position: World) -> Self {
        let shift = 32 - ZOOM;
        Self {
            x: position.x >> shift,
            y: position.y >> shift,
        }
    }

    /// Its first cell of the overview, and the one after the last.
    pub fn cells(self) -> [(u32, u32); 2] {
        let shift = Level::Overview.zoom() - ZOOM;
        [0, 1].map(|end| ((self.x + end) << shift, (self.y + end) << shift))
    }

    pub fn file_name(self) -> String {
        format!("{ZOOM}-{}-{}.pack", self.x, self.y)
    }

    /// The north-west corner and the south-east one.
    pub fn corners(self) -> [World; 2] {
        let level = Level::Overview;
        self.cells().map(|(x, y)| CellId { level, x, y }.origin())
    }

    /// Metres to the nearest point of the block, zero inside.
    pub fn distance_to(self, position: World) -> f64 {
        let [first, end] = self.corners();
        let nearest = World {
            x: position.x.clamp(first.x, end.x),
            y: position.y.clamp(first.y, end.y),
        };
        position.distance_to(nearest)
    }
}
