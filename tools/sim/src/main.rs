//! Rides a route in front of a simulated dash and reports what the rider would have seen.
//!
//! `mapache-sim <map folder> <route.json> <output folder> [option=value]...`
//!
//! The map is what `scripts/build-map.sh` or the release has, read as if it came from the network.
//! The route is a saved answer of Google's directions. Time is simulated, so a long ride takes
//! seconds. The options, with times in seconds since the start:
//!
//! - `seconds`, `kmh`, `from`: length of the ride, cruising speed and metre of the route to start at.
//! - `hour`: local time in June, to see the colours of day and night.
//! - `tunnel=40..70`: no GPS in between.
//! - `drop=80`: the link to the dash breaks.
//! - `instead=other.json`: the rider takes this other route to the same place.
//! - `pause=60..70`: the rider looks at another page of the dash.
//! - `link=quick`, `link=busy`: the quickest or the slowest link known, always the same, instead of
//!   one with the stalls and losses of a real ride.

use std::fs;
use std::ops::Range;
use std::path::Path;
use std::time::{Duration, Instant};

use mapache_core::engine::{Effect, Engine, Painter};
use mapache_core::http::{Request, Response};
use mapache_core::lang::Lang;
use mapache_core::map::Shelf;
use mapache_core::route::Place;
use mapache_core::service::Provider;
use mapache_sim::dash::{Dash, LinkModel};
use mapache_sim::ride::Rider;

const STEP_MS: u64 = 5;
/// The app waits this long before it opens a broken link again.
const RECONNECT_MS: u64 = 1500;
/// 2026-06-21 at 0:00 in the summer time of central Europe.
const MIDNIGHT_UNIX_S: i64 = 1_781_992_800;

struct Options {
    seconds: f32,
    cruise_kmh: f32,
    from_m: f32,
    hour: f32,
    tunnel: Range<f32>,
    drop: Option<f32>,
    pause: Range<f32>,
    instead: Option<String>,
    link: LinkModel,
}

impl Options {
    fn read(args: &[String]) -> Option<Self> {
        let mut options = Self {
            seconds: 120.0,
            cruise_kmh: 80.0,
            from_m: 0.0,
            hour: 12.0,
            tunnel: 0.0..0.0,
            drop: None,
            pause: 0.0..0.0,
            instead: None,
            link: LinkModel::RIDE,
        };
        for arg in args {
            let (name, value) = arg.split_once('=')?;
            match name {
                "seconds" => options.seconds = value.parse().ok()?,
                "kmh" => options.cruise_kmh = value.parse().ok()?,
                "from" => options.from_m = value.parse().ok()?,
                "hour" => options.hour = value.parse().ok()?,
                "tunnel" | "pause" => {
                    let (start, end) = value.split_once("..")?;
                    let range = start.parse().ok()?..end.parse().ok()?;
                    if name == "tunnel" {
                        options.tunnel = range;
                    } else {
                        options.pause = range;
                    }
                }
                "drop" => options.drop = Some(value.parse().ok()?),
                "instead" => options.instead = Some(value.into()),
                "link" if value == "quick" => options.link = LinkModel::QUICK,
                "link" if value == "busy" => options.link = LinkModel::BUSY,
                _ => return None,
            }
        }
        Some(options)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, map, route, out, rest @ ..] = &args[..] else {
        usage();
    };
    let options = Options::read(rest).unwrap_or_else(|| usage());

    // What the phone is told first, and from the second time on.
    let ridden = options.instead.as_ref().unwrap_or(route);
    let mut answers = [answer(route), answer(ridden)].into_iter();
    let routes = Provider::Google.routes(&answer(ridden)).expect("a route");
    let destination = Place {
        name: "Destination".into(),
        detail: String::new(),
        position: routes[0].points.last().expect("points").to_lat_lon(),
    };
    let mut rider = Rider::new(routes[0].clone(), options.cruise_kmh);
    rider.along_m = options.from_m;

