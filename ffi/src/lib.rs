//! What the Swift app sees of the core.
//!
//! Every call returns at once except [`Trazada::next_write`] and [`Trazada::preview`], which may draw
//! a picture (a few milliseconds). All calls are safe from any thread. `now_ms` is one monotonic
//! clock that keeps counting while the phone sleeps.

use std::sync::Arc;

uniffi::setup_scaffolding!();

#[derive(uniffi::Record)]
pub struct Setup {
    /// Random bytes, at least 32, different on every start.
    pub seed: Vec<u8>,
    /// Path of the offline map, if there is one.
    pub map_path: Option<String>,
    /// What [`Effect::Save`] handed over the last time.
    pub saved: Option<Vec<u8>>,
    /// Two-letter code. Spanish and English are known, anything else means English.
    pub language: String,
}

#[derive(uniffi::Record, Clone)]
pub struct Options {
    pub speak: bool,
    pub appearance: Appearance,
    pub avoid_tolls: bool,
    pub avoid_motorways: bool,
    pub avoid_ferries: bool,
    pub waze: bool,
    /// Let the dash draw these by itself instead of drawing them in the picture.
    pub native_street: bool,
    pub native_limit: bool,
    pub native_turns: bool,
    /// Pictures sent ahead of their acknowledgement: 1 to 3.
    pub pictures_in_flight: u8,
}

#[derive(uniffi::Enum, Clone, Copy)]
pub enum Appearance {
    /// Night colours from sunset to sunrise.
    Automatic,
    Day,
    Night,
}

#[derive(uniffi::Record)]
pub struct Location {
    pub time_ms: u64,
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy_m: f32,
    pub speed_mps: Option<f32>,
    pub course_deg: Option<f32>,
    /// Seconds since 1970, for the arrival time and the sun.
    pub unix_s: i64,
    pub utc_offset_s: i32,
}

#[derive(uniffi::Record)]
pub struct Write {
    /// One whole message. Write all of it before asking for the next one.
    pub data: Option<Vec<u8>>,
    /// Without data: ask again after this long, or as soon as something was received.
    pub ask_again_ms: u32,
}

#[derive(uniffi::Record)]
pub struct HttpCall {
    pub id: u32,
    pub url: String,
    pub headers: Vec<Header>,
    /// A POST when present, otherwise a GET.
    pub body: Option<Vec<u8>>,
    pub follow_redirects: bool,
}

#[derive(uniffi::Record)]
pub struct HttpAnswer {
    /// Zero when there was no answer.
    pub status: u16,
    pub headers: Vec<Header>,
    pub body: Vec<u8>,
}

#[derive(uniffi::Record)]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(uniffi::Enum)]
pub enum Effect {
    Speak {
        text: String,
        /// Interrupts what is being said.
        urgent: bool,
    },
    /// A short warning tone: over the limit close to a camera.
    Chime,
    /// Keep this on the phone and hand it back in [`Setup`].
    Save {
        data: Vec<u8>,
    },
    /// A destination was chosen on the dash or arrived by link: remember it as recent.
    Remember {
        place: PlaceInfo,
    },
    Log {
        line: String,
    },
}

