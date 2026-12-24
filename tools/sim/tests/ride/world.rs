//! A few invented streets in the middle of the sea, with a server for their map and one for the
//! ways along them.

use mapache_core::geo::{LatLon, World};
use mapache_core::map::pack::{MAGIC, VERSION, unit_shift};
use mapache_core::map::{BlockId, CellId, Level, RoadClass, Table};
use mapache_core::route::{Maneuver, Route, Turn};
use mapache_ffi::{Header, HttpAnswer, HttpCall};
use serde_json::{Value, json};

/// Metres east and south of the first street.
pub type Point = (f64, f64);

pub const HOME: Point = (900.0, 700.0);
pub const WORK: Point = (1500.0, 0.0);
pub const MILL: Point = (900.0, -650.0);
pub const CAPE: Point = (1500.0, -700.0);

struct Road {
    name: &'static str,
    class: RoadClass,
    limit: u8,
    is_tunnel: bool,
    points: &'static [Point],
}

const fn road(name: &'static str, class: RoadClass, limit: u8, points: &'static [Point]) -> Road {
    Road {
        name,
        class,
        limit,
        is_tunnel: false,
        points,
    }
}

const ROADS: &[Road] = &[
    road(
        "Calle del Puerto",
        RoadClass::Primary,
        50,
        &[(-250.0, 0.0), (500.0, 0.0)],
    ),
    road(
        "",
        RoadClass::Primary,
        50,
        &[
            (500.0, 0.0),
            (506.0, 14.0),
            (520.0, 20.0),
            (534.0, 14.0),
            (540.0, 0.0),
            (534.0, -14.0),
            (520.0, -20.0),
            (506.0, -14.0),
            (500.0, 0.0),
        ],
    ),
    road(
        "Calle del Pozo",
        RoadClass::Minor,
        50,
        &[(520.0, 20.0), (520.0, 400.0)],
    ),
    road(
        "Avenida del Faro",
        RoadClass::Primary,
        50,
        &[(540.0, 0.0), (900.0, 0.0), (1200.0, 0.0), (1500.0, 0.0)],
    ),
    road(
        "Calle del Molino",
        RoadClass::Secondary,
        50,
        &[(900.0, 0.0), (900.0, 700.0)],
    ),
    road(
        "Mill Lane",
        RoadClass::Secondary,
        50,
        &[(900.0, 0.0), (900.0, -650.0)],
    ),
    road(
        "Hill Road",
        RoadClass::Secondary,
        50,
        &[(1200.0, 0.0), (1200.0, -650.0), (900.0, -650.0)],
    ),
    road(
        "Camino del Cabo",
        RoadClass::Primary,
        70,
        &[(0.0, -900.0), (200.0, -900.0)],
    ),
    Road {
        name: "Túnel del Cabo",
        class: RoadClass::Primary,
        limit: 70,
        is_tunnel: true,
        points: &[
            (200.0, -900.0),
            (600.0, -900.0),
            (900.0, -1000.0),
            (1200.0, -1050.0),
        ],
    },
    road(
        "Avenida del Cabo",
        RoadClass::Primary,
        70,
        &[(1200.0, -1050.0), (1500.0, -1050.0), (1700.0, -1050.0)],
    ),
    road(
        "Calle de la Playa",
        RoadClass::Minor,
        50,
        &[(1500.0, -1050.0), (1500.0, -700.0)],
    ),
];

/// Along [`TO_HOME`].
pub const CAMERA_M: f32 = 550.0;
/// Where, the way it looks and its limit. The second is for those who come the other way.
const CAMERAS: [(Point, u16, u8); 2] = [((300.0, 3.0), 90, 50), ((370.0, -3.0), 270, 50)];

pub struct Way {
    pub points: &'static [Point],
    /// The point where each step starts, its icon and the road to take.
    steps: &'static [(usize, &'static str, &'static str)],
}

pub const TO_HOME: Way = Way {
    points: &[
        (-250.0, 0.0),
        (500.0, 0.0),
        (506.0, 14.0),
        (520.0, 20.0),
        (534.0, 14.0),
        (540.0, 0.0),
        (900.0, 0.0),
        HOME,
    ],
    steps: &[
        (1, "roundabout-right", "Avenida del Faro"),
        (6, "turn-right", "Calle del Molino"),
    ],
};
pub const TO_WORK: Way = Way {
    points: &[
        (-250.0, 0.0),
        (500.0, 0.0),
        (506.0, 14.0),
        (520.0, 20.0),
        (534.0, 14.0),
        (540.0, 0.0),
        WORK,
    ],
    steps: &[(1, "roundabout-right", "Avenida del Faro")],
};
pub const TO_MILL: Way = Way {
    points: &[(540.0, 0.0), (900.0, 0.0), MILL],
    steps: &[(1, "turn-left", "Mill Lane")],
};
pub const PAST_MILL: Way = Way {
    points: &[(540.0, 0.0), (1200.0, 0.0), (1200.0, -650.0), MILL],
    steps: &[(1, "turn-left", "Hill Road"), (2, "turn-left", "Hill Road")],
};
pub const TO_CAPE: Way = Way {
    points: &[
        (0.0, -900.0),
        (200.0, -900.0),
        (600.0, -900.0),
        (900.0, -1000.0),
        (1200.0, -1050.0),
        (1500.0, -1050.0),
        CAPE,
    ],
    steps: &[
        (4, "fork-right", "Avenida del Cabo"),
        (5, "ramp-right", "Calle de la Playa"),
    ],
};
/// From the best on, for each destination.
const WAYS: [&Way; 5] = [&TO_HOME, &TO_WORK, &TO_MILL, &PAST_MILL, &TO_CAPE];

