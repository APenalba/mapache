//! Decides what the dash shows at this moment.

use super::{Appearance, Engine, sun};
use crate::alert::{Alert, AlertKind};
use crate::draw::hud::{AlertCard, Hud};
use crate::draw::map::{Camera, MapView, Marker, NextTurn, RouteView};
use crate::geo::{World, bearing_difference};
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
const MOST_MARKERS: usize = 12;
/// The way after the next turn matters this far, or a little past the turn that follows it.
const FAR_AFTER_M: f32 = 300.0;
const PAST_FOLLOWING_M: f32 = 30.0;
/// Room for the arrow to stand clear of the corner.
const ARROW_AFTER_PX: f64 = 10.0;
/// With a route to follow, small streets go beyond the second scale and come back at the first.
const SMALL_STREETS: (f64, f64) = (2.2, 2.5);
const STOPPED_MPS: f64 = 0.5;

/// Everything a picture needs, so that drawing it holds up nothing else.
pub struct Scene {
    pub map: Option<MapView>,
    pub hud: Hud,
    pub night: bool,
    /// Bytes the picture may have.
    pub target: usize,
}

pub struct View {
    /// Steps the rider moved in (positive) or out from the automatic scale.
    steps: i32,
    metres_per_pixel: f64,
    last_ms: u64,
    /// Since when the rider has been asking for more than there is.
    stuck_ms: Option<u64>,
    last_camera: Option<Camera>,
    hides_streets: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            steps: 0,
            metres_per_pixel: 1.6,
            last_ms: 0,
            stuck_ms: None,
            last_camera: None,
            hides_streets: false,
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

    fn shows_small_streets(&mut self, metres_per_pixel: f64) -> bool {
        let (back, gone) = SMALL_STREETS;
        self.hides_streets = metres_per_pixel > if self.hides_streets { back } else { gone };
        !self.hides_streets
    }

    fn camera(&mut self, camera: Camera, stopped: bool) -> Camera {
        let stable = self.last_camera.is_some_and(|last| {
            stopped
                && last.position.distance_to(camera.position) / last.metres_per_pixel <= 1.0
                && (last.metres_per_pixel - camera.metres_per_pixel).abs() / last.metres_per_pixel
                    <= 0.01
                && bearing_difference(last.heading_deg, camera.heading_deg) <= 1.0
        });
        if stable {
            self.last_camera.unwrap_or(camera)
        } else {
            self.last_camera = Some(camera);
            camera
        }
    }
}

