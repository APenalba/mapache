//! Which of the alerts around matter to the rider, and what became of each.

use std::sync::Arc;

use super::KMH;
use super::line::Line;
use super::tracker::Course;
use crate::alert::{Alert, AlertKind};
use crate::geo::{World, bearing_difference};
use crate::options::{AlertSound, AlertTiming, Options};
use crate::route::Route;

/// An alert the rider is coming to.
#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    pub kind: AlertKind,
    pub limit_kmh: Option<u8>,
    pub position: World,
    pub distance_m: f64,
}

/// A stretch where the average speed is measured.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub limit_kmh: Option<u8>,
    pub average_kmh: f64,
    /// Until its end, when that is known.
    pub remaining_m: Option<f64>,
}

#[derive(Default)]
pub struct Warnings {
    pub(super) options: Options,
    alerts: Vec<Alert>,
    /// Alerts on the line ahead, as distances along it, ordered.
    on_line: Vec<(f64, usize)>,
    /// The line `on_line` was made for.
    line: Option<Arc<Line>>,
    ahead: Vec<Warning>,
    seen: Vec<Memory>,
    section: Option<Measured>,
    last_update_ms: Option<u64>,
    chime: bool,
}

/// Kept for a while after an alert is gone, because sources rename and repeat them.
struct Memory {
    kind: AlertKind,
    position: World,
    distance_m: f64,
    last_ahead_ms: u64,
    said: bool,
    chimed: bool,
}

struct Measured {
    limit_kmh: Option<u8>,
    travelled_m: f64,
    seconds: f64,
    end: Option<World>,
    remaining_m: Option<f64>,
    /// The closest it came to the end, to notice that the bike left the road before.
    nearest_m: f64,
}

/// Passed, or left on another road, this long ago: meeting it again is news.
const FORGET_MS: u64 = 60_000;
/// Reports of the same thing by several drivers.
const SAME_REPORT_M: f64 = 200.0;
const SAME_CAMERA_M: f64 = 60.0;
pub const LONGEST_SECTION_M: f64 = 30_000.0;

impl Warnings {
    /// Replaces all the alerts known. What was already said is remembered.
    pub fn set_alerts(&mut self, alerts: &[Alert]) {
        self.alerts = alerts.to_vec();
        self.line = None;
    }

    pub fn update(&mut self, now_ms: u64, course: &Course, speed_mps: f64, limit_kmh: Option<u8>) {
        if self
            .line
            .as_ref()
            .is_none_or(|l| !Arc::ptr_eq(l, &course.line))
        {
            self.place(course);
        }
        let position = course.line.at(course.along_m);
        let mut coming = self.coming(course);
        coming.sort_by(|a, b| a.distance_m.total_cmp(&b.distance_m));
        self.ahead.clear();
        let timing = match self.options.alert_timing {
            AlertTiming::Early => 1.5,
            AlertTiming::Normal => 1.0,
            AlertTiming::Late => 0.7,
        };
        let beep_over = self.options.beep_over_kmh.map(f64::from);
        let beep_over = beep_over.filter(|_| self.options.alert_sound != AlertSound::Silent);
        let is_too_fast =
            |limit: u8| beep_over.is_some_and(|over| speed_mps * KMH > f64::from(limit) + over);
        for warning in coming {
            let near = |distance: f64| warning.distance_m < distance;
            let known = self
                .seen
                .iter()
                .position(|m| is_same(m.kind, m.position, warning.kind, warning.position));
            // Slowing down must not hide it again, but a route may also come back here much later.
            let slack = if known.is_some() { 2.0 } else { 1.0 };
            if !near(slack * timing * reach(warning.kind, speed_mps)) {
                continue;
            }
            let index = known.unwrap_or_else(|| {
                self.seen.push(Memory {
                    kind: warning.kind,
                    position: warning.position,
                    distance_m: f64::INFINITY,
                    last_ahead_ms: now_ms,
                    said: false,
                    chimed: false,
                });
                self.seen.len() - 1
            });
            let repeated = self
                .ahead
                .iter()
                .any(|a| is_same(a.kind, a.position, warning.kind, warning.position));
            if repeated {
                continue;
            }
            let memory = &mut self.seen[index];
            memory.last_ahead_ms = now_ms;
            memory.distance_m = warning.distance_m;
            memory.position = warning.position;
            let limit = warning.limit_kmh.or(limit_kmh);
            if is_speed_camera(warning.kind)
                && !memory.chimed
                && near((speed_mps * 8.0).max(80.0))
                && limit.is_some_and(is_too_fast)
            {
                memory.chimed = true;
                self.chime = true;
            }
            self.ahead.push(warning);
        }

        let passed = |m: &Memory, kind| {
            m.kind == kind
                && m.last_ahead_ms < now_ms
                && m.last_ahead_ms == self.last_update_ms.unwrap_or(now_ms)
                && m.distance_m < speed_mps * 1.5 + 20.0
        };
        if let Some(start) = self
            .seen
            .iter()
            .find(|m| passed(m, AlertKind::SectionStart))
        {
            self.section = Some(self.enter_section(start.position, position, course));
        } else if self.seen.iter().any(|m| passed(m, AlertKind::SectionEnd)) {
            self.section = None;
        }
        let seconds = now_ms.saturating_sub(self.last_update_ms.unwrap_or(now_ms)) as f64 / 1000.0;
        self.measure_section(position, speed_mps, seconds, course);
        self.last_update_ms = Some(now_ms);
        self.seen
            .retain(|m| now_ms.saturating_sub(m.last_ahead_ms) < FORGET_MS);
    }

