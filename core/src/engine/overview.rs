use std::sync::Arc;

use crate::alert::{Alert, AlertKind};
use crate::geo::World;
use crate::map::shape;
use crate::nav::{LONGEST_SECTION_M, alerts_on_route};
use crate::route::{Route, Traffic};

/// Points of one route. More would only slow the phone's map down.
const MOST_POINTS: usize = 2000;

/// What the map on the phone shows of the trip. The engine only gathers it: the rest is slower and
/// must not keep the dash waiting.
#[derive(Default)]
pub struct Overview {
    pub routes: Vec<Arc<Route>>,
    pub chosen: usize,
    pub alerts: Vec<Alert>,
}

pub struct RouteLine {
    pub points: Vec<World>,
    pub traffic: Vec<(Traffic, Vec<World>)>,
    /// Where it is farthest from the others: the place for its label.
    pub apart: Option<World>,
}

#[derive(Default)]
pub struct Signs {
    /// The chosen route's alerts, or those around the rider without one.
    pub alerts: Vec<Alert>,
    /// Where the average speed is measured.
    pub sections: Vec<Vec<World>>,
}

impl Overview {
    pub fn lines(&self) -> Vec<RouteLine> {
        let outlines: Vec<Route> = self.routes.iter().map(|route| outline(route)).collect();
        let line = |(index, route): (usize, &Route)| RouteLine {
            points: route.points.clone(),
            traffic: route
                .traffic
                .iter()
                .map(|span| (span.level, route.stretch(span.from_m, span.to_m)))
                .collect(),
            apart: apart(&outlines, index),
        };
        outlines.iter().enumerate().map(line).collect()
    }

    pub fn signs(&self) -> Signs {
        let is_sign = |alert: &Alert| alert.kind != AlertKind::SectionEnd;
        let Some(route) = self.routes.get(self.chosen) else {
            return Signs {
                alerts: self.alerts.iter().filter(|a| is_sign(a)).cloned().collect(),
                sections: vec![],
            };
        };
        let route = outline(route);
        let passed = alerts_on_route(&route, &self.alerts);
        let starts = passed.iter().enumerate();
        let starts = starts.filter(|(_, (_, alert))| alert.kind == AlertKind::SectionStart);
        let sections = starts.filter_map(|(index, (start, _))| {
            let mut later = passed[index..].iter();
            let (end, _) = later.find(|(_, alert)| alert.kind == AlertKind::SectionEnd)?;
            (end - start < LONGEST_SECTION_M).then(|| route.stretch(*start as f32, *end as f32))
        });
        Signs {
            sections: sections.collect(),
            alerts: passed
                .iter()
                .filter(|(_, alert)| is_sign(alert))
                .map(|(_, alert)| (*alert).clone())
                .collect(),
        }
    }
}

/// The route with fewer points. Distances along it stay those of the real one.
fn outline(route: &Route) -> Route {
    let Some(start) = route.points.first() else {
        return Route::default();
    };
    let line: Vec<_> = (route.points.iter())
        .map(|point| [point.x, point.y].map(|v| (v ^ (1 << 31)) as i32))
        .collect();
    let mut tolerance = 3.0 / start.metres_per_unit();
    let mut kept = shape::outline(&line, tolerance, |_| false);
    while kept.len() > MOST_POINTS {
        tolerance *= 2.0;
        kept = shape::outline(&line, tolerance, |_| false);
    }
    Route {
        points: kept.iter().map(|&i| route.points[i]).collect(),
        along_m: kept.iter().map(|&i| route.along_m[i]).collect(),
        traffic: route.traffic.clone(),
        ..Route::default()
    }
}

fn apart(routes: &[Route], index: usize) -> Option<World> {
    const SAMPLES: usize = 32;
    let samples = |route: &Route| -> Vec<World> {
        let step_m = route.length_m() / SAMPLES as f32;
        let along = (1..SAMPLES).map(|i| step_m * i as f32);
        along.filter_map(|along_m| route.at(along_m)).collect()
    };
    let others = routes.iter().enumerate().filter(|(i, _)| *i != index);
    let others: Vec<World> = others.flat_map(|(_, route)| samples(route)).collect();
    let distance = |point: &World| {
        let all = others.iter().map(|other| point.distance_to(*other));
        all.fold(f64::INFINITY, f64::min)
    };
    let own = samples(routes.get(index)?).into_iter();
    own.max_by(|a, b| distance(a).total_cmp(&distance(b)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::LatLon;

    /// A route through places in metres east and south of the start, with a point every 10 m.
    fn route(corners: &[(f64, f64)]) -> Route {
        let origin = LatLon::new(49.6, 0.13).to_world();
        let mut points = vec![origin.moved_by(corners[0].0, corners[0].1)];
        for pair in corners.windows(2) {
            let (east, south) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
            let steps = (east.hypot(south) / 10.0) as usize;
            points.extend((1..=steps).map(|i| {
                let part = i as f64 / steps as f64;
                origin.moved_by(pair[0].0 + east * part, pair[0].1 + south * part)
            }));
        }
        Route {
            along_m: Route::measure(&points),
            points,
            ..Route::default()
        }
    }

    fn alert(kind: AlertKind, east: f64, heading: f32) -> Alert {
        Alert {
            id: east as u64,
            kind,
            position: LatLon::new(49.6, 0.13).to_world().moved_by(east, 5.0),
            heading_deg: Some(heading),
            limit_kmh: Some(90),
            confirmations: 0,
        }
    }

    #[test]
    fn shows_the_chosen_route_with_what_is_on_its_side_of_the_road() {
        let mut straight = route(&[(0.0, 0.0), (9000.0, 0.0)]);
        straight.traffic.push(crate::route::TrafficSpan {
            from_m: 1005.0,
            to_m: 2005.0,
            level: Traffic::Jam,
        });
        let detour = route(&[(0.0, 0.0), (4500.0, 3000.0), (9000.0, 0.0)]);
        let overview = Overview {
            routes: vec![Arc::new(straight), Arc::new(detour)],
            chosen: 0,
            alerts: vec![
                alert(AlertKind::SectionStart, 3000.0, 90.0),
                alert(AlertKind::SpeedCamera, 4000.0, 270.0),
                alert(AlertKind::SectionEnd, 7000.0, 90.0),
                alert(AlertKind::Police, 8000.0, 90.0),
            ],
        };
        let lines = overview.lines();
        assert_eq!(lines[0].points.len(), 2);
        assert_eq!(lines[1].points.len(), 3);
        let length = |line: &[World]| line[0].distance_to(line[line.len() - 1]);
        assert!((length(&lines[0].traffic[0].1) - 1000.0).abs() < 10.0);
        let label = lines[1].apart.unwrap().offset_from(lines[1].points[0]);
        assert!(label.1 > 2700.0, "{label:?}");

        let signs = overview.signs();
        let kinds: Vec<_> = signs.alerts.iter().map(|alert| alert.kind).collect();
        assert_eq!(kinds, [AlertKind::SectionStart, AlertKind::Police]);
        assert_eq!(signs.sections.len(), 1);
        assert!((length(&signs.sections[0]) - 4000.0).abs() < 10.0);
    }
}
