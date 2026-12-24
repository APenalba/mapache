//! Turns roads, areas and places into the cells of each level.

use crate::cover::Cover;
use mapache_core::{
    geo::World,
    map::{
        AreaKind, CellId, Level, PlaceKind, RoadClass, SpeedLimit,
        pack::{AREA_STEP, CELL_UNITS, unit_shift},
        shape::{Point, Rect, clip_line, clip_ring, doubled_area, simplify, simplify_ring},
    },
};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Side of a cell in the steps of its areas, and how far these reach past it.
pub const AREA_SIDE: i32 = CELL_UNITS / AREA_STEP;
pub const OVERLAP: i32 = 2;

/// How a road looks and what it allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Style {
    pub class: RoadClass,
    pub link: bool,
    pub oneway: bool,
    pub tunnel: bool,
    pub bridge: bool,
    pub roundabout: bool,
    /// Kilometres per hour, 0 unknown, 255 none, and whether assumed.
    pub limits: [(u8, bool); 2],
}

/// Indexes that are equal where roads meet, with their positions.
pub type Nodes = Vec<(usize, World)>;

/// Name and number.
pub type Label = (String, String);

pub struct Road {
    pub style: Style,
    pub label: Label,
    pub nodes: Nodes,
}

pub struct Area {
    pub kind: AreaKind,
    pub rings: Vec<Vec<World>>,
}

pub struct Place {
    pub position: World,
    pub kind: PlaceKind,
    pub population: u32,
    pub name: String,
}

/// A cell in its own units, from its north-west corner.
#[derive(Default)]
pub struct Draft {
    pub roads: Vec<(Style, Label, Vec<Point>)>,
    /// In steps of `AREA_STEP` units.
    pub areas: Vec<(AreaKind, Vec<Vec<Point>>)>,
    pub places: Vec<(PlaceKind, u8, String, Point)>,
}

pub type Drafts = BTreeMap<(u32, u32), Draft>;

/// How much detail a level keeps. Tolerances in cell units for roads and in area steps for water:
/// a unit is 0.4 m in detail and 3 m in overview.
pub struct Finish {
    road_tolerance: f64,
    pub water_tolerance: f64,
    /// In square steps.
    pub smallest_water: f64,
    town: Cover,
    forest: Cover,
}

pub const fn finish(level: Level) -> Finish {
    match level {
        Level::Detail => Finish {
            road_tolerance: 2.5,
            water_tolerance: 2.0,
            smallest_water: 300.0,
            town: Cover {
                squares: 128,
                gap: 3,
                smallest: 100.0,
            },
            forest: Cover {
                squares: 128,
                gap: 1,
                smallest: 60.0,
            },
        },
        Level::Overview => Finish {
            road_tolerance: 1.2,
            water_tolerance: 1.0,
            smallest_water: 60.0,
            town: Cover {
                squares: 512,
                gap: 2,
                smallest: 100.0,
            },
            forest: Cover {
                squares: 512,
                gap: 1,
                smallest: 100.0,
            },
        },
    }
}

impl Style {
    pub fn limits_of(limits: [Option<SpeedLimit>; 2]) -> [(u8, bool); 2] {
        limits.map(|limit| match limit {
            None => (0, false),
            Some(limit) => (limit.kmh.unwrap_or(u8::MAX), limit.assumed),
        })
    }

    fn both_ways(&self) -> bool {
        !self.oneway && self.limits[0] == self.limits[1]
    }

    /// The overview is only drawn, so it keeps what changes the picture.
    fn overview(self) -> Option<Self> {
        let important = self.class >= RoadClass::Tertiary;
        let link_worth_it = !self.link || self.class >= RoadClass::Trunk;
        (important && link_worth_it).then_some(Self {
            oneway: false,
            bridge: false,
            roundabout: false,
            limits: [(0, false); 2],
            ..self
        })
    }
}