    /// What to show, the nearest first.
    pub fn ahead(&self) -> &[Warning] {
        &self.ahead
    }

    pub fn section(&self) -> Option<Section> {
        self.section.as_ref().map(|s| Section {
            limit_kmh: s.limit_kmh,
            average_kmh: s.travelled_m / s.seconds.max(0.1) * KMH,
            remaining_m: s.remaining_m,
        })
    }

    /// True once when a sound should warn.
    pub fn take_chime(&mut self) -> bool {
        std::mem::take(&mut self.chime)
    }

    /// The next one to speak of. Say so with [`Warnings::said`].
    pub(super) fn unsaid(&self, speed_mps: f64) -> Option<&Warning> {
        self.ahead.iter().find(|warning| {
            // The section on the dash already tells about its end.
            warning.kind != AlertKind::SectionEnd
                && warning.distance_m > (speed_mps * 3.0).max(30.0)
                && self
                    .seen
                    .iter()
                    .any(|m| !m.said && is_same(m.kind, m.position, warning.kind, warning.position))
        })
    }

    /// A tone instead of words for the next one.
    pub(super) fn sound_unsaid(&mut self, speed_mps: f64) {
        if let Some(warning) = self.unsaid(speed_mps).cloned() {
            self.said(&warning);
            self.chime = true;
        }
    }

    pub(super) fn said(&mut self, warning: &Warning) {
        for memory in &mut self.seen {
            if is_same(memory.kind, memory.position, warning.kind, warning.position) {
                memory.said = true;
            }
        }
    }

    fn place(&mut self, course: &Course) {
        self.on_line = on_line(&course.line, &self.alerts);
        self.line = Some(course.line.clone());
    }

    fn coming(&self, course: &Course) -> Vec<Warning> {
        const HORIZON_M: f64 = 3000.0;
        let warning = |index: usize, distance_m| {
            let alert = &self.alerts[index];
            Warning {
                kind: alert.kind,
                limit_kmh: alert.limit_kmh.filter(|&limit| limit > 0),
                position: alert.position,
                distance_m,
            }
        };
        let first = self
            .on_line
            .partition_point(|(along, _)| *along < course.along_m);
        let mut coming: Vec<Warning> = self.on_line[first..]
            .iter()
            .map(|&(along, index)| (along - course.along_m, index))
            .take_while(|(distance, _)| *distance < HORIZON_M)
            .map(|(distance, index)| warning(index, distance))
            .collect();
        if course.is_route {
            return coming;
        }
        // Past the known road, whatever lies roughly straight on may be on it. The farther away,
        // the less certain, so the corridor opens slowly.
        let end = course.line.length_m();
        let origin = course.line.at(end);
        let bearing = course.line.bearing_at(end);
        let (sin, cos) = bearing.to_radians().sin_cos();
        for (index, alert) in self.alerts.iter().enumerate() {
            let (east, south) = alert.position.offset_from(origin);
            let forward = east * sin - south * cos;
            let aside = (east * cos + south * sin).abs();
            let known = |m: &Memory| is_same(m.kind, m.position, alert.kind, alert.position);
            // Once shown it stays through small changes of course.
            let slack = if self.seen.iter().any(known) {
                2.0
            } else {
                1.0
            };
            let fits = match alert.heading_deg.map(f64::from) {
                Some(heading) => {
                    bearing_difference(heading, bearing) < 40.0
                        && aside < slack * (15.0 + 0.08 * forward)
                }
                None => aside < slack * (12.0 + 0.05 * forward),
            };
            let on_line = self.on_line.iter().any(|&(_, placed)| placed == index);
            if fits && forward > 0.0 && !on_line {
                coming.push(warning(index, end - course.along_m + forward));
            }
        }
        coming
    }

