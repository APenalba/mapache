//! Everything in this module behind one door.

use super::phrases::{Utterance, language_of};
use super::plan::{Outlook, Plan};
use super::progress::RouteState;
use super::roads::{MatchedRoad, RoadSegment};
use super::speeding::Speeding;
use super::tracker::{Pose, Tracker};
use super::voice::Voice;
use super::warnings::{Section, Warning, Warnings};
use crate::alert::Alert;
use crate::geo::{Fix, World};
use crate::lang::Lang;
use crate::map::SpeedLimit;
use crate::options::{AlertSound, Directions, Options};
use crate::route::{Maneuver, Route, Turn};

#[derive(Default)]
pub struct Navigator {
    tracker: Tracker,
    plan: Option<Plan>,
    warnings: Warnings,
    voice: Voice,
    speeding: Speeding,
    is_speeding: bool,
    route_number: u32,
}

/// What the rider should see now, besides the map.
pub struct Guidance<'a> {
    /// `None` without a route.
    pub route: Option<RouteState>,
    /// What lies ahead on the route, unless the bike left it or rides away from it.
    pub outlook: Option<Outlook<'a>>,
    pub road: Option<&'a MatchedRoad>,
    pub limit_kmh: Option<u8>,
    pub speeding: bool,
    /// The nearest alert ahead.
    pub alert: Option<&'a Warning>,
    pub section: Option<Section>,
}

impl Navigator {
    pub fn new(lang: Lang) -> Self {
        let mut navigator = Self::default();
        navigator.set_lang(lang);
        navigator
    }

    pub fn set_lang(&mut self, lang: Lang) {
        self.voice.lang = lang;
    }

    pub fn set_options(&mut self, options: Options) {
        self.voice.options = options;
        self.warnings.options = options;
    }

    /// Something about limits or alerts that is said when no turn is near.
    pub fn tell(&mut self, text: &str) {
        if self.voice.options.alert_sound == AlertSound::VoiceAndTone {
            self.voice.notice = Some(Utterance::from(text.to_owned()));
        }
    }

    /// Why the route has just changed, said when no turn is near.
    pub fn tell_change(&mut self, text: String) {
        if self.voice.options.directions != Directions::Off {
            self.voice.news = Some(Utterance::from(text));
        }
    }

    /// Also for a new route after leaving the last one.
    pub fn set_route(&mut self, route: &Route) {
        self.tracker.follow(Some(route));
        self.plan = Some(Plan::new(route));
        self.route_number += 1;
        self.voice.new_route();
        let named = language_of(route.maneuvers.iter().map(|m| m.road.as_str()));
        self.voice.local = self.voice.local.or(named);
    }

    /// The same roads with the traffic of now. The place on the route and what was said stay.
    pub fn renew_route(&mut self, now_ms: u64, route: &Route) {
        let before = self.next_turn(now_ms);
        if !self.tracker.renew(route) {
            return self.set_route(route);
        }
        self.plan = Some(Plan::new(route));
        self.route_number += 1;
        match before.zip(self.next_turn(now_ms)) {
            Some(((from, turn), (to, same))) if turn == same => self.voice.renumber(from, to),
            _ => self.voice.new_route(),
        }
    }

    fn next_turn(&self, now_ms: u64) -> Option<(usize, Turn)> {
        let next = self.outlook(now_ms)?.next?;
        Some((next.index, next.maneuver.turn))
    }

    /// Changes with every route.
    pub fn route_number(&self) -> u32 {
        self.route_number
    }

    /// The manoeuvres that [`Outlook`] counts.
    pub fn maneuvers(&self) -> &[Maneuver] {
        self.plan.as_ref().map_or(&[], Plan::maneuvers)
    }

    /// See [`Plan::rename`].
    pub fn rename_roads(&mut self, name_at: impl FnMut(World, f64) -> Option<String>) {
        if let Some(plan) = &mut self.plan {
            plan.rename(name_at);
        }
    }

    pub fn clear_route(&mut self) {
        self.tracker.follow(None);
        self.plan = None;
        self.voice.new_trip();
    }

    pub fn set_alerts(&mut self, alerts: &[Alert]) {
        self.warnings.set_alerts(alerts);
    }

