//! Official lists of cameras that anybody may use.

use crate::{cameras, osm::Failure};
use mapache_core::{alert::Alert, geo::LatLon, map::BlockId};

pub struct List {
    pub name: &'static str,
    /// The second one is for when the first does not answer.
    pub urls: &'static [&'static str],
    read: fn(&[u8]) -> Result<Vec<Alert>, Failure>,
    /// West, south, east and north of the places it has cameras in.
    bounds: &'static [[f64; 4]],
    pub credit: &'static str,
    /// With fewer cameras than this it is an error page, or the format changed.
    least: usize,
}

pub const LISTS: [List; 3] = [
    List {
        name: "lu",
        urls: &[
            "https://data.geoportail.lu/radar",
            "https://web.archive.org/web/20260413154914id_/https://data.geoportail.lu/radar",
        ],
        read: cameras::luxembourg,
        bounds: &[[5.7, 49.4, 6.6, 50.2]],
        credit: "data.public.lu (Ponts et Chaussées)",
        least: 20,
    },
    List {
        name: "fr",
        urls: &["https://www.data.gouv.fr/api/1/datasets/r/17f7cfd9-a5fe-4b6a-9f5d-3625feaa396e"],
        read: |csv| Ok(cameras::france(csv)),
        // Europe, the Antilles and Guiana, and Réunion.
        bounds: &[
            [-5.3, 41.3, 9.7, 51.2],
            [-62.0, 2.0, -51.0, 18.2],
            [55.1, -21.5, 55.9, -20.8],
        ],
        credit: "data.gouv.fr (Ministère de l'Intérieur)",
        least: 2000,
    },
    List {
        name: "ct",
        urls: &["https://transit.gencat.cat/web/.content/documents/seguretat_viaria/radars.txt"],
        read: |table| Ok(cameras::catalonia(std::str::from_utf8(table)?)),
        bounds: &[[0.1, 40.5, 3.4, 42.9]],
        credit: "Servei Català de Trànsit (Generalitat de Catalunya)",
        least: 150,
    },
];

impl List {
    /// Whether any of its cameras may be in these blocks: the first one and the one past the last.
    pub fn touches(&self, [x0, y0, x1, y1]: [u32; 4]) -> bool {
        self.bounds.iter().any(|&[west, south, east, north]| {
            let first = BlockId::at(LatLon::new(north, west).to_world());
            let last = BlockId::at(LatLon::new(south, east).to_world());
            first.x < x1 && last.x >= x0 && first.y < y1 && last.y >= y0
        })
    }

    pub fn cameras(&self, file: &[u8]) -> Result<Vec<Alert>, Failure> {
        let mut cameras = (self.read)(file)?;
        let is_inside = |camera: &Alert| {
            let at = camera.position.to_lat_lon();
            self.bounds.iter().any(|&[west, south, east, north]| {
                (west..=east).contains(&at.lon) && (south..=north).contains(&at.lat)
            })
        };
        cameras.retain(is_inside);
        if cameras.len() < self.least {
            let (found, name) = (cameras.len(), self.name);
            return Err(format!("only {found} cameras in the list {name}").into());
        }
        Ok(cameras)
    }
}