    fn enter_section(&self, start: World, position: World, course: &Course) -> Measured {
        let started = self
            .alerts
            .iter()
            .find(|a| a.kind == AlertKind::SectionStart && a.position == start);
        let limit_kmh = started.and_then(|a| a.limit_kmh);
        let ends = || {
            self.alerts
                .iter()
                .enumerate()
                .filter(|(_, a)| a.kind == AlertKind::SectionEnd)
        };
        let on_route = self
            .on_line
            .iter()
            .filter(|(along, _)| course.is_route && *along > course.along_m)
            .map(|&(_, index)| &self.alerts[index])
            .find(|a| a.kind == AlertKind::SectionEnd);
        let bearing = course.line.bearing_at(course.along_m);
        // The id of an end is that of its start plus one.
        let own = || {
            let id = started?.id + 1;
            ends().map(|(_, a)| a).find(|a| a.id == id)
        };
        let end = on_route.or_else(own).map(|a| a.position).or_else(|| {
            ends()
                .map(|(_, a)| a)
                .filter(|a| {
                    bearing_difference(position.bearing_to(a.position), bearing) < 60.0
                        && a.heading_deg
                            .is_none_or(|h| bearing_difference(f64::from(h), bearing) < 90.0)
                })
                .map(|a| (a.position, position.distance_to(a.position)))
                .filter(|(_, distance)| (200.0..LONGEST_SECTION_M).contains(distance))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(end, _)| end)
        });
        Measured {
            limit_kmh,
            travelled_m: 0.0,
            seconds: 0.0,
            end,
            remaining_m: None,
            nearest_m: f64::INFINITY,
        }
    }

    fn measure_section(&mut self, position: World, speed_mps: f64, seconds: f64, course: &Course) {
        let Some(section) = &mut self.section else {
            return;
        };
        section.travelled_m += speed_mps * seconds;
        section.seconds += seconds;
        let mut left = section.travelled_m > LONGEST_SECTION_M;
        if let Some(end) = section.end {
            let straight = position.distance_to(end);
            let along = self
                .on_line
                .iter()
                .find(|&&(along, index)| {
                    along >= course.along_m && self.alerts[index].position == end
                })
                .map(|(along, _)| along - course.along_m);
            section.remaining_m = Some(along.unwrap_or(straight));
            section.nearest_m = section.nearest_m.min(straight);
            left |= along.is_none() && straight > section.nearest_m + 400.0;
        }
        if left {
            self.section = None;
        }
    }
}

/// The alerts a rider of the whole route passes, in order and each once, with their distance from
/// its start.
pub fn alerts_on_route<'a>(route: &Route, alerts: &'a [Alert]) -> Vec<(f64, &'a Alert)> {
    let line = Line::from_route(route);
    let placed = line.map_or(vec![], |line| on_line(&line, alerts));
    let mut found: Vec<(f64, &Alert)> = Vec::with_capacity(placed.len());
    for (along, index) in placed {
        let alert = &alerts[index];
        let is_known = |(_, known): &(f64, &Alert)| {
            is_same(known.kind, known.position, alert.kind, alert.position)
        };
        if !found.iter().any(is_known) {
            found.push((along, alert));
        }
    }
    found
}

/// Alerts on a line that concern who rides it, as distances along it and indices, ordered.
fn on_line(line: &Line, alerts: &[Alert]) -> Vec<(f64, usize)> {
    let mut found = vec![];
    for (index, alert) in alerts.iter().enumerate() {
        let heading = alert.heading_deg.map(f64::from).filter(|h| h.is_finite());
        // Without a heading, only the position tells it from one on a side street.
        let aside = match (heading, is_fixed(alert.kind)) {
            (Some(_), false) => 35.0,
            (Some(_), true) => 30.0,
            (None, _) => 18.0,
        };
        let passes = line.passes(alert.position, heading, aside);
        found.extend(passes.into_iter().map(|along| (along, index)));
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

fn is_same(kind: AlertKind, position: World, other: AlertKind, there: World) -> bool {
    let reach = if is_fixed(kind) {
        SAME_CAMERA_M
    } else {
        SAME_REPORT_M
    };
    kind == other && position.distance_to(there) < reach
}

fn is_fixed(kind: AlertKind) -> bool {
    matches!(
        kind,
        AlertKind::SpeedCamera
            | AlertKind::RedLightCamera
            | AlertKind::SectionStart
            | AlertKind::SectionEnd
    )
}

pub(super) fn is_speed_camera(kind: AlertKind) -> bool {
    matches!(
        kind,
        AlertKind::SpeedCamera | AlertKind::MobileCamera | AlertKind::SectionStart
    )
}

/// How far ahead an alert starts to matter.
fn reach(kind: AlertKind, speed_mps: f64) -> f64 {
    let (seconds, least, most) = match kind {
        AlertKind::Police if speed_mps > 22.0 => return 1000.0,
        AlertKind::Police => (25.0, 400.0, 700.0),
        AlertKind::Jam | AlertKind::RoadClosed | AlertKind::Accident => (30.0, 400.0, 1500.0),
        _ => (18.0, 300.0, 900.0),
    };
    (speed_mps * seconds).clamp(least, most)
}
