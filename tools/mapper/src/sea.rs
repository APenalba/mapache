//! The sea. OpenStreetMap only has its shore, as lines with the water on their right.
//!
//! Every cell closes the lines that cross it along its own border. A cell without shore is what the
//! nearest one says of that side. Where a line ends in the middle of nowhere, because the rest is
//! not in the extracts, nobody knows, and there is no water.

use crate::{
    build::{AREA_SIDE, Drafts, OVERLAP, Road, finish, rounded},
    plan::Bounds,
};
use mapache_core::{
    geo::World,
    map::{
        AreaKind, BlockId, CellId, Level,
        pack::{AREA_STEP, unit_shift},
        shape::{Point, Rect, clip_line, doubled_area, simplify},
    },
};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};

/// Closing is done in parts of a step of the areas. Borders are at half steps, so that no point of
/// the shore is ever on one.
const FINE: i32 = 16;
const BORDER: i32 = OVERLAP * FINE + FINE / 2;
/// Blocks with nothing but water are there as far as this from the shore, in cells of the detail.
const REACH: u32 = 3;
/// No cell of those blocks is further from the shore than this.
const FAR: u32 = 70;

type Cell = (u32, u32);
type Rings = Vec<Vec<Point>>;

pub struct Sea {
    /// Of the detail and of the overview.
    levels: [Water; 2],
    /// Those that have any.
    blocks: HashSet<BlockId>,
}

#[derive(Default)]
struct Water {
    /// The cells the shore goes through, empty in doubt.
    shore: HashMap<Cell, Rings>,
    /// The cells of water alone, with how far the shore is.
    open: HashMap<Cell, u32>,
}

impl Sea {
    pub fn new(shore: &[Vec<World>], roads: &[Road], area: Bounds) -> Self {
        let loose = loose_at_the_edge(shore);
        let levels = [Level::Detail, Level::Overview];
        let levels = levels.map(|level| Water::new(level, shore, &loose, roads, area));
        let detail = &levels[0];
        let near = detail.open.iter().filter(|(_, far)| **far <= REACH);
        let cells = detail.shore.keys().chain(near.map(|(cell, _)| cell));
        let blocks = cells.map(|cell| block(Level::Detail, *cell)).collect();
        Self { levels, blocks }
    }

    /// Puts the water in the cells between two corners.
    pub fn fill(&self, level: Level, bounds: [Cell; 2], drafts: &mut Drafts) {
        let water = &self.levels[usize::from(level == Level::Overview)];
        for x in bounds[0].0..bounds[1].0 {
            for y in bounds[0].1..bounds[1].1 {
                let cell = (x, y);
                let rings = match water.shore.get(&cell) {
                    Some(rings) => rings.clone(),
                    None if water.open.contains_key(&cell) => vec![whole().to_vec()],
                    None => continue,
                };
                if !rings.is_empty() && self.blocks.contains(&block(level, cell)) {
                    let draft = drafts.entry(cell).or_default();
                    draft.areas.push((AreaKind::Water, rings));
                }
            }
        }
    }
}

fn block(level: Level, (x, y): Cell) -> BlockId {
    BlockId::at(CellId { level, x, y }.origin())
}

/// Where lines stop at 180 degrees, as they are cut there.
fn loose_at_the_edge(shore: &[Vec<World>]) -> HashSet<World> {
    const NEAR: u32 = 1 << 10;
    let mut ends: HashMap<World, i32> = HashMap::new();
    for line in shore {
        *ends.entry(line[0]).or_default() += 1;
        *ends.entry(line[line.len() - 1]).or_default() -= 1;
    }
    ends.retain(|at, balance| *balance != 0 && !(NEAR..u32::MAX - NEAR).contains(&at.x));
    ends.into_keys().collect()
}

