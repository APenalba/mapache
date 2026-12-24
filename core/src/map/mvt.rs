//! Reads web map tiles (Mapbox Vector Tile 2, OpenMapTiles schema) into cells.
//!
//! They know less than the pack: no speed limits, no roundabouts, and road names only where the
//! separate layer of names shares its geometry with the roads.

use super::{
    Area, AreaKind, Cell, CellId, Level, Place, PlaceKind, Road, RoadClass,
    bytes::{Reader, unzigzag},
    pack::{AREA_STEP, CELL_UNITS, unit_shift},
    shape::{Point, Rect, clip_line, clip_ring, simplify_ring},
};
use crate::geo::World;
use std::{collections::HashMap, ops::Range, sync::Arc};

/// Cell units an area may lose in detail to have fewer corners: 4 m.
const AREA_TOLERANCE: f64 = 10.0;

/// `None` if the bytes are not a tile.
pub fn decode(id: CellId, tile: &[u8]) -> Option<Cell> {
    let layers = fields(tile)
        .filter_map(|field| match field {
            Some((3, Value::Bytes(bytes))) => Some(Layer::read(bytes)),
            Some(_) => None,
            None => Some(None),
        })
        .collect::<Option<Vec<_>>>()?;
    let layer = |name: &str| layers.iter().find(|layer| layer.name == name);

    let mut builder = Builder {
        cell: Cell::empty(id),
        texts: HashMap::new(),
    };
    let names = match layer("transportation_name") {
        Some(layer) => names(layer)?,
        None => Names::new(),
    };
    if let Some(layer) = layer("transportation") {
        builder.roads(layer, &names)?;
    }
    for name in ["landuse", "landcover", "water"] {
        if let Some(layer) = layer(name) {
            builder.areas(layer)?;
        }
    }
    if let Some(layer) = layer("place") {
        builder.places(layer)?;
    }
    let mut cell = builder.cell;
    cell.roads.sort_by_key(|road| (road.class, !road.link));
    cell.areas.sort_by_key(|area| area.kind);
    Some(cell)
}

enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

/// The fields of a protobuf message, with a `None` where it breaks off.
fn fields(bytes: &[u8]) -> impl Iterator<Item = Option<(u64, Value<'_>)>> {
    let mut reader = Reader(bytes);
    let mut broken = false;
    std::iter::from_fn(move || {
        if broken || reader.is_empty() {
            return None;
        }
        let mut next = || {
            let key = reader.varint()?;
            let value = match key & 7 {
                0 => Value::Number(reader.varint()?),
                1 => Value::Bytes(reader.take(8)?),
                2 => Value::Bytes(reader.chunk()?),
                5 => Value::Bytes(reader.take(4)?),
                _ => return None,
            };
            Some((key >> 3, value))
        };
        let field = next();
        broken = field.is_none();
        Some(field)
    })
}

struct Layer<'a> {
    name: &'a str,
    extent: u64,
    keys: Vec<&'a str>,
    values: Vec<Text<'a>>,
    features: Vec<&'a [u8]>,
}

/// A property. Of the numbers only small whole ones matter here.
#[derive(Clone, Copy, PartialEq)]
enum Text<'a> {
    Text(&'a str),
    Number(i64),
}

impl<'a> Layer<'a> {
    fn read(bytes: &'a [u8]) -> Option<Self> {
        let mut layer = Self {
            name: "",
            extent: 4096,
            keys: Vec::new(),
            values: Vec::new(),
            features: Vec::new(),
        };
        for field in fields(bytes) {
            match field? {
                (1, Value::Bytes(name)) => layer.name = std::str::from_utf8(name).ok()?,
                (2, Value::Bytes(feature)) => layer.features.push(feature),
                (3, Value::Bytes(key)) => layer.keys.push(std::str::from_utf8(key).ok()?),
                (4, Value::Bytes(value)) => layer.values.push(property(value)?),
                (5, Value::Number(extent)) => layer.extent = extent,
                _ => {}
            }
        }
        (1..=1 << 20).contains(&layer.extent).then_some(layer)
    }

    fn features(&self) -> impl Iterator<Item = Option<Feature<'_>>> {
        self.features.iter().map(|bytes| self.feature(bytes))
    }

    fn feature(&self, bytes: &'a [u8]) -> Option<Feature<'a>> {
        let mut feature = Feature {
            shape: 0,
            tags: Vec::new(),
            lines: Vec::new(),
        };
        for field in fields(bytes) {
            match field? {
                (2, Value::Bytes(tags)) => {
                    let mut tags = Reader(tags);
                    while !tags.is_empty() {
                        let key = self.keys.get(tags.varint()? as usize)?;
                        let value = self.values.get(tags.varint()? as usize)?;
                        feature.tags.push((key, *value));
                    }
                }
                (3, Value::Number(shape)) => feature.shape = shape,
                (4, Value::Bytes(commands)) => feature.lines = geometry(commands, self.extent)?,
                _ => {}
            }
        }
        Some(feature)
    }
}