/// The corner of the only cell of the map with streets.
fn corner() -> World {
    CellId::at(Level::Detail, LatLon::new(0.35, 0.35).to_world()).origin()
}

pub fn place((east, south): Point) -> World {
    corner().moved_by(300.0 + east, 1200.0 + south)
}

/// A line to ride along, without anybody's directions.
pub fn line(points: &[Point]) -> Route {
    let points: Vec<_> = points.iter().copied().map(place).collect();
    let along_m = Route::measure(&points);
    Route {
        maneuvers: vec![Maneuver {
            along_m: along_m[along_m.len() - 1],
            turn: Turn::Arrive,
            road: String::new(),
            is_direction: false,
            exit: None,
        }],
        points,
        along_m,
        ..Route::default()
    }
}

/// What the servers say. Zero as the status, as without a connection, for all others.
pub fn answer(call: &HttpCall) -> HttpAnswer {
    let found = if let Some((_, name)) = call.url.split_once("/map-1/") {
        part_of_map(name, &call.headers)
    } else if call.url.contains("/maps/preview/directions") {
        Some(directions(&call.url))
    } else {
        None
    };
    let (status, body) = found.unwrap_or_default();
    HttpAnswer {
        status,
        headers: vec![],
        body,
        url: call.url.clone(),
    }
}

/// The best way that passes where the rider is, or else the nearest, from there on.
fn directions(url: &str) -> (u16, Vec<u8>) {
    let numbers = |field: &str| -> Vec<f64> {
        let rest = url.split(field).skip(1);
        rest.filter_map(|rest| rest.split('%').next()?.parse().ok())
            .collect()
    };
    let (lats, lons) = (numbers("%213d"), numbers("%214d"));
    let [from, to] = [0, 1].map(|end| LatLon::new(lats[end], lons[end]).to_world());
    let leads_there = |way: &&&Way| place(way.points[way.points.len() - 1]).distance_to(to) < 30.0;
    let ways = WAYS.iter().filter(leads_there);
    let found = ways
        .map(|way| (way, way.nearest(from)))
        .min_by_key(|(_, (_, away_m))| (*away_m as u32).max(15))
        .map(|(way, (from_m, _))| way.from(from_m));
    let state = u8::from(found.is_none());
    let (routes, lines): (Vec<_>, Vec<_>) = found.into_iter().unzip();
    let body = json!([[null, routes, null, state, null, null, null, lines]]);
    (200, format!(")]}}'{body}").into_bytes())
}

