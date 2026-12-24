//! Valhalla on the public server of FOSSGIS: OpenStreetMap roads, no traffic.

use super::bend::Line;
use super::{Trip, get, position};
use crate::geo::{LatLon, World};
use crate::http::{Failure, Request, Response, escape};
use crate::route::{Maneuver, Route, Turn};
use serde_json::{Value, json};

pub fn directions(trip: &Trip) -> Request {
    let place = |at: LatLon| json!({ "lat": at.lat, "lon": at.lon });
    let mut from = place(trip.from);
    if let Some(course) = trip.course {
        from["heading"] = json!(course.rem_euclid(360.0).round());
    }
    let liking = |avoid| if avoid { 0.0 } else { 0.5 };
    let query = json!({
        "locations": [from, place(trip.to)],
        "costing": "motorcycle",
        "costing_options": { "motorcycle": {
            "use_highways": liking(trip.avoid.motorways),
            "use_tolls": liking(trip.avoid.tolls),
            "use_ferry": liking(trip.avoid.ferries),
        }},
        "alternates": 2,
        "language": trip.lang.pick("en-US", "es-ES"),
        "shape_format": "polyline6",
    });
    get(format!(
        "https://valhalla1.openstreetmap.de/route?json={}",
        escape(&query.to_string())
    ))
}

pub fn routes(response: &Response) -> Result<Vec<Route>, Failure> {
    const NO_ROAD_NEAR: u64 = 171;
    const NO_WAY_THERE: u64 = 442;

    let answer: Option<Value> = serde_json::from_slice(&response.body).ok();
    let code = answer.as_ref().and_then(|a| a["error_code"].as_u64());
    if matches!(code, Some(NO_ROAD_NEAR | NO_WAY_THERE)) {
        return Ok(Vec::new());
    }
    response.success()?;
    let answer = answer.ok_or(Failure::Unexpected("damaged JSON"))?;
    let mut routes = vec![route(&answer["trip"])?];
    let others = answer["alternates"].as_array().into_iter().flatten();
    routes.extend(others.filter_map(|other| route(&other["trip"]).ok()));
    Ok(routes)
}

fn route(trip: &Value) -> Result<Route, Failure> {
    let leg = &trip["legs"][0];
    let points = leg["shape"].as_str().and_then(polyline6);
    let points = points.ok_or(Failure::Unexpected("route line"))?;
    let along_m = Route::measure(&points);
    let maneuvers = maneuvers(&leg["maneuvers"], &points, &along_m)?;
    let duration = trip["summary"]["time"].as_f64();
    Ok(Route {
        summary: longest_road(&leg["maneuvers"]),
        duration_s: duration.ok_or(Failure::Unexpected("duration"))? as u32,
        traffic: Vec::new(),
        maneuvers,
        points,
        along_m,
    })
}

fn longest_road(steps: &Value) -> String {
    let steps = steps.as_array().into_iter().flatten();
    steps
        .filter(|step| step["street_names"][0].is_string())
        .max_by(|a, b| {
            let length = |step: &Value| step["length"].as_f64().unwrap_or(0.0);
            length(a).total_cmp(&length(b))
        })
        .map_or(String::new(), |step| road(step).0)
}

fn maneuvers(steps: &Value, points: &[World], along_m: &[f32]) -> Result<Vec<Maneuver>, Failure> {
    const LEAVES_ROUNDABOUT: u64 = 27;
    let line = Line::new(points, along_m);
    let steps = steps.as_array().map_or(&[][..], Vec::as_slice);
    let start_m = |step: &Value| {
        let index = step["begin_shape_index"].as_u64()?;
        along_m.get(index as usize).copied()
    };
    let mut maneuvers: Vec<Maneuver> = Vec::new();
    // Traffic keeps to one side all along the route, and the shape of a small circle may mislead.
    let mut clockwise_votes = 0;
    for step in steps {
        let at_m = start_m(step).ok_or(Failure::Unexpected("step position"))?;
        let kind = step["type"].as_u64().unwrap_or_default();
        if kind == LEAVES_ROUNDABOUT
            && let Some(entry) = maneuvers.last_mut()
            && let Turn::Roundabout { degrees, .. } = &mut entry.turn
        {
            clockwise_votes += match line.goes_clockwise(entry.along_m, at_m) {
                Some(true) => 1,
                Some(false) => -1,
                None => 0,
            };
            *degrees = line
                .bend(entry.along_m, at_m)
                .map(|bend| bend.round() as i16);
            (entry.road, entry.is_direction) = road(step);
            continue;
        }
        let exit = &step["sign"]["exit_number_elements"][0]["text"];
        let (road, is_direction) = road(step);
        maneuvers.push(Maneuver {
            along_m: at_m,
            turn: turn(kind, step, &line, at_m),
            road,
            is_direction,
            exit: exit.as_str().map(Into::into),
        });
    }
    if maneuvers.is_empty() {
        return Err(Failure::Unexpected("steps"));
    }
    for maneuver in &mut maneuvers {
        if let Turn::Roundabout { clockwise, .. } = &mut maneuver.turn {
            *clockwise = clockwise_votes > 0;
        }
    }
    Ok(maneuvers)
}