/// The cells of a level inside `bounds`, which are cells themselves: first and one past the last.
pub fn drafts(
    level: Level,
    bounds: [(u32, u32); 2],
    roads: &[Road],
    areas: &[Area],
    places: &[Place],
) -> Drafts {
    let mut drafts = Drafts::new();
    let kept = |cell: &(u32, u32)| {
        (bounds[0].0..bounds[1].0).contains(&cell.0) && (bounds[0].1..bounds[1].1).contains(&cell.1)
    };
    let finish = finish(level);
    let [first, end] = bounds.map(|cell| corner(cell, CELL_UNITS));
    let margin = 2 * CELL_UNITS;
    let is_near = |points: &mut dyn Iterator<Item = World>| {
        let (mut least, mut most) = ([i32::MAX; 2], [i32::MIN; 2]);
        for point in points {
            let point = rounded(point, unit_shift(level));
            for axis in 0..2 {
                least[axis] = least[axis].min(point[axis]);
                most[axis] = most[axis].max(point[axis]);
            }
        }
        (0..2).all(|i| most[i] >= first[i] - margin && least[i] <= end[i] + margin)
    };
    let near = |road: &&Road| is_near(&mut road.nodes.iter().map(|node| node.1));
    let roads = roads.iter().filter(near);

    let lines: Vec<Line> = match level {
        Level::Detail => roads.map(Line::from).collect(),
        Level::Overview => {
            let lines = roads.filter_map(|road| {
                Some(Line {
                    style: road.style.overview()?,
                    label: (String::new(), road.label.1.clone()),
                    nodes: road.nodes.clone(),
                })
            });
            lines.collect()
        }
    };
    let lines = join(lines);
    let mut uses: HashMap<usize, u32> = HashMap::new();
    for node in lines.iter().flat_map(|line| &line.nodes) {
        *uses.entry(node.0).or_default() += 1;
    }
    let shift = unit_shift(level);
    let pieces = lines.par_iter().flat_map_iter(|line| {
        let points: Vec<Point> = line.nodes.iter().map(|n| rounded(n.1, shift)).collect();
        let points = simplify(&points, finish.road_tolerance, |i| {
            uses[&line.nodes[i].0] > 1
        });
        let cells = cells_along(&points).into_iter().filter(kept);
        let pieces = cells.flat_map(move |cell| {
            let corner = corner(cell, CELL_UNITS);
            let pieces = clip_line(&points, &square(corner, CELL_UNITS)).into_iter();
            pieces.map(move |piece| (cell, relative(piece, corner)))
        });
        pieces.map(|(cell, piece)| (cell, (line.style, line.label.clone(), piece)))
    });
    for (cell, road) in pieces.collect::<Vec<_>>() {
        drafts.entry(cell).or_default().roads.push(road);
    }

    for (kind, cover) in [
        (AreaKind::BuiltUp, Some(finish.town)),
        (AreaKind::Forest, Some(finish.forest)),
        (AreaKind::Water, None),
    ] {
        let areas: Vec<&Area> = areas
            .iter()
            .filter(|area| area.kind == kind)
            .filter(|area| is_near(&mut area.rings.iter().flatten().copied()))
            .collect();
        let shift = shift + AREA_STEP.ilog2();
        let margin = cover
            .as_ref()
            .map_or(OVERLAP, |cover| cover.margin(AREA_SIDE));
        let cut = areas.par_iter().flat_map_iter(|area| {
            let rings = area.rings.iter().filter_map(|ring| {
                let ring: Vec<Point> = ring.iter().map(|point| rounded(*point, shift)).collect();
                let ring = simplify_ring(&ring, finish.water_tolerance);
                let size = doubled_area(&ring).abs() / 2.0;
                (cover.is_some() || size >= finish.smallest_water).then_some(ring)
            });
            let mut cells: BTreeMap<(u32, u32), Vec<Vec<Point>>> = BTreeMap::new();
            for ring in rings {
                for (cell, piece) in cut_ring(&ring, margin, bounds) {
                    cells.entry(cell).or_default().push(piece);
                }
            }
            cells
        });
        let mut shapes: BTreeMap<(u32, u32), Vec<Vec<Vec<Point>>>> = BTreeMap::new();
        for (cell, rings) in cut.collect::<Vec<_>>() {
            shapes.entry(cell).or_default().push(rings);
        }
        let outlined = shapes.into_par_iter().map(|(cell, shapes)| {
            let Some(cover) = &cover else {
                return (cell, shapes);
            };
            (cell, vec![cover.outline(&shapes, AREA_SIDE, OVERLAP)])
        });
        for (cell, shapes) in outlined.collect::<Vec<_>>() {
            let shapes = shapes.into_iter().filter(|rings| !rings.is_empty());
            let areas = &mut drafts.entry(cell).or_default().areas;
            areas.extend(shapes.map(|rings| (kind, rings)));
        }
    }

    for place in places {
        let small = place.kind == PlaceKind::Suburb || place.population < 1000;
        if level == Level::Overview && small {
            continue;
        }
        let id = CellId::at(level, place.position);
        let cell = (id.x, id.y);
        if kept(&cell) {
            let at = rounded(place.position, shift);
            let point = relative(vec![at], corner(cell, CELL_UNITS))[0];
            let rank = 20_u32.saturating_sub(place.population.max(1).ilog2()) as u8;
            let place = (place.kind, rank, place.name.clone(), point);
            drafts.entry(cell).or_default().places.push(place);
        }
    }
    drafts
}

