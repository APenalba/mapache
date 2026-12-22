//! Builds the offline map. `scripts/build-map.sh` shows how to call it.

mod build;
mod cameras;
mod cover;
mod osm;
mod regions;
mod tags;
mod write;

use build::{Area, Nodes, Place, Road, Style};
use osm::{Failure, Osm, ShapeKind};
use rayon::prelude::*;
use regions::Regions;
use std::{collections::HashMap, fs, path::PathBuf, time::Instant};
use tags::{Country, Limit, RoadTags, Zone};
use trazada_core::{
    geo::{LatLon, World},
    map::{AreaKind, CellId, Level, RoadClass, SpeedLimit},
};

const USAGE: &str = "trazada-mapper --bounds west,south,east,north --date yyyymmdd --out map.pack \
                     [--cameras-lu list.geojson] [--cameras-fr list.csv] extract.osm.pbf...";

struct Options {
    bounds: [f64; 4],
    date: u32,
    out: PathBuf,
    cameras_lu: Option<PathBuf>,
    cameras_fr: Option<PathBuf>,
    extracts: Vec<PathBuf>,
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
        out: named.get("out")?.into(),
        cameras_lu: named.get("cameras-lu").map(PathBuf::from),
        cameras_fr: named.get("cameras-fr").map(PathBuf::from),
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
    let mut cameras = cameras::merge(official, cameras::openstreetmap(&osm));
    cameras::place_on_roads(&mut cameras, &roads);
    step(&format!("{} cameras", cameras.len()));

    // Whole overview cells, the nearest to what was asked, so both levels cover the same ground.
    let [west, south, east, north] = options.bounds;
    let nearest = |lat: f64, lon: f64| {
        let world = LatLon::new(lat, lon).to_world();
        let half = CellId::at(Level::Overview, world).size() / 2;
        let rounded = World {
            x: world.x + half,
            y: world.y + half,
        };
        let id = CellId::at(Level::Overview, rounded);
        (id.x, id.y)
    };
    let overview = [nearest(north, west), nearest(south, east)];
    let zoom = Level::Detail.zoom() - Level::Overview.zoom();
    let detail = overview.map(|(x, y)| (x << zoom, y << zoom));

    let places: Vec<Place> = osm.places.iter().map(place).collect();
    let levels = [(Level::Detail, detail), (Level::Overview, overview)].map(|(level, bounds)| {
        let drafts = build::drafts(level, bounds, &roads, &areas, &places);
        (drafts, bounds)
    });
    step("cells cut");
    let corner = |(x, y)| {
        CellId {
            level: Level::Overview,
            x,
            y,
        }
        .origin()
    };
    let file = write::pack(write::Contents {
        build_date: options.date,
        north_west: corner(overview[0]),
        south_east: corner(overview[1]),
        attribution: &attribution.join(", "),
        cameras: &cameras,
        levels,
    });
    fs::write(&options.out, &file)?;
    step(&format!("{} bytes written", file.len()));
    Ok(())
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
