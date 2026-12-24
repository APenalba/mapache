//! What the Swift app sees of the core.
//!
//! Every call returns at once except [`Mapache::next_write`] and [`Mapache::preview`], which may draw
//! a picture (a few milliseconds). All calls are safe from any thread. `now_ms` is one monotonic
//! clock that keeps counting while the phone sleeps. A bug in the core costs one answer and a line in
//! the log, never the app: see [`faults`].

mod convert;
mod faults;
mod shelf;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mapache_core::engine::{self, Engine, Painter};
use mapache_core::http::Response;
use mapache_core::lang::Lang;
use mapache_core::map::Shelf;

uniffi::setup_scaffolding!();

#[derive(uniffi::Record)]
pub struct Setup {
    /// Random bytes, at least 16, different on every start.
    pub seed: Vec<u8>,
    /// Where to keep the map.
    pub map_folder: String,
    /// What [`Effect::Save`] handed over the last time.
    pub saved: Option<Vec<u8>>,
    /// Two-letter code. Spanish and English are known, anything else means English.
    pub language: String,
}

impl Setup {
    fn seed(&self) -> [u8; 16] {
        let mut seed = [0; 16];
        for (byte, random) in seed.iter_mut().zip(&self.seed) {
            *byte = *random;
        }
        seed
    }

    fn shelf(&self) -> Box<dyn Shelf> {
        Box::new(shelf::Folder(self.map_folder.clone().into()))
    }
}

#[derive(uniffi::Record, Clone)]
pub struct Options {
    pub avoid_tolls: bool,
    pub avoid_motorways: bool,
    pub avoid_ferries: bool,
    /// Minutes a quicker way must save for the route to change by itself. `None`: it never does.
    pub change_route_from_min: Option<u8>,
    pub units: Units,
    pub directions: Directions,
    /// Names of streets and roads in the spoken directions.
    pub speak_streets: bool,
    pub alert_cameras: bool,
    /// Police, hazards and jams come from Waze. With the three off it is not asked.
    pub alert_police: bool,
    pub alert_hazards: bool,
    pub alert_jams: bool,
    pub alert_sound: AlertSound,
    pub alert_timing: AlertTiming,
    /// Close to a camera and this much over its limit, it beeps. `None`: it never does.
    pub beep_over_kmh: Option<u8>,
    pub quality: Quality,
    pub appearance: Appearance,
    /// Steps of zoom the map on the dash starts with, in (positive) or out.
    pub zoom: i8,
    /// Also show limits that come from the law and not from a sign.
    pub unconfirmed_limits: bool,
}

#[derive(uniffi::Enum, Clone, Copy)]
pub enum Units {
    Metric,
    /// Miles and feet.
    Feet,
    /// Miles and yards.
    Yards,
}

#[derive(uniffi::Enum, Clone, Copy)]
pub enum Directions {
    All,
    /// One warning near the turn and one at it.
    Brief,
    Off,
}

#[derive(uniffi::Enum, Clone, Copy)]
pub enum AlertSound {
    VoiceAndTone,
    Tone,
    /// Only on the dash.
    Silent,
}

#[derive(uniffi::Enum, Clone, Copy)]
pub enum AlertTiming {
    Early,
    Normal,
    Late,
}

#[derive(uniffi::Enum, Clone, Copy)]
pub enum Appearance {
    /// Night colours from sunset to sunrise.
    Automatic,
    Day,
    Night,
}

/// How the map moves when the link cannot give everything.
#[derive(uniffi::Enum, Clone, Copy)]
pub enum Quality {
    Smooth,
    Balanced,
    Sharp,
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
    /// How long the whole answer may take, if there is a limit.
    pub timeout_ms: Option<u32>,
}

#[derive(uniffi::Record)]
pub struct HttpAnswer {
    /// Zero when there was no answer.
    pub status: u16,
    pub headers: Vec<Header>,
    pub body: Vec<u8>,
    /// Where redirects ended.
    pub url: String,
}

#[derive(uniffi::Record)]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(uniffi::Record)]
pub struct Spoken {
    pub text: String,
    /// "fr-FR" for a French street name. None is the language of the rider.
    pub language: Option<String>,
}

#[derive(uniffi::Enum)]
pub enum Effect {
    /// Pieces of one sentence.
    Speak {
        parts: Vec<Spoken>,
    },
    /// A short warning tone: over the limit close to a camera.
    Chime,
    /// Keep this on the phone and hand it back in [`Setup`].
    Save {
        data: Vec<u8>,
    },
    /// A new destination, wherever it was chosen: keep it among the recent ones.
    Remember {
        place: PlaceInfo,
    },
    LinkFailed {
        reason: LinkProblem,
    },
    Log {
        line: String,
    },
}