#[derive(Clone)]
struct Line {
    style: Style,
    label: Label,
    nodes: Nodes,
}

impl From<&Road> for Line {
    fn from(road: &Road) -> Self {
        Self {
            style: road.style,
            label: road.label.clone(),
            nodes: road.nodes.clone(),
        }
    }
}

/// Makes one line of those that follow each other and are alike.
fn join(lines: Vec<Line>) -> Vec<Line> {
    let mut alike: BTreeMap<(Style, Label), Vec<Nodes>> = BTreeMap::new();
    for line in lines {
        let key = (line.style, line.label);
        alike.entry(key).or_default().push(line.nodes);
    }
    let alike: Vec<_> = alike.into_iter().collect();
    let joined = alike.into_par_iter().flat_map_iter(|(key, lines)| {
        let lines = chain(lines, key.0.both_ways());
        lines.into_iter().map(move |nodes| Line {
            style: key.0,
            label: key.1.clone(),
            nodes,
        })
    });
    joined.collect()
}

fn chain(lines: Vec<Nodes>, reversible: bool) -> Vec<Nodes> {
    let mut at_end: HashMap<usize, Vec<usize>> = HashMap::new();
    for (index, line) in lines.iter().enumerate() {
        for end in [line[0].0, line[line.len() - 1].0] {
            at_end.entry(end).or_default().push(index);
        }
    }
    let mut lines: Vec<Option<_>> = lines.into_iter().map(Some).collect();
    let mut chains = Vec::new();
    for start in 0..lines.len() {
        let Some(mut chain) = lines[start].take() else {
            continue;
        };
        // Grows at its end, then turns round to grow at its start.
        for backwards in [true, false] {
            loop {
                let end = chain[chain.len() - 1];
                let [a, b] = at_end[&end.0][..] else { break };
                let next = if lines[a].is_some() { a } else { b };
                let Some(line) = &lines[next] else { break };
                let leaves = line[0].0 == end.0;
                if !reversible && leaves != backwards {
                    break;
                }
                let mut line = lines[next].take().unwrap_or_default();
                if !leaves {
                    line.reverse();
                }
                chain.extend(line.into_iter().skip(1));
            }
            chain.reverse();
        }
        chains.push(chain);
    }
    chains
}

pub fn rounded(position: World, shift: u32) -> Point {
    let half = 1 << (shift - 1);
    [position.x, position.y].map(|v| ((u64::from(v) + half) >> shift) as i32)
}

fn corner(cell: (u32, u32), side: i32) -> Point {
    [cell.0 as i32 * side, cell.1 as i32 * side]
}

fn square(corner: Point, side: i32) -> Rect {
    Rect {
        min: corner,
        max: corner.map(|v| v + side),
    }
}

fn relative(line: Vec<Point>, corner: Point) -> Vec<Point> {
    let points = line.into_iter();
    points
        .map(|p| [p[0] - corner[0], p[1] - corner[1]])
        .collect()
}

fn cells_along(line: &[Point]) -> BTreeSet<(u32, u32)> {
    let mut cells = BTreeSet::new();
    for pair in line.windows(2) {
        let range = |axis: usize| {
            let (a, b) = (pair[0][axis], pair[1][axis]);
            (a.min(b) / CELL_UNITS) as u32..=(a.max(b) / CELL_UNITS) as u32
        };
        for x in range(0) {
            cells.extend(range(1).map(|y| (x, y)));
        }
    }
    cells
}

/// The part of a ring in every cell and `margin` around it.
fn cut_ring(ring: &[Point], margin: i32, bounds: [(u32, u32); 2]) -> Vec<((u32, u32), Vec<Point>)> {
    let range = |ring: &[Point], axis: usize, from: u32, to: u32| {
        let values = || ring.iter().map(|point| point[axis]);
        let first = (values().min().unwrap_or(0) - margin) / AREA_SIDE;
        let last = (values().max().unwrap_or(0) + margin) / AREA_SIDE;
        (first as u32).max(from)..(last as u32 + 1).min(to)
    };
    let mut pieces = Vec::new();
    for x in range(ring, 0, bounds[0].0, bounds[1].0) {
        let mut column = square(corner((x, 0), AREA_SIDE), AREA_SIDE).grown(margin);
        (column.min[1], column.max[1]) = (i32::MIN, i32::MAX);
        let strip = clip_ring(ring, &column);
        for y in range(&strip, 1, bounds[0].1, bounds[1].1) {
            let corner = corner((x, y), AREA_SIDE);
            let piece = clip_ring(&strip, &square(corner, AREA_SIDE).grown(margin));
            if !piece.is_empty() {
                pieces.push(((x, y), relative(piece, corner)));
            }
        }
    }
    pieces
}