    let mut engine = Engine::new([7; 16], Lang::Es, Some(Box::new(NoShelf)), None);
    let mut painter = Painter::default();
    let mut dash = Dash::switched_on(0, options.link);
    let mut drawing = vec![];
    let mut spoken = vec![];
    engine.dash_opened(0);
    engine.go(0, destination);
    let end_ms = (options.seconds * 1000.0) as u64;
    // Where the rider was at every step, and what each picture showed as the place.
    let mut path = vec![];
    let mut drawn = vec![];
    let mut is_paused = false;
    let start_unix_s = MIDNIGHT_UNIX_S + (options.hour * 3600.0) as i64;
    let mut drop_ms = options.drop.map(|at| (at * 1000.0) as u64);
    let mut now_ms = 0;
    while now_ms < end_ms && !rider.has_arrived() {
        rider.advance(now_ms, STEP_MS);
        path.push(rider.position());
        if options.pause.contains(&(now_ms as f32 / 1000.0)) != is_paused {
            is_paused = !is_paused;
            dash.show_map(now_ms, !is_paused);
        }
        if drop_ms.is_some_and(|at| at <= now_ms) {
            drop_ms = None;
            engine.dash_closed(now_ms);
            dash.restart(now_ms + RECONNECT_MS);
            engine.dash_opened(now_ms + RECONNECT_MS);
        }
        let received = dash.read(now_ms);
        if !received.is_empty() {
            engine.dash_received(now_ms, &received);
        }
        if now_ms.is_multiple_of(1000) && now_ms > 1000 {
            let fix = rider.fix(now_ms, 4.0);
            if !options.tunnel.contains(&(now_ms as f32 / 1000.0)) {
                engine.located(fix, start_unix_s + (now_ms / 1000) as i64, 7200);
            }
            dash.say(now_ms + 300, 65, &[0, (rider.speed * 3.6) as u8, 0]);
        }
        if now_ms.is_multiple_of(250) {
            while let Some(call) = engine.next_call(now_ms) {
                let is_route = call.request.url.contains("directions");
                let answer = match is_route {
                    true => answers.next(),
                    false => part_of_map(Path::new(map), &call.request),
                };
                engine.answered(now_ms, call.id, &answer.unwrap_or_default());
            }
            while let Some(effect) = engine.next_effect() {
                match effect {
                    Effect::Speak(parts) => {
                        let text: String = parts
                            .iter()
                            .map(|(text, language)| match language {
                                Some(language) => format!("[{language}: {text}]"),
                                None => text.clone(),
                            })
                            .collect();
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
                drawn.push(scene.map.as_ref().map(|view| view.camera.position));
                dash.write(now_ms, &message);
            }
        }
        now_ms += STEP_MS;
    }
    println!("\nSpoken:\n{}", spoken.join("\n"));
    // The rider sees a picture when it arrives, not when it was drawn.
    let mut errors: Vec<_> = dash
        .pictures
        .iter()
        .zip(drawn)
        .filter_map(|(picture, drawn)| {
            let there = path.get((picture.at_ms / STEP_MS) as usize)?;
            Some(drawn?.distance_to(*there) as usize)
        })
        .collect();
    report(&dash, &mut drawing, &mut errors, now_ms);
    save(&dash, Path::new(out)).expect("the output folder");
}

fn usage() -> ! {
    eprintln!("usage: mapache-sim <map folder> <route.json> <output folder> [option=value]...");
    std::process::exit(2);
}

/// The map comes from the network each time.
struct NoShelf;

impl Shelf for NoShelf {
    fn names(&self) -> Vec<String> {
        vec![]
    }

    fn read(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn write(&self, _: &str, _: &[u8]) -> bool {
        false
    }

    fn remove(&self, _: &str) {}
}

/// The server of the map. `None` for any other address.
fn part_of_map(folder: &Path, request: &Request) -> Option<Response> {
    let (_, name) = request.url.split_once("/map-1/")?;
    let mut body = match fs::read(folder.join(name)) {
        Err(_) if name == "index.json" => index_of(folder)?.into_bytes(),
        body => body.ok()?,
    };
    let mut status = 200;
    if let Some((_, range)) = request.headers.iter().find(|(name, _)| name == "Range") {
        let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
        body = body.get(first.parse().ok()?..=last.parse().ok()?)?.to_vec();
        status = 206;
    }
    Some(Response {
        status,
        body,
        ..Response::default()
    })
}

/// From the entries beside the areas, when they come straight from the mapper.
fn index_of(folder: &Path) -> Option<String> {
    let files = fs::read_dir(folder).ok()?.flatten().map(|file| file.path());
    let entries = files.filter(|path| path.extension().is_some_and(|end| end == "json"));
    let entries: Vec<String> = entries.flat_map(fs::read_to_string).collect();
    Some(format!(r#"{{"format":1,"areas":[{}]}}"#, entries.join(",")))
}

fn answer(path: &String) -> Response {
    Response {
        status: 200,
        body: fs::read(path).expect("the route"),
        ..Response::default()
    }
}

fn report(dash: &Dash, drawing: &mut [Duration], errors: &mut Vec<usize>, end_ms: u64) {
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
    println!(
        "metres from the true position: median {}, worst tenth {}, worst {}",
        part(errors, 0.5),
        part(errors, 0.9),
        part(errors, 1.0)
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
