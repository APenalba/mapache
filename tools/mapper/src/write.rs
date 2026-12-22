//! Writes the pack described in `trazada_core::map::pack`.

use crate::build::{Draft, Drafts, Label, Style};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap};
use trazada_core::{
    alert::{Alert, AlertKind},
    geo::World,
    map::{
        pack::{AREA_STEP, MAGIC, VERSION},
        shape::Point,
    },
};

pub struct Contents<'a> {
    pub build_date: u32,
    pub north_west: World,
    pub south_east: World,
    pub attribution: &'a str,
    pub cameras: &'a [Alert],
    /// Cells of each level and the first and one past the last that are covered.
    pub levels: [(Drafts, [(u32, u32); 2]); 2],
}

pub fn pack(mut contents: Contents) -> Vec<u8> {
    let mut style_uses: HashMap<Style, usize> = HashMap::new();
    let mut labels = HashMap::from([(Label::default(), 0)]);
    let mut label_text = Vec::new();
    for draft in contents.levels.iter_mut().flat_map(|l| l.0.values_mut()) {
        arrange(draft);
        for (style, label, _) in &draft.roads {
            *style_uses.entry(*style).or_default() += 1;
            // Numbered as they appear, so the labels of a cell are close to each other.
            let next = labels.len();
            labels.entry(label.clone()).or_insert_with(|| {
                text(&mut label_text, &label.0);
                text(&mut label_text, &label.1);
                next
            });
        }
    }
    // The most used styles get the numbers that fit in one byte.
    let mut styles: Vec<(Style, usize)> = style_uses.into_iter().collect();
    styles.sort_by_key(|(style, uses)| (std::cmp::Reverse(*uses), *style));
    let style_bits: Vec<u8> = styles
        .iter()
        .flat_map(|s| style_code(&s.0).to_le_bytes())
        .collect();
    let numbers = styles.iter().enumerate().map(|(i, s)| (s.0, i)).collect();

    let grids = contents.levels.each_ref().map(|(drafts, [first, end])| {
        let rows = first.1..end.1;
        let ids: Vec<_> = rows
            .flat_map(|y| (first.0..end.0).map(move |x| (x, y)))
            .collect();
        let cells: Vec<Vec<u8>> = ids
            .par_iter()
            .map(|id| {
                let draft = drafts.get(id);
                draft.map_or(Vec::new(), |draft| cell(draft, &numbers, &labels))
            })
            .collect();
        let mut grid = Vec::new();
        for value in [first.0, first.1, end.0 - first.0, end.1 - first.1] {
            grid.extend(value.to_le_bytes());
        }
        let mut offset = 0;
        for cell in &cells {
            offset += cell.len() as u32;
            grid.extend(offset.to_le_bytes());
        }
        grid.extend(cells.concat());
        grid
    });

    let [detail, overview] = grids;
    let cameras = contents.cameras.iter().flat_map(camera).collect();
    let attribution = contents.attribution.as_bytes().to_vec();
    let sections = [
        attribution,
        style_bits,
        label_text,
        cameras,
        detail,
        overview,
    ];
    let mut file = MAGIC.to_vec();
    file.extend(VERSION.to_le_bytes());
    let (north_west, south_east) = (contents.north_west, contents.south_east);
    let mut header = vec![contents.build_date];
    header.extend([north_west.x, north_west.y, south_east.x, south_east.y]);
    header.extend(sections.iter().map(|section| section.len() as u32));
    file.extend(header.into_iter().flat_map(u32::to_le_bytes));
    for (name, section) in [
        "attribution",
        "styles",
        "labels",
        "cameras",
        "detail",
        "overview",
    ]
    .iter()
    .zip(&sections)
    {
        eprintln!("  {name}: {} bytes", section.len());
    }
    file.extend(sections.concat());
    file
}