impl Water {
    fn new(
        level: Level,
        shore: &[Vec<World>],
        loose: &HashSet<World>,
        roads: &[Road],
        area: Bounds,
    ) -> Self {
        let [x0, y0, x1, y1] = area;
        let bounds = [
            BlockId { x: x0, y: y0 },
            BlockId {
                x: x1 - 1,
                y: y1 - 1,
            },
        ];
        let [first, last] = bounds.map(BlockId::cells);
        let zoom = level.zoom() - Level::Overview.zoom();
        let bounds = [first[0], last[1]].map(|(x, y)| (x << zoom, y << zoom));
        let is_inside = |(x, y): &Cell| {
            (bounds[0].0..bounds[1].0).contains(x) && (bounds[0].1..bounds[1].1).contains(y)
        };

        let shift = unit_shift(level) + AREA_STEP.ilog2();
        let finish = finish(level);
        let cut = |tolerance: f64, is_wanted: &(dyn Fn(&Cell) -> bool + Sync)| {
            let pieces = shore.par_iter().flat_map_iter(|line| {
                let points: Vec<Point> = line.iter().map(|at| rounded(*at, shift)).collect();
                let mut points = simplify(&points, tolerance, |_| false);
                let beyond = |at: World, [x, y]: Point| {
                    let out = if at.x < 1 << 31 {
                        -AREA_SIDE
                    } else {
                        AREA_SIDE
                    };
                    loose.contains(&at).then_some([x + out, y])
                };
                let ends = [line[0], line[line.len() - 1]];
                if let (Some(first), Some(last)) = (points.first(), points.last()) {
                    let [before, after] = [beyond(ends[0], *first), beyond(ends[1], *last)];
                    points.splice(0..0, before);
                    points.extend(after);
                }
                let pairs = points.windows(2).map(|pair| [pair[0], pair[1]]);
                let pieces = pairs.flat_map(pieces).filter(|(cell, _)| is_wanted(cell));
                pieces.collect::<Vec<_>>()
            });
            let mut cells: HashMap<Cell, Vec<[Point; 2]>> = HashMap::new();
            for (cell, piece) in pieces.collect::<Vec<_>>() {
                cells.entry(cell).or_default().push(piece);
            }
            cells
        };
        let closed = |cells: HashMap<Cell, Vec<[Point; 2]>>| -> HashMap<Cell, Option<Closed>> {
            let cells = cells.into_par_iter();
            cells
                .filter_map(|(cell, pieces)| {
                    let closed = close(pieces, finish.smallest_water).transpose()?;
                    Some((cell, closed.ok()))
                })
                .collect()
        };
        let mut cells = closed(cut(finish.water_tolerance, &is_inside));
        // Thinner lines may cross each other: those cells take all the points.
        let doubtful = |cell: &Cell| matches!(cells.get(cell), Some(None));
        let again = closed(cut(0.0, &doubtful));
        cells.extend(again);

        // From the shore outwards, and doubt before water.
        let mut queue = Vec::new();
        for (cell, closed) in &cells {
            for side in 0..4 {
                let is_water = closed
                    .as_ref()
                    .map_or(Some(false), |closed| closed.sides[side]);
                queue.extend(is_water.map(|is_water| (is_water, neighbour(*cell, side), 1)));
            }
        }
        queue.sort_unstable();
        let mut queue = VecDeque::from(queue);
        let mut open: HashMap<Cell, Option<u32>> = HashMap::new();
        while let Some((is_water, cell, far)) = queue.pop_front() {
            let is_known = cells.contains_key(&cell) || open.contains_key(&cell);
            if far > FAR || is_known || !is_inside(&cell) {
                continue;
            }
            open.insert(cell, is_water.then_some(far));
            queue.extend((0..4).map(|side| (is_water, neighbour(cell, side), far + 1)));
        }
        let mut open: HashMap<Cell, u32> = open
            .into_iter()
            .filter_map(|(cell, far)| Some((cell, far?)))
            .collect();
        // Roads at sea are bridges. If not, the shore is wrong.
        let on_ground = roads
            .iter()
            .filter(|road| !road.style.bridge && !road.style.tunnel);
        for (_, at) in on_ground.flat_map(|road| &road.nodes) {
            let cell = CellId::at(level, *at);
            open.remove(&(cell.x, cell.y));
        }
        Self {
            shore: cells
                .into_iter()
                .map(|(cell, closed)| (cell, closed.map_or(vec![], |closed| closed.rings)))
                .collect(),
            open,
        }
    }
}

