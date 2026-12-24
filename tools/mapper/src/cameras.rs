//! Fixed cameras, from official lists and OpenStreetMap.

use crate::{
    build::{Road, Style},
    osm::{Control, ControlKind, Failure, Osm},
};
use mapache_core::{
    alert::{Alert, AlertKind},
    geo::{LatLon, World, bearing_difference},
};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// The top byte of an [`Alert::id`] says where it comes from.
#[derive(Clone, Copy)]
enum Source {
    Luxembourg = 1,
    France,
    Node,
    Relation,
    Catalonia,
}

fn alert(source: Source, id: u64, kind: AlertKind, position: World) -> Alert {
    Alert {
        id: (source as u64) << 56 | id & ((1 << 56) - 1),
        kind,
        position,
        heading_deg: None,
        limit_kmh: None,
        confirmations: 0,
    }
}

/// Both ends of a stretch where the average speed counts. The end has the start's id plus one.
fn section(source: Source, id: u64, start: World, end: World) -> [Alert; 2] {
    let heading = Some(start.bearing_to(end) as f32);
    let start = alert(source, 2 * id, AlertKind::SectionStart, start);
    let end = alert(source, 2 * id + 1, AlertKind::SectionEnd, end);
    [start, end].map(|end| Alert {
        heading_deg: heading,
        ..end
    })
}

/// The GeoJSON of Luxembourg's roads administration. It gives no limits.
pub fn luxembourg(json: &[u8]) -> Result<Vec<Alert>, Failure> {
    let json: serde_json::Value = serde_json::from_slice(json)?;
    let features = json["features"].as_array().ok_or("no features")?;
    let mut cameras = Vec::new();
    for feature in features {
        let id = feature["properties"]["ID"].as_str();
        let id: u64 = id.ok_or("a camera without number")?.parse()?;
        let point = |value: &serde_json::Value| {
            Some(LatLon::new(value[1].as_f64()?, value[0].as_f64()?).to_world())
        };
        let coordinates = &feature["geometry"]["coordinates"];
        if let Some(position) = point(coordinates) {
            let camera = alert(Source::Luxembourg, 4 * id, AlertKind::SpeedCamera, position);
            cameras.push(camera);
        } else if let Some(line) = coordinates.as_array()
            && let (Some(a), Some(b)) = (line.first().and_then(point), line.last().and_then(point))
        {
            // A line is a section, watched in both directions.
            cameras.extend(section(Source::Luxembourg, 2 * id, a, b));
            cameras.extend(section(Source::Luxembourg, 2 * id + 1, b, a));
        }
    }
    Ok(cameras)
}

/// The CSV of the French interior ministry, in Latin-1: number, type, date, limit, latitude,
/// longitude.
pub fn france(csv: &[u8]) -> Vec<Alert> {
    let text: String = csv.iter().map(|byte| char::from(*byte)).collect();
    let cameras = text.lines().skip(1).filter_map(|line| {
        let fields: Vec<&str> = line.split(';').map(str::trim).collect();
        let [number, kind, _, limit, lat, lon, ..] = fields[..] else {
            return None;
        };
        let kind = match kind {
            "ETFR" | "ETPN" => AlertKind::RedLightCamera,
            "ETVM" => AlertKind::SectionStart,
            _ => AlertKind::SpeedCamera,
        };
        let id = number.bytes().fold(0_u64, |id, byte| {
            id.wrapping_mul(37).wrapping_add(byte.into())
        });
        let position = LatLon::new(lat.parse().ok()?, lon.parse().ok()?).to_world();
        Some(Alert {
            limit_kmh: limit.parse().ok(),
            ..alert(Source::France, 2 * id, kind, position)
        })
    });
    cameras.collect()
}

/// The table of the Catalan traffic service: road, kilometre, limit and UTM coordinates. Its sections
/// have other columns, some without decimal commas, and are left to OpenStreetMap.
pub fn catalonia(table: &str) -> Vec<Alert> {
    let cameras = table.lines().enumerate().filter_map(|(line, text)| {
        let number = |text: &str| text.replace(',', ".").parse::<f64>().ok();
        let mut fields = text.split_whitespace().rev();
        let (north, east) = (number(fields.next()?)?, number(fields.next()?)?);
        let limit = fields.next()?.parse().ok()?;
        let _kilometre = number(fields.next()?)?;
        let in_catalonia =
            (250_000.0..540_000.0).contains(&east) && (4_480_000.0..4_760_000.0).contains(&north);
        in_catalonia.then(|| Alert {
            limit_kmh: Some(limit),
            ..alert(
                Source::Catalonia,
                line as u64,
                AlertKind::SpeedCamera,
                from_utm(31, east, north).to_world(),
            )
        })
    });
    cameras.collect()
}

