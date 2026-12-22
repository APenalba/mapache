//! Decides what the dash shows at this moment.

use super::{Appearance, Engine, sun};
use crate::alert::AlertKind;
use crate::draw::hud::{AlertCard, Hud, TurnCard};
use crate::draw::map::{Camera, MapView, Marker};
use crate::draw::trial::TrialCard;
use crate::nav::{Guidance, RouteState, short_distance};
use crate::route::Turn;
use crate::trial::turn_message;

const ZOOM_STEP: f64 = 1.35;
/// Closer than this to a turn, the view moves in.
const NEAR_TURN_M: f64 = 250.0;
/// Further away, the turn after the next one only distracts.
const THEN_WITHIN_M: f64 = 500.0;
const BARE_NOTICE_MS: u64 = 15_000;
const MARKERS_WITHIN_M: f64 = 2500.0;

/// Everything a picture needs, so that drawing it holds up nothing else.
pub struct Scene {
    pub map: Option<MapView>,
    pub hud: Hud,
    pub night: bool,
    /// Bytes the picture may have.
    pub target: usize,
    pub trial: Option<TrialCard>,
}

pub struct View {
    /// Steps the rider moved in (positive) or out from the automatic scale.
    steps: i32,
    metres_per_pixel: f64,
    last_ms: u64,
}

impl Default for View {
    fn default() -> Self {
        Self {
            steps: 0,
            metres_per_pixel: 1.6,
            last_ms: 0,
        }
    }
}

impl View {
    pub fn zoom(&mut self, steps: i32) {
        self.steps = (self.steps + steps).clamp(-6, 3);
    }

    /// Glides towards the scale that suits the speed and the distance to the next turn.
    fn scale(&mut self, now_ms: u64, speed_mps: f64, turn_m: Option<f64>) -> f64 {
        let ahead = 1.3 + speed_mps * 0.075;
        let automatic = match turn_m {
            Some(distance) if distance < NEAR_TURN_M => ahead.min(1.1 + distance / 250.0),
            _ => ahead,
        };
        let wanted = automatic.clamp(1.1, 4.5) * ZOOM_STEP.powi(-self.steps);
        let elapsed_s = now_ms.saturating_sub(self.last_ms) as f64 / 1000.0;
        self.last_ms = now_ms;
        self.metres_per_pixel +=
            (wanted - self.metres_per_pixel) * (1.0 - (-elapsed_s / 0.8).exp());
        self.metres_per_pixel
    }
}

impl Engine {
    pub(super) fn scene(&mut self, now_ms: u64, target: usize) -> Scene {
        let night = self.is_night(now_ms);
        if let Some(trial) = self.trial.as_ref().filter(|trial| trial.is_on_dash(now_ms)) {
            let setup = trial.setup();
            let card = TrialCard {
                number: trial.number(),
                count: trial.count(),
                text: trial.text(),
                remaining_s: (trial.remaining_ms(now_ms) / 1000) as u32,
                grid: setup.grid,
                answers: if trial.is_question() {
                    self.lang.pick("+ yes   − no", "+ sí   − no")
                } else {
                    ""
                },
            };
            if let Some(session) = &mut self.session {
                session.set_street(setup.street.unwrap_or_default());
                session.set_limit(setup.limit_kmh);
                session.set_guidance(setup.guidance);
            }
            return Scene {
                map: None,
                hud: Hud::default(),
                night,
                target: setup.size,
                trial: Some(card),
            };
        }

        let pose = self.pose(now_ms);
        let guidance = self.navigator.guidance(now_ms);
        let hud = self.hud(now_ms, &guidance, pose.is_some_and(|pose| pose.estimated));
        self.tell_dash(now_ms, night);
        let guidance = self.navigator.guidance(now_ms);
        let turn_m = guidance
            .outlook
            .as_ref()
            .and_then(|outlook| Some(outlook.next.as_ref()?.distance_m));
        let map = pose.map(|pose| {
            let camera = Camera {
                position: pose.position,
                heading_deg: pose.heading_deg,
                metres_per_pixel: self.view.scale(now_ms, pose.speed_mps, turn_m),
            };
            let route = self.trip.as_ref().and_then(|trip| trip.route());
            // Drawn from the bike, or from where it is easiest to come back to.
            let from_m = pose
                .along_m
                .or_else(|| self.navigator.route_from(now_ms, pose.position))
                .unwrap_or(0.0);
            MapView {
                camera,
                cells: self.atlas.cells(&camera.cells()),
                route: route.map(|route| (route.clone(), from_m as f32)),
                markers: self.markers(&camera),
                estimated: pose.estimated,
            }
        });
        Scene {
            map,
            hud,
            night,
            target,
            trial: None,
        }
    }

    fn is_night(&self, now_ms: u64) -> bool {
        match self.options.appearance {
            Appearance::Day => false,
            Appearance::Night => true,
            Appearance::Automatic => match (self.fix, self.unix_s(now_ms)) {
                (Some(fix), Some(unix_s)) => sun::is_night(fix.position, unix_s),
                _ => true,
            },
        }
    }

    fn markers(&self, camera: &Camera) -> Vec<Marker> {
        let within = MARKERS_WITHIN_M.min(camera.metres_per_pixel * 400.0);
        let near = self.alerts.iter().filter(|alert| {
            alert.kind != AlertKind::RoadClosed
                && alert.position.distance_to(camera.position) < within
        });
        let marker = |alert: &crate::alert::Alert| Marker {
            position: alert.position,
            kind: alert.kind,
        };
        near.take(12).map(marker).collect()
    }