/// North, east, south and west.
fn neighbour((x, y): Cell, side: usize) -> Cell {
    match side {
        0 => (x, y.wrapping_sub(1)),
        1 => (x + 1, y),
        2 => (x, y + 1),
        _ => (x.wrapping_sub(1), y),
    }
}

fn whole() -> [Point; 4] {
    let (min, max) = (-OVERLAP, AREA_SIDE + OVERLAP);
    [[min, min], [max, min], [max, max], [min, max]]
}

const SIDE: i32 = AREA_SIDE * FINE;
/// Around a cell, in fine steps from its corner.
const AROUND: Rect = Rect {
    min: [-BORDER; 2],
    max: [SIDE + BORDER; 2],
};

/// The parts of a stretch of the shore in the cells it goes through.
fn pieces(pair: [Point; 2]) -> Vec<(Cell, [Point; 2])> {
    let pair = pair.map(|point| point.map(|v| v * FINE));
    let range = |axis: usize| {
        let (a, b) = (pair[0][axis], pair[1][axis]);
        let (first, last) = (a.min(b) - BORDER, a.max(b) + BORDER);
        first.div_euclid(SIDE).max(0)..=last.div_euclid(SIDE)
    };
    let cells = range(0).flat_map(|x| range(1).map(move |y| (x, y)));
    let pieces = cells.filter_map(|(x, y)| {
        let line = pair.map(|point| [point[0] - x * SIDE, point[1] - y * SIDE]);
        let piece = clip_line(&line, &AROUND).pop()?;
        Some(((x as u32, y as u32), [piece[0], piece[1]]))
    });
    pieces.collect()
}

struct Closed {
    /// In steps of the areas.
    rings: Rings,
    /// Whether there is water along each side, `None` if the shore crosses it.
    sides: [Option<bool>; 4],
}

/// How far along the border a point is, clockwise from the north-west. `None` inside.
fn along_border([x, y]: Point) -> Option<i32> {
    let (min, max) = (-BORDER, SIDE + BORDER);
    let length = max - min;
    match () {
        () if y == min => Some(x - min),
        () if x == max => Some(length + y - min),
        () if y == max => Some(2 * length + max - x),
        () if x == min => Some(3 * length + max - y),
        () => None,
    }
}

