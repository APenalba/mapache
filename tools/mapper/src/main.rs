//! Builds the offline map. `scripts/build-map.sh` and `scripts/publish-map.sh` show how to call it.

mod build;
mod cameras;
mod cover;
mod lists;
mod osm;
mod plan;
mod publish;
mod regions;
mod sea;
mod tags;
mod world;
mod write;

use build::{Drafts, Nodes, Place, Road, Style};
use lists::LISTS;
use mapache_core::{
    alert::Alert,
    geo::World,
    map::{AreaKind, BlockId, CellId, Level, RoadClass, SpeedLimit, Table},
};
use osm::{Failure, Osm, ShapeKind};
use rayon::prelude::*;
use regions::Regions;
use sea::Sea;
use serde_json::json;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Write},
    path::Path,
    time::Instant,
};
use tags::{Country, Limit, RoadTags, Zone};

const USAGE: &str = "mapache-mapper addresses <index-v1.json>
    the path of every extract
mapache-mapper plan <index-v1.json> <lines with path and size>
    the areas of the world
mapache-mapper names <areas.json> [<part>]
    the names of the areas, as JSON
mapache-mapper needs <areas.json> <area>
    lines with what to fetch: `osm <path>` and `cameras <name> <address>...`
mapache-mapper build <areas.json> <area> <yyyymmddhhmm> <folder with what it needs> <output folder>
mapache-mapper publish <areas.json> <index-v1.json> <index.json or -> <folder> <output folder> [--force]
    index.json and regions.json, and the names of the areas that stay as they were";
/// Alerts begin before the block they are in.
const CAMERAS_AROUND_M: f64 = 20_000.0;

