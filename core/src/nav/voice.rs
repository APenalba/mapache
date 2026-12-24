//! When to speak and what about. One thing at a time, and nothing that is no longer true.

use super::phrases::{self, Utterance};
use super::plan::{Outlook, Step};
use super::progress::RouteState;
use super::warnings::{Warnings, is_speed_camera};
use crate::lang::Lang;
use crate::options::{AlertSound, Directions, Options};
use crate::route::{Maneuver, Turn};
use crate::units::{METRES_IN_MILE, Units};

/// Silence between two sentences.
const PAUSE_S: f64 = 0.7;
/// Between two calls to turn round, for a rider who does not do it.
const TURN_ROUND_EVERY_MS: u64 = 60_000;

#[derive(Default)]
pub struct Voice {
    pub lang: Lang,
    pub options: Options,
    /// The language of the street names around.
    pub local: Option<&'static str>,
    /// Something that can wait until the road leaves time for it.
    pub notice: Option<Utterance>,
    /// Why the route is another one. It waits as well, and is gone with that route.
    pub news: Option<Utterance>,
    busy_until_ms: u64,
    /// The last manoeuvre spoken of, by index, and how close it was then.
    spoken: Option<(usize, Stage)>,
    arrived: bool,
    /// Kept from route to route: each new one may begin behind the bike again.
    turn_round_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Far,
    Near,
    Now,
}

impl Voice {
    pub fn new_route(&mut self) {
        self.spoken = None;
        self.arrived = false;
        self.news = None;
    }

    pub fn new_trip(&mut self) {
        self.new_route();
        self.turn_round_ms = None;
    }

    /// The next manoeuvre has another index now.
    pub fn renumber(&mut self, from: usize, to: usize) {
        self.spoken = self
            .spoken
            .and_then(|(index, stage)| Some((to + index.checked_sub(from)?, stage)));
    }

    /// The speaker went quiet. Without this the length of each sentence is guessed.
    pub fn finished(&mut self, now_ms: u64) {
        self.busy_until_ms = now_ms + (PAUSE_S * 500.0) as u64;
    }

    /// What to say at this moment, if anything. The caller starts to speak it at once.
    pub fn next(
        &mut self,
        now_ms: u64,
        speed_mps: f64,
        route: Option<(RouteState, &Outlook)>,
        warnings: &mut Warnings,
    ) -> Option<Utterance> {
        if now_ms < self.busy_until_ms {
            return None;
        }
        let said = self.choose(now_ms, speed_mps, route, warnings)?;
        self.busy_until_ms = now_ms + ((said.seconds() + PAUSE_S) * 1000.0) as u64;
        Some(said)
    }

    fn choose(
        &mut self,
        now_ms: u64,
        speed: f64,
        route: Option<(RouteState, &Outlook)>,
        warnings: &mut Warnings,
    ) -> Option<Utterance> {
        let route = route.filter(|_| self.options.directions != Directions::Off);
        let mut direction = None;
        // Seconds until a direction that cannot wait.
        let mut free_s = f64::INFINITY;
        match route {
            Some((RouteState::Arrived, _)) if !self.arrived => {
                self.arrived = true;
                return Some(phrases::arrived(self.lang));
            }
            Some((RouteState::WrongWay, _)) => {
                let since_ms = self.turn_round_ms.map(|told| now_ms.saturating_sub(told));
                if since_ms.is_none_or(|since| since > TURN_ROUND_EVERY_MS) {
                    self.turn_round_ms = Some(now_ms);
                    return Some(phrases::turn_round(self.lang));
                }
            }
            Some((state @ (RouteState::OnRoute | RouteState::Joining), outlook)) => {
                if state == RouteState::OnRoute {
                    self.turn_round_ms = None;
                }
                if let Some(next) = &outlook.next {
                    direction = self.due(next, speed);
                    if !self.is_said(next.index, Stage::Now) && next.maneuver.turn != Turn::Arrive {
                        free_s = (next.distance_m - now_distance(speed)) / speed.max(1.0);
                    }
                    if direction == Some(Stage::Now) {
                        return Some(self.direct(outlook, next, Stage::Now, speed));
                    }
                }
            }
            _ => {}
        }

        let has_time = |said: &Utterance| said.seconds() + PAUSE_S < free_s;
        let alert = match self.options.alert_sound {
            AlertSound::VoiceAndTone => warnings.unsaid(speed).cloned().and_then(|warning| {
                let said = phrases::alert(self.lang, self.options.units, &warning);
                has_time(&said).then_some((warning, said))
            }),
            // A tone gets in nobody's way.
            AlertSound::Tone => {
                warnings.sound_unsaid(speed);
                None
            }
            AlertSound::Silent => None,
        };
        match (direction, alert) {
            (Some(stage), alert)
                if alert.as_ref().is_none_or(|(w, _)| !is_speed_camera(w.kind)) =>
            {
                let (_, outlook) = route?;
                let next = outlook.next.as_ref()?;
                Some(self.direct(outlook, next, stage, speed))
            }
            (_, Some((warning, said))) => {
                warnings.said(&warning);
                Some(said)
            }
            _ => (self.news.take_if(|news| has_time(news)))
                .or_else(|| self.notice.take_if(|notice| has_time(notice))),
        }
    }

