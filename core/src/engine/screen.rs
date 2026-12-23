//! Decides what the dash shows at this moment.

use super::{Appearance, Engine, sun};
use crate::alert::AlertKind;
use crate::draw::hud::{AlertCard, Hud, TurnCard};
use crate::draw::map::{Camera, MapView, Marker};
use crate::draw::trial::TrialCard;
use crate::lang::Lang;
use crate::link::{self, ListedTurn, turn_icon};
use crate::nav::{Guidance, RouteState, describe_maneuver, short_distance};
use crate::route::{Maneuver, Turn};

const ZOOM_STEP: f64 = 1.35;
/// Closer than this to a turn, the view moves in.
const NEAR_TURN_M: f64 = 250.0;
/// Further away, the turn after the next one only distracts.
const THEN_WITHIN_M: f64 = 500.0;
const BARE_NOTICE_MS: u64 = 8_000;
const ZOOM_NOTICE_MS: u64 = 1_500;
/// No real route has this number.
const TRIAL_ROUTE: u32 = u32::MAX;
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
    /// Since when the rider has been asking for more than there is.
    stuck_ms: Option<u64>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            steps: 0,
            metres_per_pixel: 1.6,
            last_ms: 0,
            stuck_ms: None,
        }
    }
}

impl View {
    pub fn zoom(&mut self, now_ms: u64, steps: i32) {
        let wanted = self.steps + steps;
        self.steps = wanted.clamp(-6, 3);
        self.stuck_ms = (wanted != self.steps).then_some(now_ms);
    }

    pub fn steps(&self) -> i32 {
        self.steps
    }

    fn is_stuck(&self, now_ms: u64) -> bool {
        self.stuck_ms
            .is_some_and(|since_ms| now_ms < since_ms + ZOOM_NOTICE_MS)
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
        self.tell_dash(now_ms);
        let night = self.is_night(now_ms);
        if let Some(trial) = self.trial.as_ref().filter(|trial| trial.is_on_dash(now_ms)) {
            let remaining_s = (trial.remaining_ms(now_ms) / 1000) as u32;
            let card = TrialCard {
                number: trial.number(),
                count: trial.count(),
                text: trial.text(),
                // Until then the picture stays the same, and so gets sharp.
                remaining_s: if remaining_s < 10 { remaining_s } else { 0 },
                grid: trial.setup(now_ms).grid,
                answers: if trial.is_question() {
                    self.lang.pick("+ yes   − no", "+ sí   − no")
                } else {
                    ""
                },
            };
            return Scene {
                map: None,
                hud: Hud::default(),
                night,
                target,
                trial: Some(card),
            };
        }

        let pose = self.pose(now_ms);
        let guidance = self.navigator.guidance(now_ms);
        let hud = self.hud(now_ms, &guidance, pose.is_some_and(|pose| pose.estimated));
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
    pub(super) fn tell_dash(&mut self, now_ms: u64) {
        let night = self.is_night(now_ms);
        let guidance = self.navigator.guidance(now_ms);
        let next = guidance.outlook.as_ref().and_then(|outlook| {
            let step = outlook.next.as_ref()?;
            Some(link::Guidance {
                icon: turn_icon(step.maneuver.turn),
                distance_m: step.distance_m,
                road: road_with_exit(self.lang, step.maneuver),
                remaining_m: outlook.remaining_m,
                remaining_min: (outlook.remaining_s / 60.0) as i32,
                arrival: self.local_time(now_ms, outlook.remaining_s),
                index: step.index,
            })
        });
        let Some(session) = &mut self.session else {
            return;
        };
        session.set_night(night);
        session.set_saved_places(self.places.home.is_some(), self.places.work.is_some());
        if let Some(trial) = self.trial.as_ref().filter(|trial| trial.is_on_dash(now_ms)) {
            let setup = trial.setup(now_ms);
            session.leaves_room = setup.panel;
            session.set_alert(setup.alert);
            session.set_street(setup.street);
            session.set_limit(setup.limit_kmh);
            session.set_turns(TRIAL_ROUTE, setup.turns);
            return session.guide(now_ms, setup.guidance.as_ref());
        }
        session.leaves_room = false;
        session.set_alert(None);
        session.set_street(guidance.road.map_or("", |road| road.name()));
        session.set_limit(guidance.limit_kmh);
        let route = self.navigator.route_number();
        if session.route() != Some(route) {
            let mut from_m = 0.0;
            let turns = self.navigator.maneuvers().iter().map(|maneuver| {
                let along_m = f64::from(maneuver.along_m);
                ListedTurn {
                    icon: turn_icon(maneuver.turn),
                    text: describe_maneuver(self.lang, maneuver),
                    leg_m: along_m - std::mem::replace(&mut from_m, along_m),
                }
            });
            session.set_turns(route, turns.collect());
        }
        session.guide(now_ms, next.as_ref());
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
                Some((hour, minute)) => format!("{hour}:{minute:02} · {distance}"),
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
        } else if self.view.is_stuck(now_ms) {
            Some(if self.view.steps() > 0 {
                lang.pick("Closest view", "Zoom máximo")
            } else {
                lang.pick("Widest view", "Zoom mínimo")
            })
        } else if estimated {
            Some(lang.pick("No GPS", "Sin GPS"))
        } else if now_ms < self.told_bare_ms + BARE_NOTICE_MS && self.told_bare_ms > 0 {
            Some(lang.pick("No limits or cameras here", "Aquí sin límites ni radares"))
        } else {
            None
        };
        Hud {
            turn,
            alert,
            arrival,
            speeding: guidance.speeding,
            notice: notice.map(Into::into),
            ..Hud::default()
        }
    }

    /// Hour and minute on the rider's watch `after_s` from now.
    fn local_time(&self, now_ms: u64, after_s: f64) -> Option<(u8, u8)> {
        let (_, offset_s) = self.clock?;
        let seconds = self.unix_s(now_ms)? + i64::from(offset_s) + after_s as i64;
        let minutes = seconds.div_euclid(60).rem_euclid(24 * 60);
        Some(((minutes / 60) as u8, (minutes % 60) as u8))
    }
}

/// The dash has no place of its own for the number of an exit.
fn road_with_exit(lang: Lang, maneuver: &Maneuver) -> String {
    let number = match (&maneuver.exit, maneuver.turn) {
        (Some(exit), _) => exit.clone(),
        (
            _,
            Turn::Roundabout {
                exit: Some(exit), ..
            },
        ) => exit.to_string(),
        _ => return maneuver.road.clone(),
    };
    let exit = lang.pick("Exit", "Salida");
    match maneuver.road.as_str() {
        "" => format!("{exit} {number}"),
        road => format!("{exit} {number} · {road}"),
    }
}