/// Puts a cell in drawing order, each road near the one before it.
fn arrange(draft: &mut Draft) {
    draft.areas.sort_by_key(|area| area.0);
    draft.places.sort_by_key(|place| place.1);
    draft
        .roads
        .sort_by_key(|(style, ..)| (style.class, !style.link));
    let distance = |a: &Point, b: &Point| {
        let [x, y] = [0, 1].map(|i| i64::from(a[i]) - i64::from(b[i]));
        x * x + y * y
    };
    let mut at = [0, 0];
    for index in 0..draft.roads.len() {
        let group = (draft.roads[index].0.class, draft.roads[index].0.link);
        let same = draft.roads[index..]
            .iter()
            .take_while(|(style, ..)| (style.class, style.link) == group);
        let nearest = same
            .enumerate()
            .min_by_key(|(_, (.., line))| distance(&line[0], &at))
            .map_or(0, |(offset, _)| offset);
        draft.roads.swap(index, index + nearest);
        at = draft.roads[index].2[draft.roads[index].2.len() - 1];
    }
}

fn cell(draft: &Draft, styles: &HashMap<Style, usize>, labels: &HashMap<Label, usize>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = [0, 0];
    let used: BTreeSet<usize> = draft
        .roads
        .iter()
        .map(|(_, label, _)| labels[label])
        .collect();
    // Label 0 is "no label" and is not written; the rest count from 0 in the file.
    let used: Vec<usize> = used.into_iter().filter(|label| *label != 0).collect();
    varint(&mut out, used.len() as u64);
    let mut before = 1;
    for label in &used {
        varint(&mut out, (label - before) as u64);
        before = *label;
    }
    varint(&mut out, draft.roads.len() as u64);
    for (style, label, line) in &draft.roads {
        varint(&mut out, styles[style] as u64);
        let place = used.iter().position(|used| *used == labels[label]);
        varint(&mut out, place.map_or(0, |place| place as u64 + 1));
        varint(&mut out, line.len() as u64);
        points(&mut out, &mut at, line);
    }
    varint(&mut out, draft.areas.len() as u64);
    if !draft.areas.is_empty() {
        at = at.map(|v| v.div_euclid(AREA_STEP));
    }
    for (kind, rings) in &draft.areas {
        out.push(*kind as u8);
        varint(&mut out, rings.len() as u64);
        for ring in rings {
            varint(&mut out, ring.len() as u64);
            points(&mut out, &mut at, ring);
        }
    }
    if !draft.areas.is_empty() {
        at = at.map(|v| v * AREA_STEP);
    }
    varint(&mut out, draft.places.len() as u64);
    for (kind, rank, name, point) in &draft.places {
        out.extend([*kind as u8, *rank]);
        text(&mut out, name);
        points(&mut out, &mut at, &[*point]);
    }
    out
}

