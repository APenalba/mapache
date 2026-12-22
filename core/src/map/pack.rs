//! The offline map: one file, built by `tools/mapper`, read in place.
//!
//! ```text
//! header   "TRZMAP", u16 version, u32 build date as yyyymmdd,
//!          4 × u32 bounds (west, north, east, south in World units), 6 × u32 section lengths
//! sections attribution (UTF-8), road styles, labels, cameras, detail grid, overview grid
//! styles   u32 each: bits 0-3 class, 4 link, 5 one-way, 6 tunnel, 7 bridge, 8 roundabout,
//!          9-16 limit along the points, 17-24 limit against them (0 unknown, 255 none),
//!          25 and 26 whether those are assumed
//! labels   text name, text number
//! cameras  20 bytes each: u64 id, u32 x, u32 y, u16 heading in degrees (65535 unknown),
//!          u8 limit (0 unknown), u8 kind
//! grid     4 × u32 x, y, width, height in cells; u32 end of each cell, row by row; the cells
//! cell     label list: count, ids as differences from the one before
//!          roads: count; style, 1 + index in the label list or 0, points
//!          areas: count; kind, number of rings, points of each
//!          places: count; kind, rank, text, point
//! points   count, then differences from the point before, x and y
//! text     length, UTF-8
//! ```
//!
//! Numbers without a size are varints, signed ones zigzag. A cell is 4096 units wide, 0.4 m each
//! in the detail level, and areas use steps of [`AREA_STEP`] units. The point before the first
//! of a line or ring is the last one of the previous line or ring, or the cell's corner.

use super::{
    Area, AreaKind, Cell, CellId, Level, Place, PlaceKind, Road, RoadClass, SpeedLimit,
    bytes::Reader,
};
use crate::{
    alert::{Alert, AlertKind},
    geo::World,
};
use std::sync::Arc;

pub const MAGIC: &[u8; 6] = b"TRZMAP";
pub const VERSION: u16 = 1;
/// Units along the side of a cell. Vector tiles use the same grid.
pub const CELL_UNITS: i32 = 4096;
pub const AREA_STEP: i32 = 4;

/// [`World`] units per cell unit, as a shift.
pub const fn unit_shift(level: Level) -> u32 {
    32 - level.zoom() - CELL_UNITS.ilog2()
}

pub struct Pack {
    bytes: Bytes,
    build_date: u32,
    north_west: World,
    south_east: World,
    attribution: String,
    styles: Vec<Style>,
    labels: Vec<Label>,
    cameras: Vec<Alert>,
    grids: [Grid; 2],
}

type Bytes = Box<dyn AsRef<[u8]> + Send + Sync>;

struct Grid {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    /// Where the table of ends and the cells begin in the file.
    ends: usize,
    cells: usize,
}

#[derive(Clone, Copy)]
struct Style {
    class: RoadClass,
    flags: u32,
    limits: [Option<SpeedLimit>; 2],
}

#[derive(Clone, Default)]
struct Label {
    name: Option<Arc<str>>,
    reference: Option<Arc<str>>,
}