fn property(bytes: &[u8]) -> Option<Text<'_>> {
    let mut property = Text::Number(0);
    for field in fields(bytes) {
        property = match field? {
            (1, Value::Bytes(text)) => Text::Text(std::str::from_utf8(text).ok()?),
            (6, Value::Number(number)) => Text::Number(unzigzag(number).into()),
            (4 | 5 | 7, Value::Number(number)) => Text::Number(number as i64),
            _ => continue,
        };
    }
    Some(property)
}

/// Lines or rings in cell units. Rings come without repeating their first point.
fn geometry(commands: &[u8], extent: u64) -> Option<Vec<Vec<Point>>> {
    let scale = f64::from(CELL_UNITS) / extent as f64;
    let mut commands = Reader(commands);
    let mut lines: Vec<Vec<Point>> = Vec::new();
    let mut at: Point = [0, 0];
    while !commands.is_empty() {
        let command = commands.varint()?;
        let count = command >> 3;
        match command & 7 {
            kind @ (1 | 2) => {
                for _ in 0..count {
                    for axis in &mut at {
                        *axis = axis.wrapping_add(commands.zigzag()?);
                    }
                    if kind == 1 {
                        lines.push(Vec::new());
                    }
                    let point = at.map(|v| (f64::from(v) * scale).round() as i32);
                    lines.last_mut()?.push(point);
                }
            }
            7 => {}
            _ => return None,
        }
    }
    Some(lines)
}

struct Feature<'a> {
    shape: u64,
    tags: Vec<(&'a str, Text<'a>)>,
    lines: Vec<Vec<Point>>,
}

impl<'a> Feature<'a> {
    fn text(&self, key: &str) -> &'a str {
        match self.tags.iter().find(|tag| tag.0 == key) {
            Some((_, Text::Text(text))) => text,
            _ => "",
        }
    }

    fn number(&self, key: &str) -> i64 {
        match self.tags.iter().find(|tag| tag.0 == key) {
            Some((_, Text::Number(number))) => *number,
            _ => 0,
        }
    }
}

/// Name and number of the road along each stretch between two points.
type Names<'a> = HashMap<[Point; 2], (&'a str, &'a str)>;

fn stretch(pair: &[Point]) -> Option<[Point; 2]> {
    let &[a, b] = pair else { return None };
    Some([a.min(b), a.max(b)])
}

fn names<'a>(layer: &'a Layer) -> Option<Names<'a>> {
    let mut names = Names::new();
    for feature in layer.features() {
        let feature = feature?;
        let label = (feature.text("name:latin"), feature.text("ref"));
        let pairs = feature.lines.iter().flat_map(|line| line.windows(2));
        names.extend(pairs.filter_map(stretch).map(|pair| (pair, label)));
    }
    Some(names)
}

struct Builder<'a> {
    cell: Cell,
    texts: HashMap<&'a str, Arc<str>>,
}

impl<'a> Builder<'a> {
    fn roads(&mut self, layer: &Layer, names: &Names<'a>) -> Option<()> {
        for feature in layer.features() {
            let mut feature = feature?;
            let (Some(class), 2) = (road_class(feature.text("class")), feature.shape) else {
                continue;
            };
            let link = feature.number("ramp") == 1;
            if self.cell.id.level == Level::Overview
                && (class < RoadClass::Tertiary || link && class < RoadClass::Trunk)
            {
                continue;
            }
            let oneway = feature.number("oneway");
            let brunnel = feature.text("brunnel");
            for line in &mut feature.lines {
                if oneway == -1 {
                    line.reverse();
                }
                let known = line.windows(2).filter_map(stretch);
                let label = known.filter_map(|pair| names.get(&pair)).next();
                let (name, reference) = label.copied().unwrap_or_default();
                let (name, reference) = (self.shared(name), self.shared(reference));
                for piece in clip_line(line, &square(0)) {
                    let points = self.add(&piece);
                    self.cell.roads.push(Road {
                        points,
                        class,
                        link,
                        oneway: oneway != 0,
                        tunnel: brunnel == "tunnel",
                        bridge: brunnel == "bridge",
                        roundabout: false,
                        limits: [None; 2],
                        name: name.clone(),
                        reference: reference.clone(),
                    });
                }
            }
        }
        Some(())
    }

    fn areas(&mut self, layer: &Layer) -> Option<()> {
        for feature in layer.features() {
            let feature = feature?;
            let kind = match (layer.name, feature.text("class")) {
                ("water", class) if class != "swimming_pool" => AreaKind::Water,
                ("landcover", "wood") => AreaKind::Forest,
                (
                    "landuse",
                    "residential" | "suburb" | "quarter" | "neighbourhood" | "commercial"
                    | "retail" | "industrial",
                ) => AreaKind::BuiltUp,
                _ => continue,
            };
            if feature.shape != 3 {
                continue;
            }
            let first = self.cell.rings.len() as u32;
            for ring in &feature.lines {
                let ring = clip_ring(ring, &square(2 * AREA_STEP));
                let ring = simplify_ring(&ring, AREA_TOLERANCE);
                if !ring.is_empty() {
                    let points = self.add(&ring);
                    self.cell.rings.push(points);
                }
            }
            let rings = first..self.cell.rings.len() as u32;
            if !rings.is_empty() {
                self.cell.areas.push(Area { kind, rings });
            }
        }
        Some(())
    }