fn points(out: &mut Vec<u8>, at: &mut Point, line: &[Point]) {
    for point in line {
        for axis in 0..2 {
            let difference = i64::from(point[axis] - at[axis]);
            varint(out, ((difference << 1) ^ (difference >> 63)) as u64);
        }
        *at = *point;
    }
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn text(out: &mut Vec<u8>, text: &str) {
    varint(out, text.len() as u64);
    out.extend(text.as_bytes());
}

fn style_code(style: &Style) -> u32 {
    let flags = [
        style.link,
        style.oneway,
        style.tunnel,
        style.bridge,
        style.roundabout,
    ];
    let mut code = style.class as u32;
    for (bit, flag) in flags.into_iter().enumerate() {
        code |= u32::from(flag) << (4 + bit);
    }
    for (index, (kmh, assumed)) in style.limits.into_iter().enumerate() {
        code |= u32::from(kmh) << (9 + 8 * index);
        code |= u32::from(assumed) << (25 + index);
    }
    code
}

fn camera(camera: &Alert) -> Vec<u8> {
    let mut out = camera.id.to_le_bytes().to_vec();
    out.extend(camera.position.x.to_le_bytes());
    out.extend(camera.position.y.to_le_bytes());
    let heading = camera
        .heading_deg
        .map_or(u16::MAX, |heading| heading.round() as u16 % 360);
    out.extend(heading.to_le_bytes());
    out.push(camera.limit_kmh.unwrap_or(0));
    out.push(match camera.kind {
        AlertKind::RedLightCamera => 1,
        AlertKind::SectionStart => 2,
        AlertKind::SectionEnd => 3,
        _ => 0,
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Area, Place, Road, drafts};
    use trazada_core::{
        geo::LatLon,
        map::{AreaKind, Cell, CellId, Level, Pack, PlaceKind, RoadClass},
    };

    /// A road across four cells, over a lake that covers the corner where they meet.
    fn file() -> (Vec<u8>, CellId, Vec<World>) {
        let middle = CellId::at(Level::Detail, LatLon::new(49.6, 6.1).to_world());
        let meeting = middle.origin();
        let line = [
            (-1500.0, -700.0),
            (-3.0, -20.0),
            (240.0, 90.0),
            (900.0, 1000.0),
        ];
        let line = line.map(|(east, south)| meeting.moved_by(east, south));
        let around = [
            (-400.0, -300.0),
            (500.0, -300.0),
            (500.0, 200.0),
            (-400.0, 300.0),
        ];
        let roads = [Road {
            style: Style {
                class: RoadClass::Primary,
                link: false,
                oneway: false,
                tunnel: false,
                bridge: true,
                roundabout: false,
                limits: [(90, false), (255, true)],
            },
            label: ("Rue de la Gare".into(), "N 7".into()),
            nodes: line.iter().copied().enumerate().collect(),
        }];
        let areas = [Area {
            kind: AreaKind::Water,
            rings: vec![
                around
                    .map(|(east, south)| meeting.moved_by(east, south))
                    .to_vec(),
            ],
        }];
        let places = [Place {
            position: meeting.moved_by(50.0, 50.0),
            kind: PlaceKind::Village,
            population: 1000,
            name: "Käerch".into(),
        }];
        let levels = [Level::Detail, Level::Overview].map(|level| {
            let id = CellId::at(level, meeting);
            let bounds = [(id.x - 1, id.y - 1), (id.x + 1, id.y + 1)];
            (drafts(level, bounds, &roads, &areas, &places), bounds)
        });
        let file = pack(Contents {
            build_date: 20260101,
            north_west: line[0],
            south_east: line[3],
            attribution: "© nobody",
            cameras: &[],
            levels,
        });
        (file, middle, line.to_vec())
    }

    fn cells(pack: &Pack, middle: CellId) -> Vec<Cell> {
        let corners = [(1, 1), (0, 1), (1, 0), (0, 0)];
        let ids = corners.map(|(x, y)| CellId {
            level: Level::Detail,
            x: middle.x - x,
            y: middle.y - y,
        });
        ids.into_iter().filter_map(|id| pack.cell(id)).collect()
    }

    #[test]
    fn roads_that_cross_cells_join_up() {
        let (file, middle, line) = file();
        let cells = cells(&Pack::open(file).unwrap(), middle);
        assert_eq!(cells.len(), 4);
        let mut pieces = Vec::new();
        for cell in &cells {
            for road in &cell.roads {
                assert_eq!(road.name.as_deref(), Some("Rue de la Gare"));
                assert_eq!(road.limits[0].unwrap().kmh, Some(90));
                assert!(road.limits[1].is_some_and(|l| l.kmh.is_none() && l.assumed));
                pieces.push(cell.line(road).to_vec());
            }
        }
        pieces.sort_by_key(|piece| piece[0].x);
        assert!(pieces.len() >= 3);
        for pair in pieces.windows(2) {
            assert_eq!(pair[0].last(), pair[1].first());
        }
        let ends = [pieces[0][0], *pieces[pieces.len() - 1].last().unwrap()];
        assert!(ends[0].distance_to(line[0]) < 0.5 && ends[1].distance_to(line[3]) < 0.5);

        assert!(cells.iter().all(|cell| cell.areas.len() == 1));
        assert_eq!(&*cells[3].places[0].name, "Käerch");
    }

    #[test]
    fn a_damaged_file_is_refused_or_read_but_never_panics() {
        let (file, middle, _) = file();
        for length in 0..file.len() {
            if let Some(pack) = Pack::open(file[..length].to_vec()) {
                cells(&pack, middle);
            }
        }
        for at in 0..file.len() {
            for value in [0, 1, 0x7f, 0x80, 0xff] {
                let mut damaged = file.clone();
                damaged[at] = value;
                if let Some(pack) = Pack::open(damaged) {
                    for cell in cells(&pack, middle) {
                        cell.roads
                            .iter()
                            .for_each(|road| assert!(cell.line(road).len() <= cell.points.len()));
                    }
                }
            }
        }
    }
}