fn main() -> Result<(), Failure> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["addresses", extracts] => {
            for extract in world::read(&fs::read(extracts)?)? {
                println!("{}", extract.path);
            }
        }
        ["plan", extracts, sizes] => {
            let sizes = fs::read_to_string(sizes)?;
            let sizes = sizes.lines().filter_map(|line| line.split_once(' '));
            let sizes = sizes.filter_map(|(path, size)| Some((path, size.parse().ok()?)));
            let areas = plan::plan(&world::read(&fs::read(extracts)?)?, &sizes.collect())?;
            print!("{}", plan::to_json(&areas));
        }
        ["names", areas, ref part @ ..] => {
            let areas = plan::read(&fs::read(areas)?)?;
            let wanted = areas
                .iter()
                .filter(|area| part.iter().all(|part| *part == area.part));
            println!(
                "{}",
                json!(wanted.map(|area| &area.name).collect::<Vec<_>>())
            );
        }
        ["needs", areas, name] => {
            let area = area(areas, name)?;
            for path in &area.extracts {
                println!("osm {path}");
            }
            for list in LISTS.iter().filter(|list| list.touches(area.bounds)) {
                println!("cameras {} {}", list.name, list.urls.join(" "));
            }
        }
        ["build", areas, name, time, inputs, output] => {
            build(
                &area(areas, name)?,
                time,
                Path::new(inputs),
                Path::new(output),
            )?;
        }
        [
            "publish",
            areas,
            extracts,
            old,
            folder,
            output,
            ref force @ ..,
        ] => {
            let old = (old != "-").then(|| fs::read(old)).transpose()?;
            let (index, regions, refused) = publish::publish(
                &plan::read(&fs::read(areas)?)?,
                &world::read(&fs::read(extracts)?)?,
                old.as_deref(),
                Path::new(folder),
                force == ["--force"],
            )?;
            fs::write(Path::new(output).join("index.json"), index.to_string())?;
            fs::write(Path::new(output).join("regions.json"), regions.to_string())?;
            for name in refused {
                println!("{name}");
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn area(areas: &str, name: &str) -> Result<plan::Area, Failure> {
    let areas = plan::read(&fs::read(areas)?)?;
    let area = areas.into_iter().find(|area| area.name == name);
    Ok(area.ok_or_else(|| format!("no area {name}"))?)
}

/// Writes the file of an area and, beside it, its entry for the index.
fn build(area: &plan::Area, time: &str, inputs: &Path, output: &Path) -> Result<(), Failure> {
    // Without the century it fits in 32 bits.
    let date = time.get(2..).filter(|date| date.len() == 10);
    let date: u32 = date.ok_or("a strange date")?.parse()?;
    let start = Instant::now();
    let step = |what: &str| eprintln!("{:5.1} s  {what}", start.elapsed().as_secs_f32());

    let extract = |path: &String| {
        let name = format!("{}.osm.pbf", path.replace('/', "_"));
        inputs.join("osm").join(name)
    };
    let osm = Osm::read(&area.extracts.iter().map(extract).collect::<Vec<_>>())?;
    step("extracts read");
    let (areas, countries) = shapes(&osm);
    let roads = roads(&osm, &areas, &countries);
    step(&format!("{} roads, {} areas", roads.len(), areas.len()));

    let mut official = Vec::new();
    let mut attribution = vec!["© OpenStreetMap contributors"];
    for list in LISTS.iter().filter(|list| list.touches(area.bounds)) {
        official.extend(list.cameras(&fs::read(inputs.join("cameras").join(list.name))?)?);
        attribution.push(list.credit);
    }
    let mut cameras = cameras::merge(official, cameras::openstreetmap(&osm));
    cameras::place_on_roads(&mut cameras, &roads);
    cameras::drop_repeated(&mut cameras);
    step(&format!("{} cameras", cameras.len()));

    let places: Vec<Place> = osm.places.iter().map(place).collect();
    let shore = shore(&osm);
    drop(osm);
    let sea = Sea::new(&shore, &roads, area.bounds);
    drop(shore);
    step("sea closed");
    let map = Map {
        roads,
        areas,
        places,
        sea,
        cameras,
        date,
        attribution: attribution.join(", "),
    };

    fs::create_dir_all(output)?;
    let packs_path = output.join(format!("{}.part", area.name));
    let mut packs = File::create(&packs_path)?;
    let mut blocks = Vec::new();
    let [x0, y0, x1, y1] = area.bounds;
    for y in y0..y1 {
        // Row by row, because all the cells of a country take a lot of memory.
        let row = [x0, x1 - 1].map(|x| BlockId { x, y }.cells());
        let mut of_blocks: HashMap<BlockId, [Drafts; 2]> = HashMap::new();
        for (index, (level, drafts)) in map.drafts([row[0][0], row[1][1]]).into_iter().enumerate() {
            for (cell, draft) in drafts {
                let block = BlockId::at(origin(level, cell));
                of_blocks.entry(block).or_default()[index].insert(cell, draft);
            }
        }
        let mut of_blocks: Vec<(BlockId, [Drafts; 2])> = of_blocks.into_iter().collect();
        of_blocks.sort_by_key(|(block, _)| block.x);
        for (block, drafts) in of_blocks {
            let near = |camera: &&Alert| block.distance_to(camera.position) < CAMERAS_AROUND_M;
            let cameras: Vec<Alert> = map.cameras.iter().filter(near).cloned().collect();
            let pack = map.pack(block.cells(), drafts, &cameras);
            packs.write_all(&pack)?;
            blocks.push((block, u32::try_from(pack.len())?));
        }
        step(&format!("row {y} of {y1}, {} blocks", blocks.len()));
    }

    let table = Table::write(date, &blocks);
    let file = format!("{}-{time}.map", area.name);
    let mut whole = File::create(output.join(&file))?;
    whole.write_all(&table)?;
    io::copy(&mut File::open(&packs_path)?, &mut whole)?;
    fs::remove_file(&packs_path)?;

    let is_inside = |at: World| {
        let BlockId { x, y } = BlockId::at(at);
        (x0..x1).contains(&x) && (y0..y1).contains(&y)
    };
    let own_roads = map
        .roads
        .par_iter()
        .filter(|road| is_inside(road.nodes[0].1));
    let metres = own_roads.map(|road| {
        let steps = road.nodes.windows(2);
        steps
            .map(|pair| pair[0].1.distance_to(pair[1].1))
            .sum::<f64>()
    });
    let entry = json!({
        "name": area.name,
        "part": area.part,
        "bounds": area.bounds,
        "file": file,
        "date": date,
        "table": table.len(),
        "bytes": whole.metadata()?.len(),
        "blocks": blocks.len(),
        "roads_km": (metres.sum::<f64>() / 1000.0).round(),
        "cameras": map.cameras.iter().filter(|camera| is_inside(camera.position)).count(),
    });
    fs::write(
        output.join(format!("{}.json", area.name)),
        entry.to_string(),
    )?;
    step(&entry.to_string());
    Ok(())
}

/// Everything that goes into packs.
struct Map {
    roads: Vec<Road>,
    areas: Vec<build::Area>,
    places: Vec<Place>,
    sea: Sea,
    cameras: Vec<Alert>,
    date: u32,
    attribution: String,
}

type Corners = [(u32, u32); 2];

fn origin(level: Level, (x, y): (u32, u32)) -> World {
    CellId { level, x, y }.origin()
}

/// The same corners as cells of the detail level.
fn in_detail(overview: Corners) -> Corners {
    let zoom = Level::Detail.zoom() - Level::Overview.zoom();
    overview.map(|(x, y)| (x << zoom, y << zoom))
}

impl Map {
    /// The cells of both levels between two corners of the overview.
    fn drafts(&self, bounds: Corners) -> [(Level, Drafts); 2] {
        let levels = [
            (Level::Detail, in_detail(bounds)),
            (Level::Overview, bounds),
        ];
        levels.map(|(level, bounds)| {
            let mut drafts = build::drafts(level, bounds, &self.roads, &self.areas, &self.places);
            self.sea.fill(level, bounds, &mut drafts);
            (level, drafts)
        })
    }

    fn pack(&self, bounds: Corners, drafts: [Drafts; 2], cameras: &[Alert]) -> Vec<u8> {
        let [detail, overview] = drafts;
        write::pack(write::Contents {
            build_date: self.date,
            north_west: origin(Level::Overview, bounds[0]),
            south_east: origin(Level::Overview, bounds[1]),
            attribution: &self.attribution,
            cameras,
            levels: [(detail, in_detail(bounds)), (overview, bounds)],
        })
    }
}

fn place(node: &osm::PlaceNode) -> Place {
    Place {
        position: node.position,
        kind: node.kind,
        population: node.population,
        name: node.name.clone(),
    }
}

fn shapes(osm: &Osm) -> (Vec<build::Area>, Regions<Country>) {
    let ways: HashMap<i64, &osm::Way> = osm.ways.iter().map(|way| (way.id, way)).collect();
    let mut countries = Vec::new();
    let mut areas = Vec::new();
    for shape in &osm.shapes {
        let rings = osm.rings(shape, &ways);
        match shape.kind {
            ShapeKind::Area(kind) => areas.push(build::Area { kind, rings }),
            ShapeKind::Country(country) => countries.push((country, rings)),
        }
    }
    for way in &osm.ways {
        if let Some(kind) = way.area {
            let nodes = way.nodes.iter().skip(1);
            let ring = nodes.filter_map(|node| osm.position(*node)).collect();
            areas.push(build::Area {
                kind,
                rings: vec![ring],
            });
        }
    }
    // The smallest first: it may be a region inside its country. One without a law of its own only
    // counts where nothing else is known, as it may be part of a region that has one.
    countries.sort_by_cached_key(|(country, rings)| {
        let points = || rings.iter().flatten();
        let size = |along: fn(&World) -> u32| {
            let (least, most) = (points().map(along).min(), points().map(along).max());
            u64::from(most.unwrap_or(0) - least.unwrap_or(0))
        };
        let size = size(|point| point.x) * size(|point| point.y);
        (country.is_inherited, size)
    });
    (areas, Regions::new(countries))
}

/// The lines of the shore, in parts where points are missing.
fn shore(osm: &Osm) -> Vec<Vec<World>> {
    let ways = osm.ways.iter().filter(|way| way.is_shore);
    let lines = ways.flat_map(|way| {
        let points: Vec<_> = way.nodes.iter().map(|node| osm.position(*node)).collect();
        let parts = points.split(|point| point.is_none());
        let parts = parts.map(|part| part.iter().copied().flatten().collect::<Vec<_>>());
        parts.filter(|part| part.len() > 1).collect::<Vec<_>>()
    });
    lines.collect()
}

fn roads(osm: &Osm, areas: &[build::Area], countries: &Regions<Country>) -> Vec<Road> {
    let built_up = areas.iter().filter(|area| area.kind == AreaKind::BuiltUp);
    let towns = Regions::new(built_up.map(|area| ((), area.rings.clone())).collect());
    let roads = osm.ways.par_iter().filter_map(|way| {
        let tags = way.road.as_ref()?;
        let nodes = way.nodes.iter();
        let nodes: Nodes = nodes
            .filter_map(|id| Some((osm.index(*id)?, osm.position(*id)?)))
            .collect();
        if nodes.len() < 2 {
            return None;
        }
        let samples = [1, 3, 5].map(|sixth| nodes[nodes.len() * sixth / 6].1);
        let country = samples.iter().find_map(|at| countries.at(*at));
        let in_town = || samples.iter().filter(|at| towns.at(**at).is_some()).count() >= 2;
        Some(Road {
            style: Style {
                class: tags.class,
                link: tags.link,
                oneway: tags.oneway,
                tunnel: tags.tunnel,
                bridge: tags.bridge,
                roundabout: tags.roundabout,
                limits: Style::limits_of(limits(tags, country, in_town)),
            },
            label: (tags.name.clone(), tags.reference.clone()),
            nodes,
        })
    });
    roads.collect()
}

fn limits(
    tags: &RoadTags,
    country: Option<Country>,
    in_town: impl Fn() -> bool,
) -> [Option<SpeedLimit>; 2] {
    let legal = |zone: Zone, assumed: bool| {
        let kmh = country?.legal_limit(zone, tags)?;
        Some(SpeedLimit { kmh, assumed })
    };
    let limit = |signposted: Option<Limit>| match signposted {
        Some(Limit::Kmh(kmh)) => Some(SpeedLimit {
            kmh: Some(kmh),
            assumed: false,
        }),
        Some(Limit::Unlimited) => Some(SpeedLimit {
            kmh: None,
            assumed: false,
        }),
        Some(Limit::Zone(zone)) => legal(zone, false),
        None => match tags.zone {
            Some(zone) => legal(zone, !tags.zone_is_known),
            None if tags.class == RoadClass::Motorway => legal(Zone::Motorway, true),
            None if in_town() => legal(Zone::Urban, true),
            None => legal(Zone::Rural, true),
        },
    };
    let [ahead, back] = tags.limits;
    [limit(ahead), limit(back).filter(|_| !tags.oneway)]
}