impl Pack {
    /// Takes anything that holds the file: a buffer or a memory map. `None` if it is not a pack
    /// this version can read.
    pub fn open(bytes: impl AsRef<[u8]> + Send + Sync + 'static) -> Option<Self> {
        let bytes: Bytes = Box::new(bytes);
        let file: &[u8] = (*bytes).as_ref();
        let mut header = Reader(file);
        if header.take(MAGIC.len())? != MAGIC || header.u16()? != VERSION {
            return None;
        }
        let build_date = header.u32()?;
        let mut corner = || {
            Some(World {
                x: header.u32()?,
                y: header.u32()?,
            })
        };
        let (north_west, south_east) = (corner()?, corner()?);
        let mut lengths = [0; 6];
        for length in &mut lengths {
            *length = header.u32()? as usize;
        }
        let mut sections = [(0, [].as_slice()); 6];
        for (section, length) in sections.iter_mut().zip(lengths) {
            *section = (file.len() - header.0.len(), header.take(length)?);
        }
        let [attribution, styles, labels, cameras, detail, overview] = sections;
        Some(Self {
            build_date,
            north_west,
            south_east,
            attribution: std::str::from_utf8(attribution.1).ok()?.to_owned(),
            styles: styles
                .1
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bits| style(u32::from_le_bytes(*bits)))
                .collect::<Option<_>>()?,
            labels: read_labels(labels.1)?,
            cameras: read_cameras(cameras.1)?,
            grids: [grid(detail)?, grid(overview)?],
            bytes,
        })
    }

    /// The day it was made, as yyyymmdd.
    pub fn build_date(&self) -> u32 {
        self.build_date
    }

    /// The north-west and south-east corners of what it covers.
    pub fn bounds(&self) -> (World, World) {
        (self.north_west, self.south_east)
    }

    /// Whom to thank where the map is shown.
    pub fn attribution(&self) -> &str {
        &self.attribution
    }

    /// Fixed cameras, also those of the countries around the map. The id of a section's end is
    /// that of its start plus one; some French sections have only a start.
    pub fn cameras(&self) -> &[Alert] {
        &self.cameras
    }

    /// `None` outside the pack, or if the cell is damaged.
    pub fn cell(&self, id: CellId) -> Option<Cell> {
        self.decode(id, self.cell_bytes(id)?)
    }

    pub fn covers(&self, id: CellId) -> bool {
        self.cell_bytes(id).is_some()
    }

    fn cell_bytes(&self, id: CellId) -> Option<&[u8]> {
        let grid = &self.grids[id.level as usize];
        let column = id.x.checked_sub(grid.x).filter(|c| *c < grid.width)?;
        let row = id.y.checked_sub(grid.y).filter(|r| *r < grid.height)?;
        let index = row as usize * grid.width as usize + column as usize;
        let file: &[u8] = (*self.bytes).as_ref();
        let end = |index: usize| Reader(file.get(grid.ends + 4 * index..)?).u32();
        let from = index.checked_sub(1).map_or(Some(0), end)? as usize;
        file.get(grid.cells + from..grid.cells + end(index)? as usize)
    }

    fn decode(&self, id: CellId, bytes: &[u8]) -> Option<Cell> {
        let mut cell = Cell::empty(id);
        let mut bytes = Reader(bytes);
        if bytes.is_empty() {
            return Some(cell);
        }
        let mut pen = Pen {
            origin: id.origin(),
            shift: unit_shift(id.level),
            at: [0, 0],
        };

        let mut labels = vec![Label::default()];
        let mut label = 0_u64;
        for _ in 0..bytes.count()? {
            label = label.wrapping_add(bytes.varint()?);
            labels.push(self.labels.get(usize::try_from(label).ok()?)?.clone());
        }
        let roads = bytes.count()?;
        cell.roads.reserve(roads);
        cell.points.reserve(bytes.0.len() / 2);
        for _ in 0..roads {
            let style = self.styles.get(usize::try_from(bytes.varint()?).ok()?)?;
            let label = labels.get(usize::try_from(bytes.varint()?).ok()?)?;
            let start = cell.points.len() as u32;
            pen.draw(&mut bytes, 1, &mut cell.points)?;
            let flag = |bit: u32| style.flags >> bit & 1 == 1;
            cell.roads.push(Road {
                points: start..cell.points.len() as u32,
                class: style.class,
                link: flag(4),
                oneway: flag(5),
                tunnel: flag(6),
                bridge: flag(7),
                roundabout: flag(8),
                limits: style.limits,
                name: label.name.clone(),
                reference: label.reference.clone(),
            });
        }

        for _ in 0..bytes.count()? {
            let kind = area_kind(bytes.byte()?)?;
            let first = cell.rings.len() as u32;
            for _ in 0..bytes.count()? {
                let start = cell.points.len() as u32;
                pen.draw(&mut bytes, AREA_STEP, &mut cell.points)?;
                cell.rings.push(start..cell.points.len() as u32);
            }
            let rings = first..cell.rings.len() as u32;
            cell.areas.push(Area { kind, rings });
        }

        for _ in 0..bytes.count()? {
            cell.places.push(Place {
                kind: place_kind(bytes.byte()?)?,
                rank: bytes.byte()?,
                name: text(&mut bytes)?.into(),
                position: pen.step(&mut bytes, 1)?,
            });
        }
        cell.points.shrink_to_fit();
        Some(cell)
    }
}

