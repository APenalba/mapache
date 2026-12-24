//! What the app around the core does, with a simulated dash, GPS and network in place of the real
//! ones, and a memory of what the rider heard and saw.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use mapache_ffi::{
    AlertSound, AlertTiming, Appearance, Directions, Effect, Header, HttpAnswer, Location, Mapache,
    Options, PlaceInfo, Quality, SavedPlaces, Setup, Trip, Units,
};
use mapache_sim::dash::{Dash, LinkModel, decode};
use mapache_sim::ride::Rider;

use crate::world::{self, HOME, Point, WORK};

const STEP_MS: u64 = 5;
/// The app waits this long before it opens a broken link again.
const RECONNECT_MS: u64 = 1500;
/// 2026-06-21 at 10:00 in UTC, and two hours more on the rider's watch.
const START_UNIX_S: i64 = 1_782_036_000;
const UTC_OFFSET_S: i32 = 7200;

pub struct Phone {
    pub core: Arc<Mapache>,
    pub dash: Dash,
    pub now_ms: u64,
    pub has_gps: bool,
    /// The dash is there but says nothing any more.
    pub is_frozen: bool,
    /// The next position is this many metres off to the east and south, though the phone is sure of it.
    pub next_fix_off_m: Point,
    /// How long the server of short links takes.
    pub link_takes_ms: u64,
    /// Everything spoken, with the time.
    pub said: Vec<(u64, String)>,
    /// Where along the ride each warning tone came.
    pub chimes_m: Vec<f32>,
    /// When a route was asked for.
    pub asked_ms: Vec<u64>,
    /// How often the link was opened.
    pub opened: usize,
    /// The turns in the dash's own panel, and where along the ride each came.
    pub icons: Vec<(u8, f32)>,
    /// Below the map.
    pub streets: Vec<String>,
    rider: Option<Rider>,
    answers: Vec<(u64, u32, HttpAnswer)>,
    open_at_ms: Option<u64>,
    write_at_ms: u64,
    folder: PathBuf,
}

impl Phone {
    pub fn new(language: &str, link: LinkModel) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let (process, number) = (std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(format!("mapache-{process}-{number}"));
        let core = Mapache::new(Setup {
            seed: vec![7; 32],
            map_folder: folder.to_string_lossy().into(),
            saved: None,
            language: language.into(),
        });
        core.set_options(Options {
            avoid_tolls: false,
            avoid_motorways: false,
            avoid_ferries: false,
            change_route_from_min: Some(3),
            units: Units::Metric,
            directions: Directions::All,
            speak_streets: true,
            alert_cameras: true,
            alert_police: false,
            alert_hazards: false,
            alert_jams: false,
            alert_sound: AlertSound::VoiceAndTone,
            alert_timing: AlertTiming::Normal,
            beep_over_kmh: Some(5),
            quality: Quality::Balanced,
            appearance: Appearance::Automatic,
            zoom: 0,
            unconfirmed_limits: false,
        });
        core.set_saved_places(SavedPlaces {
            home: Some(info("Casa", HOME)),
            work: Some(info("Trabajo", WORK)),
            favourites: vec![],
        });
        core.dash_opened(0);
        Self {
            core,
            dash: Dash::switched_on(0, link),
            now_ms: 0,
            has_gps: true,
            is_frozen: false,
            next_fix_off_m: (0.0, 0.0),
            link_takes_ms: 300,
            said: vec![],
            chimes_m: vec![],
            asked_ms: vec![],
            opened: 1,
            icons: vec![],
            streets: vec![],
            rider: None,
            answers: vec![],
            open_at_ms: None,
            write_at_ms: 0,
            folder,
        }
    }

    /// Sets off along these points.
    pub fn ride(&mut self, points: &[Point], kmh: f32) {
        self.rider = Some(Rider::new(world::line(points), kmh));
    }

    pub fn go(&mut self, name: &str, to: Point) {
        self.core.go(self.now_ms, info(name, to));
        self.work();
    }

    pub fn wait(&mut self, seconds: u64) {
        let end_ms = self.now_ms + seconds * 1000;
        while self.now_ms < end_ms {
            self.step();
        }
    }