    /// Keeps what the dash writes by itself up to date.
    fn tell_dash(&mut self, now_ms: u64, night: bool) {
        let guidance = self.navigator.guidance(now_ms);
        let Some(session) = &mut self.session else {
            return;
        };
        let options = &self.options;
        session.set_night(night);
        session.set_saved_places(self.places.home.is_some(), self.places.work.is_some());
        let street = guidance.road.map_or("", |road| road.name());
        session.set_street(if options.native_street { street } else { "" });
        session.set_limit(guidance.limit_kmh.filter(|_| options.native_limit));
        let turn = options
            .native_turns
            .zip(guidance.outlook)
            .and_then(|(layout, outlook)| {
                let next = outlook.next?;
                Some(turn_message(
                    layout,
                    turn_icon(next.maneuver.turn),
                    (next.distance_m / 10.0).round() as f32 * 10.0,
                    &next.maneuver.road,
                    (outlook.remaining_m / 100.0).round() as f32 * 100.0,
                    (outlook.remaining_s / 60.0) as u16,
                ))
            });
        session.set_guidance(turn);
    }

    fn hud(&self, now_ms: u64, guidance: &Guidance, estimated: bool) -> Hud {
        let lang = self.lang;
        let has_arrived = guidance.route == Some(RouteState::Arrived);
        let outlook = guidance.outlook.as_ref().filter(|_| !has_arrived);
        let turn = outlook.and_then(|outlook| {
            let next = outlook.next.as_ref()?;
            Some(TurnCard {
                turn: next.maneuver.turn,
                distance: short_distance(lang, next.distance_m),
                road: match &next.maneuver.exit {
                    Some(exit) => format!("{exit} · {}", next.maneuver.road),
                    None => next.maneuver.road.clone(),
                },
                then: outlook
                    .then
                    .as_ref()
                    .filter(|_| next.distance_m < THEN_WITHIN_M)
                    .map(|step| step.maneuver.turn),
            })
        });
        let alert = match (&guidance.section, guidance.alert) {
            (Some(section), _) => Some(AlertCard {
                kind: AlertKind::SectionEnd,
                distance: section
                    .remaining_m
                    .map_or(String::new(), |metres| short_distance(lang, metres)),
                limit_kmh: section.limit_kmh,
                average_kmh: Some(section.average_kmh.round() as u16),
            }),
            (None, Some(warning)) => Some(AlertCard {
                kind: warning.kind,
                distance: short_distance(lang, warning.distance_m),
                limit_kmh: warning.limit_kmh,
                average_kmh: None,
            }),
            (None, None) => None,
        };
        let arrival = outlook.map_or(String::new(), |outlook| {
            let distance = short_distance(lang, outlook.remaining_m);
            match self.local_time(now_ms, outlook.remaining_s) {
                Some(time) => format!("{time} · {distance}"),
                None => distance,
            }
        });
        let is_calculating = self
            .trip
            .as_ref()
            .is_some_and(|trip| trip.state == super::TripState::Calculating);
        let notice = if self.fix.is_none() {
            Some(lang.pick("Waiting for GPS", "Buscando GPS"))
        } else if has_arrived {
            Some(lang.pick("You have arrived", "Has llegado"))
        } else if self
            .trip
            .as_ref()
            .is_some_and(|trip| trip.state == super::TripState::Failed)
        {
            Some(lang.pick("No route", "Sin ruta"))
        } else if is_calculating || guidance.route == Some(RouteState::OffRoute) {
            Some(lang.pick("Finding the way", "Calculando ruta"))
        } else if estimated {
            Some(lang.pick("No GPS", "Sin GPS"))
        } else if now_ms < self.told_bare_ms + BARE_NOTICE_MS && self.told_bare_ms > 0 {
            Some(lang.pick("No limits or cameras here", "Aquí sin límites ni radares"))
        } else {
            None
        };
        Hud {
            turn: turn.filter(|_| self.options.native_turns.is_none()),
            alert,
            arrival,
            limit_kmh: guidance.limit_kmh,
            street: guidance
                .road
                .map_or(String::new(), |road| road.name().into()),
            speeding: guidance.speeding,
            notice: notice.map(Into::into),
        }
    }

    /// The time on the rider's watch `after_s` from now.
    fn local_time(&self, now_ms: u64, after_s: f64) -> Option<String> {
        let (_, offset_s) = self.clock?;
        let seconds = self.unix_s(now_ms)? + i64::from(offset_s) + after_s as i64;
        let minutes = seconds.div_euclid(60).rem_euclid(24 * 60);
        Some(format!("{}:{:02}", minutes / 60, minutes % 60))
    }
}

/// The dash's own numbers for its turn pictures.
fn turn_icon(turn: Turn) -> u8 {
    match turn {
        Turn::Arrive => 0,
        Turn::KeepLeft | Turn::SlightLeft => 6,
        Turn::KeepRight | Turn::SlightRight => 7,
        Turn::Depart | Turn::Straight | Turn::Merge => 8,
        Turn::ExitLeft => 10,
        Turn::ExitRight => 11,
        Turn::Ferry => 13,
        Turn::Roundabout { .. } => 14,
        Turn::SharpLeft => 32,
        Turn::SharpRight => 33,
        Turn::Left => 34,
        Turn::Right => 35,
        Turn::UTurnLeft => 36,
        Turn::UTurnRight => 37,
    }
}
