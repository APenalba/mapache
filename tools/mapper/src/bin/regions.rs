//! Lists which blocks of the map each region needs, for the downloads of the app.
//! `scripts/list-regions.sh` shows how to call it.

use serde_json::{Value, json};
use std::{collections::HashMap, error::Error, fs};
use trazada_core::{
    geo::{LatLon, World},
    map::BlockId,
};

/// Points looked at along each side of a block.
const SAMPLES: u32 = 24;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().collect();
    let [_, regions, files] = &arguments[..] else {
        return Err("trazada-regions <index of Geofabrik> <lines with file name and size>".into());
    };
    let index: Value = serde_json::from_str(&fs::read_to_string(regions)?)?;
    let files = fs::read_to_string(files)?;
    let sizes: HashMap<&str, u64> = files
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter_map(|(name, size)| Some((name, size.parse().ok()?)))
        .collect();

    let features = index["features"].as_array().ok_or("no regions")?;
    let regions: Vec<Value> = features
        .iter()
        .filter_map(|region| {
            let about = &region["properties"];
            // Countries without regions of their own are one. Luxembourg comes with the app.
            let country = match about["parent"].as_str()? {
                "spain" => "ES",
                "france" => "FR",
                // The map ends halfway through the others.
                "germany" if matches!(about["id"].as_str()?, "rheinland-pfalz" | "saarland") => {
                    "DE"
                }
                _ => match about["iso3166-1:alpha2"][0].as_str()? {
                    code @ ("BE" | "AD" | "PT") => code,
                    _ => return None,
                },
            };
            let found: Vec<Value> = blocks(&region["geometry"]["coordinates"])
                .iter()
                .filter_map(|id| Some(json!([id.x, id.y, sizes.get(&*id.file_name())?])))
                .collect();
            (!found.is_empty()).then(|| {
                json!({
                    "id": about["id"],
                    "country": country,
                    "name": about["name"],
                    "blocks": found,
                })
            })
        })
        .collect();
    println!("{}", json!({ "regions": regions }));
    Ok(())
}

/// The blocks a region touches, from its GeoJSON polygons.
fn blocks(polygons: &Value) -> Vec<BlockId> {
    let rings: Vec<Vec<World>> = polygons
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|polygon| polygon.as_array().into_iter().flatten())
        .map(|ring| {
            let points = ring.as_array().into_iter().flatten();
            points
                .filter_map(|p| Some(LatLon::new(p[1].as_f64()?, p[0].as_f64()?).to_world()))
                .collect()
        })
        .collect();
    let corners = rings.iter().flatten().map(|point| BlockId::at(*point));
    let (columns, rows): (Vec<u32>, Vec<u32>) = corners.map(|id| (id.x, id.y)).unzip();
    let range = |values: &[u32]| Some(*values.iter().min()?..=*values.iter().max()?);
    let (Some(columns), Some(rows)) = (range(&columns), range(&rows)) else {
        return vec![];
    };
    rows.flat_map(|y| columns.clone().map(move |x| BlockId { x, y }))
        .filter(|id| {
            let [first, end] = id.corners();
            let step = (end.x - first.x) / SAMPLES;
            (0..SAMPLES * SAMPLES).any(|i| {
                let point = World {
                    x: first.x + step * (i % SAMPLES),
                    y: first.y + step * (i / SAMPLES),
                };
                is_inside(point, &rings)
            })
        })
        .collect()
}

fn is_inside(point: World, rings: &[Vec<World>]) -> bool {
    let edges = rings.iter().flat_map(|ring| ring.windows(2));
    let crossed = edges.filter(|edge| {
        let (a, b) = (edge[0], edge[1]);
        let along = (f64::from(point.y) - f64::from(a.y)) / (f64::from(b.y) - f64::from(a.y));
        (a.y > point.y) != (b.y > point.y)
            && f64::from(point.x) < f64::from(a.x) + along * (f64::from(b.x) - f64::from(a.x))
    });
    crossed.count() % 2 == 1
}
