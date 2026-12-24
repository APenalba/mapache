//! Photon by Komoot: places of OpenStreetMap, also while typing.

use super::{get, position};
use crate::geo::LatLon;
use crate::http::{Failure, Request, Response, escape};
use crate::lang::Lang;
use crate::route::Place;
use serde_json::Value;

pub fn search(text: &str, near: Option<LatLon>, lang: Lang) -> Request {
    // Spanish is not offered and would be refused; without a language the names are the local ones.
    let lang = lang.pick("&lang=en", "");
    let near = near.map_or_else(String::new, |near| {
        format!("&lat={:.4}&lon={:.4}", near.lat, near.lon)
    });
    get(format!(
        "https://photon.komoot.io/api?q={}&limit=10{near}{lang}",
        escape(text),
    ))
}

/// By kind of place: few petrol stations are called "petrol station".
pub fn fuel(near: LatLon, lang: Lang) -> Request {
    let lang = lang.pick("&lang=en", "");
    get(format!(
        "https://photon.komoot.io/reverse?lat={:.4}&lon={:.4}&radius=30&osm_tag=amenity:fuel&limit=10{lang}",
        near.lat, near.lon
    ))
}

pub fn places(response: &Response) -> Result<Vec<Place>, Failure> {
    let answer: Value = serde_json::from_slice(response.success()?)
        .map_err(|_| Failure::Unexpected("damaged JSON"))?;
    let found = answer["features"]
        .as_array()
        .ok_or(Failure::Unexpected("places"))?;
    Ok(found.iter().filter_map(place).collect())
}

fn place(found: &Value) -> Option<Place> {
    let about = &found["properties"];
    let at = &found["geometry"]["coordinates"];
    let part = |key: &str| about[key].as_str();
    let street = part("street").map(|street| match part("housenumber") {
        Some(number) => format!("{street} {number}"),
        None => street.into(),
    });
    let town = part("city").or(part("county")).map(String::from);
    let country = part("country").map(String::from);
    let (name, street) = match part("name") {
        Some(name) => (name.into(), street),
        None => (street?, None),
    };
    let detail: Vec<_> = [street, town, country].into_iter().flatten().collect();
    Some(Place {
        name,
        detail: detail.join(", "),
        position: position(at[1].as_f64()?, at[0].as_f64()?)?,
    })
}
