//! Joins everything: what comes from the dash, the GPS and the network goes in, and what to send,
//! ask and say comes out.

mod fuel;
mod overview;
mod painter;
mod presence;
mod reports;
mod screen;
mod search;
mod stats;
mod sun;
mod trip;

use std::collections::{HashMap, VecDeque};

use crate::alert::{Alert, AlertKind};
use crate::geo::{Fix, LatLon, World};
use crate::http::{Connection, Request, Response};
use crate::lang::Lang;
use crate::link::{Event, ListKind, Session};
use crate::map::{Atlas, Download, Ground, RegionState, RoadClass, Shelf};
use crate::nav::{Navigator, RouteState, Utterance, road_name, roads_near};
use crate::options::Directions;
pub use crate::options::{Appearance, Options};
use crate::route::Place;
use crate::service::Turns;
use crate::service::shared::{self, Shared};
use crate::waze::Waze;

use fuel::Fuel;
pub use overview::{Overview, RouteLine, Signs};
pub use painter::Painter;
use presence::Presence;
use reports::{Reports, ReportsNews};
pub use screen::Scene;
pub use search::SearchState;
use search::{Led, Search};
use stats::Stats;
use trip::Ride;
pub use trip::{Trip, TripState};

/// Alerts farther than this do not matter yet.
const ALERTS_WITHIN_M: f64 = 20_000.0;
/// Roads known around the bike, to follow them without a route.
const ROADS_WITHIN_M: f64 = 400.0;
/// Google and the map draw a wide road this far from each other.
const NAMED_WITHIN_M: f64 = 25.0;
/// Long enough for a block to arrive.
const BARE_FOR_MS: u64 = 20_000;
/// Without a fix for this long, the position is not worth much.
const FIX_LOST_MS: u64 = 4000;
/// Short links lead to another link and that one to the place. More hops are a loop.
const MAX_HOPS: u8 = 4;