impl Way {
    /// How far along it is closest to a place, and how close.
    fn nearest(&self, place: World) -> (f32, f64) {
        let route = line(self.points);
        (0..route.length_m() as usize)
            .filter_map(|metre| {
                let there = route.at(metre as f32)?;
                Some((metre as f32, there.distance_to(place)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .expect("a way with some length")
    }

    /// As Google writes a route and its line.
    fn from(&self, from_m: f32) -> (Value, Value) {
        let route = line(self.points);
        let end_m = route.length_m();
        let start = route.at(from_m).expect("a place on the way");
        let ahead = route.along_m.iter().zip(&route.points);
        let ahead = ahead.filter(|(along_m, _)| **along_m > from_m + 0.5);
        let points: Vec<_> = [start].into_iter().chain(ahead.map(|(_, p)| *p)).collect();

        let mut starts = vec![(from_m, "straight", "")];
        let steps = self.steps.iter();
        starts.extend(
            steps
                .map(|(point, icon, road)| (route.along_m[*point], *icon, *road))
                .filter(|(at_m, ..)| *at_m > from_m),
        );
        let ends = starts[1..].iter().map(|step| step.0).chain([end_m]);
        let steps: Vec<_> = starts
            .iter()
            .zip(ends)
            .map(|(&(at_m, icon, road), end_m)| {
                let at = route.at(at_m).unwrap_or(start).to_lat_lon();
                let markup = match icon {
                    "roundabout-right" => "<step maneuver='ROUNDABOUT'><exit number='SECOND'>",
                    _ => "",
                };
                let mut step = vec![Value::Null; 15];
                step[1] = json!(markup);
                step[2] = json!([end_m - at_m]);
                step[7] = json!([null, null, [null, null, at.lat, at.lon]]);
                step[14] = json!([[1, ["to "]], [2, [road, 1]]]);
                json!([step, null, [null, format!("dir-tt-{icon}")]])
            })
            .collect();
        let length_m = end_m - from_m;
        let about = json!([null, "", [length_m], [length_m / 12.0]]);
        let axis = |of: fn(LatLon) -> f64| {
            let mut before = 0;
            let mut step = |point: &World| {
                let now = (of(point.to_lat_lon()) * 1e7).round() as i64;
                now - std::mem::replace(&mut before, now)
            };
            points.iter().map(&mut step).collect::<Vec<_>>()
        };
        (
            json!([about, [[null, [[null, steps]]]], null, []]),
            json!([axis(|at| at.lat), axis(|at| at.lon)]),
        )
    }
}

fn part_of_map(name: &str, headers: &[Header]) -> Option<(u16, Vec<u8>)> {
    let id = BlockId::at(corner());
    let pack = pack();
    let table = Table::write(20260101, &[(id, pack.len() as u32)]);
    match name {
        "index.json" => {
            let index = json!({ "format": 1, "areas": [{
                "bounds": [id.x, id.y, id.x + 1, id.y + 1],
                "file": "sea.blocks",
                "date": 20260101,
                "table": table.len(),
            }]});
            Some((200, index.to_string().into_bytes()))
        }
        "sea.blocks" => {
            let range = headers.iter().find(|header| header.name == "Range")?;
            let (first, last) = range.value.strip_prefix("bytes=")?.split_once('-')?;
            let file = [table, pack].concat();
            let part = file.get(first.parse().ok()?..=last.parse().ok()?)?;
            Some((206, part.to_vec()))
        }
        _ => None,
    }
}

/// The streets in the format of `mapache_core::map::pack`, all in one cell.
fn pack() -> Vec<u8> {
    let (mut styles, mut labels, mut cell) = (vec![], vec![], vec![]);
    varint(&mut cell, ROADS.len() as u32);
    for index in 0..ROADS.len() {
        varint(&mut cell, u32::from(index > 0));
    }
    varint(&mut cell, ROADS.len() as u32);
    let mut pen = [0, 0];
    for (index, road) in (0..).zip(ROADS) {
        let is_circle = road.points.first() == road.points.last();
        let mut style = road.class as u32 | u32::from(road.is_tunnel) << 6;
        style |= u32::from(is_circle) << 8;
        style |= u32::from(road.limit) << 9 | u32::from(road.limit) << 17;
        styles.extend(style.to_le_bytes());
        varint(&mut labels, road.name.len() as u32);
        labels.extend(road.name.as_bytes());
        varint(&mut labels, 0);

        for number in [index, index + 1, road.points.len() as u32] {
            varint(&mut cell, number);
        }
        for point in road.points {
            let (at, shift) = (place(*point), unit_shift(Level::Detail));
            let at = [at.x - corner().x, at.y - corner().y].map(|v| (v >> shift) as i32);
            for axis in 0..2 {
                let step = at[axis] - pen[axis];
                varint(&mut cell, (step << 1 ^ step >> 31) as u32);
            }
            pen = at;
        }
    }
    // No areas and no places.
    cell.extend([0, 0]);

    let mut cameras = vec![];
    for (id, (point, heading, limit)) in (1_u64..).zip(CAMERAS) {
        let at = place(point);
        cameras.extend(id.to_le_bytes());
        cameras.extend([at.x, at.y].map(u32::to_le_bytes).concat());
        cameras.extend(heading.to_le_bytes());
        cameras.extend([limit, 0]);
    }
    let grid = |level: Level, cell: &[u8]| {
        let id = CellId::at(level, corner());
        let head = [id.x, id.y, 1, 1, cell.len() as u32];
        [&head.map(u32::to_le_bytes).concat(), cell].concat()
    };
    let sections = [
        b"Nobody".to_vec(),
        styles,
        labels,
        cameras,
        grid(Level::Detail, &cell),
        grid(Level::Overview, &[]),
    ];
    let (id, side) = (BlockId::at(corner()), 1 << 23);
    let mut head = vec![20260101, id.x * side, id.y * side];
    head.extend([(id.x + 1) * side, (id.y + 1) * side]);
    head.extend(sections.iter().map(|section| section.len() as u32));
    let head: Vec<u8> = head.into_iter().flat_map(u32::to_le_bytes).collect();
    [
        &MAGIC[..],
        &VERSION.to_le_bytes(),
        &head,
        &sections.concat(),
    ]
    .concat()
}

fn varint(bytes: &mut Vec<u8>, mut value: u32) {
    while value > 127 {
        bytes.push(value as u8 | 128);
        value >>= 7;
    }
    bytes.push(value as u8);
}
