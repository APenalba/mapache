//! Splits the world in areas, each built on its own from a few extracts.

use crate::{osm::Failure, world::Extract};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Extracts of one area together, so that they fit in the memory and the disk of a small machine.
const MOST_BYTES: u64 = 3_000_000_000;
/// Regions together hold their whole country, but for what is lost between them.
const WHOLE: f64 = 0.9;

/// A rectangle of blocks: the first one and the one past the last.
pub type Bounds = [u32; 4];

pub struct Area {
    pub name: String,
    /// The continent, as Geofabrik divides them.
    pub part: String,
    pub bounds: Bounds,
    /// Paths of the extracts.
    pub extracts: Vec<String>,
}

pub fn overlap(a: Bounds, b: Bounds) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// `sizes` has the bytes of each extract, by path.
pub fn plan(extracts: &[Extract], sizes: &HashMap<&str, u64>) -> Result<Vec<Area>, Failure> {
    let size = |extract: &Extract| {
        let size = sizes.get(&*extract.path).copied();
        size.ok_or_else(|| format!("no size for {}", extract.path))
    };
    let mut pieces = Vec::new();
    // Nobody rides in Antarctica.
    let roots = extracts
        .iter()
        .filter(|e| e.parent.is_none() && e.id != "antarctica");
    let mut whole: Vec<&Extract> = roots.collect();
    while let Some(extract) = whole.pop() {
        let own = |e: &&Extract| e.parent.as_ref() == Some(&extract.id) && !e.is_extra;
        let regions: Vec<&Extract> = extracts.iter().filter(own).collect();
        let own_size = size(extract)?;
        let mut together = 0;
        for region in &regions {
            together += size(region)?;
        }
        let is_divided = together as f64 >= own_size as f64 * WHOLE;
        if !regions.is_empty() && (extract.parent.is_none() || is_divided) {
            whole.extend(regions);
        } else {
            pieces.push(Piece {
                path: &extract.path,
                bytes: own_size,
                blocks: extract.blocks.iter().copied().collect(),
            });
        }
    }
    pieces.sort_by_key(|piece| piece.path);

    let mut areas = Vec::new();
    split(pieces, &mut areas);
    let mut counts: HashMap<String, usize> = HashMap::new();
    let areas = areas.into_iter().map(|(bounds, pieces)| {
        // The one of its largest extract.
        let largest = pieces.iter().max_by_key(|piece| piece.bytes);
        let part = largest.map_or("", |piece| piece.path.split('/').next().unwrap_or(""));
        let count = counts.entry(part.to_owned()).or_default();
        *count += 1;
        Area {
            name: format!("{part}-{count}"),
            part: part.to_owned(),
            bounds,
            extracts: pieces.iter().map(|piece| piece.path.to_owned()).collect(),
        }
    });
    Ok(areas.collect())
}

/// An extract, with its blocks inside the rectangle at hand.
#[derive(Clone)]
struct Piece<'a> {
    path: &'a str,
    bytes: u64,
    blocks: Vec<(u32, u32)>,
}