#[derive(uniffi::Enum)]
pub enum LinkProblem {
    NotUnderstood,
    NoConnection,
    /// It was understood but led to no place.
    NoPlace,
    /// It only has a name. The places called like that are in [`Mapache::search_results`], for the
    /// rider to choose.
    SeveralPlaces,
}

/// What the phone has to reach others with.
#[derive(uniffi::Enum, Clone, Copy)]
pub enum Connection {
    Offline,
    /// The rider pays for what is downloaded.
    Metered,
    Free,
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

#[derive(uniffi::Record, Default)]
pub struct SearchResults {
    /// The text these answer. Older than the last search while it is still running.
    pub text: String,
    pub places: Vec<PlaceInfo>,
    pub searching: bool,
    pub failed: bool,
}

#[derive(uniffi::Enum, Default)]
pub enum DashState {
    /// The bike is off or out of reach.
    #[default]
    Absent,
    /// Greeting each other.
    Connecting,
    /// Connected, but the rider has to open the map page on the dash.
    Waiting,
    Showing,
    /// Opens and drops again and again: another app wants the link.
    Contested,
}

#[derive(uniffi::Record, Default)]
pub struct Status {
    pub dash: DashState,
    pub has_position: bool,
    /// Somebody needs the position: keep the GPS on.
    pub wants_position: bool,
    pub trip: Option<Trip>,
    /// Finding out where a shared link leads.
    pub opening_link: bool,
    /// The next alert in words, such as "Radar de 50 a 400 m".
    pub alert: Option<String>,
    pub traffic: ServiceState,
    pub waze: ServiceState,
    /// `None` without a position.
    pub map: Option<MapState>,
    /// When it changes, [`Mapache::overview`] has news.
    pub overview_revision: u64,
}

#[derive(uniffi::Enum, Default)]
pub enum ServiceState {
    #[default]
    Off,
    Working,
    /// Answers from the fallback service, or old ones.
    Limited,
    Failing,
}

/// What is known of the ground under the rider.
#[derive(uniffi::Enum)]
pub enum MapState {
    /// Roads with their limits, and the fixed cameras.
    Complete,
    /// That is being downloaded.
    Coming,
    /// No limits and no cameras.
    RoadsOnly,
    Unknown,
}

/// A part of the map the rider can download before leaving.
#[derive(uniffi::Record)]
pub struct Region {
    pub id: String,
    /// The first of `countries`, or nothing.
    pub country: String,
    /// Two letters each. Some neighbours come together, and a few islands have none.
    pub countries: Vec<String>,
    /// Not a part of another one in the list.
    pub is_whole: bool,
    pub name: String,
    pub bytes: u64,
    /// Pieces on the phone and in all.
    pub kept: u32,
    pub count: u32,
    pub is_downloading: bool,
}

#[derive(uniffi::Record)]
pub struct Trip {
    pub destination: PlaceInfo,
    pub phase: TripPhase,
    /// What is left of the chosen route. `None` while nobody knows.
    pub remaining_m: Option<u32>,
    pub remaining_s: Option<u32>,
    /// Seconds since 1970.
    pub arrival_unix_s: Option<i64>,
    /// "In 300 m, right onto Rue de Hollerich."
    pub next: Option<String>,
    /// The times count the traffic of now.
    pub has_traffic: bool,
    /// Changes with the list of routes. [`Mapache::choose_route`] wants to know which one was seen.
    pub routes_id: u32,
    pub routes: Vec<RouteChoice>,
}

#[derive(uniffi::Enum)]
pub enum TripPhase {
    /// Nothing can be asked before the first position.
    WaitingForPosition,
    Calculating,
    /// Nobody answers or knows a way. It goes on trying.
    Failed,
    OnTheWay,
    /// Riding away from where the route goes.
    WrongWay,
    Arrived,
}

/// Another way to the same place, for the phone's screen.
#[derive(uniffi::Record)]
pub struct RouteChoice {
    pub summary: String,
    /// From here on, like the time, and not from where the trip began.
    pub length_m: u32,
    pub duration_s: u32,
    /// Against the chosen one.
    pub extra_s: i32,
    pub chosen: bool,
}

/// What the map on the phone's screen shows, besides the ground and the rider.
#[derive(uniffi::Record, Default)]
pub struct Overview {
    /// In the order of [`Trip::routes`].
    pub routes: Vec<RouteLine>,
    /// Stretches of the chosen route where the average speed is measured.
    pub sections: Vec<Vec<Coordinate>>,
    /// Those of the chosen route, or around the rider without one.
    pub alerts: Vec<AlertSign>,
}

#[derive(uniffi::Record)]
pub struct Coordinate {
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(uniffi::Record)]
pub struct RouteLine {
    pub duration_s: u32,
    pub chosen: bool,
    pub points: Vec<Coordinate>,
    pub slow: Vec<SlowStretch>,
    /// Where to write its time: far from the other routes.
    pub label: Option<Coordinate>,
}

#[derive(uniffi::Record)]
pub struct SlowStretch {
    pub is_jam: bool,
    pub points: Vec<Coordinate>,
}

#[derive(uniffi::Record)]
pub struct AlertSign {
    pub id: u64,
    pub kind: SignKind,
    /// "Radar de 50".
    pub name: String,
    pub position: Coordinate,
}

#[derive(uniffi::Enum)]
pub enum SignKind {
    Camera,
    AverageSpeed,
    Police,
    Accident,
    Jam,
    RoadClosed,
    RoadWorks,
    Hazard,
}

#[derive(uniffi::Object)]
pub struct Mapache {
    engine: Mutex<Engine>,
    /// Apart from the engine, so that drawing never delays what the dash says.
    painter: Mutex<Painter>,
}

#[uniffi::export]
impl Mapache {
    #[uniffi::constructor]
    pub fn new(setup: Setup) -> Arc<Self> {
        faults::watch();
        let lang = Lang::from_code(&setup.language);
        let (seed, shelf) = (setup.seed(), setup.shelf());
        let engine = Engine::new(seed, lang, Some(shelf), setup.saved.as_deref());
        Arc::new(Self {
            engine: Mutex::new(engine),
            painter: Mutex::default(),
        })
    }