#[derive(Clone, Debug, Default)]
pub struct SavedPlaces {
    pub home: Option<Place>,
    pub work: Option<Place>,
    pub favourites: Vec<Place>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Pieces of one sentence, with the language of those that are not in the rider's own.
    Speak(Vec<(String, Option<&'static str>)>),
    Chime,
    Save(Vec<u8>),
    Remember(Place),
    LinkFailed(LinkProblem),
    Log(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DashState {
    Absent,
    Connecting,
    Waiting,
    Showing,
    Contested,
}

/// What a request in flight is for.
enum Purpose {
    /// For the trip with this number: the answer for an older one comes too late.
    Trip(u32),
    Search(u32),
    Fuel,
    Link {
        hops: u8,
        act: u32,
    },
    Waze,
    Map(Download),
}

pub struct Call {
    pub id: u32,
    pub request: Request,
    pub follow_redirects: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkProblem {
    NotUnderstood,
    NoConnection,
    /// It was understood but led to no place.
    NoPlace,
    /// It only has a name. The places called like that wait in the search for the rider to choose.
    SeveralPlaces,
}

pub struct Engine {
    lang: Lang,
    options: Options,
    connection: Connection,
    /// Somebody looks at the phone.
    is_visible: bool,
    presence: Presence,
    places: SavedPlaces,
    session: Option<Session>,
    stats: Stats,
    navigator: Navigator,
    fix: Option<Fix>,
    /// Seconds since 1970 when the clock of `now_ms` started, and the local offset from UTC.
    clock: Option<(i64, i32)>,
    atlas: Atlas,
    waze: Waze,
    waze_account: Option<Vec<u8>>,
    reports: Reports,
    alerts: Vec<Alert>,
    /// Where and with which cameras and reports `alerts` was put together.
    alerts_from: Option<(LatLon, [u64; 2], bool)>,
    /// Counts how often that happened, which is also whenever the routes change.
    overview_revision: u64,
    trip: Option<Trip>,
    trip_number: u32,
    /// Counts what the rider asks for. A link that opens after something newer is dropped.
    last_act: u32,
    turns: Turns,
    search: Search,
    fuel: Fuel,
    link: Option<(Request, u8)>,
    calls: HashMap<u32, Purpose>,
    last_call: u32,
    /// Since when the map lacks limits and cameras where the rider is.
    bare_since_ms: Option<u64>,
    told_bare_ms: u64,
    /// The warning on the dash, to log each one once.
    logged_warning: Option<(AlertKind, World)>,
    logged_route: Option<RouteState>,
    view: screen::View,
    speaking_until_ms: u64,
    effects: VecDeque<Effect>,
}

impl Engine {
    /// `shelf` is where the map beyond `map` is kept, and without it there is none.
    pub fn new(
        seed: [u8; 16],
        lang: Lang,
        shelf: Option<Box<dyn Shelf>>,
        saved: Option<&[u8]>,
    ) -> Self {
        Self {
            lang,
            options: Options::default(),
            connection: Connection::default(),
            is_visible: false,
            presence: Presence::default(),
            places: SavedPlaces::default(),
            session: None,
            stats: Stats::default(),
            navigator: Navigator::new(lang),
            fix: None,
            clock: None,
            atlas: Atlas::new(shelf),
            waze: Waze::new(seed, saved),
            waze_account: saved.map(Into::into),
            reports: Reports::default(),
            alerts: vec![],
            alerts_from: None,
            overview_revision: 0,
            trip: None,
            trip_number: 0,
            last_act: 0,
            turns: Turns::default(),
            search: Search::default(),
            fuel: Fuel::default(),
            link: None,
            calls: HashMap::new(),
            last_call: 0,
            bare_since_ms: None,
            told_bare_ms: 0,
            logged_warning: None,
            logged_route: None,
            view: screen::View::default(),
            speaking_until_ms: 0,
            effects: VecDeque::new(),
        }
    }

    /// The phone starts the app also before its first unlock, when no file can be read. Now they
    /// can: `shelf` and `saved` as for [`Engine::new`].
    pub fn read_again(&mut self, seed: [u8; 16], shelf: Box<dyn Shelf>, saved: Option<&[u8]>) {
        self.atlas = Atlas::new(Some(shelf));
        if saved.is_some() {
            self.waze = Waze::new(seed, saved);
            self.waze_account = saved.map(Into::into);
        }
        self.alerts_from = None;
    }

    pub fn set_options(&mut self, options: Options) {
        if options.avoid != self.options.avoid
            && let Some(trip) = &mut self.trip
        {
            trip.ask_again();
            self.trip_number = self.trip_number.wrapping_add(1);
        }
        self.options = options;
        self.navigator.set_options(options);
        if let Some(session) = &mut self.session {
            session.pace.set_quality(self.options.quality);
        }
        // Some may have been switched off.
        self.alerts_from = None;
    }

    pub fn set_places(&mut self, places: SavedPlaces) {
        self.places = places;
    }

    pub fn next_effect(&mut self) -> Option<Effect> {
        self.effects.pop_front()
    }

    fn log(&mut self, line: impl Into<String>) {
        self.effects.push_back(Effect::Log(line.into()));
    }

    // The dash

    pub fn dash_opened(&mut self, now_ms: u64) {
        // Before the first picture shows the way to where the bike was left yesterday.
        self.end_old_trip(now_ms);
        if let Some(trip) = &mut self.trip {
            trip.wait_for_position(now_ms);
        }
        self.session = Some(Session::new(now_ms, self.options.quality));
        self.stats.opened(now_ms);
        self.log("dash: link opened");
    }

    /// Also when it could not be opened at all.
    pub fn dash_closed(&mut self, now_ms: u64) {
        let was_ready = self
            .session
            .take()
            .is_some_and(|session| session.is_ready());
        self.stats.closed(now_ms, was_ready);
        if was_ready {
            self.presence.park();
        }
        self.log(format!("dash: link closed, greeted: {was_ready}"));
    }

    pub fn dash_received(&mut self, now_ms: u64, bytes: &[u8]) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.receive(now_ms, bytes);
        let events: Vec<_> = std::iter::from_fn(|| session.next_event()).collect();
        for event in events {
            self.handle(now_ms, event);
        }
    }

    pub fn dash_is_dead(&self, now_ms: u64) -> bool {
        let session = self.session.as_ref();
        session.is_some_and(|session| session.is_dead(now_ms))
    }

    pub fn dash_state(&self, now_ms: u64) -> DashState {
        match &self.session {
            _ if self.stats.is_contested(now_ms) => DashState::Contested,
            None => DashState::Absent,
            Some(session) if !session.is_ready() => DashState::Connecting,
            Some(session) if session.is_hidden() || !self.stats.is_shown(now_ms) => {
                DashState::Waiting
            }
            Some(_) => DashState::Showing,
        }
    }

    fn handle(&mut self, now_ms: u64, event: Event) {
        match event {
            Event::PictureShown { took_ms, bytes } => {
                if self.stats.picture_shown(now_ms, took_ms, bytes) {
                    self.log(format!("dash: a picture took {took_ms} ms"));
                }
                return;
            }
            Event::BikeSpeed { kmh } => {
                self.stats.bike_kmh = Some(kmh);
                return self.navigator.on_bike_speed(now_ms, kmh);
            }
            _ => self.log(format!("dash: {event:?}")),
        }
        match event {
            Event::Ready { .. } => self.stats.greeted(),
            Event::ZoomIn | Event::ZoomOut => {
                let closer = event == Event::ZoomIn;
                self.zoom(now_ms, if closer { 1 } else { -1 });
            }
            Event::GoHome => {
                let name = self.lang.pick("home", "casa");
                self.go_to_saved(now_ms, self.places.home.clone(), Some(name));
            }
            Event::GoWork => {
                let name = self.lang.pick("work", "el trabajo");
                self.go_to_saved(now_ms, self.places.work.clone(), Some(name));
            }
            Event::StopRoute => {
                self.stop();
                self.confirm(now_ms, self.lang.pick("Route stopped", "Ruta terminada"));
            }
            Event::ListOpened(list) => {
                if list == ListKind::Fuel {
                    self.fuel.look_for(now_ms);
                }
                self.show_list(list);
            }
            Event::ListChoice { list, index } => {
                let places = match list {
                    ListKind::Favourites => &self.places.favourites[..],
                    ListKind::Fuel => self.fuel.stations(),
                };
                self.go_to_saved(now_ms, places.get(index).cloned(), None);
            }
            _ => {}
        }
    }

    fn show_list(&mut self, list: ListKind) {
        let Some(session) = &mut self.session else {
            return;
        };
        let here = self.fix.map(|fix| fix.position);
        let places = match list {
            ListKind::Favourites => &self.places.favourites[..],
            ListKind::Fuel => self.fuel.stations(),
        };
        let entries = places.iter().map(|place| {
            let distance = here.map_or(0.0, |here| here.distance_to(place.position));
            (place.name.as_str(), distance)
        });
        session.show_list(list, entries);
    }

    /// The next message for the dash other than a picture.
    pub fn next_message(&mut self) -> Option<Vec<u8>> {
        self.session.as_mut()?.next_message()
    }

    /// What to draw next, when the dash has room for another picture.
    pub fn next_scene(&mut self, now_ms: u64) -> Option<Scene> {
        let session = self.session.as_mut()?;
        if !session.wants_picture(now_ms) {
            return None;
        }
        let target = session.pace.target_size();
        Some(self.scene(now_ms, target))
    }

    /// What the dash would show, for the phone's own screen.
    pub fn preview_scene(&mut self, now_ms: u64) -> Scene {
        self.scene(now_ms, 0)
    }

    /// Wraps a picture that was drawn for [`Engine::next_scene`].
    pub fn picture(&mut self, now_ms: u64, jpeg: &[u8]) -> Option<Vec<u8>> {
        // The rider may have left the map page while it was being drawn.
        let session = self.session.as_mut().filter(|session| session.is_shown())?;
        Some(session.picture(now_ms, jpeg))
    }

    // The world

    pub fn located(&mut self, fix: Fix, unix_s: i64, utc_offset_s: i32) {
        self.clock = Some((unix_s - (fix.time_ms / 1000) as i64, utc_offset_s));
        self.fix = Some(fix);
        self.atlas.rider_at(fix.position);
        let cells = self.atlas.around(fix.position);
        let roads = roads_near(
            cells.iter().map(|cell| &**cell),
            fix.position.to_world(),
            ROADS_WITHIN_M,
        );
        self.navigator.on_fix(&fix, &roads);
        self.rename_roads(fix.time_ms);
    }

    /// Google names roads in the letters of the country, and the map in ours.
    fn rename_roads(&mut self, now_ms: u64) {
        let atlas = &mut self.atlas;
        self.navigator.rename_roads(|place, bearing| {
            let position = place.to_lat_lon();
            if atlas.ground(position, now_ms) != Ground::Complete {
                return None;
            }
            let cells = atlas.around(position);
            let roads = roads_near(cells.iter().map(|cell| &**cell), place, NAMED_WITHIN_M);
            Some(road_name(&roads, place, bearing).to_owned())
        });
    }

    /// In a tunnel the roads go on without fixes.
    fn go_on_without_fixes(&mut self, now_ms: u64) {
        let Some(place) = self.navigator.estimate(now_ms) else {
            return;
        };
        let cells = self.atlas.around(place.to_lat_lon());
        let roads = roads_near(cells.iter().map(|cell| &**cell), place, ROADS_WITHIN_M);
        self.navigator.on_estimate(now_ms, &roads);
    }

    /// Call it about once a second and after every answer, until it returns `None`.
    pub fn next_call(&mut self, now_ms: u64) -> Option<Call> {
        self.tick(now_ms);
        let (purpose, request) = self.next_request(now_ms)?;
        self.last_call = self.last_call.wrapping_add(1);
        let follow_redirects = !matches!(purpose, Purpose::Link { .. });
        self.calls.insert(self.last_call, purpose);
        Some(Call {
            id: self.last_call,
            request,
            follow_redirects,
        })
    }

    fn next_request(&mut self, now_ms: u64) -> Option<(Purpose, Request)> {
        if let Some((request, hops)) = self.link.take() {
            let act = self.last_act;
            return Some((Purpose::Link { hops, act }, request));
        }
        let near = self.fix.map(|fix| fix.position);
        if let Some(request) = self.search.poll(now_ms, near, self.lang, &self.turns) {
            return Some((Purpose::Search(self.search.number()), request));
        }
        if let Some(request) = self.fuel.poll(now_ms, near, self.lang, &self.turns) {
            return Some((Purpose::Fuel, request));
        }
        if let Some(ride) = self.ride(now_ms)
            && let Some(trip) = &mut self.trip
            && let Some(request) = trip.poll(&ride, self.options.avoid, self.lang, &self.turns)
        {
            self.log(format!("trip: asking for routes, {:?}", ride.state));
            return Some((Purpose::Trip(self.trip_number), request));
        }
        if let Some((download, request)) = self.atlas.poll(now_ms) {
            return Some((Purpose::Map(download), request));
        }
        let fix = self.fix?;
        if self.options.asks_waze()
            && (self.is_riding() || self.is_visible)
            && let Some(request) = self.waze.poll(now_ms, &fix)
        {
            return Some((Purpose::Waze, request));
        }
        None
    }

    pub fn answered(&mut self, now_ms: u64, id: u32, response: &Response) {
        let Some(purpose) = self.calls.remove(&id) else {
            return;
        };
        match purpose {
            Purpose::Trip(number) if number == self.trip_number => {
                self.trip_answered(now_ms, response);
            }
            Purpose::Search(number) if number == self.search.number() => {
                self.search.answered(now_ms, response, &mut self.turns);
                match self.search.take_link() {
                    Some(Led::To(place)) => self.go(now_ms, place),
                    Some(Led::ToSeveral) => self.link_failed(response, LinkProblem::SeveralPlaces),
                    Some(Led::Nowhere) => self.link_failed(response, LinkProblem::NoPlace),
                    None => {}
                }
            }
            Purpose::Link { hops, act } if act == self.last_act => {
                self.link_answered(now_ms, hops, response);
            }
            Purpose::Trip(_) | Purpose::Search(_) | Purpose::Link { .. } => {
                self.log("net: an answer to something older");
            }
            Purpose::Fuel => {
                let here = self.fix.map(|fix| fix.position);
                if (self.fuel).answered(now_ms, response, here, &mut self.turns) {
                    self.show_list(ListKind::Fuel);
                }
            }
            Purpose::Map(download) => {
                self.atlas.answered(now_ms, download, response);
                if matches!(download, Download::Block(_)) {
                    // It may have cameras of the route.
                    self.alerts_from = None;
                }
            }
            Purpose::Waze => {
                self.waze.on_response(now_ms, response);
                self.reports.answered(now_ms, self.waze.status());
                let account = self.waze.saved_account();
                if account.is_some() && account != self.waze_account {
                    self.waze_account.clone_from(&account);
                    self.effects.extend(account.map(Effect::Save));
                }
                let count = self.waze.alerts().len();
                let line = format!("waze: {count} alerts, {:?}", self.waze.status());
                self.log(line);
            }
        }
    }

    fn is_riding(&self) -> bool {
        self.session.is_some() || self.trip.is_some()
    }

    fn ride(&self, now_ms: u64) -> Option<Ride> {
        let guidance = self.navigator.guidance(now_ms);
        Some(Ride {
            now_ms,
            fix: self.fix?,
            state: guidance.route,
            remaining_m: guidance.outlook.map(|outlook| outlook.remaining_m as f32),
            is_parked: self.presence.is_parked(),
        })
    }

    fn trip_answered(&mut self, now_ms: u64, response: &Response) {
        let (Some(ride), Some(trip)) = (self.ride(now_ms), &mut self.trip) else {
            return;
        };
        if ride.state == Some(RouteState::Arrived) {
            return;
        }
        let change_from_min = self.options.change_route_from_min;
        let news = trip.answered(&ride, change_from_min, response, &mut self.turns);
        if let Some(route) = &news.route {
            if news.is_same {
                self.navigator.renew_route(now_ms, route);
            } else {
                self.navigator.set_route(route);
            }
            self.alerts_from = None;
            // Before the first instruction.
            self.rename_roads(now_ms);
        }
        self.log(news.log);
        if let Some(minutes) = news.saved_minutes {
            let text = self.lang.pick(
                format!("Changing to a faster route, you save {minutes} minutes"),
                format!("Cambio a una ruta más rápida, ahorras {minutes} minutos"),
            );
            self.navigator.tell_change(text);
        } else if news.is_other_way {
            let text = self.lang.pick("The route changes", "Cambio de ruta");
            self.navigator.tell_change(text.into());
        }
    }

    fn end_old_trip(&mut self, now_ms: u64) {
        if self.trip.is_some() && self.presence.is_trip_over(now_ms) {
            self.log("trip: nobody has ridden for hours");
            self.end_trip();
        }
    }

    /// Ends the trip, or part of it, when the ride says so.
    fn follow_ride(&mut self, now_ms: u64, speed_mps: f64) {
        let (has_dash, has_trip) = (self.session.is_some(), self.trip.is_some());
        (self.presence).update(now_ms, has_dash, has_trip, speed_mps);
        if self.is_visible {
            self.presence.looked_at(now_ms);
        }
        let guidance = self.navigator.guidance(now_ms);
        let state = guidance.route;
        let remaining_m = guidance.outlook.map(|outlook| outlook.remaining_m as f32);
        if self.logged_route != state {
            self.logged_route = state;
            let left = remaining_m.map_or(String::new(), |left| format!(", {left:.0} m left"));
            self.log(format!("route: {state:?}{left}"));
        }
        let (Some(trip), Some(fix)) = (&mut self.trip, self.fix) else {
            return;
        };
        if state == Some(RouteState::Arrived) {
            if trip.arrived(now_ms) {
                self.end_trip();
            }
            return;
        }
        // Walking away from the bike is as good as standing still.
        let is_standing = speed_mps < if has_dash { 0.5 } else { 2.5 };
        if trip.is_parked_at_end(now_ms, fix.position, is_standing) {
            self.confirm(now_ms, self.lang.pick("You have arrived", "Has llegado"));
            self.end_trip();
        } else if state == Some(RouteState::OnRoute)
            && remaining_m.is_some_and(|left_m| trip.drop_passed(left_m))
        {
            self.overview_revision += 1;
        }
    }

    fn tick(&mut self, now_ms: u64) {
        self.waze.tick(now_ms);
        self.end_old_trip(now_ms);
        self.collect_alerts(now_ms);
        self.watch_ground(now_ms);
        self.watch_reports(now_ms);
        self.tell_dash(now_ms);
        self.go_on_without_fixes(now_ms);
        let pose = self.navigator.pose(now_ms);
        self.follow_ride(now_ms, pose.map_or(0.0, |pose| pose.speed_mps));
        if let Some(pose) = pose {
            self.log_warning(now_ms, pose.speed_mps);
            if now_ms >= self.speaking_until_ms && !self.presence.is_parked() {
                if self.speaking_until_ms > 0 {
                    self.navigator.announcement_finished(self.speaking_until_ms);
                    self.speaking_until_ms = 0;
                }
                if let Some(said) = self.navigator.next_announcement(now_ms) {
                    self.say(now_ms, &said);
                }
            }
            if self.navigator.take_chime() && !self.presence.is_parked() {
                self.effects.push_back(Effect::Chime);
            }
        }
        if let Some(line) = self.stats.report(now_ms) {
            let session = self.session.as_ref();
            let (lost, damaged, window) = session.map_or((0, 0, 0), |s| {
                (s.pace.lost, s.damaged_frames(), s.pace.window())
            });
            let age_ms = self.fix.map_or(0, |fix| now_ms.saturating_sub(fix.time_ms));
            // Side by side, to learn the unit of the bike's own speed.
            let bike = self.stats.bike_kmh.unwrap_or(-1.0);
            let gps = self
                .fix
                .and_then(|fix| fix.speed_mps)
                .map_or(-1.0, |mps| mps * 3.6);
            self.log(format!(
                "{line}, {window} at once, lost {lost}, damaged {damaged}, fix {age_ms} ms old, bike {bike:.0}, gps {gps:.0} km/h"
            ));
        }
    }

    fn say(&mut self, now_ms: u64, said: &Utterance) {
        if self.presence.is_parked() {
            return;
        }
        let own = |(text, language): (&str, Option<&'static str>)| (text.into(), language);
        let parts: Vec<(String, _)> = said.parts().into_iter().map(own).collect();
        // Close enough for spacing announcements: some 14 characters a second.
        let letters: usize = parts.iter().map(|(text, _)| text.chars().count()).sum();
        self.speaking_until_ms = now_ms + 600 + letters as u64 * 70;
        self.effects.push_back(Effect::Speak(parts));
    }

    pub fn ground(&self, now_ms: u64) -> Option<Ground> {
        Some(self.atlas.ground(self.fix?.position, now_ms))
    }

    fn log_warning(&mut self, now_ms: u64, speed_mps: f64) {
        let warning = self.navigator.guidance(now_ms).alert.cloned();
        let shown = warning
            .as_ref()
            .map(|warning| (warning.kind, warning.position));
        if self.logged_warning == shown {
            return;
        }
        self.logged_warning = shown;
        self.log(match warning {
            Some(warning) => format!(
                "warning: {:?} in {:.0} m, limit {}, at {:.0} km/h",
                warning.kind,
                warning.distance_m,
                warning
                    .limit_kmh
                    .map_or("unknown".into(), |limit| limit.to_string()),
                speed_mps * 3.6,
            ),
            None => "warning: over".into(),
        });
    }

    /// Says it once when the limits and cameras end, because silence would mean a free road.
    fn watch_ground(&mut self, now_ms: u64) {
        let is_riding = self.is_riding();
        match self.ground(now_ms) {
            Some(Ground::RoadsOnly | Ground::Unknown) if is_riding => {
                let since_ms = *self.bare_since_ms.get_or_insert(now_ms);
                let is_new = since_ms + BARE_FOR_MS > self.told_bare_ms;
                if now_ms >= since_ms + BARE_FOR_MS && is_new {
                    self.told_bare_ms = now_ms;
                    self.log("map: no limits or cameras here");
                    self.navigator.tell(self.lang.pick(
                        "From here on I know no speed limits or fixed cameras",
                        "A partir de aquí no conozco los límites ni los radares fijos",
                    ));
                }
            }
            Some(Ground::Coming) => {}
            _ => self.bare_since_ms = None,
        }
    }

    fn watch_reports(&mut self, now_ms: u64) {
        let is_wanted = self.options.asks_waze() && self.is_riding();
        if !is_wanted {
            self.reports.pause();
        } else if !self.presence.is_parked()
            && let Some(news) = self.reports.news(now_ms)
        {
            let text = match news {
                ReportsNews::Lost => self.lang.pick(
                    "No alerts from other drivers for now",
                    "De momento no llegan los avisos de otros conductores",
                ),
                ReportsNews::Back => self.lang.pick(
                    "Alerts from other drivers are back",
                    "Vuelven los avisos de otros conductores",
                ),
            };
            self.log(format!("waze: {news:?}"));
            self.navigator.tell(text);
        }
    }

    /// Fixed cameras and reports near the rider, put together again when either changes.
    fn collect_alerts(&mut self, now_ms: u64) {
        let Some(fix) = self.fix else {
            return;
        };
        let revision = [self.atlas.revision(), self.waze.revision()];
        let route = self.trip.as_ref().and_then(Trip::route);
        let has_route = route.is_some();
        if self.alerts_from.is_some_and(|(place, seen, route)| {
            (seen, route) == (revision, has_route) && place.distance_to(fix.position) < 3000.0
        }) {
            return;
        }
        self.alerts_from = Some((fix.position, revision, has_route));
        self.overview_revision += 1;
        let ahead = route.map(|route| {
            let outlook = self.navigator.guidance(now_ms).outlook;
            let length_m = route.length_m();
            let along_m = outlook.map_or(0.0, |outlook| length_m - outlook.remaining_m as f32);
            route.stretch(along_m, length_m)
        });
        // Without a route any more, what is left of its map is not worth a download.
        self.atlas
            .route_along(ahead.unwrap_or_default().into_iter());
        let here = fix.position.to_world();
        // Old closures of side streets stay in Waze for years. On a route they mean something.
        let reports = self.waze.alerts().iter();
        let reports = reports.filter(|alert| has_route || alert.kind != AlertKind::RoadClosed);
        self.alerts = self
            .atlas
            .cameras()
            .into_iter()
            .chain(reports)
            .filter(|alert| self.options.wants(alert.kind))
            .filter(|alert| alert.position.distance_to(here) < ALERTS_WITHIN_M)
            .cloned()
            .collect();
        self.navigator.set_alerts(&self.alerts);
    }

    // The rider

    /// Whatever was still on its way for something the rider asked before is not wanted any more.
    fn new_act(&mut self) {
        self.last_act = self.last_act.wrapping_add(1);
        self.link = None;
        self.search.forget_link();
    }

    /// An empty text is a field that was cleared or closed, not something the rider asks for.
    pub fn search(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.new_act();
        } else if self.search.is_opening_link() {
            return;
        }
        self.search.type_text(text);
    }

    pub fn search_submit(&mut self, text: &str) {
        self.search.submit(text);
    }

    pub fn search_state(&self) -> SearchState<'_> {
        self.search.state()
    }

    pub fn go(&mut self, now_ms: u64, place: Place) {
        self.new_act();
        self.log("trip: new destination");
        self.navigator.clear_route();
        self.view.zoom_back();
        self.effects.push_back(Effect::Remember(place.clone()));
        self.trip = Some(Trip::new(now_ms, place));
        self.trip_number = self.trip_number.wrapping_add(1);
        self.presence.trip_started(now_ms);
    }

    /// Goes on with a trip of before. The rider may be on foot, so it keeps quiet until they ride.
    pub fn resume(&mut self, now_ms: u64, place: Place) {
        self.go(now_ms, place);
        self.presence.park();
    }

    /// Chosen on the dash, with the phone out of sight: the voice confirms it.
    fn go_to_saved(&mut self, now_ms: u64, place: Option<Place>, name: Option<&str>) {
        let Some(place) = place else { return };
        let name = name.unwrap_or(&place.name);
        let text = self
            .lang
            .pick(format!("Route to {name}"), format!("Ruta a {name}"));
        self.go(now_ms, place);
        self.confirm(now_ms, text);
    }

    fn confirm(&mut self, now_ms: u64, text: impl Into<String>) {
        if self.options.directions != Directions::Off {
            self.say(now_ms, &Utterance::from(text.into()));
        }
    }

    /// Whether the text has a place in it. It may take a moment to find out where.
    pub fn go_to_link(&mut self, now_ms: u64, text: &str) -> bool {
        match shared::read(text) {
            Some(found) => {
                self.new_act();
                // A link with only a name needs to know where the rider is.
                self.presence.looked_at(now_ms);
                self.follow_link(now_ms, 0, found);
                true
            }
            None => false,
        }
    }

    fn link_answered(&mut self, now_ms: u64, hops: u8, response: &Response) {
        match shared::expanded(response) {
            Ok(found) => self.follow_link(now_ms, hops + 1, found),
            Err(failure) => {
                self.log(format!("link: {failure:?}"));
                self.link_failed(response, LinkProblem::NotUnderstood);
            }
        }
    }

    fn follow_link(&mut self, now_ms: u64, hops: u8, found: Shared) {
        match found {
            Shared::Place(place) => self.go(now_ms, place),
            Shared::Search { text, near } => self.search.open_link(&text, near),
            Shared::Expand(request) if hops < MAX_HOPS => self.link = Some((request, hops)),
            Shared::Expand(_) => {
                self.log("link: too many hops");
                let failed = Effect::LinkFailed(LinkProblem::NotUnderstood);
                self.effects.push_back(failed);
            }
        }
    }

    // What the rider can download

    pub fn show_regions(&mut self) {
        self.atlas.show_regions();
    }

    pub fn regions(&self) -> Vec<RegionState> {
        self.atlas.regions()
    }

    pub fn download_region(&mut self, id: &str) {
        self.atlas.download_region(id);
    }

    pub fn cancel_region(&mut self, id: &str) {
        self.atlas.cancel_region(id);
    }

    pub fn remove_region(&mut self, id: &str) {
        self.atlas.remove_region(id);
    }

    /// Whether a download the rider is waiting for failed and will be tried again.
    pub fn is_download_stuck(&self, now_ms: u64) -> bool {
        self.atlas.is_stuck(now_ms)
    }

    /// Whether the phone has no room for the map that is downloaded.
    pub fn is_storage_full(&self) -> bool {
        self.atlas.is_full()
    }

    /// Finding out where a link leads.
    pub fn is_opening_link(&self) -> bool {
        let is_link = |purpose: &Purpose| matches!(purpose, Purpose::Link { act, .. } if *act == self.last_act);
        self.link.is_some() || self.search.is_opening_link() || self.calls.values().any(is_link)
    }

    /// `routes_id` is the list the rider saw: by now there may be another one.
    pub fn choose_route(&mut self, routes_id: u32, index: usize) {
        let trip = self
            .trip
            .as_mut()
            .filter(|trip| trip.routes_id == routes_id);
        if let Some(route) = trip.and_then(|trip| trip.choose(index)) {
            self.navigator.set_route(&route);
            self.alerts_from = None;
            self.new_act();
        }
    }

    pub fn stop(&mut self) {
        self.new_act();
        self.end_trip();
    }

    /// Also when it ends by itself, and then a link that is being opened still leads somewhere.
    fn end_trip(&mut self) {
        self.trip = None;
        self.navigator.clear_route();
        self.log("trip: stopped");
    }

    fn zoom(&mut self, now_ms: u64, steps: i32) {
        let steps = self.view.zoom(now_ms, self.options.zoom.into(), steps);
        self.log(format!("zoom: {steps}"));
    }

    fn link_failed(&mut self, response: &Response, problem: LinkProblem) {
        let problem = match response.status {
            0 => LinkProblem::NoConnection,
            _ => problem,
        };
        self.effects.push_back(Effect::LinkFailed(problem));
    }

    pub fn set_connection(&mut self, connection: Connection) {
        self.connection = connection;
        self.atlas.set_free(connection == Connection::Free);
    }

    pub fn app_visible(&mut self, visible: bool) {
        self.is_visible = visible;
    }

    /// Somebody needs to know where the rider is.
    pub fn wants_position(&self, now_ms: u64) -> bool {
        self.session.is_some() || self.is_visible || self.presence.needs_position(now_ms)
    }

    /// The limit to show. Most of those that only come from the law are wrong somewhere: a sign the
    /// map does not know. Motorways and slow zones are what the law says.
    pub fn shown_limit(&self, now_ms: u64) -> Option<u8> {
        const SLOW_ZONE_KMH: u8 = 32;
        let road = self.navigator.guidance(now_ms).road?;
        let limit = road.limit()?;
        let is_sure = !limit.assumed
            || road.road.class == RoadClass::Motorway
            || limit.kmh.is_some_and(|kmh| kmh <= SLOW_ZONE_KMH);
        limit
            .kmh
            .filter(|_| is_sure || self.options.unconfirmed_limits)
    }

    pub fn trip(&self) -> Option<&Trip> {
        self.trip.as_ref()
    }

    /// Another number means that [`Engine::overview`] would be different.
    pub fn overview_revision(&self) -> u64 {
        self.overview_revision
    }

    pub fn overview(&mut self) -> Overview {
        let trip = self.trip.as_ref().filter(|trip| trip.route().is_some());
        let Some(trip) = trip else {
            return Overview {
                alerts: self.alerts.clone(),
                ..Overview::default()
            };
        };
        let reports = self.waze.alerts().iter();
        let cameras = self.atlas.cameras_on_route().into_iter();
        Overview {
            routes: trip.routes.clone(),
            chosen: trip.chosen,
            alerts: cameras
                .chain(reports)
                .filter(|alert| self.options.wants(alert.kind))
                .cloned()
                .collect(),
        }
    }

    pub fn navigator(&self) -> &Navigator {
        &self.navigator
    }

    pub fn waze_status(&self) -> Option<&crate::waze::Status> {
        self.options.asks_waze().then(|| self.waze.status())
    }

    pub fn has_position(&self, now_ms: u64) -> bool {
        self.fix
            .is_some_and(|fix| now_ms.saturating_sub(fix.time_ms) < FIX_LOST_MS)
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// Seconds since 1970 at `now_ms`.
    pub fn unix_s(&self, now_ms: u64) -> Option<i64> {
        Some(self.clock?.0 + (now_ms / 1000) as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> Place {
        Place {
            name: name.into(),
            detail: String::new(),
            position: LatLon::new(41.0, 2.0),
        }
    }

    fn engine_at(position: LatLon) -> Engine {
        let mut engine = Engine::new([7; 16], Lang::Es, None, None);
        let fix = Fix {
            time_ms: 1000,
            position,
            accuracy_m: 5.0,
            speed_mps: Some(0.0),
            course_deg: None,
        };
        engine.located(fix, 1_700_000_000, 0);
        engine
    }

    fn answer(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Response {
        let own = |(name, value): &(&str, &str)| (name.to_string(), value.to_string());
        Response {
            status,
            headers: headers.iter().map(own).collect(),
            body: body.into(),
            ..Response::default()
        }
    }

    #[test]
    fn a_link_that_opens_late_changes_nothing_the_rider_did_since() {
        let place_in_link = [("location", "https://www.google.com/maps?q=48.0,5.0")];
        let late = answer(302, &place_in_link, b"");
        let opened = || {
            let mut engine = engine_at(LatLon::new(41.38, 2.17));
            assert!(engine.go_to_link(1000, "https://maps.app.goo.gl/abc"));
            let call = engine.next_call(1000).unwrap();
            assert!(engine.is_opening_link());
            (engine, call.id)
        };
        let (mut engine, link) = opened();
        engine.go(5000, place("Home"));
        engine.answered(13_000, link, &late);
        assert_eq!(engine.trip().unwrap().destination.name, "Home");

        let (mut engine, link) = opened();
        engine.stop();
        assert!(!engine.is_opening_link());
        engine.answered(13_000, link, &late);
        assert!(engine.trip().is_none());

        let (mut engine, link) = opened();
        engine.search("");
        engine.answered(13_000, link, &late);
        assert!(engine.trip().is_some(), "closing the search is not an act");

        let mut engine = engine_at(LatLon::new(41.38, 2.17));
        engine.go(1000, place("Yesterday"));
        let morning_ms = 14 * 3_600_000;
        assert!(engine.go_to_link(morning_ms, "https://maps.app.goo.gl/abc"));
        let link = engine.next_call(morning_ms).unwrap().id;
        assert!(engine.trip().is_none());
        engine.answered(morning_ms, link, &late);
        assert!(engine.trip().is_some(), "nor is the end of an old trip");
    }

    #[test]
    fn a_bike_left_for_the_night_ends_its_trip_and_keeps_quiet() {
        let mut engine = engine_at(LatLon::new(41.38, 2.17));
        engine.go(1000, place("Far away"));
        engine.next_call(1000);
        assert!(engine.wants_position(60_000));
        engine.presence.park();
        engine.confirm(2000, "Nobody hears this");
        let is_speech = |effect| matches!(effect, Effect::Speak(_));
        assert!(!std::iter::from_fn(|| engine.next_effect()).any(is_speech));

        let hour_ms = 3_600_000;
        engine.next_call(2 * hour_ms);
        assert!(engine.trip().is_some() && !engine.wants_position(2 * hour_ms));
        engine.dash_opened(14 * hour_ms);
        assert!(engine.trip().is_none() && engine.wants_position(14 * hour_ms));
    }

    #[test]
    fn a_trip_of_before_goes_on_in_silence_until_somebody_rides() {
        let mut engine = engine_at(LatLon::new(41.38, 2.17));
        engine.resume(1000, place("Far away"));
        assert!(engine.next_call(1000).is_some(), "the app shows the route");
        assert!(engine.presence.is_parked());
        engine.dash_opened(2000);
        engine.next_call(2000);
        assert!(!engine.presence.is_parked());
    }

    #[test]
    fn standing_next_to_the_destination_is_having_arrived() {
        let home = place("Home");
        let mut engine = engine_at(LatLon::new(41.001, 2.0));
        engine.go(1000, home);
        engine.next_call(2000);
        engine.next_call(50_000);
        assert!(engine.trip().is_some());
        engine.next_call(63_000);
        assert!(engine.trip().is_none());
    }

    #[test]
    fn a_link_with_only_a_name_leaves_for_the_place_it_shows_or_asks() {
        let found = br#"{"features":[{"properties":{"name":"Pharmacy"},
            "geometry":{"coordinates":[6.131,49.612]}}]}"#;
        // Photon answers after Google fails.
        let open = |link| {
            let mut engine = engine_at(LatLon::new(41.38, 2.17));
            assert!(engine.go_to_link(1000, link));
            let google = engine.next_call(1000).unwrap();
            engine.answered(1000, google.id, &answer(403, &[], b""));
            let photon = engine.next_call(1000).unwrap();
            engine.answered(1000, photon.id, &answer(200, &[], found));
            (engine, photon.request.url)
        };
        let (engine, url) = open("https://www.google.com/maps/place/Pharmacy/@49.6117,6.13,17z");
        assert!(url.contains("lat=49.6117"), "{url}");
        assert_eq!(engine.trip().unwrap().destination.name, "Pharmacy");

        let (mut engine, _) = open("https://www.google.com/maps/place/Pharmacy");
        assert!(engine.trip().is_none());
        assert_eq!(engine.search_state().places.len(), 1);
        let asks = Effect::LinkFailed(LinkProblem::SeveralPlaces);
        assert!(std::iter::from_fn(|| engine.next_effect()).any(|effect| effect == asks));
    }
}