fn split<'a>(pieces: Vec<Piece<'a>>, areas: &mut Vec<(Bounds, Vec<Piece<'a>>)>) {
    let blocks = || pieces.iter().flat_map(|piece| &piece.blocks);
    let Some(&(x, y)) = blocks().next() else {
        return;
    };
    let bounds = blocks().fold([x, y, x + 1, y + 1], |bounds, &(x, y)| {
        let [x0, y0, x1, y1] = bounds;
        [x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)]
    });
    let [x0, y0, x1, y1] = bounds;
    let bytes: u64 = pieces.iter().map(|piece| piece.bytes).sum();
    if bytes <= MOST_BYTES || (x1 - x0, y1 - y0) == (1, 1) {
        areas.push((bounds, pieces));
        return;
    }
    let along = |axis: usize, &(x, y): &(u32, u32)| [x, y][axis];
    let cuts = (x0 + 1..x1)
        .map(|cut| (0, cut))
        .chain((y0 + 1..y1).map(|cut| (1, cut)));
    // The one that leaves the least work for the heavier side.
    let best = cuts.min_by_key(|&(axis, cut)| {
        let (mut before, mut after) = (0, 0);
        for piece in &pieces {
            let places = || piece.blocks.iter().map(|block| along(axis, block));
            before += piece.bytes * u64::from(places().any(|at| at < cut));
            after += piece.bytes * u64::from(places().any(|at| at >= cut));
        }
        (before.max(after), before + after)
    });
    let Some((axis, cut)) = best else {
        return;
    };
    for is_before in [true, false] {
        let half = pieces.iter().cloned().filter_map(|mut piece| {
            piece
                .blocks
                .retain(|block| (along(axis, block) < cut) == is_before);
            (!piece.blocks.is_empty()).then_some(piece)
        });
        split(half.collect(), areas);
    }
}

pub fn to_json(areas: &[Area]) -> String {
    let areas = areas.iter().map(|area| {
        let area = json!({
            "name": area.name,
            "part": area.part,
            "bounds": area.bounds,
            "extracts": area.extracts,
        });
        format!("  {area}")
    });
    let areas: Vec<String> = areas.collect();
    format!("{{\"areas\": [\n{}\n]}}\n", areas.join(",\n"))
}

pub fn read(json: &[u8]) -> Result<Vec<Area>, Failure> {
    let json: Value = serde_json::from_slice(json)?;
    let area = |area: &Value| {
        let text = |value: &Value| Some(value.as_str()?.to_owned());
        Some(Area {
            name: text(&area["name"])?,
            part: text(&area["part"])?,
            bounds: bounds(&area["bounds"])?,
            extracts: area["extracts"]
                .as_array()?
                .iter()
                .map(text)
                .collect::<Option<_>>()?,
        })
    };
    let areas = json["areas"].as_array().ok_or("no areas")?;
    let areas: Option<Vec<Area>> = areas.iter().map(area).collect();
    Ok(areas.ok_or("a strange area")?)
}

pub fn bounds(json: &Value) -> Option<Bounds> {
    let numbers = json
        .as_array()?
        .iter()
        .map(|n| u32::try_from(n.as_u64()?).ok());
    numbers.collect::<Option<Vec<_>>>()?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract(id: &str, parent: Option<&str>, blocks: &[(u32, u32)]) -> Extract {
        Extract {
            id: id.to_owned(),
            path: id.to_owned(),
            name: id.to_owned(),
            parent: parent.map(str::to_owned),
            countries: vec![],
            is_extra: false,
            blocks: blocks.iter().copied().collect(),
        }
    }

    #[test]
    fn every_block_is_in_one_area() {
        // The last one is on both sides of the line of 180 degrees.
        let extracts = [
            extract("land", None, &[]),
            extract("a", Some("land"), &[(10, 10), (11, 10), (12, 11)]),
            extract("b", Some("land"), &[(12, 10), (12, 11), (13, 12)]),
            extract("c", Some("land"), &[(0, 40), (511, 40), (511, 41)]),
        ];
        let sizes = [
            ("land", 6_000_000_000),
            ("a", 2_000_000_000),
            ("b", 2_000_000_000),
        ];
        let sizes = sizes.into_iter().chain([("c", 2_000_000_000)]).collect();
        let areas = plan(&extracts, &sizes).unwrap();
        assert!(areas.len() > 2);
        for extract in &extracts {
            for &(x, y) in &extract.blocks {
                let block = [x, y, x + 1, y + 1];
                let holding = areas.iter().filter(|area| overlap(area.bounds, block));
                let holding: Vec<_> = holding.collect();
                assert_eq!(holding.len(), 1, "{x} {y}");
                assert!(holding[0].extracts.contains(&extract.path));
            }
        }
    }
}