    fn is_said(&self, index: usize, stage: Stage) -> bool {
        self.spoken.is_some_and(|spoken| spoken >= (index, stage))
    }

    /// The announcement whose moment has come, if there is still time for it before the next one.
    fn due(&self, next: &Step, speed: f64) -> Option<Stage> {
        let distance = next.distance_m;
        let now = now_distance(speed);
        // Where the distances that people say in their units are.
        let (far, near) = match (speed, self.options.units) {
            (25.0.., Units::Metric) => (2000.0, 800.0),
            (17.0.., Units::Metric) => (0.0, 600.0),
            (25.0.., _) => (METRES_IN_MILE, 0.5 * METRES_IN_MILE),
            (17.0.., _) => (0.0, 0.25 * METRES_IN_MILE),
            _ => (0.0, 300.0),
        };
        let far = match self.options.directions {
            Directions::All => far,
            Directions::Brief | Directions::Off => 0.0,
        };
        let stage = if distance <= now {
            Stage::Now
        } else if distance <= near {
            // Too short a time before the turn itself, two sentences would only follow each other.
            if !is_setting_off(speed, distance) && distance < now + speed * 5.0 {
                return None;
            }
            Stage::Near
        } else if distance <= far && distance > near + speed * 15.0 {
            Stage::Far
        } else {
            return None;
        };
        let silent = next.maneuver.turn == Turn::Arrive && stage != Stage::Near;
        (!silent && !self.is_said(next.index, stage)).then_some(stage)
    }

    fn direct(&mut self, outlook: &Outlook, next: &Step, stage: Stage, speed: f64) -> Utterance {
        let announced = self.is_said(next.index, Stage::Far);
        self.spoken = Some((next.index, stage));
        if stage != Stage::Now {
            // A long sentence would last until the turn, because the bike is faster by then.
            let name = match is_setting_off(speed, next.distance_m) {
                true => String::new(),
                false => self.name(next.maneuver),
            };
            let (units, metres) = (self.options.units, next.distance_m);
            let name = (&*name, self.local);
            return phrases::ahead(self.lang, units, next.maneuver, name, metres);
        }
        let then = outlook.then.as_ref().filter(|then| {
            let gap = then.distance_m - next.distance_m;
            gap < now_distance(speed) + speed * 5.0
        });
        if let Some(then) = then {
            let gap = then.distance_m - next.distance_m;
            // Right behind the first turn there is no time to say the second one again.
            let stage = if gap < 40.0 { Stage::Now } else { Stage::Near };
            self.spoken = Some((then.index, stage));
        }
        phrases::now(
            self.lang,
            next.maneuver,
            (&self.name(next.maneuver), self.local),
            then.map(|t| t.maneuver),
            announced,
        )
    }

    fn name(&self, maneuver: &Maneuver) -> String {
        match self.options.speak_streets {
            true => phrases::in_full(self.lang, &maneuver.road, self.local),
            false => String::new(),
        }
    }
}

fn is_setting_off(speed: f64, distance_m: f64) -> bool {
    speed < 5.5 && distance_m < 100.0
}

/// Where "now" has to be said to be heard in time to brake and turn.
pub fn now_distance(speed: f64) -> f64 {
    (15.0 + speed * 4.5).clamp(30.0, 220.0)
}
