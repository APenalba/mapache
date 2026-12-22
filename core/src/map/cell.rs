//! What a cell of the map holds, whichever source it came from.

use crate::geo::World;
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// Everything, in cells of about 1.6 km.
    Detail,
    /// Motorways to tertiary roads and the larger areas, in cells of about 13 km.
    Overview,
}

impl Level {
    /// The web map zoom whose tiles are this level's cells.
    pub const fn zoom(self) -> u32 {
        match self {
            Self::Detail => 14,
            Self::Overview => 11,
        }
    }
}

/// A web map tile of the zoom of its level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellId {
    pub level: Level,
    pub x: u32,
    pub y: u32,
}

impl CellId {
    pub fn at(level: Level, position: World) -> Self {
        let shift = 32 - level.zoom();
        Self {
            level,
            x: position.x >> shift,
            y: position.y >> shift,
        }
    }

    /// The north-west corner.
    pub fn origin(self) -> World {
        let shift = 32 - self.level.zoom();
        World {
            x: self.x << shift,
            y: self.y << shift,
        }
    }

    /// Side of the cell in [`World`] units.
    pub const fn size(self) -> u32 {
        1 << (32 - self.level.zoom())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub id: CellId,
    /// The points of every road and ring, one after the other.
    pub points: Vec<World>,
    /// The start and end of every ring in `points`.
    pub rings: Vec<Range<u32>>,
    /// Least important first, so drawing them in order leaves the main ones on top.
    pub roads: Vec<Road>,
    /// In drawing order: built-up, forest, water.
    pub areas: Vec<Area>,
    pub places: Vec<Place>,
}

/// Roads meet where they share a point. One that leaves the cell ends on its border, at the very
/// point where the neighbour's part begins.
#[derive(Clone, Debug, PartialEq)]
pub struct Road {
    /// In [`Cell::points`]; see [`Cell::line`].
    pub points: Range<u32>,
    pub class: RoadClass,
    /// A slip road of its class.
    pub link: bool,
    /// Only open in the direction of its points.
    pub oneway: bool,
    pub tunnel: bool,
    pub bridge: bool,
    pub roundabout: bool,
    /// Along the points and against them. `None` when unknown.
    pub limits: [Option<SpeedLimit>; 2],
    pub name: Option<Arc<str>>,
    /// Road number, such as `A 1`.
    pub reference: Option<Arc<str>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum RoadClass {
    /// Car parks, access roads and the like. For matching, not for drawing.
    Service,
    Minor,
    Tertiary,
    Secondary,
    Primary,
    Trunk,
    Motorway,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpeedLimit {
    /// `None` where any speed is legal, as on parts of the German motorways.
    pub kmh: Option<u8>,
    /// Not signposted as far as the map knows: the country's rule for such a road.
    pub assumed: bool,
}

/// A filled shape. Its rings follow the even-odd rule, so inner ones are holes. They reach a few
/// metres past the cell to leave no seam between neighbours.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub kind: AreaKind,
    /// In [`Cell::rings`]; see [`Cell::rings_of`].
    pub rings: Range<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum AreaKind {
    BuiltUp,
    Forest,
    Water,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub position: World,
    pub kind: PlaceKind,
    /// 0 for the largest places, growing as they get smaller.
    pub rank: u8,
    pub name: Arc<str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum PlaceKind {
    City,
    Town,
    Village,
    Suburb,
}

impl Cell {
    pub fn empty(id: CellId) -> Self {
        Self {
            id,
            points: Vec::new(),
            rings: Vec::new(),
            roads: Vec::new(),
            areas: Vec::new(),
            places: Vec::new(),
        }
    }

    pub fn line(&self, road: &Road) -> &[World] {
        slice(&self.points, &road.points)
    }

    pub fn rings_of(&self, area: &Area) -> impl Iterator<Item = &[World]> {
        let rings = slice(&self.rings, &area.rings);
        rings.iter().map(|ring| slice(&self.points, ring))
    }
}

fn slice<'a, T>(items: &'a [T], range: &Range<u32>) -> &'a [T] {
    items
        .get(range.start as usize..range.end as usize)
        .unwrap_or_default()
}
