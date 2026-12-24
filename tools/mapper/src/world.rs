//! The extracts of Geofabrik and the blocks each one touches.

use crate::osm::Failure;
use mapache_core::map::BlockId;
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};

/// Blocks along each side of the world.
const ACROSS: f64 = 512.0;
/// Countries that the index of Geofabrik leaves without a code. The phone names them by it.
const CODES: [(&str, &[&str]); 6] = [
    ("american-oceania", &["AS", "GU", "MP"]),
    ("canary-islands", &["IC"]),
    ("comores", &["KM"]),
    ("guernsey-jersey", &["GG", "JE"]),
    ("isle-of-man", &["IM"]),
    ("kosovo", &["XK"]),
];

pub struct Extract {
    pub id: String,
    /// As in its address: `europe/spain/aragon`.
    pub path: String,
    pub name: String,
    pub parent: Option<String>,
    /// Two letters each. Empty for a region of a country.
    pub countries: Vec<String>,
    /// It repeats what others have, like the Alps.
    pub is_extra: bool,
    pub blocks: BTreeSet<(u32, u32)>,
}

/// Reads `index-v1.json`.
pub fn read(json: &[u8]) -> Result<Vec<Extract>, Failure> {
    let json: Value = serde_json::from_slice(json)?;
    let features = json["features"].as_array().ok_or("no extracts")?;
    let mut extras = HashSet::new();
    for about in features.iter().map(|feature| &feature["properties"]) {
        let special = about["special_regions"].as_array().into_iter().flatten();
        extras.extend(special.filter_map(|id| Some((about["id"].as_str()?, id.as_str()?))));
    }
    let extract = |feature: &Value| {
        let about = &feature["properties"];
        let text = |key: &str| about[key].as_str().map(str::to_owned);
        let path = about["urls"]["pbf"].as_str()?;
        let path = path.strip_prefix("https://download.geofabrik.de/")?;
        let (id, parent) = (text("id")?, text("parent"));
        let codes = about["iso3166-1:alpha2"].as_array().into_iter().flatten();
        let missing = CODES.iter().find(|(country, _)| *country == id);
        let missing = missing.into_iter().flat_map(|(_, codes)| codes.iter());
        Some(Extract {
            path: path.strip_suffix("-latest.osm.pbf")?.to_owned(),
            name: text("name")?,
            countries: (codes.filter_map(Value::as_str).chain(missing.copied()))
                .map(str::to_owned)
                .collect(),
            is_extra: parent
                .as_ref()
                .is_some_and(|parent| extras.contains(&(&**parent, &*id))),
            blocks: blocks(&feature["geometry"]["coordinates"]),
            id,
            parent,
        })
    };
    let extracts = features
        .iter()
        .map(|feature| extract(feature).ok_or("a strange extract"));
    Ok(extracts.collect::<Result<_, _>>()?)
}

type Point = (f64, f64);

/// The blocks a shape touches, from its GeoJSON polygons.
fn blocks(polygons: &Value) -> BTreeSet<(u32, u32)> {
    let polygons = polygons.as_array().into_iter().flatten();
    let rings = polygons.flat_map(|polygon| polygon.as_array().into_iter().flatten());
    let rings: Vec<Vec<Point>> = rings
        .map(|ring| {
            let points = ring.as_array().into_iter().flatten();
            points
                .filter_map(|p| Some(on_grid(p[0].as_f64()?, p[1].as_f64()?)))
                .collect()
        })
        .collect();
    let mut found = BTreeSet::new();
    let edges: Vec<[Point; 2]> = rings
        .iter()
        .flat_map(|ring| ring.windows(2))
        .map(|edge| [edge[0], edge[1]])
        .collect();
    // The blocks its border crosses. The others are inside or outside as a whole.
    for [a, b] in &edges {
        let steps = ((b.0 - a.0).abs().max((b.1 - a.1).abs()) * 50.0)
            .ceil()
            .max(1.0);
        for step in 0..=steps as u32 {
            let along = f64::from(step) / steps;
            let (x, y) = (a.0 + along * (b.0 - a.0), a.1 + along * (b.1 - a.1));
            found.insert((x as u32, y as u32));
        }
    }
    let rows = found.iter().map(|block| block.1);
    let (first, last) = (rows.clone().min().unwrap_or(1), rows.max().unwrap_or(0));
    for row in first..=last {
        let y = f64::from(row) + 0.5;
        let crossing = |[a, b]: &[Point; 2]| {
            ((a.1 > y) != (b.1 > y)).then(|| a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0))
        };
        let mut crossings: Vec<f64> = edges.iter().filter_map(crossing).collect();
        crossings.sort_by(f64::total_cmp);
        for span in crossings.as_chunks::<2>().0 {
            let [first, end] = span.map(|x| (x - 0.5).ceil() as u32);
            found.extend((first..end).map(|x| (x, row)));
        }
    }
    found
}

/// Counted in blocks. The edges of the world stay inside of it.
fn on_grid(lon: f64, lat: f64) -> Point {
    let down = 0.5 - lat.to_radians().tan().asinh() / std::f64::consts::TAU;
    [(lon + 180.0) / 360.0, down]
        .map(|part| (part * ACROSS).clamp(0.0, ACROSS - 1e-6))
        .into()
}

impl Extract {
    pub fn touches(&self, [x0, y0, x1, y1]: [u32; 4]) -> bool {
        self.blocks
            .iter()
            .any(|(x, y)| (x0..x1).contains(x) && (y0..y1).contains(y))
    }

    pub fn block_ids(&self) -> impl Iterator<Item = BlockId> {
        self.blocks.iter().map(|&(x, y)| BlockId { x, y })
    }
}