fn turn(kind: u64, step: &Value, line: &Line, at_m: f32) -> Turn {
    match kind {
        1..=3 => Turn::Depart,
        4..=6 => Turn::Arrive,
        9 => Turn::SlightRight,
        10 => Turn::Right,
        11 => Turn::SharpRight,
        12 => Turn::UTurnRight,
        13 => Turn::UTurnLeft,
        14 => Turn::SharpLeft,
        15 => Turn::Left,
        16 => Turn::SlightLeft,
        18 => line.ramp(at_m, false),
        19 => line.ramp(at_m, true),
        20 => Turn::ExitRight,
        21 => Turn::ExitLeft,
        23 => Turn::KeepRight,
        24 => Turn::KeepLeft,
        25 | 37 | 38 => Turn::Merge,
        26 => Turn::Roundabout {
            exit: step["roundabout_exit_count"]
                .as_u64()
                .and_then(|exit| exit.try_into().ok()),
            degrees: None,
            clockwise: false,
        },
        28 => Turn::Ferry,
        _ => Turn::Straight,
    }
}

/// The road to take, or else the place on its sign, and which of them it is.
fn road(step: &Value) -> (String, bool) {
    let sign = &step["sign"];
    let road = [
        &sign["exit_branch_elements"][0]["text"],
        &step["begin_street_names"][0],
        &step["street_names"][0],
    ];
    let toward = sign["exit_toward_elements"][0]["text"].as_str();
    match road.into_iter().find_map(Value::as_str) {
        Some(road) => (road.into(), false),
        None => (toward.unwrap_or_default().into(), toward.is_some()),
    }
}

/// Google's polyline encoding with six decimals.
fn polyline6(text: &str) -> Option<Vec<World>> {
    let mut bytes = text.bytes();
    let mut difference = || {
        let mut value = 0i64;
        for shift in (0..35).step_by(5) {
            let chunk = i64::from(bytes.next()?.checked_sub(63)?);
            value |= (chunk & 31) << shift;
            if chunk < 32 {
                return Some((value >> 1) ^ -(value & 1));
            }
        }
        None
    };
    let (mut lat, mut lon) = (0, 0);
    let mut points = Vec::new();
    while let Some(d_lat) = difference() {
        lat += d_lat;
        lon += difference()?;
        points.push(position(lat as f64 / 1e6, lon as f64 / 1e6)?.to_world());
    }
    (points.len() >= 2).then_some(points)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entering_and_leaving_a_roundabout_is_one_manoeuvre() {
        // North for 111 m, a quarter of a small circle, then west.
        let body = r#"{"trip": {"summary": {"time": 40.7}, "legs": [{
            "shape": "_c`|@_ibEo}@?o}@?wLoKwLnK?n}@?n}@",
            "maneuvers": [
                {"type": 1, "begin_shape_index": 0, "street_names": ["N 7"]},
                {"type": 26, "begin_shape_index": 2, "roundabout_exit_count": 3},
                {"type": 27, "begin_shape_index": 4, "street_names": ["Rue du Pont"]},
                {"type": 4, "begin_shape_index": 6}
            ]}]}}"#;
        let response = Response {
            status: 200,
            body: body.into(),
            ..Response::default()
        };
        let routes = routes(&response).unwrap();
        let turns: Vec<_> = routes[0].maneuvers.iter().map(|m| m.turn).collect();
        let roundabout = Turn::Roundabout {
            exit: Some(3),
            degrees: Some(-90),
            clockwise: false,
        };
        assert_eq!(turns, [Turn::Depart, roundabout, Turn::Arrive]);
        assert_eq!(routes[0].maneuvers[1].road, "Rue du Pont");
    }
}