/// The shape of the water in a cell. `Ok(None)` if no line is left, an error if they make no sense.
fn close(pieces: Vec<[Point; 2]>, smallest: f64) -> Result<Option<Closed>, ()> {
    let mut leaving: HashMap<Point, Vec<Point>> = HashMap::new();
    let mut entries = Vec::new();
    for [from, to] in pieces {
        match along_border(from) {
            Some(_) => entries.push([from, to]),
            None => leaving.entry(from).or_default().push(to),
        }
    }
    let mut lines = Vec::new();
    for entry in entries {
        let line = follow(&mut leaving, entry.to_vec()).ok_or(())?;
        along_border(line[line.len() - 1]).ok_or(())?;
        lines.push(line);
    }
    let mut islands = Vec::new();
    let mut starts: Vec<Point> = leaving.keys().copied().collect();
    starts.sort_unstable();
    for start in starts {
        while let Some(next) = leaving.get_mut(&start).and_then(Vec::pop) {
            let mut line = follow(&mut leaving, vec![start, next]).ok_or(())?;
            if line.pop() != Some(start) {
                return Err(());
            }
            islands.push(line);
        }
    }

    // Water is on the right, so round water lines run clockwise, which is a positive area.
    let area = |ring: &Vec<Point>| doubled_area(ring) / 2.0 / f64::from(FINE * FINE);
    let largest = islands
        .iter()
        .map(area)
        .max_by(|a, b| a.abs().total_cmp(&b.abs()));
    let (mut rings, sides) = if lines.is_empty() {
        let Some(largest) = largest.filter(|area| *area != 0.0) else {
            return Ok(None);
        };
        let is_sea = largest < 0.0;
        let around = is_sea.then(|| whole().map(|point| point.map(|v| v * FINE)).to_vec());
        (Vec::from_iter(around), [Some(is_sea); 4])
    } else {
        close_along_border(lines)?
    };
    rings.extend(
        islands
            .into_iter()
            .filter(|ring| area(ring).abs() >= smallest),
    );
    let to_steps = |v: i32| {
        (v + FINE / 2)
            .div_euclid(FINE)
            .clamp(-OVERLAP, AREA_SIDE + OVERLAP)
    };
    let rings = rings.into_iter().filter_map(|ring| {
        let mut ring: Vec<Point> = ring.into_iter().map(|point| point.map(to_steps)).collect();
        ring.dedup();
        (ring.len() > 2 && doubled_area(&ring) != 0.0).then_some(ring)
    });
    Ok(Some(Closed {
        rings: rings.collect(),
        sides,
    }))
}

/// Goes on along a line until it is out of the cell or back. `None` if it ends before.
fn follow(leaving: &mut HashMap<Point, Vec<Point>>, mut line: Vec<Point>) -> Option<Vec<Point>> {
    loop {
        let end = line[line.len() - 1];
        if end == line[0] || along_border(end).is_some() {
            return Some(line);
        }
        line.push(leaving.get_mut(&end)?.pop()?);
    }
}