impl Engine {
    pub(super) fn scene(&mut self, now_ms: u64, target: usize) -> Scene {
        self.tell_dash(now_ms);
        let night = self.is_night(now_ms);
        let pose = self.pose(now_ms);
        let guidance = self.navigator.guidance(now_ms);
        let hud = self.hud(now_ms, &guidance, pose.is_some_and(|pose| pose.estimated));
        let next = guidance
            .outlook
            .as_ref()
            .and_then(|outlook| outlook.next.as_ref());
        let turn_m = next.map(|next| next.distance_m);
        let turn = next.filter(|next| next.maneuver.turn != Turn::Arrive);
        let turn = turn.map(|next| {
            let start_m = next.maneuver.along_m;
            let end_m = next.end_m as f32;
            let following = self.navigator.maneuvers().get(next.index + 1);
            let following_m = following.map_or(f32::INFINITY, |turn| turn.along_m);
            (start_m, end_m, following_m)
        });
        let card = guidance.alert.map(|alert| (alert.kind, alert.position));
        let map = pose.map(|pose| {
            let metres_per_pixel = self.view.scale(now_ms, pose.speed_mps, turn_m);
            let camera = self.view.camera(
                Camera {
                    position: pose.position,
                    heading_deg: pose.heading_deg,
                    metres_per_pixel,
                },
                pose.speed_mps < STOPPED_MPS,
            );
            let route = self.trip.as_ref().and_then(|trip| trip.route());
            // Drawn from the bike, or from where it is easiest to come back to.
            let from_m = pose
                .along_m
                .or_else(|| self.navigator.route_from(now_ms, pose.position))
                .unwrap_or(0.0);
            MapView {
                camera,
                cells: self.atlas.cells(&camera.cells()),
                small_streets: self.view.shows_small_streets(metres_per_pixel) || route.is_none(),
                route: route.map(|route| RouteView {
                    route: route.clone(),
                    passed_m: from_m as f32,
                    turn: turn.map(|(start_m, end_m, following_m)| NextTurn {
                        made_m: end_m.max(start_m + (ARROW_AFTER_PX * metres_per_pixel) as f32),
                        far_from_m: (end_m + FAR_AFTER_M).min(following_m + PAST_FOLLOWING_M),
                    }),
                }),
                markers: self.markers(&camera, card),
                estimated: pose.estimated,
            }
        });
        Scene {
            map,
            hud,
            night,
            target,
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

    /// What can be seen of the alerts: the one of the card first, then the nearest.
    fn markers(&self, camera: &Camera, card: Option<(AlertKind, World)>) -> Vec<Marker> {
        let is_card = |alert: &Alert| {
            card.is_some_and(|(kind, position)| alert.kind == kind && alert.position == position)
        };
        let mut seen: Vec<_> = self
            .alerts
            .iter()
            // Most closed roads are beside the way. The one on it has a card.
            .filter(|alert| alert.kind != AlertKind::RoadClosed || is_card(alert))
            .filter(|alert| camera.shows(alert.position))
            .map(|alert| {
                let distance_m = alert.position.distance_to(camera.position);
                (if is_card(alert) { 0.0 } else { distance_m }, alert)
            })
            .collect();
        seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        let marker = |(_, alert): (f64, &Alert)| Marker {
            position: alert.position,
            kind: alert.kind,
        };
        seen.into_iter().take(MOST_MARKERS).map(marker).collect()
    }

    /// Keeps what the dash writes by itself up to date.
    pub(super) fn tell_dash(&mut self, now_ms: u64) {
        let night = self.is_night(now_ms);
        let limit_kmh = self.shown_limit(now_ms);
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
        session.set_units(self.options.units);
        session.set_night(night);
        session.set_has_position(self.fix.is_some());
        session.set_saved_places(self.places.home.is_some(), self.places.work.is_some());
        session.set_street(guidance.road.map_or("", |road| road.name()));
        session.set_limit(limit_kmh);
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
        let then = outlook.and_then(|outlook| {
            let next = outlook.next.as_ref()?;
            let then = outlook.then.as_ref()?;
            (next.distance_m < THEN_WITHIN_M)
                .then_some((lang.pick("Then", "Luego"), then.maneuver.turn))
        });
        let alert = match (&guidance.section, guidance.alert) {
            (Some(section), _) => Some(AlertCard {
                kind: AlertKind::SectionEnd,
                distance: section.remaining_m.map_or(String::new(), |metres| {
                    short_distance(lang, self.options.units, metres)
                }),
                limit_kmh: section.limit_kmh,
                average_kmh: Some(section.average_kmh.round() as u16),
            }),
            (None, Some(warning)) => Some(AlertCard {
                kind: warning.kind,
                distance: short_distance(lang, self.options.units, warning.distance_m),
                limit_kmh: warning.limit_kmh,
                average_kmh: None,
            }),
            (None, None) => None,
        };
        let is_calculating = self
            .trip
            .as_ref()
            .is_some_and(|trip| trip.state == super::TripState::Calculating);
        let notice = if self.fix.is_none() {
            Some(lang.pick("Waiting for GPS", "Buscando GPS"))
        } else if has_arrived {
            Some(lang.pick("You have arrived", "Has llegado"))
        } else if guidance.route == Some(RouteState::WrongWay) {
            Some(lang.pick("Turn round when you can", "Da la vuelta cuando puedas"))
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
            then,
            alert,
            speeding: guidance.speeding,
            notice: notice.map(Into::into),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::LatLon;

    #[test]
    fn a_stopped_camera_ignores_small_position_scale_and_heading_noise() {
        let origin = LatLon::new(0.0, 0.0).to_world();
        let mut view = View::default();
        let first = Camera {
            position: origin,
            heading_deg: 90.0,
            metres_per_pixel: 2.0,
        };
        let shown = view.camera(first, true);
        assert_eq!(shown.position, first.position);
        assert_eq!(shown.heading_deg, first.heading_deg);
        assert_eq!(shown.metres_per_pixel, first.metres_per_pixel);

        let noisy = Camera {
            position: origin.moved_by(1.0, 0.0),
            heading_deg: 90.8,
            metres_per_pixel: 2.01,
        };
        let shown = view.camera(noisy, true);
        assert_eq!(shown.position, first.position);
        assert_eq!(shown.heading_deg, first.heading_deg);
        assert_eq!(shown.metres_per_pixel, first.metres_per_pixel);
        let moving = view.camera(noisy, false);
        assert_eq!(moving.position, noisy.position);
        assert_eq!(moving.heading_deg, noisy.heading_deg);
        assert_eq!(moving.metres_per_pixel, noisy.metres_per_pixel);
    }
}