/// Follows the differences between points across a cell.
struct Pen {
    origin: World,
    shift: u32,
    at: [i32; 2],
}

impl Pen {
    fn step(&mut self, bytes: &mut Reader, scale: i32) -> Option<World> {
        for axis in &mut self.at {
            // Lines and areas share the pen, so areas start from a multiple of their step.
            let from = axis.div_euclid(scale);
            *axis = from.wrapping_add(bytes.zigzag()?).wrapping_mul(scale);
        }
        Some(World {
            x: self.origin.x.wrapping_add_signed(self.at[0] << self.shift),
            y: self.origin.y.wrapping_add_signed(self.at[1] << self.shift),
        })
    }

    fn draw(&mut self, bytes: &mut Reader, scale: i32, points: &mut Vec<World>) -> Option<()> {
        for _ in 0..bytes.count()? {
            points.push(self.step(bytes, scale)?);
        }
        Some(())
    }
}

fn grid((offset, bytes): (usize, &[u8])) -> Option<Grid> {
    let mut reader = Reader(bytes);
    let [x, y, width, height] = [reader.u32()?, reader.u32()?, reader.u32()?, reader.u32()?];
    let table = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    reader.take(table)?;
    Some(Grid {
        x,
        y,
        width,
        height,
        ends: offset + 16,
        cells: offset + 16 + table,
    })
}

fn style(bits: u32) -> Option<Style> {
    let limit = |shift: u32, assumed: u32| match (bits >> shift) as u8 {
        0 => None,
        kmh => Some(SpeedLimit {
            kmh: (kmh != u8::MAX).then_some(kmh),
            assumed: bits >> assumed & 1 == 1,
        }),
    };
    Some(Style {
        class: road_class(bits & 15)?,
        flags: bits,
        limits: [limit(9, 25), limit(17, 26)],
    })
}

fn read_labels(bytes: &[u8]) -> Option<Vec<Label>> {
    let mut bytes = Reader(bytes);
    let mut labels = Vec::new();
    while !bytes.is_empty() {
        let mut part = || {
            let text = text(&mut bytes)?;
            Some((!text.is_empty()).then(|| text.into()))
        };
        labels.push(Label {
            name: part()?,
            reference: part()?,
        });
    }
    Some(labels)
}

fn read_cameras(bytes: &[u8]) -> Option<Vec<Alert>> {
    let camera = |bytes: &[u8; 20]| {
        let mut bytes = Reader(bytes);
        Some(Alert {
            id: bytes.u64()?,
            position: World {
                x: bytes.u32()?,
                y: bytes.u32()?,
            },
            heading_deg: Some(bytes.u16()?).filter(|h| *h < 360).map(f32::from),
            limit_kmh: Some(bytes.byte()?).filter(|limit| *limit != 0),
            kind: match bytes.byte()? {
                0 => AlertKind::SpeedCamera,
                1 => AlertKind::RedLightCamera,
                2 => AlertKind::SectionStart,
                3 => AlertKind::SectionEnd,
                _ => return None,
            },
            confirmations: 0,
        })
    };
    bytes.as_chunks().0.iter().map(camera).collect()
}

fn text<'a>(bytes: &mut Reader<'a>) -> Option<&'a str> {
    std::str::from_utf8(bytes.chunk()?).ok()
}

fn road_class(code: u32) -> Option<RoadClass> {
    use RoadClass::*;
    let classes = [
        Service, Minor, Tertiary, Secondary, Primary, Trunk, Motorway,
    ];
    classes.get(code as usize).copied()
}

fn area_kind(code: u8) -> Option<AreaKind> {
    use AreaKind::*;
    [BuiltUp, Forest, Water].get(usize::from(code)).copied()
}

fn place_kind(code: u8) -> Option<PlaceKind> {
    use PlaceKind::*;
    [City, Town, Village, Suburb]
        .get(usize::from(code))
        .copied()
}
