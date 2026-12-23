//! Builds the offline map. `scripts/build-map.sh` shows how to call it.

mod build;
mod cameras;
mod cover;
mod osm;
mod regions;
mod tags;
mod write;

use build::{Area, Drafts, Nodes, Place, Road, Style};
use mapache_core::{
    alert::Alert,
    geo::{LatLon, World},
    map::{AreaKind, BlockId, CellId, Level, RoadClass, SpeedLimit},
};
use osm::{Failure, Osm, ShapeKind};
use rayon::prelude::*;
use regions::Regions;
use std::{collections::HashMap, fs, path::PathBuf, time::Instant};
use tags::{Country, Limit, RoadTags, Zone};

const USAGE: &str = "mapache-mapper --bounds west,south,east,north --date yyyymmdd \
                     (--out map.pack | --blocks folder) \
                     [--cameras-lu list.geojson] [--cameras-fr list.csv] [--cameras-ct table.txt] \
                     extract.osm.pbf...";
/// Alerts begin before the block they are in.
const CAMERAS_AROUND_M: f64 = 20_000.0;

struct Options {
    bounds: [f64; 4],
    date: u32,
    out: Out,
    cameras_lu: Option<PathBuf>,
    cameras_fr: Option<PathBuf>,
    cameras_ct: Option<PathBuf>,
    extracts: Vec<PathBuf>,
}

enum Out {
    /// One file with everything inside the bounds.
    Pack(PathBuf),
    /// A file for each [`BlockId`] with something in it.
    Blocks(PathBuf),
}

fn options() -> Option<Options> {
    let mut named: HashMap<String, String> = HashMap::new();
    let mut extracts = Vec::new();
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.strip_prefix("--") {
            Some(name) => drop(named.insert(name.to_owned(), arguments.next()?)),
            None => extracts.push(argument.into()),
        }
    }
    let bounds = named.get("bounds")?.split(',').map(|v| v.parse().ok());
    Some(Options {
        bounds: bounds.collect::<Option<Vec<f64>>>()?.try_into().ok()?,
        date: named.get("date")?.parse().ok()?,
        out: match (named.get("out"), named.get("blocks")) {
            (Some(file), None) => Out::Pack(file.into()),
            (None, Some(folder)) => Out::Blocks(folder.into()),
            _ => return None,
        },
        cameras_lu: named.get("cameras-lu").map(PathBuf::from),
        cameras_fr: named.get("cameras-fr").map(PathBuf::from),
        cameras_ct: named.get("cameras-ct").map(PathBuf::from),
        extracts,
    })
}

