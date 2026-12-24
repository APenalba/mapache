//! Reads the parts of OpenStreetMap extracts the map is made of.

use crate::tags::{self, RoadTags, Tags};
use mapache_core::{
    geo::{LatLon, World},
    map::{AreaKind, PlaceKind},
};
use osmpbf::{BlobDecode, BlobReader, PrimitiveBlock, RelMemberType, TagIter};
use rayon::prelude::*;
use std::{
    collections::{HashMap, HashSet},
    error::Error,
    path::PathBuf,
};

pub type Failure = Box<dyn Error + Send + Sync>;

/// A node tagged as a speed camera.
pub struct CameraNode {
    pub id: i64,
    pub position: World,
    pub limit: Option<u8>,
}

/// Everything of interest in all extracts, each thing once although neighbours overlap.
#[derive(Default)]
pub struct Osm {
    pub ways: Vec<Way>,
    pub shapes: Vec<Shape>,
    pub controls: Vec<Control>,
    pub places: Vec<PlaceNode>,
    pub cameras: Vec<CameraNode>,
    nodes: Vec<i64>,
    positions: Vec<Option<World>>,
}

pub struct Way {
    pub id: i64,
    pub nodes: Vec<i64>,
    pub road: Option<RoadTags>,
    pub area: Option<AreaKind>,
    /// The shore of the sea, with the water on its right.
    pub is_shore: bool,
}

/// An area made of several ways.
pub struct Shape {
    id: i64,
    pub kind: ShapeKind,
    pub ways: Vec<i64>,
}

pub enum ShapeKind {
    Area(AreaKind),
    Country(tags::Country),
}

/// An `enforcement` relation: what is checked, and the nodes where that happens.
pub struct Control {
    pub id: i64,
    pub kind: ControlKind,
    pub limit: Option<u8>,
    pub devices: Vec<i64>,
    pub from: Vec<i64>,
    pub to: Vec<i64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    Speed,
    RedLight,
    AverageSpeed,
}

pub struct PlaceNode {
    id: i64,
    pub position: World,
    pub kind: PlaceKind,
    pub population: u32,
    pub name: String,
}

impl Osm {
    pub fn read(extracts: &[PathBuf]) -> Result<Self, Failure> {
        let mut osm = Self::default();
        for found in scan(extracts, relations)? {
            osm.shapes.extend(found.0);
            osm.controls.extend(found.1);
        }
        unique(&mut osm.shapes, |shape| shape.id);
        unique(&mut osm.controls, |control| control.id);

        let members: HashSet<i64> = osm.shapes.iter().flat_map(|s| &s.ways).copied().collect();
        for found in scan(extracts, |block| ways(block, &members))? {
            osm.ways.extend(found);
        }
        unique(&mut osm.ways, |way| way.id);

        let of_ways = osm.ways.par_iter().flat_map_iter(|way| &way.nodes);
        let mut nodes: Vec<i64> = of_ways.copied().collect();
        for control in &osm.controls {
            nodes.extend(
                control
                    .devices
                    .iter()
                    .chain(&control.from)
                    .chain(&control.to),
            );
        }
        nodes.par_sort_unstable();
        nodes.dedup();

        osm.positions = vec![None; nodes.len()];
        for found in scan(extracts, |block| read_nodes(block, &nodes))? {
            for (index, position) in found.positions {
                osm.positions[index] = Some(position);
            }
            osm.places.extend(found.places);
            osm.cameras.extend(found.cameras);
        }
        osm.nodes = nodes;
        unique(&mut osm.places, |place| place.id);
        unique(&mut osm.cameras, |camera| camera.id);
        Ok(osm)
    }

    /// A small number for a node, to look things up with.
    pub fn index(&self, node: i64) -> Option<usize> {
        self.nodes.binary_search(&node).ok()
    }

    pub fn position(&self, node: i64) -> Option<World> {
        self.positions[self.index(node)?]
    }

    /// The closed rings the ways of a shape form. Nothing if some are missing from the extracts.
    pub fn rings(&self, shape: &Shape, ways: &HashMap<i64, &Way>) -> Vec<Vec<World>> {
        let parts: Option<Vec<&[i64]>> = shape
            .ways
            .iter()
            .map(|id| Some(ways.get(id)?.nodes.as_slice()))
            .collect();
        let rings = join_rings(parts.unwrap_or_default());
        let place = |ring: Vec<i64>| {
            ring.iter()
                .filter_map(|node| self.position(*node))
                .collect()
        };
        rings.into_iter().map(place).collect()
    }
}

/// Runs `read` over every block of the extracts, several at a time.
fn scan<T: Send>(
    extracts: &[PathBuf],
    read: impl Fn(&PrimitiveBlock) -> T + Sync,
) -> Result<Vec<T>, Failure> {
    let mut found = Vec::new();
    for path in extracts {
        let blobs = BlobReader::from_path(path)?.par_bridge();
        let blocks = blobs.map(|blob| match blob?.decode()? {
            BlobDecode::OsmData(block) => Ok(Some(read(&block))),
            _ => Ok(None),
        });
        let blocks: Vec<Option<T>> = blocks.collect::<Result<_, osmpbf::Error>>()?;
        found.extend(blocks.into_iter().flatten());
    }
    Ok(found)
}

fn unique<T: Send>(items: &mut Vec<T>, id: impl Fn(&T) -> i64 + Sync) {
    items.par_sort_by_key(&id);
    items.dedup_by_key(|item| id(item));
}