    /// Once the phone has been unlocked, if the files could not be read at the start.
    pub fn read_again(&self, setup: Setup) {
        let (seed, shelf) = (setup.seed(), setup.shelf());
        guarded(|| {
            self.engine()
                .read_again(seed, shelf, setup.saved.as_deref());
        });
    }

    pub fn set_options(&self, options: Options) {
        guarded(|| self.engine().set_options(options.into()));
    }

    pub fn set_saved_places(&self, places: SavedPlaces) {
        guarded(|| self.engine().set_places(places.into()));
    }

    // The dash

    pub fn dash_opened(&self, now_ms: u64) {
        guarded(|| self.engine().dash_opened(now_ms));
    }

    pub fn dash_received(&self, now_ms: u64, data: Vec<u8>) {
        guarded(|| self.engine().dash_received(now_ms, &data));
    }

    /// Also when the session could not be opened at all.
    pub fn dash_closed(&self, now_ms: u64) {
        guarded(|| self.engine().dash_closed(now_ms));
    }

    /// The next message for the dash. Draws and packs a picture when it is time for one.
    pub fn next_write(&self, now_ms: u64) -> Write {
        faults::catch(|| self.write(now_ms)).unwrap_or_else(|| {
            *lock(&self.painter) = Painter::default();
            Write {
                data: None,
                ask_again_ms: 60,
            }
        })
    }

    /// The dash has been silent for too long: close the session and open it again.
    pub fn dash_is_dead(&self, now_ms: u64) -> bool {
        guarded(|| self.engine().dash_is_dead(now_ms))
    }

    // The world

    pub fn located(&self, location: Location) {
        guarded(|| {
            let (unix_s, utc_offset_s) = (location.unix_s, location.utc_offset_s);
            self.engine().located(location.into(), unix_s, utc_offset_s);
        });
    }

    /// Call about once a second, also without news, until it returns nothing.
    pub fn next_call(&self, now_ms: u64) -> Option<HttpCall> {
        guarded(|| self.engine().next_call(now_ms).map(Into::into))
    }

    pub fn answered(&self, now_ms: u64, id: u32, answer: HttpAnswer) {
        guarded(|| self.engine().answered(now_ms, id, &Response::from(answer)));
    }

    pub fn set_connection(&self, connection: Connection) {
        guarded(|| self.engine().set_connection(connection.into()));
    }

    /// Somebody looks at the app, or stopped looking.
    pub fn app_visible(&self, visible: bool) {
        guarded(|| self.engine().app_visible(visible));
    }

    pub fn next_effect(&self) -> Option<Effect> {
        if let Some(line) = faults::next() {
            return Some(Effect::Log { line });
        }
        guarded(|| self.engine().next_effect().map(Into::into))
    }

    // The rider

    /// Searches while typing. An empty text clears the results.
    pub fn search(&self, text: String) {
        guarded(|| self.engine().search(&text));
    }

    /// Everything there is for a finished text, instead of suggestions.
    pub fn search_submit(&self, text: String) {
        guarded(|| self.engine().search_submit(&text));
    }