fn main() -> Result<(), Failure> {
    let options = options().filter(|options| !options.extracts.is_empty());
    let options = options.ok_or(USAGE)?;
    let start = Instant::now();
    let step = |what: &str| eprintln!("{:5.1} s  {what}", start.elapsed().as_secs_f32());

    let osm = Osm::read(&options.extracts)?;
    step("extracts read");
    let (areas, countries) = shapes(&osm);
    let roads = roads(&osm, &areas, &countries);
    step(&format!("{} roads, {} areas", roads.len(), areas.len()));

    let mut official = Vec::new();
    let mut attribution = vec!["© OpenStreetMap contributors"];
    if let Some(path) = &options.cameras_lu {
        official.extend(cameras::luxembourg(&fs::read_to_string(path)?)?);
        attribution.push("data.public.lu (Ponts et Chaussées)");
    }
    if let Some(path) = &options.cameras_fr {
        official.extend(cameras::france(&fs::read(path)?));
        attribution.push("data.gouv.fr (Ministère de l'Intérieur)");
    }
    if let Some(path) = &options.cameras_ct {
        official.extend(cameras::catalonia(&fs::read_to_string(path)?));
        attribution.push("Servei Català de Trànsit (Generalitat de Catalunya)");
    }
    let mut cameras = cameras::merge(official, cameras::openstreetmap(&osm));
    cameras::place_on_roads(&mut cameras, &roads);
    step(&format!("{} cameras", cameras.len()));

    let places: Vec<Place> = osm.places.iter().map(place).collect();
    drop(osm);
    let map = Map {
        roads,
        areas,
        places,
        cameras,
        date: options.date,
        attribution: attribution.join(", "),
    };
    let [west, south, east, north] = options.bounds;
    let corners = [LatLon::new(north, west), LatLon::new(south, east)].map(LatLon::to_world);
    match options.out {
        Out::Pack(path) => {
            // Whole overview cells, the nearest to what was asked.
            let nearest = corners.map(|world| {
                let half = CellId::at(Level::Overview, world).size() / 2;
                let id = CellId::at(
                    Level::Overview,
                    World {
                        x: world.x + half,
                        y: world.y + half,
                    },
                );
                (id.x, id.y)
            });
            let file = map.pack(nearest, map.drafts(nearest), &map.cameras);
            fs::write(&path, &file)?;
            step(&format!("{} bytes written", file.len()));
        }
        Out::Blocks(folder) => {
            fs::create_dir_all(&folder)?;
            let [first, last] = corners.map(BlockId::at);
            for y in first.y..=last.y {
                // Row by row, because all the cells of a country take a lot of memory.
                let row = [first.x, last.x].map(|x| BlockId { x, y }.cells());
                let mut drafts = map.drafts([row[0][0], row[1][1]]);
                for block in (first.x..=last.x).map(|x| BlockId { x, y }) {
                    let own = drafts.each_mut().map(|(level, drafts)| {
                        let inside =
                            |cell: &(u32, u32)| BlockId::at(origin(*level, *cell)) == block;
                        (
                            *level,
                            drafts.extract_if(.., |cell, _| inside(cell)).collect(),
                        )
                    });
                    if own
                        .iter()
                        .all(|(_, drafts): &(Level, Drafts)| drafts.is_empty())
                    {
                        continue;
                    }
                    let near =
                        |camera: &&Alert| block.distance_to(camera.position) < CAMERAS_AROUND_M;
                    let cameras: Vec<Alert> = map.cameras.iter().filter(near).cloned().collect();
                    let file = map.pack(block.cells(), own, &cameras);
                    fs::write(folder.join(block.file_name()), &file)?;
                }
                step(&format!("row {y} written"));
            }
        }
    }
    Ok(())
}

/// Everything that goes into packs.
struct Map {
    roads: Vec<Road>,
    areas: Vec<Area>,
    places: Vec<Place>,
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
            let drafts = build::drafts(level, bounds, &self.roads, &self.areas, &self.places);
            (level, drafts)
        })
    }

    fn pack(&self, bounds: Corners, drafts: [(Level, Drafts); 2], cameras: &[Alert]) -> Vec<u8> {
        let [(_, detail), (_, overview)] = drafts;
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

fn shapes(osm: &Osm) -> (Vec<Area>, Regions<Country>) {
    let ways: HashMap<i64, &osm::Way> = osm.ways.iter().map(|way| (way.id, way)).collect();
    let mut countries = Vec::new();
    let mut areas = Vec::new();
    for shape in &osm.shapes {
        let rings = osm.rings(shape, &ways);
        match shape.kind {
            ShapeKind::Area(kind) => areas.push(Area { kind, rings }),
            ShapeKind::Country(country) => countries.push((country, rings)),
        }
    }
    for way in &osm.ways {
        if let Some(kind) = way.area {
            let nodes = way.nodes.iter().skip(1);
            let ring = nodes.filter_map(|node| osm.position(*node)).collect();
            areas.push(Area {
                kind,
                rings: vec![ring],
            });
        }
    }
    (areas, Regions::new(countries))
}

fn roads(osm: &Osm, areas: &[Area], countries: &Regions<Country>) -> Vec<Road> {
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
            Some(zone) => legal(zone, true),
            None if tags.class == RoadClass::Motorway => legal(Zone::Motorway, true),
            None if in_town() => legal(Zone::Urban, true),
            None => legal(Zone::Rural, true),
        },
    };
    let [ahead, back] = tags.limits;
    [limit(ahead), limit(back).filter(|_| !tags.oneway)]
}