/// The inverse of the UTM projection in the northern half of the world (Snyder, 1987).
fn from_utm(zone: u8, east: f64, north: f64) -> LatLon {
    const RADIUS: f64 = 6_378_137.0;
    const E2: f64 = 0.006_694_38;
    const SCALE: f64 = 0.9996;
    let arc = north / SCALE / (RADIUS * (1.0 - E2 / 4.0 - 3.0 * E2 * E2 / 64.0));
    let root = (1.0 - E2).sqrt();
    let e1 = (1.0 - root) / (1.0 + root);
    // Where the same distance along the central meridian ends.
    let foot = arc + 1.5 * e1 * (2.0 * arc).sin() + 21.0 / 16.0 * e1 * e1 * (4.0 * arc).sin();
    let (sin, cos, tan) = (foot.sin(), foot.cos(), foot.tan());
    let across = RADIUS / (1.0 - E2 * sin * sin).sqrt();
    let along = across * (1.0 - E2) / (1.0 - E2 * sin * sin);
    let d = (east - 500_000.0) / (across * SCALE);
    let (t, c) = (tan * tan, E2 / (1.0 - E2) * cos * cos);
    let lat = foot
        - across * tan / along * (d.powi(2) / 2.0 - (5.0 + 3.0 * t + 10.0 * c) * d.powi(4) / 24.0);
    let lon = (d - (1.0 + 2.0 * t + c) * d.powi(3) / 6.0) / cos;
    LatLon::new(
        lat.to_degrees(),
        lon.to_degrees() + f64::from(zone) * 6.0 - 183.0,
    )
}

pub fn openstreetmap(osm: &Osm) -> Vec<Alert> {
    let mut cameras = Vec::new();
    let mut devices: HashSet<i64> = HashSet::new();
    for control in &osm.controls {
        devices.extend(&control.devices);
        cameras.extend(controlled(osm, control));
    }
    let loose = osm
        .cameras
        .iter()
        .filter(|node| !devices.contains(&node.id));
    cameras.extend(loose.map(|node| Alert {
        limit_kmh: node.limit,
        ..alert(
            Source::Node,
            node.id as u64,
            AlertKind::SpeedCamera,
            node.position,
        )
    }));
    cameras
}

fn controlled(osm: &Osm, control: &Control) -> Vec<Alert> {
    let first = |nodes: &[i64]| nodes.iter().find_map(|node| osm.position(*node));
    let (from, to) = (first(&control.from), first(&control.to));
    let id = control.id as u64;
    let kind = match control.kind {
        ControlKind::Speed => AlertKind::SpeedCamera,
        ControlKind::RedLight => AlertKind::RedLightCamera,
        ControlKind::AverageSpeed => {
            let start = from.or_else(|| first(&control.devices));
            let end = to.or_else(|| osm.position(*control.devices.last()?));
            let (Some(start), Some(end)) = (start, end) else {
                return Vec::new();
            };
            if start.distance_to(end) < 100.0 {
                return Vec::new();
            }
            let limit_kmh = control.limit;
            let ends = section(Source::Relation, id, start, end);
            return ends.map(|end| Alert { limit_kmh, ..end }).to_vec();
        }
    };
    let devices = control.devices.iter().filter_map(|id| osm.position(*id));
    let camera = |(index, position): (usize, World)| {
        let heading = from
            .filter(|from| from.distance_to(position) > 5.0)
            .map(|from| from.bearing_to(position))
            .or_else(|| Some(position.bearing_to(to.filter(|to| to.distance_to(position) > 5.0)?)));
        Alert {
            heading_deg: heading.map(|heading| heading as f32),
            limit_kmh: control.limit,
            ..alert(Source::Relation, 16 * id + index as u64, kind, position)
        }
    };
    devices.enumerate().map(camera).collect()
}

/// One list of both. An official camera takes the place, which volunteers measure
/// better, and whatever else it lacks from the nearest one on OpenStreetMap.
pub fn merge(official: Vec<Alert>, volunteers: Vec<Alert>) -> Vec<Alert> {
    let (official_sections, official) = split_sections(official);
    let (sections, volunteers) = split_sections(volunteers);
    let mut merged = merge_cameras(official, volunteers);
    merged.extend(merge_sections(official_sections, sections));
    merged
}