    /// `roads` come from [`super::roads_near`]. Some 400 m around the bike let alerts follow the
    /// bends of the road without a route.
    pub fn on_fix(&mut self, fix: &Fix, roads: &[RoadSegment]) {
        self.tracker.on_fix(fix, roads);
        let names = roads.iter().filter_map(|s| s.road.name.as_deref());
        self.voice.local = language_of(names).or(self.voice.local);
    }

    /// Where the bike should be by now, when the GPS does not say it. Give the roads there to
    /// [`Navigator::on_estimate`] about once a second.
    pub fn estimate(&self, now_ms: u64) -> Option<World> {
        self.tracker.estimate(now_ms)
    }

    pub fn on_estimate(&mut self, now_ms: u64, roads: &[RoadSegment]) {
        self.tracker.on_estimate(now_ms, roads);
    }

    pub fn on_bike_speed(&mut self, now_ms: u64, kmh: f32) {
        self.tracker.on_bike_speed(now_ms, kmh);
    }

    /// Where the bike is. Call it often, before [`Navigator::guidance`].
    pub fn pose(&mut self, now_ms: u64) -> Option<Pose> {
        self.pose_ahead(now_ms, 0)
    }

    /// Where to draw the bike in a picture that will be seen `ahead_ms` from now. Warnings and the
    /// limit stay with where it is.
    pub fn pose_ahead(&mut self, now_ms: u64, ahead_ms: u64) -> Option<Pose> {
        let pose = self.tracker.pose(now_ms + ahead_ms)?;
        let speed_mps = self.tracker.speed_mps(now_ms);
        let limit = self.limit_kmh();
        // A reproach needs a real sign, not a guess from the kind of road.
        let is_signed = self.limit().is_some_and(|limit| !limit.assumed);
        let signed = limit.filter(|_| is_signed);
        self.is_speeding = self.speeding.update(now_ms, speed_mps, signed);
        if let Some(course) = self.tracker.course(now_ms) {
            self.warnings.update(now_ms, &course, speed_mps, limit);
        }
        Some(pose)
    }

    /// Metres along the route from which to draw it.
    pub fn route_from(&self, now_ms: u64, position: World) -> Option<f64> {
        self.tracker.route_from(now_ms, position)
    }

    pub fn guidance(&self, now_ms: u64) -> Guidance<'_> {
        Guidance {
            route: self.tracker.state(),
            outlook: self.outlook(now_ms),
            road: self.tracker.road(),
            limit_kmh: self.limit_kmh(),
            speeding: self.is_speeding,
            alert: self.warnings.ahead().first(),
            section: self.warnings.section(),
        }
    }

    /// What to say now, if anything. The caller starts to speak it at once.
    pub fn next_announcement(&mut self, now_ms: u64) -> Option<Utterance> {
        let speed = self.tracker.speed_mps(now_ms);
        let state = self.tracker.state();
        let along_m = self.tracker.along_m(now_ms).zip(self.plan.as_ref());
        let outlook = along_m.map(|(along, plan)| plan.outlook(along, speed));
        let route = state.zip(outlook.as_ref());
        self.voice.next(now_ms, speed, route, &mut self.warnings)
    }

    /// The last announcement was spoken to its end.
    pub fn announcement_finished(&mut self, now_ms: u64) {
        self.voice.finished(now_ms);
    }

    /// True once when a short sound should warn of what comes. Ask after
    /// [`Navigator::next_announcement`].
    pub fn take_chime(&mut self) -> bool {
        self.warnings.take_chime()
    }

    fn limit(&self) -> Option<SpeedLimit> {
        self.tracker.road()?.limit()
    }

    fn limit_kmh(&self) -> Option<u8> {
        self.limit()?.kmh
    }

    fn outlook(&self, now_ms: u64) -> Option<Outlook<'_>> {
        if self.tracker.state() == Some(RouteState::WrongWay) {
            return None;
        }
        let along = self.tracker.along_m(now_ms)?;
        let speed = self.tracker.speed_mps(now_ms);
        Some(self.plan.as_ref()?.outlook(along, speed))
    }
}