    /// Until the bike stands at the end of its way.
    pub fn arrive(&mut self) {
        let last_ms = self.now_ms + 300_000;
        while !self.rider.as_ref().is_none_or(Rider::has_arrived) {
            assert!(self.now_ms < last_ms, "the ride never ends");
            self.step();
        }
    }

    /// Until the bike is this far along the points it follows.
    pub fn ride_to(&mut self, along_m: f32) {
        while (self.rider.as_ref()).is_some_and(|rider| rider.along_m < along_m) {
            self.step();
        }
    }

    pub fn lose_link(&mut self, seconds: u64) {
        self.core.dash_closed(self.now_ms);
        self.open_at_ms = Some(self.now_ms + seconds * 1000);
    }

    /// The rider presses a button of the dash.
    pub fn press(&mut self, button: u8) {
        self.dash.say(self.now_ms, button, &[]);
    }

    /// Hours in a garage without the dash, a second at a time.
    pub fn park(&mut self, hours: u64) {
        self.lose_link(hours * 3600);
        self.now_ms = self.now_ms.next_multiple_of(1000);
        for _ in 0..hours * 3600 {
            self.answer();
            if self.core.status(self.now_ms).wants_position {
                self.locate();
            }
            self.work();
            self.now_ms += 1000;
        }
    }

    /// How far the bike is along the points it follows.
    pub fn along_m(&self) -> f32 {
        self.rider.as_ref().map_or(0.0, |rider| rider.along_m)
    }

    pub fn trip(&self) -> Option<Trip> {
        self.core.status(self.now_ms).trip
    }

    /// Metres to the next turn in the dash's own panel.
    pub fn turn_in_m(&self) -> f32 {
        let turn = &self.dash.shown[&19];
        let number = f32::from_le_bytes([turn[1], turn[2], turn[3], turn[4]]);
        let is_km = turn[5] == 2;
        number * if is_km { 1000.0 } else { 1.0 }
    }

    pub fn said_since(&self, since_ms: u64) -> Vec<&str> {
        let said = self.said.iter().filter(|(at_ms, _)| *at_ms >= since_ms);
        said.map(|(_, text)| text.as_str()).collect()
    }

    /// Pictures that reached the dash in each whole second from `since_ms` until now.
    pub fn pace(&self, since_ms: u64) -> Vec<usize> {
        let seconds = since_ms.div_ceil(1000)..self.now_ms / 1000;
        let count = |second| {
            let pictures = self.dash.pictures.iter();
            pictures.filter(|p| p.at_ms / 1000 == second).count()
        };
        seconds.map(count).collect()
    }

    /// The colour the dash shows now at a point of the picture.
    fn colour(&self, x: usize, y: usize) -> [u8; 3] {
        let mut pictures = self.dash.pictures.iter().rev();
        let shown = pictures.find(|picture| picture.at_ms <= self.now_ms);
        let pixels = decode(&shown.expect("a picture").jpeg).expect("a whole picture");
        let start = (y * 480 + x) * 3;
        [0, 1, 2].map(|channel| pixels[start + channel])
    }

    /// The card with a camera: its dark corner and the red ring of its limit.
    pub fn shows_camera(&self) -> bool {
        self.colour(278, 5).iter().all(|value| *value < 60) && is_red(self.colour(450, 12))
    }

    /// The red frame of a speed over the limit.
    pub fn shows_too_fast(&self) -> bool {
        is_red(self.colour(4, 120))
    }