fn split_sections(cameras: Vec<Alert>) -> (Vec<Alert>, Vec<Alert>) {
    let is_end = |kind| matches!(kind, AlertKind::SectionStart | AlertKind::SectionEnd);
    cameras.into_iter().partition(|camera| is_end(camera.kind))
}

/// Sections stay whole: both ends come from the same list. The French one only has a point for
/// each, so it gives way to any section with two ends.
fn merge_sections(official: Vec<Alert>, volunteers: Vec<Alert>) -> Vec<Alert> {
    const SAME_M: f64 = 500.0;
    let same = |a: &Alert, b: &Alert| {
        let opposite = a.heading_deg.zip(b.heading_deg).is_some_and(opposite);
        !opposite && a.position.distance_to(b.position) < SAME_M
    };
    let (points, whole): (Vec<Alert>, Vec<Alert>) = official
        .into_iter()
        .partition(|end| end.heading_deg.is_none());
    let repeated: HashSet<u64> = volunteers
        .iter()
        .filter(|end| {
            whole
                .iter()
                .any(|other| other.kind == end.kind && same(end, other))
        })
        .map(|end| end.id & !1)
        .collect();
    let mut sections = whole;
    let volunteers = volunteers.into_iter();
    sections.extend(volunteers.filter(|end| !repeated.contains(&(end.id & !1))));
    let alone = |point: &Alert| !sections.iter().any(|end| same(point, end));
    let alone: Vec<Alert> = points.into_iter().filter(alone).collect();
    sections.extend(alone);
    sections
}