fn relations(block: &PrimitiveBlock) -> (Vec<Shape>, Vec<Control>) {
    let (mut shapes, mut controls) = (Vec::new(), Vec::new());
    for relation in block.groups().flat_map(|group| group.relations()) {
        let tags: Tags = relation.tags().collect();
        let tag = |key: &str| tags.get(key).copied().unwrap_or("");
        let country = || {
            let code = tags.get("ISO3166-1").or(tags.get("ISO3166-2"))?;
            tags::Country::from_code(code).map(ShapeKind::Country)
        };
        let kind = match tag("type") {
            "multipolygon" => tags::area(&tags).map(ShapeKind::Area),
            "boundary" if tag("boundary") == "administrative" => country(),
            _ => None,
        };
        let members = |kind: RelMemberType, role: Option<&str>| {
            let members = relation.members().filter(|m| {
                m.member_type == kind && role.is_none_or(|role| m.role().is_ok_and(|r| r == role))
            });
            members.map(|member| member.member_id).collect::<Vec<_>>()
        };
        if let Some(kind) = kind {
            shapes.push(Shape {
                id: relation.id(),
                kind,
                ways: members(RelMemberType::Way, None),
            });
        }
        let kind = match (tag("type"), tag("enforcement")) {
            ("enforcement", "maxspeed") => ControlKind::Speed,
            ("enforcement", "traffic_signals") => ControlKind::RedLight,
            ("enforcement", "average_speed") => ControlKind::AverageSpeed,
            _ => continue,
        };
        controls.push(Control {
            id: relation.id(),
            kind,
            limit: number(tag("maxspeed")),
            devices: members(RelMemberType::Node, Some("device")),
            from: members(RelMemberType::Node, Some("from")),
            to: members(RelMemberType::Node, Some("to")),
        });
    }
    (shapes, controls)
}

fn number(limit: &str) -> Option<u8> {
    match tags::parse_limit(limit)? {
        tags::Limit::Kmh(kmh) => Some(kmh),
        _ => None,
    }
}

fn ways(block: &PrimitiveBlock, members: &HashSet<i64>) -> Vec<Way> {
    let mut found = Vec::new();
    for way in block.groups().flat_map(|group| group.ways()) {
        let tags: Tags = way.tags().collect();
        let road = tags::road(&tags);
        let mut nodes: Vec<i64> = way.refs().collect();
        let closed = nodes.len() > 3 && nodes.first() == nodes.last();
        let area = tags::area(&tags).filter(|_| closed);
        let is_shore = tags.get("natural") == Some(&"coastline") && nodes.len() > 1;
        if road.is_some() || area.is_some() || is_shore || members.contains(&way.id()) {
            if road.as_ref().is_some_and(|road| road.reversed) && !is_shore {
                nodes.reverse();
            }
            found.push(Way {
                id: way.id(),
                nodes,
                road,
                area,
                is_shore,
            });
        }
    }
    found
}

#[derive(Default)]
struct Nodes {
    positions: Vec<(usize, World)>,
    places: Vec<PlaceNode>,
    cameras: Vec<CameraNode>,
}

fn read_nodes(block: &PrimitiveBlock, wanted: &[i64]) -> Nodes {
    let mut found = Nodes::default();
    // Both lists are sorted, so they are walked side by side.
    let mut next = None;
    let mut visit = |id: i64, lat: f64, lon: f64, tags: Tags| {
        let position = || LatLon::new(lat, lon).to_world();
        let mut index = next.unwrap_or_else(|| wanted.partition_point(|w| *w < id));
        if wanted.get(index).is_some_and(|w| *w < id) {
            index += wanted[index..].iter().take_while(|w| **w < id).count();
        }
        next = Some(index);
        if wanted.get(index) == Some(&id) {
            found.positions.push((index, position()));
        }
        if let (Some((kind, population)), Some(name)) =
            (tags::place(&tags), tags::latin_name(&tags))
        {
            found.places.push(PlaceNode {
                id,
                position: position(),
                kind,
                population,
                name: name.to_owned(),
            });
        }
        if tags.get("highway") == Some(&"speed_camera") {
            let limit = tags.get("maxspeed").and_then(|limit| number(limit));
            found.cameras.push(CameraNode {
                id,
                position: position(),
                limit,
            });
        }
    };
    for group in block.groups() {
        for node in group.dense_nodes() {
            visit(node.id(), node.lat(), node.lon(), node.tags().collect());
        }
        for node in group.nodes() {
            let tags: TagIter = node.tags();
            visit(node.id(), node.lat(), node.lon(), tags.collect());
        }
    }
    found
}

/// Chains lines that share end nodes into closed rings. Loose ends are left out.
fn join_rings(parts: Vec<&[i64]>) -> Vec<Vec<i64>> {
    let mut at_end: HashMap<i64, Vec<usize>> = HashMap::new();
    for (index, part) in parts.iter().enumerate() {
        if let [first, .., last] = part {
            at_end.entry(*first).or_default().push(index);
            at_end.entry(*last).or_default().push(index);
        }
    }
    let mut used = vec![false; parts.len()];
    let mut rings = Vec::new();
    for start in 0..parts.len() {
        if used[start] || parts[start].len() < 2 {
            continue;
        }
        used[start] = true;
        let mut ring = parts[start].to_vec();
        while ring.first() != ring.last() {
            let end = ring[ring.len() - 1];
            let Some(&next) = at_end[&end].iter().find(|index| !used[**index]) else {
                break;
            };
            used[next] = true;
            let part = parts[next].iter().copied();
            if parts[next][0] == end {
                ring.extend(part.skip(1));
            } else {
                ring.extend(part.rev().skip(1));
            }
        }
        if ring.first() == ring.last() {
            ring.pop();
            rings.push(ring);
        }
    }
    rings
}