    fn step(&mut self) {
        let now_ms = self.now_ms;
        if let Some(rider) = &mut self.rider {
            rider.advance(now_ms, STEP_MS);
        }
        if self.open_at_ms.is_some_and(|at| at <= now_ms) {
            self.open_at_ms = None;
            self.opened += 1;
            self.dash.restart(now_ms);
            self.core.dash_opened(now_ms);
        }
        let received = self.dash.read(now_ms);
        let is_open = self.open_at_ms.is_none();
        if !received.is_empty() && is_open && !self.is_frozen {
            self.core.dash_received(now_ms, received);
            self.write_at_ms = now_ms;
        }
        self.answer();
        if now_ms.is_multiple_of(1000) {
            if self.has_gps {
                self.locate();
            }
            let kmh = (self.rider.as_ref()).map_or(0.0, |rider| rider.speed * 3.6);
            self.dash.say(now_ms + 300, 65, &[0, kmh as u8, 0]);
            self.work();
            if is_open && self.core.dash_is_dead(now_ms) {
                self.core.dash_closed(now_ms);
                self.open_at_ms = Some(now_ms + RECONNECT_MS);
                self.is_frozen = false;
            }
        }
        while self.open_at_ms.is_none() && self.write_at_ms <= now_ms {
            let write = self.core.next_write(now_ms);
            self.write_at_ms = now_ms + u64::from(write.ask_again_ms);
            if let Some(data) = write.data {
                self.dash.write(now_ms, &data);
            }
        }
        self.look();
        self.now_ms += STEP_MS;
    }

    fn look(&mut self) {
        let along_m = self.along_m();
        let shown = |command| self.dash.shown.get(&command);
        if let Some(icon) = shown(19).and_then(|turn| turn.first())
            && self.icons.last().is_none_or(|(last, _)| last != icon)
        {
            self.icons.push((*icon, along_m));
        }
        if let Some(street) = shown(3).map(|street| String::from_utf8_lossy(street))
            && self.streets.last().is_none_or(|last| *last != street)
        {
            self.streets.push(street.into());
        }
    }

    fn locate(&mut self) {
        let Some(rider) = &mut self.rider else {
            return;
        };
        let fix = rider.fix(self.now_ms, 2.0);
        let (east_m, south_m) = std::mem::take(&mut self.next_fix_off_m);
        let position = fix
            .position
            .to_world()
            .moved_by(east_m, south_m)
            .to_lat_lon();
        self.core.located(Location {
            time_ms: fix.time_ms,
            latitude: position.lat,
            longitude: position.lon,
            accuracy_m: fix.accuracy_m,
            speed_mps: fix.speed_mps,
            course_deg: fix.course_deg,
            unix_s: START_UNIX_S + (fix.time_ms / 1000) as i64,
            utc_offset_s: UTC_OFFSET_S,
        });
    }

    fn answer(&mut self) {
        let now_ms = self.now_ms;
        while let Some(due) = self.answers.iter().position(|(at, ..)| *at <= now_ms) {
            let (_, id, answer) = self.answers.remove(due);
            self.core.answered(now_ms, id, answer);
            self.work();
        }
    }

    fn work(&mut self) {
        while let Some(call) = self.core.next_call(self.now_ms) {
            let mut takes_ms = 300;
            let answer = if call.url.contains("maps.app.goo.gl") {
                takes_ms = self.link_takes_ms;
                let to = world::place(WORK).to_lat_lon();
                let value = format!("https://www.google.com/maps?q={},{}", to.lat, to.lon);
                HttpAnswer {
                    status: 302,
                    headers: vec![Header {
                        name: "location".into(),
                        value,
                    }],
                    body: vec![],
                    url: call.url,
                }
            } else {
                if call.url.contains("directions") {
                    self.asked_ms.push(self.now_ms);
                }
                world::answer(&call)
            };
            self.answers.push((self.now_ms + takes_ms, call.id, answer));
        }
        while let Some(effect) = self.core.next_effect() {
            match effect {
                Effect::Speak { parts } => {
                    let text = parts.into_iter().map(|part| part.text).collect();
                    self.said.push((self.now_ms, text));
                }
                Effect::Chime => self.chimes_m.push(self.along_m()),
                // Shown when a test fails.
                Effect::Log { line } => println!("{:7.1} {line}", self.now_ms as f32 / 1000.0),
                _ => {}
            }
        }
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn is_red([red, green, blue]: [u8; 3]) -> bool {
    red > 150 && green < 110 && blue < 110
}

fn info(name: &str, at: Point) -> PlaceInfo {
    let position = world::place(at).to_lat_lon();
    PlaceInfo {
        name: name.into(),
        detail: String::new(),
        latitude: position.lat,
        longitude: position.lon,
    }
}
