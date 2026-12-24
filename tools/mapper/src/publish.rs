//! What a publication of the map says of itself: the index of its areas and the regions a rider
//! can download.

use crate::{
    osm::Failure,
    plan::{Area, Bounds, bounds, overlap},
    world::Extract,
};
use mapache_core::map::{BlockId, Pack, Table};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::Path,
};

/// Of the blocks, the roads and the cameras of an area, how much its next version must keep.
const KEPT: f64 = 0.8;
/// Fewer than this may well go in a month.
const FEW: f64 = 50.0;

/// The new index and list of regions. `folder` has an entry `.json` beside each new area, and
/// at least the table of all the others. The names at the end are of new areas that lost too much:
/// they keep their old file.
pub fn publish(
    plan: &[Area],
    extracts: &[Extract],
    old_index: Option<&[u8]>,
    folder: &Path,
    is_forced: bool,
) -> Result<(Value, Value, Vec<String>), Failure> {
    let old: Vec<Value> = match old_index {
        Some(json) => {
            let mut index: Value = serde_json::from_slice(json)?;
            serde_json::from_value(index["areas"].take())?
        }
        None => vec![],
    };
    let limits = |entry: &Value| bounds(&entry["bounds"]).ok_or("an area without bounds");
    let mut entries: Vec<(Bounds, Value)> = Vec::new();
    let mut refused = Vec::new();
    for file in fs::read_dir(folder)? {
        let path = file?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let entry: Value = serde_json::from_slice(&fs::read(&path)?)?;
            if let Err(failure) = check(&entry, &old, folder) {
                let name = entry["name"].as_str().ok_or("an area without name")?;
                eprintln!("{name}: {failure}");
                if !is_forced {
                    refused.push(name.to_owned());
                    continue;
                }
            }
            entries.push((limits(&entry)?, entry));
        }
    }
    for entry in old {
        let bounds = limits(&entry)?;
        if !entries.iter().any(|(other, _)| overlap(*other, bounds)) {
            entries.push((bounds, entry));
        }
    }
    entries.sort_by_key(|(bounds, _)| (bounds[1], bounds[0]));

    let mut blocks = HashMap::new();
    for (_, entry) in &entries {
        let table = table(entry, folder)?;
        blocks.extend(
            table
                .blocks()
                .map(|(id, range)| (id, range.end - range.start)),
        );
    }
    let has = |bounds: Bounds| entries.iter().any(|(other, _)| *other == bounds);
    let missing: Vec<Bounds> = plan
        .iter()
        .map(|area| area.bounds)
        .filter(|bounds| !has(*bounds))
        .collect();
    let regions = regions(extracts, &blocks, &missing);
    let date = entries
        .iter()
        .filter_map(|(_, entry)| entry["date"].as_u64())
        .max();
    let areas: Vec<Value> = entries.into_iter().map(|(_, entry)| entry).collect();
    Ok((
        json!({ "format": 1, "date": date, "areas": areas }),
        json!({ "format": 1, "date": date, "regions": regions }),
        refused,
    ))
}

fn table(entry: &Value, folder: &Path) -> Result<Table, Failure> {
    let name = entry["file"].as_str().ok_or("an area without file")?;
    let mut start = Vec::new();
    let length = entry["table"].as_u64().ok_or("an area without table")?;
    let file = fs::File::open(folder.join(name)).map_err(|e| format!("{name}: {e}"))?;
    std::io::Read::read_to_end(&mut std::io::Read::take(file, length), &mut start)?;
    Ok(Table::read(&start).ok_or_else(|| format!("{name} has no table"))?)
}

/// Opens every block of a new area and compares it with what riders have now.
fn check(entry: &Value, old: &[Value], folder: &Path) -> Result<(), Failure> {
    let file = fs::read(folder.join(entry["file"].as_str().ok_or("no file")?))?;
    let table = Table::read(&file).ok_or("no table")?;
    for (id, range) in table.blocks() {
        let pack = file.get(range.start as usize..range.end as usize);
        let pack = pack.and_then(|bytes| Pack::open(bytes.to_vec()));
        pack.ok_or_else(|| format!("block {} {} is damaged", id.x, id.y))?;
    }
    let Some(old) = old.iter().find(|old| old["bounds"] == entry["bounds"]) else {
        return Ok(());
    };
    for what in ["blocks", "roads_km", "cameras"] {
        let [before, now] = [old, entry].map(|entry| entry[what].as_f64().unwrap_or(0.0));
        if before >= FEW && now < before * KEPT {
            return Err(format!("{what} fell from {before} to {now}").into());
        }
    }
    Ok(())
}

/// The countries and their regions whose blocks have all been published.
fn regions(extracts: &[Extract], sizes: &HashMap<BlockId, u64>, missing: &[Bounds]) -> Vec<Value> {
    let by_id: BTreeMap<&str, &Extract> = extracts.iter().map(|e| (&*e.id, e)).collect();
    let country_of = |extract: &Extract| -> Option<&Extract> {
        let parent = by_id.get(extract.parent.as_deref()?).copied()?;
        (!parent.countries.is_empty()).then_some(parent)
    };
    let regions = extracts.iter().filter_map(|extract| {
        let continent = extract.parent.as_ref()?;
        let parent = country_of(extract);
        // Not the Alps, nor the districts of a region.
        let is_country = by_id.get(&**continent)?.parent.is_none();
        if extract.is_extra || !(is_country || parent.is_some()) {
            return None;
        }
        if missing.iter().any(|bounds| extract.touches(*bounds)) {
            return None;
        }
        // Runs along a row: x, y and how many.
        let mut runs: Vec<[u32; 3]> = Vec::new();
        let mut bytes = 0;
        let mut blocks: Vec<BlockId> = extract.block_ids().collect();
        blocks.sort_by_key(|id| (id.y, id.x));
        for id in blocks {
            let Some(size) = sizes.get(&id) else {
                continue;
            };
            bytes += size;
            match runs.last_mut() {
                Some([x, y, count]) if *y == id.y && *x + *count == id.x => *count += 1,
                _ => runs.push([id.x, id.y, 1]),
            }
        }
        let countries = parent.unwrap_or(extract).countries.clone();
        (!runs.is_empty()).then(|| {
            json!({
                "id": extract.id,
                "name": extract.name,
                "countries": countries,
                "parent": parent.map(|parent| &parent.id),
                "bytes": bytes,
                "blocks": runs,
            })
        })
    });
    regions.collect()
}