    pub fn search_results(&self) -> SearchResults {
        guarded(|| self.engine().search_state().into())
    }

    pub fn go(&self, now_ms: u64, place: PlaceInfo) {
        guarded(|| self.engine().go(now_ms, place.into()));
    }

    /// Like [`Mapache::go`] with a trip of before, but quiet until there is a dash or the phone moves
    /// like a motorcycle.
    pub fn resume(&self, now_ms: u64, place: PlaceInfo) {
        guarded(|| self.engine().resume(now_ms, place.into()));
    }

    /// Understands links and text shared from Google Maps, Apple Maps and Waze.
    pub fn go_to_link(&self, now_ms: u64, text: String) -> bool {
        guarded(|| self.engine().go_to_link(now_ms, &text))
    }

    /// Does nothing if the list is not `routes_id` any more.
    pub fn choose_route(&self, routes_id: u32, index: u8) {
        guarded(|| self.engine().choose_route(routes_id, index.into()));
    }

    pub fn stop(&self) {
        guarded(|| self.engine().stop());
    }

    pub fn status(&self, now_ms: u64) -> Status {
        guarded(|| convert::status(&self.engine(), now_ms))
    }

    /// Thousands of points: ask only when [`Status::overview_revision`] changes.
    pub fn overview(&self) -> Overview {
        guarded(|| {
            let mut engine = self.engine();
            let (overview, lang) = (engine.overview(), engine.lang());
            let units = engine.options().units;
            drop(engine);
            convert::overview(&overview, lang, units)
        })
    }

    /// The picture on the dash, as a JPEG. Without a dash it is drawn for the phone.
    pub fn preview(&self, now_ms: u64) -> Option<Vec<u8>> {
        guarded(|| {
            let mut engine = self.engine();
            let is_on_dash = engine.dash_state(now_ms) == engine::DashState::Showing;
            let scene = (!is_on_dash).then(|| engine.preview_scene(now_ms));
            drop(engine);
            let mut painter = lock(&self.painter);
            let jpeg = match &scene {
                Some(scene) => painter.preview(scene),
                None => painter.shown(),
            };
            (!jpeg.is_empty()).then(|| jpeg.to_vec())
        })
    }

    // The map to download

    /// Call it when the rider looks at the list, to fetch it.
    pub fn show_regions(&self) {
        guarded(|| self.engine().show_regions());
    }

    pub fn regions(&self) -> Vec<Region> {
        guarded(|| {
            let regions = self.engine().regions();
            regions.into_iter().map(Into::into).collect()
        })
    }

    /// Goes on while the app is awake. Pieces that are there already are not downloaded again.
    pub fn download_region(&self, id: String) {
        guarded(|| self.engine().download_region(&id));
    }

    /// Fetches no more of it. What is here stays.
    pub fn cancel_region(&self, id: String) {
        guarded(|| self.engine().cancel_region(&id));
    }

    /// Also stops its download.
    pub fn remove_region(&self, id: String) {
        guarded(|| self.engine().remove_region(&id));
    }

    /// No connection: a download will be tried again shortly.
    pub fn is_download_stuck(&self, now_ms: u64) -> bool {
        guarded(|| self.engine().is_download_stuck(now_ms))
    }

    /// The phone has no room for the map. A download goes on by itself some minutes after there is,
    /// or at once when the rider asks for a region again or removes one.
    pub fn is_storage_full(&self) -> bool {
        guarded(|| self.engine().is_storage_full())
    }
}

impl Mapache {
    fn write(&self, now_ms: u64) -> Write {
        let mut engine = self.engine();
        if let Some(message) = engine.next_message() {
            return Write {
                data: Some(message),
                ask_again_ms: 0,
            };
        }
        let scene = engine.next_scene(now_ms);
        // What the dash has to know before it gets this picture.
        let message = engine.next_message();
        drop(engine);
        let Some(scene) = scene.filter(|_| message.is_none()) else {
            return Write {
                ask_again_ms: if message.is_some() { 0 } else { 50 },
                data: message,
            };
        };
        let mut painter = lock(&self.painter);
        let picture = painter.next(now_ms, &scene);
        let data = picture.and_then(|jpeg| self.engine().picture(now_ms, jpeg));
        // Nothing moved: look again at a pace that costs little.
        Write {
            ask_again_ms: if data.is_some() { 0 } else { 60 },
            data,
        }
    }

    fn engine(&self) -> MutexGuard<'_, Engine> {
        lock(&self.engine)
    }
}

fn guarded<T: Default>(work: impl FnOnce() -> T) -> T {
    faults::catch(work).unwrap_or_default()
}

/// A panic in one call must not take the map away from the rider in all the following ones.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
