//! Which road the bike is on when there is no route to say it.

use super::line::Line;
use super::progress::Seen;
use crate::geo::{World, bearing_difference};
use crate::map::{Cell, Road, RoadClass, SpeedLimit};

/// A straight piece of a road of the map.
#[derive(Clone, Copy, Debug)]
pub struct RoadSegment<'a> {
    pub road: &'a Road,
    /// The same for all the pieces of one road.
    pub id: u64,
    pub from: World,
    pub to: World,
}

/// The pieces of road within `reach_m` of a position.
pub fn roads_near<'a>(
    cells: impl IntoIterator<Item = &'a Cell>,
    position: World,
    reach_m: f64,
) -> Vec<RoadSegment<'a>> {
    let mut found = Vec::new();
    for cell in cells {
        let cell_id = (u64::from(cell.id.x) << 40) ^ (u64::from(cell.id.y) << 20);
        for (index, road) in cell.roads.iter().enumerate() {
            let segments = cell.line(road).windows(2).map(|ends| RoadSegment {
                road,
                id: cell_id ^ index as u64,
                from: ends[0],
                to: ends[1],
            });
            found.extend(segments.filter(|s| distance(s, position) < reach_m));
        }
    }
    found
}

/// What to call it: its name, or else its number.
fn name(road: &Road) -> &str {
    let name = road.name.as_ref().or(road.reference.as_ref());
    name.map_or("", |name| name)
}

/// The name of the road that passes by a place with about this bearing, either way.
pub fn road_name<'a>(roads: &[RoadSegment<'a>], place: World, bearing: f64) -> &'a str {
    let runs_along = |segment: &&RoadSegment| {
        let turned = bearing_difference(segment.from.bearing_to(segment.to), bearing);
        turned.min(180.0 - turned) < 30.0
    };
    let along = roads.iter().filter(runs_along);
    let nearest = along.min_by(|a, b| distance(a, place).total_cmp(&distance(b, place)));
    nearest.map_or("", |segment| name(segment.road))
}

/// The road the bike is on.
#[derive(Clone, Debug)]
pub struct MatchedRoad {
    pub road: Road,
    id: u64,
    /// Ridden in the direction of its points.
    forward: bool,
}

impl MatchedRoad {
    pub fn limit(&self) -> Option<SpeedLimit> {
        self.road.limits[usize::from(!self.forward)]
    }

    pub fn name(&self) -> &str {
        name(&self.road)
    }

    fn continues_in(&self, other: &Road) -> bool {
        self.road.name == other.name
            && self.road.reference == other.reference
            && (self.road.name.is_some() || self.road.reference.is_some())
    }
}

/// Evidence needed to believe that the bike changed to a road that does not touch the last one.
const APART: f64 = 14.0;
const TOUCHING: f64 = 1.5;
/// How much better another road must be to take the place of the current one.
const LEAD: f64 = 1.0;
const LEAD_SAME_NAME: f64 = 0.2;
const REACH_M: f64 = 40.0;
/// Fixes that follow each other share most of their error, so each counts only in part.
const NEW_PER_FIX: f64 = 0.7;

#[derive(Default)]
pub(super) struct RoadMatcher {
    /// Accumulated misfit of each road nearby, zero for the best.
    misfit: Vec<(u64, f64)>,
    current: Option<MatchedRoad>,
    misses: u32,
}

/// A segment in the direction it is ridden.
#[derive(Clone, Copy)]
struct Ridden {
    road: u64,
    from: World,
    to: World,
}

impl Ridden {
    fn bearing(self) -> f64 {
        self.from.bearing_to(self.to)
    }
}

impl RoadMatcher {
    pub fn current(&self) -> Option<&MatchedRoad> {
        self.current.as_ref()
    }

    pub fn on_fix(&mut self, seen: &Seen, segments: &[RoadSegment]) {
        // Standing at a crossing, the noise alone would walk through the streets around.
        if seen.course.is_none() && self.current.is_some() {
            return;
        }
        let close: Vec<_> = segments
            .iter()
            .copied()
            .filter(|s| distance(s, seen.position) < REACH_M)
            .collect();
        let mut nearby: Vec<(u64, f64)> = Vec::new();
        for segment in &close {
            let Some(misfit) = misfit(segment, seen) else {
                continue;
            };
            match nearby.iter_mut().find(|(road, _)| *road == segment.id) {
                Some((_, best)) => *best = best.min(misfit),
                None => nearby.push((segment.id, misfit)),
            }
        }
        for (road, misfit) in &mut nearby {
            let come_from = self
                .misfit
                .iter()
                .map(|&(before, misfit)| misfit + change_cost(before, *road, &close))
                .min_by(f64::total_cmp);
            *misfit = *misfit * NEW_PER_FIX + come_from.unwrap_or(0.0);
        }
        let Some(&(best, least)) = nearby.iter().min_by(|a, b| a.1.total_cmp(&b.1)) else {
            self.misses += 1;
            if self.misses >= 3 {
                *self = Self::default();
            }
            return;
        };
        self.misses = 0;
        for (_, misfit) in &mut nearby {
            *misfit -= least;
        }
        self.misfit = nearby;
        let Some(road) = segments.iter().find(|s| s.id == best).map(|s| s.road) else {
            return;
        };
        let stays = self.current.as_ref().is_some_and(|current| {
            let lead = if current.continues_in(road) {
                LEAD_SAME_NAME
            } else {
                LEAD
            };
            self.misfit
                .iter()
                .any(|&(id, misfit)| id == current.id && misfit < lead)
        });
        if !stays {
            self.current = Some(MatchedRoad {
                road: road.clone(),
                id: best,
                forward: true,
            });
        }
        if let (Some(current), Some(course)) = (&mut self.current, seen.course) {
            let closest = segments
                .iter()
                .filter(|s| s.id == current.id && s.from != s.to)
                .min_by(|a, b| distance(a, seen.position).total_cmp(&distance(b, seen.position)));
            if let Some(segment) = closest {
                let bearing = segment.from.bearing_to(segment.to);
                current.forward =
                    current.road.oneway || bearing_difference(bearing, course) <= 90.0;
            }
        }
    }