    fn places(&mut self, layer: &'a Layer) -> Option<()> {
        for feature in layer.features() {
            let feature = feature?;
            // The rank of a place of usual size, as the pack counts them.
            let (kind, rank) = match feature.text("class") {
                "city" => (PlaceKind::City, 4),
                "town" => (PlaceKind::Town, 7),
                "village" => (PlaceKind::Village, 12),
                "suburb" => (PlaceKind::Suburb, 9),
                _ => continue,
            };
            let Some(&point) = feature.lines.first().and_then(|line| line.first()) else {
                continue;
            };
            // Tiles repeat what lies just outside, for labels cut by their border.
            let inside = point.iter().all(|v| (0..CELL_UNITS).contains(v));
            if let (Some(name), true) = (self.shared(feature.text("name:latin")), inside) {
                self.cell.places.push(Place {
                    position: self.world(point),
                    kind,
                    rank,
                    name,
                });
            }
        }
        Some(())
    }

    fn shared(&mut self, text: &'a str) -> Option<Arc<str>> {
        let shared = || {
            self.texts
                .entry(text)
                .or_insert_with(|| text.into())
                .clone()
        };
        (!text.is_empty()).then(shared)
    }

    fn add(&mut self, line: &[Point]) -> Range<u32> {
        let start = self.cell.points.len() as u32;
        let points: Vec<World> = line.iter().map(|point| self.world(*point)).collect();
        self.cell.points.extend(points);
        start..self.cell.points.len() as u32
    }

    fn world(&self, [x, y]: Point) -> World {
        let (origin, shift) = (self.cell.id.origin(), unit_shift(self.cell.id.level));
        World {
            x: origin.x.wrapping_add_signed(x << shift),
            y: origin.y.wrapping_add_signed(y << shift),
        }
    }
}

fn square(margin: i32) -> Rect {
    Rect {
        min: [0, 0],
        max: [CELL_UNITS, CELL_UNITS],
    }
    .grown(margin)
}

fn road_class(class: &str) -> Option<RoadClass> {
    Some(match class {
        "motorway" => RoadClass::Motorway,
        "trunk" => RoadClass::Trunk,
        "primary" => RoadClass::Primary,
        "secondary" => RoadClass::Secondary,
        "tertiary" => RoadClass::Tertiary,
        "minor" => RoadClass::Minor,
        "service" => RoadClass::Service,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(parts: &[(u64, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (field, bytes) in parts {
            // Everything in these tests is shorter than 128 bytes.
            out.extend([(field << 3 | 2) as u8, bytes.len() as u8]);
            out.extend(*bytes);
        }
        out
    }

    fn layer(name: &str, class: &str, shape: u8, extent: &[u8], geometry: &[i32]) -> Vec<u8> {
        let mut commands = Vec::new();
        for number in geometry {
            let mut number = *number as u32;
            while number >= 0x80 {
                commands.push(number as u8 | 0x80);
                number >>= 7;
            }
            commands.push(number as u8);
        }
        let mut feature = message(&[(2, &[0, 0]), (4, &commands)]);
        feature.extend([3 << 3, shape]);
        let value = message(&[(1, class.as_bytes())]);
        let mut layer = message(&[
            (1, name.as_bytes()),
            (2, &feature),
            (3, b"class"),
            (4, &value),
        ]);
        layer.push(5 << 3);
        layer.extend(extent);
        message(&[(3, &layer)])
    }

    const fn zigzag(value: i32) -> i32 {
        value << 1 ^ value >> 31
    }

    const ID: CellId = CellId {
        level: Level::Detail,
        x: 8470,
        y: 5583,
    };

    #[test]
    fn a_road_is_cut_where_the_tile_ends() {
        // Extent 512, so 8 cell units each, from 16 units outside to the middle.
        let geometry = [9, zigzag(-16), zigzag(10), 10, zigzag(272), 0];
        let tile = layer("transportation", "primary", 2, &[0x80, 4], &geometry);
        let cell = decode(ID, &tile).unwrap();
        let origin = ID.origin();
        let at = |x: u32, y: u32| World {
            x: origin.x + ((x * 8) << 6),
            y: origin.y + ((y * 8) << 6),
        };
        assert_eq!(cell.line(&cell.roads[0]), [at(0, 10), at(256, 10)]);
        for end in 0..tile.len() {
            decode(ID, &tile[..end]);
        }
    }

    #[test]
    fn a_ring_closes_without_repeating_its_first_point() {
        let side = zigzag(1000);
        let back = zigzag(-1000);
        let geometry = [9, side, side, 26, side, 0, 0, side, back, 0, 15];
        let tile = layer("water", "lake", 3, &[0x80, 32], &geometry);
        let cell = decode(ID, &tile).unwrap();
        let rings: Vec<_> = cell.rings_of(&cell.areas[0]).collect();
        assert_eq!((rings.len(), rings[0].len()), (1, 4));
    }
}