#[derive(uniffi::Record, Clone)]
pub struct PlaceInfo {
    pub name: String,
    pub detail: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// The places the dash's own menus offer.
#[derive(uniffi::Record)]
pub struct SavedPlaces {
    pub home: Option<PlaceInfo>,
    pub work: Option<PlaceInfo>,
    pub favourites: Vec<PlaceInfo>,
}

#[derive(uniffi::Record)]
pub struct SearchResults {
    /// The text these answer. Older than the last search while it is still running.
    pub text: String,
    pub places: Vec<PlaceInfo>,
    pub searching: bool,
    pub failed: bool,
}

#[derive(uniffi::Enum)]
pub enum DashState {
    /// The bike is off or out of reach.
    Absent,
    /// Greeting each other.
    Connecting,
    /// Connected, but the rider has to open the map page on the dash.
    Waiting,
    Showing,
    /// Opens and drops again and again: another app wants the link.
    Contested,
}

#[derive(uniffi::Record)]
pub struct Status {
    pub dash: DashState,
    pub has_position: bool,
    pub street: String,
    pub speed_kmh: Option<u16>,
    pub limit_kmh: Option<u16>,
    pub trip: Option<Trip>,
    /// The next alert in words, such as "Radar de 50 a 400 m".
    pub alert: Option<String>,
    pub traffic: ServiceState,
    pub waze: ServiceState,
    pub pictures_per_second: f32,
    pub picture_bytes: u32,
    pub test: Option<TestStep>,
}

#[derive(uniffi::Enum)]
pub enum ServiceState {
    Off,
    Working,
    /// Answers from the fallback service, or old ones.
    Limited,
    Failing,
}

#[derive(uniffi::Record)]
pub struct Trip {
    pub destination: PlaceInfo,
    /// Searching for a route, the first one or a new one.
    pub calculating: bool,
    pub failed: bool,
    pub remaining_m: u32,
    pub remaining_s: u32,
    /// Seconds since 1970.
    pub arrival_unix_s: i64,
    pub delay_s: u32,
    /// "In 300 m, right onto Rue de Hollerich."
    pub next: String,
    pub routes: Vec<RouteChoice>,
}

/// Another way to the same place, for the phone's screen.
#[derive(uniffi::Record)]
pub struct RouteChoice {
    pub summary: String,
    pub length_m: u32,
    pub duration_s: u32,
    pub chosen: bool,
}

/// The guided test of the dash.
#[derive(uniffi::Record)]
pub struct TestStep {
    pub number: u8,
    pub count: u8,
    /// What is being tried and what to look at.
    pub text: String,
    /// The step waits for an answer: yes with zoom in on the handlebar or [`Trazada::answer_test`].
    pub question: bool,
    pub remaining_s: u16,
    /// Filled at the end: what was found, one line each.
    pub findings: Vec<String>,
}

#[derive(uniffi::Object)]
pub struct Trazada {}

#[uniffi::export]
#[allow(unused_variables)]
impl Trazada {
    #[uniffi::constructor]
    pub fn new(setup: Setup) -> Arc<Self> {
        Arc::new(Self {})
    }

    pub fn set_options(&self, options: Options) {}
    pub fn set_saved_places(&self, places: SavedPlaces) {}

    // The dash

    pub fn dash_opened(&self, now_ms: u64) {}
    pub fn dash_received(&self, now_ms: u64, data: Vec<u8>) {}
    pub fn dash_closed(&self, now_ms: u64) {}
    /// The next message for the dash. Draws and packs a picture when it is time for one.
    pub fn next_write(&self, now_ms: u64) -> Write {
        Write {
            data: None,
            ask_again_ms: 100,
        }
    }
    /// The dash has been silent for too long: close the session and open it again.
    pub fn dash_is_dead(&self, now_ms: u64) -> bool {
        false
    }

    // The world

    pub fn located(&self, location: Location) {}
    /// Call about once a second, also without news.
    pub fn next_call(&self, now_ms: u64) -> Option<HttpCall> {
        None
    }
    pub fn answered(&self, now_ms: u64, id: u32, answer: HttpAnswer) {}
    pub fn next_effect(&self) -> Option<Effect> {
        None
    }

    // The rider

    /// Searches while typing. An empty text clears the results.
    pub fn search(&self, now_ms: u64, text: String) {}
    pub fn search_results(&self) -> SearchResults {
        SearchResults {
            text: String::new(),
            places: vec![],
            searching: false,
            failed: false,
        }
    }
    pub fn go(&self, now_ms: u64, place: PlaceInfo) {}
    /// Understands links and text shared from Google Maps, Apple Maps and Waze.
    pub fn go_to_link(&self, now_ms: u64, text: String) -> bool {
        false
    }
    pub fn choose_route(&self, now_ms: u64, index: u8) {}
    pub fn stop(&self, now_ms: u64) {}
    pub fn zoom(&self, now_ms: u64, steps: i8) {}
    pub fn status(&self, now_ms: u64) -> Status {
        Status {
            dash: DashState::Absent,
            has_position: false,
            street: String::new(),
            speed_kmh: None,
            limit_kmh: None,
            trip: None,
            alert: None,
            traffic: ServiceState::Off,
            waze: ServiceState::Off,
            pictures_per_second: 0.0,
            picture_bytes: 0,
            test: None,
        }
    }
    /// The picture on the dash, as a JPEG. Without a dash it is drawn for the phone.
    pub fn preview(&self, now_ms: u64) -> Option<Vec<u8>> {
        None
    }

    // The guided test

    pub fn start_test(&self, now_ms: u64) {}
    pub fn answer_test(&self, now_ms: u64, yes: bool) {}
    pub fn stop_test(&self, now_ms: u64) {}
}