    /// Whether the current road is not the one at `position`, which another road of the map fits,
    /// but runs beside it.
    pub fn is_beside(&self, position: World, bearing: f64, segments: &[RoadSegment]) -> bool {
        let Some(current) = self.current.as_ref().filter(|road| road.road.oneway) else {
            return false;
        };
        let nearest = |is_current: bool| {
            segments
                .iter()
                .filter(|s| (s.id == current.id) == is_current)
                .filter(|s| {
                    ridden(s, bearing)
                        .is_some_and(|r| bearing_difference(r.bearing(), bearing) < 40.0)
                })
                .map(|s| distance(s, position))
                .fold(f64::INFINITY, f64::min)
        };
        nearest(true) > 12.0 && nearest(false) < 8.0
    }

    /// The current road from the bike on, as far as the segments go, with a little behind it.
    /// At a fork it follows the road, then whatever goes straightest.
    pub fn ahead(&self, position: World, heading: f64, segments: &[RoadSegment]) -> Option<Line> {
        const MAX_SEGMENTS: usize = 200;
        let road = self.current.as_ref()?.id;
        let start = segments
            .iter()
            .filter(|s| s.id == road)
            .filter_map(|s| {
                let ridden = ridden(s, heading)?;
                (bearing_difference(ridden.bearing(), heading) < 60.0)
                    .then_some((ridden, distance(s, position)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(ridden, _)| ridden)?;

        let mut points = vec![start.from, start.to];
        let mut last = start;
        while points.len() < MAX_SEGMENTS
            && let Some(next) = next_segment(last, segments, true)
            && !points.contains(&next.to)
        {
            points.push(next.to);
            last = next;
        }
        if let Some(before) = next_segment(start, segments, false) {
            points.insert(0, before.from);
        }
        Line::new(&points)
    }
}

/// The segment that goes on best from the end of `current`, or from its start when looking behind.
fn next_segment(current: Ridden, segments: &[RoadSegment], ahead: bool) -> Option<Ridden> {
    let joint = if ahead { current.to } else { current.from };
    segments
        .iter()
        .filter_map(|s| {
            let as_drawn = Ridden {
                road: s.id,
                from: s.from,
                to: s.to,
            };
            let reversed = Ridden {
                from: s.to,
                to: s.from,
                ..as_drawn
            };
            let next = [as_drawn, reversed]
                .into_iter()
                .take(if s.road.oneway { 1 } else { 2 })
                .find(|r| joined(joint, if ahead { r.from } else { r.to }))?;
            let turn = bearing_difference(next.bearing(), current.bearing());
            let other = if next.road == current.road { 0.0 } else { 40.0 };
            (turn + other < 110.0).then_some((next, turn + other))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(next, _)| next)
}

fn ridden(segment: &RoadSegment, heading: f64) -> Option<Ridden> {
    if segment.from == segment.to {
        return None;
    }
    let along = Ridden {
        road: segment.id,
        from: segment.from,
        to: segment.to,
    };
    let backwards = bearing_difference(along.bearing(), heading) > 90.0;
    Some(if backwards && !segment.road.oneway {
        Ridden {
            from: segment.to,
            to: segment.from,
            ..along
        }
    } else {
        along
    })
}

fn distance(segment: &RoadSegment, position: World) -> f64 {
    let (east, south) = segment.to.offset_from(segment.from);
    let (x, y) = position.offset_from(segment.from);
    let length = east * east + south * south;
    let share = if length > 0.0 {
        ((x * east + y * south) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x - share * east).hypot(y - share * south)
}

fn misfit(segment: &RoadSegment, seen: &Seen) -> Option<f64> {
    let gap = distance(segment, seen.position);
    let turned = match seen.course_with_sigma() {
        Some((course, sigma)) => {
            bearing_difference(ridden(segment, course)?.bearing(), course) / sigma
        }
        None => 0.0,
    };
    // Car parks and yards run beside the streets they belong to.
    let unlikely = if segment.road.class == RoadClass::Service {
        2.0
    } else {
        0.0
    };
    Some((gap / seen.sigma_m).powi(2) + turned.powi(2).min(30.0) + unlikely)
}

/// Neighbouring cells may round a shared point differently, by less than 2 m.
fn joined(a: World, b: World) -> bool {
    a.x.abs_diff(b.x) < 250 && a.y.abs_diff(b.y) < 250
}

fn change_cost(from: u64, to: u64, segments: &[RoadSegment]) -> f64 {
    if from == to {
        return 0.0;
    }
    let ends = |road| {
        segments
            .iter()
            .filter(move |s| s.id == road)
            .flat_map(|s| [s.from, s.to])
    };
    let touch = ends(from).any(|a| ends(to).any(|b| joined(a, b)));
    if touch { TOUCHING } else { APART }
}