/// Joins lines that cross the cell. The water of one that leaves goes on along the border, clockwise,
/// up to where the next one enters.
fn close_along_border(lines: Vec<Vec<Point>>) -> Result<(Rings, [Option<bool>; 4]), ()> {
    let length = SIDE + 2 * BORDER;
    // Where, whether it enters, and which line.
    let mut ends = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        ends.push((along_border(line[0]).ok_or(())?, true, index));
        ends.push((along_border(line[line.len() - 1]).ok_or(())?, false, index));
    }
    ends.sort_unstable();
    // Two at the same place may be either way round.
    for i in 1..ends.len() - 1 {
        if ends[i].1 == ends[i - 1].1 && ends[i].0 == ends[i + 1].0 {
            ends.swap(i, i + 1);
        }
    }
    let count = ends.len();
    if (0..count).any(|i| ends[i].1 == ends[(i + 1) % count].1) {
        return Err(());
    }

    let mut next_line = vec![(0, 0, 0); lines.len()];
    for i in 0..count {
        let ((from, enters, line), (to, _, next)) = (ends[i], ends[(i + 1) % count]);
        if !enters {
            next_line[line] = (next, from, to);
        }
    }
    let corners = whole().map(|corner| corner.map(|v| if v < 0 { -BORDER } else { SIDE + BORDER }));
    let mut used = vec![false; lines.len()];
    let mut rings = Vec::new();
    for first in 0..lines.len() {
        let mut ring = Vec::new();
        let mut index = first;
        while !used[index] {
            used[index] = true;
            ring.extend(&lines[index]);
            let (next, from, to) = next_line[index];
            let to = if to < from { to + 4 * length } else { to };
            let passed = (from / length + 1..).take_while(|corner| corner * length < to);
            ring.extend(passed.map(|corner| corners[corner as usize % 4]));
            index = next;
        }
        if !ring.is_empty() {
            rings.push(ring);
        }
    }
    let sides = [0, 1, 2, 3].map(|side| {
        let (start, end) = (side * length, (side + 1) * length);
        if ends.iter().any(|(at, ..)| (start..=end).contains(at)) {
            return None;
        }
        let before = ends.iter().rfind(|(at, ..)| *at < start).or(ends.last());
        before.map(|(_, enters, _)| !enters)
    });
    Ok((rings, sides))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn water(lines: &[&[Point]]) -> Option<Option<(f64, [Option<bool>; 4])>> {
        let pairs = lines.iter().flat_map(|line| line.windows(2));
        let pieces = pairs.flat_map(|pair| pieces([pair[0], pair[1]]));
        let here = pieces
            .filter(|(cell, _)| *cell == (1, 1))
            .map(|(_, piece)| piece);
        let closed = close(here.collect(), 10.0).ok()?;
        Some(closed.map(|closed| {
            let area: f64 = closed.rings.iter().map(|ring| doubled_area(ring)).sum();
            (area / 2.0 / 1024.0 / 1024.0, closed.sides)
        }))
    }

    #[test]
    fn water_is_on_the_right_of_the_shore() {
        const N: i32 = AREA_SIDE;
        let at = |x: i32, y: i32| [N + x, N + y];
        let is_about = |a: f64, b: f64| assert!((a - b).abs() < 0.01, "{a} is not {b}");

        // Northwards, in two parts, then back south.
        let (up, down) = ([at(300, 2000), at(300, 700)], [at(300, 700), at(300, -900)]);
        let (area, sides) = water(&[&down, &up]).unwrap().unwrap();
        is_about(area, 724.0 / 1024.0);
        assert_eq!(sides, [None, Some(true), None, Some(false)]);
        let back = [at(300, -900), at(300, 2000)];
        let (area, sides) = water(&[&back]).unwrap().unwrap();
        is_about(area, 300.0 / 1024.0);
        assert_eq!(sides, [None, Some(false), None, Some(true)]);

        // An island, and the same the other way round, a lagoon.
        let mut island = vec![
            at(200, 200),
            at(200, 712),
            at(712, 712),
            at(712, 200),
            at(200, 200),
        ];
        let (area, sides) = water(&[&island]).unwrap().unwrap();
        is_about(area, 0.75);
        assert_eq!(sides, [Some(true); 4]);
        island.reverse();
        let (area, sides) = water(&[&island]).unwrap().unwrap();
        is_about(area, 0.25);
        assert_eq!(sides, [Some(false); 4]);

        // The rest is missing, or a line runs the wrong way.
        assert!(water(&[&up]).is_none());
        let same = [at(600, 2000), at(600, -900)];
        assert!(water(&[&same, &[at(300, 2000), at(300, -900)]]).is_none());
        assert!(water(&[&[at(5000, 0), at(5000, 9)]]).unwrap().is_none());
    }

    #[test]
    fn the_shore_is_cut_at_180_degrees() {
        // The western half of an island.
        let (x, y) = (511 << 23, 270 << 23);
        let at = |x: u32, y: u32| World { x, y };
        let (coast, cut) = (u32::MAX - (1 << 21), u32::MAX);
        let (north, south) = (y + (1 << 21), y + (1 << 22));
        let island = vec![
            at(cut, north),
            at(coast, north),
            at(coast, south),
            at(cut, south),
        ];
        let sea = Sea::new(&[island], &[], [511, 270, 512, 271]);
        let mut drafts = Drafts::new();
        let cell = |at: World| {
            let id = CellId::at(Level::Detail, at);
            (id.x, id.y)
        };
        let bounds = [cell(at(x, y)), (1 << 14, 271 << 5)];
        sea.fill(Level::Detail, bounds, &mut drafts);
        assert!(!drafts.contains_key(&cell(at(cut - (1 << 19), y + 3 * (1 << 20)))));
        assert_eq!(drafts[&cell(at(x, y))].areas[0].1, [whole().to_vec()]);
        assert!(drafts.len() > 900, "{}", drafts.len());
    }
}