fn merge_cameras(official: Vec<Alert>, volunteers: Vec<Alert>) -> Vec<Alert> {
    const SAME_M: f64 = 150.0;
    let mut pairs = Vec::new();
    for (i, a) in official.iter().enumerate() {
        for (j, b) in volunteers.iter().enumerate() {
            let opposite = a.heading_deg.zip(b.heading_deg).is_some_and(opposite);
            if a.kind == b.kind && !opposite && are_close(a, b) {
                let distance = a.position.distance_to(b.position);
                if distance < SAME_M {
                    pairs.push((distance, i, j));
                }
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut merged = official;
    let (mut matched, mut used) = (HashSet::new(), HashSet::new());
    for (_, i, j) in pairs {
        if !matched.contains(&i) && !used.contains(&j) {
            matched.insert(i);
            used.insert(j);
            let (camera, found) = (&mut merged[i], &volunteers[j]);
            camera.position = found.position;
            camera.heading_deg = camera.heading_deg.or(found.heading_deg);
            camera.limit_kmh = camera.limit_kmh.or(found.limit_kmh);
        }
    }
    let rest = volunteers.into_iter().enumerate();
    let rest = rest.filter(|(j, _)| !used.contains(j));
    merged.extend(rest.map(|(_, camera)| camera));
    merged
}

fn is_repeated(other: &Alert, camera: &Alert) -> bool {
    const REPEATED_M: f64 = 60.0;
    const REPEATED_AHEAD_M: f64 = 150.0;
    if other.kind != camera.kind || !are_close(other, camera) {
        return false;
    }
    let apart = other.position.distance_to(camera.position);
    match other.heading_deg.zip(camera.heading_deg) {
        Some(headings) if opposite(headings) => false,
        Some((a, b)) if bearing_difference(a.into(), b.into()) < 30.0 => {
            let limits = other.limit_kmh.zip(camera.limit_kmh);
            apart < REPEATED_M || (apart < REPEATED_AHEAD_M && limits.is_none_or(|(a, b)| a == b))
        }
        _ => apart < REPEATED_M,
    }
}

/// Only once the roads have told where each camera looks: before, those of two carriageways seem the
/// same one. Official lists know what they say.
pub fn drop_repeated(cameras: &mut Vec<Alert>) {
    const ASIDE_M: f64 = 30.0;
    let is_volunteer = |camera: &Alert| {
        [Source::Node, Source::Relation]
            .map(|source| source as u64)
            .contains(&(camera.id >> 56))
    };
    let is_end = |kind| matches!(kind, AlertKind::SectionStart | AlertKind::SectionEnd);
    let is_behind = |other: &Alert, camera: &Alert| {
        let Some(heading) = other.heading_deg.filter(|_| camera.heading_deg.is_some()) else {
            return true;
        };
        let (east, south) = camera.position.offset_from(other.position);
        let (sin, cos) = f64::from(heading).to_radians().sin_cos();
        (east * cos + south * sin).abs() < ASIDE_M
    };
    let mut kept: Vec<Alert> = Vec::with_capacity(cameras.len());
    for camera in cameras.drain(..) {
        let is_same = |other: &Alert| is_repeated(other, &camera) && is_behind(other, &camera);
        let can_go = is_volunteer(&camera) && !is_end(camera.kind);
        if !can_go || !kept.iter().any(is_same) {
            kept.push(camera);
        }
    }
    *cameras = kept;
}

/// A quick look at the grid saves most of the trigonometry.
fn are_close(a: &Alert, b: &Alert) -> bool {
    a.position.y.abs_diff(b.position.y) < 1 << 16
}

fn opposite((a, b): (f32, f32)) -> bool {
    bearing_difference(a.into(), b.into()) > 90.0
}

/// Takes from the road beside each camera the exact heading of its traffic and a missing limit.
pub fn place_on_roads(cameras: &mut [Alert], roads: &[Road]) {
    const BESIDE_M: f64 = 25.0;
    let square = |at: World| (at.x >> 18, at.y >> 18);
    let mut around: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (index, camera) in cameras.iter().enumerate() {
        let (x, y) = square(camera.position);
        for (x, y) in (x.saturating_sub(1)..=x + 1)
            .flat_map(|x| (y.saturating_sub(1)..=y + 1).map(move |y| (x, y)))
        {
            around.entry((x, y)).or_default().push(index);
        }
    }
    let beside = roads.par_iter().flat_map_iter(|road| {
        let segments = road.nodes.windows(2).map(|pair| (pair[0].1, pair[1].1));
        let (around, cameras) = (&around, &*cameras);
        segments.filter(|(a, b)| a != b).flat_map(move |(a, b)| {
            let near = around.get(&square(a)).into_iter().flatten();
            near.filter_map(move |&index| {
                let distance = distance_to(cameras[index].position, [a, b]);
                let segment = (distance, a.bearing_to(b), &road.style);
                (distance < BESIDE_M).then_some((index, segment))
            })
        })
    });
    let mut near = vec![Vec::new(); cameras.len()];
    for (index, segment) in beside.collect::<Vec<_>>() {
        near[index].push(segment);
    }
    for (camera, mut near) in cameras.iter_mut().zip(near) {
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        settle(camera, &near);
    }
}

/// `near` has the segments around the camera, closest first: distance, bearing and road.
fn settle(camera: &mut Alert, near: &[(f64, f64, &Style)]) {
    // Beside a junction the nearest may be the side street.
    let along = |segment: &&(f64, f64, &Style)| {
        let heading = camera.heading_deg.unwrap_or(0.0).into();
        let turn = bearing_difference(segment.1, heading);
        turn < 45.0 || (turn > 135.0 && !segment.2.oneway)
    };
    let aligned = near
        .iter()
        .find(along)
        .filter(|_| camera.heading_deg.is_some());
    let Some(&(distance, bearing, style)) = aligned.or(near.first()) else {
        return;
    };
    let against = |other: f64| bearing_difference(other, bearing) > 90.0;
    let backwards = match camera.heading_deg {
        Some(heading) => against(heading.into()),
        // Between two carriageways nobody can tell which one it watches.
        None if style.oneway => match near.iter().find(|near| against(near.1)) {
            Some(other) if other.0 < distance + 8.0 => return,
            _ => false,
        },
        None => {
            let [ahead, back] = style.limits;
            camera.limit_kmh = camera.limit_kmh.or(known(ahead).filter(|_| ahead == back));
            return;
        }
    };
    // Nobody rides against a one-way road, so there the road is right.
    let backwards = backwards && !style.oneway;
    let bearing = if backwards { bearing + 180.0 } else { bearing };
    camera.heading_deg = Some((bearing % 360.0) as f32);
    let limit = known(style.limits[usize::from(backwards)]);
    camera.limit_kmh = camera.limit_kmh.or(limit);
}

fn known((kmh, assumed): (u8, bool)) -> Option<u8> {
    (!assumed && kmh != 0 && kmh != u8::MAX).then_some(kmh)
}

fn distance_to(position: World, [a, b]: [World; 2]) -> f64 {
    let ((px, py), (bx, by)) = (position.offset_from(a), b.offset_from(a));
    let along = ((px * bx + py * by) / (bx * bx + by * by)).clamp(0.0, 1.0);
    (px - along * bx).hypot(py - along * by)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mapache_core::map::RoadClass;

    #[test]
    fn reads_the_catalan_table() {
        // A camera, with the place OpenStreetMap has for it, and a section.
        let table = "Via  PK  Velocitat  X  Y\n\
                     A-2         597,45      120         416250,5113 4586903,1977\n\
                     C-17        37,79-41,0  80          462228682   462463775\n";
        let cameras = catalonia(table);
        assert_eq!(cameras.len(), 1);
        assert_eq!(cameras[0].limit_kmh, Some(120));
        let there = LatLon::new(41.4293, 1.9976);
        assert!(cameras[0].position.distance_to(there.to_world()) < 20.0);
    }

    #[test]
    fn a_camera_in_two_lists_is_one_camera() {
        let centre = LatLon::new(49.6, 6.1).to_world();
        let kind = AlertKind::SpeedCamera;
        let official = |east: f64| Alert {
            limit_kmh: Some(90),
            ..alert(Source::France, 1, kind, centre.moved_by(east, 0.0))
        };
        let volunteer = |id, east: f64, heading| Alert {
            heading_deg: heading,
            ..alert(Source::Node, id, kind, centre.moved_by(east, 0.0))
        };
        let mut merged = merge(
            vec![official(0.0)],
            vec![
                volunteer(1, 80.0, Some(10.0)),
                // The same one again, the one for the other direction, and a different one.
                volunteer(2, 95.0, None),
                volunteer(3, 100.0, Some(190.0)),
                volunteer(4, 400.0, None),
            ],
        );
        drop_repeated(&mut merged);
        let ids: Vec<u64> = merged.iter().map(|camera| camera.id & 0xff).collect();
        assert_eq!(ids, [1, 3, 4]);
        assert_eq!(merged[0].position, volunteer(1, 80.0, None).position);
        assert_eq!(merged[0].heading_deg, Some(10.0));
        assert_eq!(merged[0].limit_kmh, Some(90));

        // The roads have said that two look the same way: on one road, and on two side by side.
        let mut found = [
            (1, 0.0, 0.0),
            (2, 0.0, 100.0),
            (3, 100.0, 0.0),
            (4, 0.0, 200.0),
        ]
        .map(|(id, east, south)| Alert {
            position: centre.moved_by(east, south),
            ..volunteer(id, 0.0, Some(3.0))
        })
        .to_vec();
        drop_repeated(&mut found);
        let ids: Vec<u64> = found.iter().map(|camera| camera.id & 0xff).collect();
        assert_eq!(ids, [1, 3, 4]);
    }

    #[test]
    fn each_carriageway_keeps_its_camera() {
        let centre = LatLon::new(-23.6, -46.7).to_world();
        let node = |id, east: f64, south: f64| {
            let position = centre.moved_by(east, south);
            alert(Source::Node, id, AlertKind::SpeedCamera, position)
        };
        let road = |east: f64, [from, to]: [f64; 2], oneway| Road {
            style: Style {
                class: RoadClass::Primary,
                link: false,
                oneway,
                tunnel: false,
                bridge: false,
                roundabout: false,
                limits: [(0, false); 2],
            },
            label: Default::default(),
            nodes: vec![
                (0, centre.moved_by(east, from)),
                (1, centre.moved_by(east, to)),
            ],
        };
        let left = |roads: &[Road]| {
            // One on each side, and the first one again.
            let nodes = vec![node(1, 0.0, 0.0), node(2, 20.0, 0.0), node(3, 0.0, 15.0)];
            let mut cameras = merge(vec![], nodes);
            place_on_roads(&mut cameras, roads);
            drop_repeated(&mut cameras);
            let left = cameras.iter().map(|camera| camera.id & 0xff);
            left.collect::<Vec<_>>()
        };
        let (south, north) = ([-300.0, 300.0], [300.0, -300.0]);
        assert_eq!(
            left(&[road(0.0, south, true), road(20.0, north, true)]),
            [1, 2]
        );
        assert_eq!(left(&[road(10.0, south, false)]), [1]);
    }

    #[test]
    fn a_section_keeps_both_ends_of_one_list() {
        let start = LatLon::new(49.6, 6.1).to_world();
        let end = start.moved_by(3000.0, 0.0);
        let french = alert(Source::France, 8, AlertKind::SectionStart, end);
        let known = section(Source::Relation, 5, start, end);
        let merged = merge(vec![french.clone()], known.to_vec());
        assert_eq!(merged, known);

        let official = section(Source::Luxembourg, 6, start.moved_by(300.0, 0.0), end);
        let back = section(Source::Luxembourg, 7, end, start);
        let official = [official, back].concat();
        assert_eq!(merge(official.clone(), known.to_vec()), official);
    }
}
