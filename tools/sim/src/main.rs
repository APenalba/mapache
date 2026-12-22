//! Rides a route in front of a simulated dash and reports what the rider would have seen.
//!
//! `trazada-sim <map.pack> <route.json> <output folder> [seconds] [km/h] [start metre] [busy]`
//!
//! The route is a saved answer of Google's directions. Time is simulated, so a long ride takes seconds.
//! `busy` slows the link down to the worst that is known of it.

mod dash;
mod ride;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use dash::{Dash, LinkModel};
use ride::Rider;
use trazada_core::engine::{Effect, Engine, Painter};
use trazada_core::http::Response;
use trazada_core::lang::Lang;
use trazada_core::map::Pack;
use trazada_core::route::Place;
use trazada_core::service::Provider;

const STEP_MS: u64 = 5;
/// 2026-06-21 at 21:30 in Luxembourg.
const START_UNIX_S: i64 = 1_782_070_200;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, pack, route, out, rest @ ..] = &args[..] else {
        eprintln!(
            "usage: trazada-sim <map.pack> <route.json> <output folder> [seconds] [km/h] [start metre] [busy]"
        );
        std::process::exit(2);
    };
    let number = |index: usize, default: f32| {
        rest.get(index)
            .map_or(default, |text| text.parse().expect("a number"))
    };
    let (seconds, cruise_kmh, start_m) = (number(0, 120.0), number(1, 80.0), number(2, 0.0));

    let is_busy = rest.get(3).is_some_and(|text| text == "busy");
    let link = if is_busy {
        LinkModel::BUSY
    } else {
        LinkModel::QUICK
    };

    let map = Pack::open(fs::read(pack).expect("the map")).expect("a map pack");
    let answer = Response {
        status: 200,
        body: fs::read(route).expect("the route"),
        ..Response::default()
    };
    let routes = Provider::Google.routes(&answer).expect("a route");
    let destination = Place {
        name: "Destination".into(),
        detail: String::new(),
        position: routes[0].points.last().expect("points").to_lat_lon(),
    };
    let mut rider = Rider::new(routes[0].clone(), cruise_kmh);
    rider.along_m = start_m;

    let mut engine = Engine::new([7; 16], Lang::Es, Some(map), None);
    let mut painter = Painter::default();
    let mut dash = Dash::switched_on(0, link);
    let mut drawing = vec![];
    let mut spoken = vec![];
    engine.dash_opened(0);
    engine.go(0, destination);
    let end_ms = (seconds * 1000.0) as u64;
    let mut now_ms = 0;
    while now_ms < end_ms && !rider.has_arrived() {
        rider.advance(now_ms, STEP_MS);
        let received = dash.read(now_ms);
        if !received.is_empty() {
            engine.dash_received(now_ms, &received);
        }
        if now_ms.is_multiple_of(1000) && now_ms > 1000 {
            engine.located(
                rider.fix(now_ms, 4.0),
                START_UNIX_S + (now_ms / 1000) as i64,
                7200,
            );
            dash.say(now_ms + 300, 65, &[0, (rider.speed * 3.6) as u8, 0]);
        }
        if now_ms.is_multiple_of(250) {
            while let Some(call) = engine.next_call(now_ms) {
                let is_route = call.request.url.contains("directions");
                let offline = Response::default();
                engine.answered(now_ms, call.id, if is_route { &answer } else { &offline });
            }
            while let Some(effect) = engine.next_effect() {
                match effect {
                    Effect::Speak { text, .. } => {
                        spoken.push(format!("{:6.1} {text}", now_ms as f32 / 1000.0))
                    }
                    Effect::Log(line) => println!("{:6.1} {line}", now_ms as f32 / 1000.0),
                    _ => {}
                }
            }
        }
        while let Some(message) = engine.next_message() {
            dash.write(now_ms, &message);
        }
        if let Some(scene) = engine.next_scene(now_ms) {
            let start = Instant::now();
            let jpeg = painter.next(now_ms, &scene).map(<[u8]>::to_vec);
            drawing.push(start.elapsed());
            if let Some(message) = jpeg.and_then(|jpeg| engine.picture(now_ms, &jpeg)) {
                dash.write(now_ms, &message);
            }
        }
        now_ms += STEP_MS;
    }
    println!("\nSpoken:\n{}", spoken.join("\n"));
    report(&dash, &mut drawing, now_ms);
    save(&dash, Path::new(out)).expect("the output folder");
}

fn report(dash: &Dash, drawing: &mut [Duration], end_ms: u64) {
    let mut sizes: Vec<_> = dash.pictures.iter().map(|picture| picture.bytes).collect();
    let mut rates: Vec<_> = (0..end_ms / 1000)
        .map(|second| {
            dash.pictures
                .iter()
                .filter(|p| p.at_ms / 1000 == second)
                .count()
        })
        .collect();
    let part = |values: &mut Vec<usize>, part: f32| {
        values.sort_unstable();
        let index = (values.len().saturating_sub(1)) as f32 * part;
        values.get(index as usize).copied().unwrap_or_default()
    };
    drawing.sort_unstable();
    println!(
        "\npictures per second: median {}, slowest tenth {}",
        part(&mut rates, 0.5),
        part(&mut rates, 0.1)
    );
    println!(
        "bytes: median {}, largest tenth {}",
        part(&mut sizes, 0.5),
        part(&mut sizes, 0.9)
    );
    println!(
        "drawn and packed in: median {:?}, slowest {:?}",
        drawing[drawing.len() / 2],
        drawing[drawing.len() - 1]
    );
    println!("problems: {:?}", dash.problems);
}

/// Every picture as the dash got it, and the times to make a video with ffmpeg:
/// `ffmpeg -f concat -i pictures.txt -vf fps=30 ride.mp4`.
fn save(dash: &Dash, folder: &Path) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    let mut list = String::from("ffconcat version 1.0\n");
    for (index, picture) in dash.pictures.iter().enumerate() {
        fs::write(folder.join(format!("{index:05}.jpg")), &picture.jpeg)?;
        let next_ms = dash
            .pictures
            .get(index + 1)
            .map_or(picture.at_ms + 50, |next| next.at_ms);
        let lasts_s = next_ms.saturating_sub(picture.at_ms) as f32 / 1000.0;
        list += &format!("file {index:05}.jpg\nduration {lasts_s:.3}\n");
    }
    fs::write(folder.join("pictures.txt"), list)
}
