use super::simulator::{Moment, Noise, fixes, ride};
use super::*;
use crate::alert::{Alert, AlertKind};
use crate::geo::{Fix, LatLon, World};
use crate::lang::Lang;
use crate::map::{Cell, CellId, Level, Road, RoadClass, SpeedLimit};
use crate::options::{AlertSound, Directions, Options};
use crate::route::{Maneuver, Route, Turn};
use crate::units::Units;

const TOWN: f64 = 13.9;
const MOTORWAY: f64 = 33.0;

/// Points given as metres east and north of a crossing in Luxembourg.
fn path(points: &[(f64, f64)]) -> Vec<World> {
    let origin = LatLon::new(49.6, 6.1).to_world();
    points
        .iter()
        .map(|&(e, n)| origin.moved_by(e, -n))
        .collect()
}

/// Four kilometres of streets from Luxembourg's main station.
fn city() -> Vec<World> {
    include_str!("city.txt")
        .lines()
        .filter_map(|line| {
            let (lat, lon) = line.split_once(' ')?;
            Some(LatLon::new(lat.parse().ok()?, lon.parse().ok()?).to_world())
        })
        .collect()
}

fn route(points: &[World], maneuvers: &[(f32, Turn, &str)]) -> Route {
    Route {
        points: points.to_vec(),
        along_m: Route::measure(points),
        maneuvers: maneuvers
            .iter()
            .map(|&(along_m, turn, road)| Maneuver {
                along_m,
                turn,
                road: road.into(),
                is_direction: false,
                exit: None,
            })
            .collect(),
        duration_s: 600,
        ..Route::default()
    }
}

fn alert(kind: AlertKind, at: (f64, f64), heading_deg: Option<f32>) -> Alert {
    Alert {
        id: 0,
        kind,
        position: path(&[at])[0],
        heading_deg,
        limit_kmh: Some(90),
        confirmations: 0,
    }
}

/// Plays a ride and calls `watch` at every picture.
fn play(
    navigator: &mut Navigator,
    ride: &[Moment],
    fixes: &[(u64, Fix)],
    mut watch: impl FnMut(&mut Navigator, &Moment, Pose),
) {
    let mut waiting = fixes.iter().peekable();
    for moment in ride {
        while let Some((_, fix)) = waiting.next_if(|(at, _)| *at <= moment.time_ms) {
            navigator.on_fix(fix, &[]);
        }
        if let Some(pose) = navigator.pose(moment.time_ms) {
            watch(navigator, moment, pose);
        }
    }
}

fn spoken(navigator: &mut Navigator, ride: &[Moment]) -> Vec<(f64, String)> {
    let fixes = fixes(ride, 4.0, &mut Noise::new(3));
    let mut said = Vec::new();
    play(navigator, ride, &fixes, |navigator, moment, _| {
        if let Some(sentence) = navigator.next_announcement(moment.time_ms) {
            said.push((moment.along_m, sentence.text));
        }
    });
    said
}

#[test]
fn a_noisy_ride_stays_on_the_route_and_moves_evenly() {
    let points = city();
    let ride = ride(&points, TOWN, &[300.0, 1500.0, 2600.0]);
    for seed in 1..8 {
        let mut navigator = Navigator::default();
        navigator.set_route(&route(&points, &[]));
        let fixes = fixes(&ride, 7.0, &mut Noise::new(seed));
        let mut last: Option<Pose> = None;
        play(&mut navigator, &ride, &fixes, |navigator, moment, pose| {
            let state = navigator.guidance(moment.time_ms).route;
            assert_ne!(state, Some(RouteState::OffRoute), "at {}", moment.along_m);
            if let Some(last) = last {
                let step = pose.position.distance_to(last.position);
                assert!(step < moment.speed * 0.05 + 1.0, "step of {step} m");
            }
            last = Some(pose);
        });
    }
}

#[test]
fn a_missed_turn_is_noticed_within_five_seconds() {
    let points = path(&[(0.0, 0.0), (0.0, 400.0), (400.0, 400.0)]);
    let ride = ride(&path(&[(0.0, 0.0), (0.0, 800.0)]), 12.0, &[]);
    for seed in 1..20 {
        let mut navigator = Navigator::default();
        navigator.set_route(&route(&points, &[]));
        let fixes = fixes(&ride, 6.0, &mut Noise::new(seed));
        let mut noticed_m = None;
        play(&mut navigator, &ride, &fixes, |navigator, moment, _| {
            if navigator.guidance(moment.time_ms).route == Some(RouteState::OffRoute) {
                noticed_m.get_or_insert(moment.along_m - 400.0);
            }
        });
        let noticed_m = noticed_m.expect("never noticed");
        assert!((0.0..60.0).contains(&noticed_m), "after {noticed_m} m");
    }
}

#[test]
fn routes_that_meet_themselves_are_followed_in_order() {
    let eight = [
        (0.0, 0.0),
        (0.0, 800.0),
        (300.0, 800.0),
        (300.0, 400.0),
        (-300.0, 400.0),
    ];
    let hairpin = [
        (0.0, 0.0),
        (400.0, 0.0),
        (410.0, 6.0),
        (400.0, 12.0),
        (0.0, 12.0),
    ];
    let there_and_back = [(0.0, 0.0), (500.0, 0.0), (0.0, 1.0)];
    for shape in [&eight[..], &hairpin, &there_and_back] {
        let points = path(shape);
        let ride = ride(&points, TOWN, &[]);
        let mut navigator = Navigator::default();
        navigator.set_route(&route(&points, &[]));
        let fixes = fixes(&ride, 5.0, &mut Noise::new(9));
        play(&mut navigator, &ride, &fixes, |_, moment, pose| {
            if let Some(along) = pose.along_m {
                let error = (along - moment.along_m).abs();
                assert!(error < 30.0, "{error} m off at {}", moment.along_m);
            }
        });
        let end = ride.last().unwrap().time_ms;
        assert_eq!(navigator.guidance(end).route, Some(RouteState::Arrived));
    }
}

#[test]
fn a_tunnel_is_crossed_with_the_speed_of_the_bike() {
    let points = path(&[(0.0, 0.0), (1500.0, 0.0), (2500.0, 700.0), (4000.0, 700.0)]);
    let ride = ride(&points, 25.0, &[1200.0]);
    let tunnel = 800.0..3000.0;
    let time_at = |along: f64| ride.iter().find(|m| m.along_m >= along).unwrap().time_ms;
    let dark = time_at(tunnel.start)..time_at(tunnel.end);
    let mut fixes = fixes(&ride, 5.0, &mut Noise::new(4));
    fixes.retain(|(_, fix)| !dark.contains(&fix.time_ms));
    for every_ms in [1000, 200] {
        let mut navigator = Navigator::default();
        navigator.set_route(&route(&points, &[]));
        let mut last: Option<Pose> = None;
        play(&mut navigator, &ride, &fixes, |navigator, moment, pose| {
            if moment.time_ms % every_ms == 0 {
                navigator.on_bike_speed(moment.time_ms, (moment.speed * 3.6 * 1.04).round() as f32);
            }
            if (1500.0..tunnel.end).contains(&moment.along_m) {
                assert!(pose.estimated);
                assert!(pose.position.distance_to(moment.position) < 40.0);
            }
            if let Some(last) = last {
                assert!(pose.position.distance_to(last.position) < moment.speed * 0.05 + 1.0);
            }
            last = Some(pose);
        });
    }
}

#[test]
fn close_turns_are_spoken_in_time_and_together() {
    let points = path(&[
        (0.0, 0.0),
        (0.0, 600.0),
        (120.0, 600.0),
        (120.0, 1200.0),
        (600.0, 1200.0),
    ]);
    let mut navigator = Navigator::new(Lang::Es);
    navigator.set_route(&route(
        &points,
        &[
            (0.0, Turn::Depart, ""),
            (600.0, Turn::Right, "rue de Hollerich"),
            (720.0, Turn::Left, ""),
            (
                1320.0,
                Turn::Roundabout {
                    exit: Some(2),
                    degrees: None,
                    clockwise: false,
                },
                "Esch-sur-Alzette",
            ),
            (1800.0, Turn::Arrive, ""),
        ],
    ));
    // Its moment comes together with the first turn, and both have to be heard.
    navigator.set_alerts(&[alert(AlertKind::Police, (5.0, 690.0), None), {
        alert(AlertKind::SpeedCamera, (8.0, 560.0), Some(0.0))
    }]);
    let said = spoken(&mut navigator, &ride(&points, TOWN, &[]));
    let texts: Vec<_> = said.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Radar de 90 a 300 metros",
            "En 300 metros, gira a la derecha por la rue de Hollerich",
            "Ahora, a la derecha, y después, a la izquierda",
            "Ahora, a la izquierda",
            "En 300 metros, en la rotonda, toma la segunda salida, hacia Esch-sur-Alzette",
            "En la rotonda, toma la segunda salida",
            "En 300 metros, llegarás a tu destino",
            "Has llegado",
        ]
    );
    assert!((500.0..560.0).contains(&said[2].0));
}

#[test]
fn fresh_traffic_does_not_repeat_what_was_said() {
    let points = path(&[(0.0, 0.0), (0.0, 800.0), (400.0, 800.0)]);
    let turns = |along_m| {
        [
            (along_m, Turn::Right, ""),
            (along_m + 400.0, Turn::Arrive, ""),
        ]
    };
    let mut navigator = Navigator::new(Lang::Es);
    navigator.set_route(&route(&points, &turns(800.0)));
    let ride = ride(&points, TOWN, &[]);
    let fixes = fixes(&ride, 4.0, &mut Noise::new(3));
    let from_here = path(&[(0.0, 540.0), (0.0, 800.0), (400.0, 800.0)]);
    let mut fresh = Some(route(&from_here, &turns(260.0)));
    let mut said = Vec::new();
    play(&mut navigator, &ride, &fixes, |navigator, moment, _| {
        if let Some(fresh) = fresh.take_if(|_| moment.along_m > 560.0) {
            navigator.renew_route(moment.time_ms, &fresh);
            let guidance = navigator.guidance(moment.time_ms);
            assert_eq!(guidance.route, Some(RouteState::OnRoute));
        }
        said.extend(navigator.next_announcement(moment.time_ms));
    });
    let texts: Vec<_> = said.iter().map(|said| said.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "En 300 metros, gira a la derecha",
            "Ahora, a la derecha",
            "En 300 metros, llegarás a tu destino",
            "Has llegado"
        ]
    );
}

#[test]
fn only_alerts_for_this_side_of_the_road_are_told_and_once() {
    let points = path(&[(0.0, 0.0), (6000.0, 0.0)]);
    let alerts = [
        alert(AlertKind::Accident, (2000.0, 15.0), Some(270.0)),
        alert(AlertKind::SpeedCamera, (2500.0, -300.0), Some(90.0)),
        alert(AlertKind::Police, (4000.0, -8.0), Some(88.0)),
        alert(AlertKind::Police, (4120.0, 6.0), None),
    ];
    for with_route in [true, false] {
        let mut navigator = Navigator::new(Lang::Es);
        if with_route {
            navigator.set_route(&route(&points, &[]));
        }
        navigator.set_alerts(&alerts);
        let said = spoken(&mut navigator, &ride(&points, MOTORWAY, &[]));
        let texts: Vec<_> = said
            .iter()
            .map(|(_, text)| text.as_str())
            .filter(|text| *text != "Has llegado")
            .collect();
        assert_eq!(texts, ["Policía a un kilómetro"], "route: {with_route}");
    }
}

#[test]
fn a_section_measures_the_average_until_its_end() {
    let points = path(&[(0.0, 0.0), (5000.0, 0.0)]);
    let ride = ride(&points, 25.0, &[]);
    for with_route in [true, false] {
        let mut navigator = Navigator::default();
        if with_route {
            navigator.set_route(&route(&points, &[]));
        }
        navigator.set_alerts(&[
            alert(AlertKind::SectionStart, (1000.0, -8.0), Some(90.0)),
            alert(AlertKind::SectionEnd, (4000.0, -8.0), Some(90.0)),
        ]);
        let fixes = fixes(&ride, 4.0, &mut Noise::new(2));
        play(&mut navigator, &ride, &fixes, |navigator, moment, _| {
            let section = navigator.guidance(moment.time_ms).section;
            match moment.along_m {
                1100.0..3900.0 => {
                    let section = section.expect("inside the section");
                    assert!((section.average_kmh - 90.0).abs() < 4.0);
                    let left = section.remaining_m.expect("its end is known");
                    assert!((left - (4000.0 - moment.along_m)).abs() < 40.0);
                }
                ..900.0 | 4100.0.. => assert_eq!(section, None),
                _ => {}
            }
        });
    }
}

fn empty_cell() -> Cell {
    Cell::empty(CellId {
        level: Level::Detail,
        x: 0,
        y: 0,
    })
}

fn add_road<'a>(cell: &'a mut Cell, name: &str, points: &[(f64, f64)]) -> &'a mut Road {
    let start = cell.points.len() as u32;
    cell.points.extend(path(points));
    cell.roads.push(Road {
        points: start..cell.points.len() as u32,
        class: RoadClass::Minor,
        link: false,
        oneway: false,
        tunnel: false,
        bridge: false,
        roundabout: false,
        limits: [None; 2],
        name: Some(name.into()),
        reference: None,
    });
    cell.roads.last_mut().unwrap()
}

#[test]
fn the_street_does_not_change_at_crossings_nor_beside_another_road() {
    let mut cell = empty_cell();
    let mut add = |name, points: &[_]| {
        add_road(&mut cell, name, points);
    };
    add(
        "main",
        &[(0.0, 0.0), (400.0, 0.0), (800.0, 0.0), (1600.0, 0.0)],
    );
    add("side", &[(400.0, 0.0), (400.0, 300.0)]);
    add("bridge", &[(600.0, -200.0), (600.0, 200.0)]);
    add("beside", &[(900.0, 14.0), (1500.0, 14.0)]);

    let ride = ride(&path(&[(0.0, 0.0), (1590.0, 0.0)]), TOWN, &[395.0]);
    for seed in 1..6 {
        let mut navigator = Navigator::default();
        for (_, fix) in fixes(&ride, 5.0, &mut Noise::new(seed)) {
            let roads = roads_near([&cell], fix.position.to_world(), 300.0);
            navigator.on_fix(&fix, &roads);
            let road = navigator.guidance(fix.time_ms).road.expect("a road");
            assert_eq!(road.name(), "main");
        }
    }
}

#[test]
fn a_road_in_other_letters_takes_its_name_from_the_map() {
    let points = path(&[(0.0, 0.0), (0.0, 500.0), (500.0, 500.0)]);
    let turns = [(0.0, Turn::Depart, ""), (500.0, Turn::Right, "玉川通り")];
    let mut cell = empty_cell();
    add_road(&mut cell, "Jingu-dori", &[(0.0, -100.0), (0.0, 700.0)]);
    add_road(
        &mut cell,
        "Tamagawa-dori",
        &[(-100.0, 508.0), (600.0, 508.0)],
    );
    let mut navigator = Navigator::new(Lang::En);
    navigator.set_route(&route(&points, &turns));
    navigator.rename_roads(|_, _| None);
    assert_eq!(navigator.maneuvers()[0].road, "玉川通り");
    navigator.rename_roads(|place, bearing| {
        let roads = roads_near([&cell], place, 25.0);
        Some(road_name(&roads, place, bearing).to_owned())
    });
    assert_eq!(navigator.maneuvers()[0].road, "Tamagawa-dori");
}

#[test]
fn a_route_that_comes_on_the_move_starts_where_the_bike_is() {
    let points = path(&[(0.0, 0.0), (0.0, 800.0), (400.0, 800.0)]);
    let turns = [
        (30.0, Turn::Left, "Plaza Mayor"),
        (800.0, Turn::Right, "Av. de América"),
        (1200.0, Turn::Arrive, ""),
    ];
    let mut route = Some(route(&points, &turns));
    let mut navigator = Navigator::new(Lang::Es);
    let ride = ride(&points, TOWN, &[]);
    let fixes = fixes(&ride, 4.0, &mut Noise::new(3));
    let mut said = Vec::new();
    play(&mut navigator, &ride, &fixes, |navigator, moment, _| {
        if let Some(route) = route.take_if(|_| moment.along_m > 400.0) {
            navigator.set_route(&route);
        }
        said.extend(navigator.next_announcement(moment.time_ms));
    });
    assert_eq!(
        said[0].text,
        "En 300 metros, gira a la derecha por la Avenida de América"
    );
}

#[test]
fn the_first_turn_of_a_quicker_route_is_said_before_the_news_of_it() {
    let points = path(&[(0.0, 0.0), (0.0, 800.0), (400.0, 800.0)]);
    let mut route = Some(route(&points, &[(800.0, Turn::Right, "")]));
    let mut navigator = Navigator::new(Lang::En);
    let news = "Changing to a faster route, you save 5 minutes";
    let ride = ride(&points, TOWN, &[]);
    let fixes = fixes(&ride, 4.0, &mut Noise::new(3));
    let mut said = Vec::new();
    play(&mut navigator, &ride, &fixes, |navigator, moment, _| {
        if let Some(route) = route.take_if(|_| moment.along_m > 700.0) {
            navigator.set_route(&route);
            navigator.tell_change(news.into());
        }
        said.extend(navigator.next_announcement(moment.time_ms));
    });
    let texts: Vec<_> = said.iter().map(|said| said.text.as_str()).collect();
    assert_eq!(texts[..2], ["Turn right", news]);
}

#[test]
fn a_rider_who_goes_the_other_way_only_hears_to_turn_round() {
    let turns = [(0.0, Turn::Depart, ""), (200.0, Turn::Left, "Rue Neuve")];
    let away = path(&[(0.0, 5.0), (0.0, 700.0)]);
    let mut navigator = Navigator::new(Lang::Es);
    let ride = ride(&away, TOWN, &[]);
    let fixes = fixes(&ride, 4.0, &mut Noise::new(3));
    let mut routes = [100.0, 250.0].into_iter().peekable();
    let mut said = vec![];
    play(&mut navigator, &ride, &fixes, |navigator, moment, _| {
        // The new one goes back as well.
        if let Some(from) = routes.next_if(|from| moment.along_m > *from) {
            let points = path(&[(0.0, from), (0.0, from - 200.0), (300.0, from - 200.0)]);
            navigator.set_route(&route(&points, &turns));
            let guidance = navigator.guidance(moment.time_ms);
            assert_eq!(guidance.route, Some(RouteState::WrongWay));
            assert!(guidance.outlook.is_none());
        }
        said.extend(navigator.next_announcement(moment.time_ms));
    });
    let texts: Vec<_> = said.iter().map(|said| said.text.as_str()).collect();
    assert_eq!(texts, ["Da la vuelta cuando puedas"]);
}

#[test]
fn parking_a_little_before_the_end_is_arriving() {
    let ride = ride(&path(&[(0.0, 0.0), (0.0, 400.0)]), TOWN, &[]);
    let mut navigator = Navigator::default();
    let points = path(&[(0.0, 0.0), (0.0, 520.0)]);
    navigator.set_route(&route(&points, &[]));
    let fixes = fixes(&ride, 4.0, &mut Noise::new(3));
    let (_, mut parked) = *fixes.last().unwrap();
    play(&mut navigator, &ride, &fixes, |_, _, _| {});
    let mut state_after = |seconds| {
        for _ in 0..seconds {
            parked.time_ms += 1000;
            parked.speed_mps = Some(0.0);
            navigator.on_fix(&parked, &[]);
        }
        navigator.guidance(parked.time_ms).route
    };
    assert_eq!(state_after(40), Some(RouteState::OnRoute), "a red light");
    assert_eq!(state_after(25), Some(RouteState::Arrived));
}

#[test]
fn a_roundabout_lasts_until_its_exit() {
    // In from the south, out to the west. `side` 1 rides it anticlockwise, -1 as in Britain.
    for (side, arc) in [(1.0, 270.0), (-1.0, 90.0f64)] {
        let circle = (0..=30).map(|i| {
            let angle = (arc * f64::from(i) / 30.0 - 90.0).to_radians();
            (side * 20.0 * angle.cos(), 120.0 + 20.0 * angle.sin())
        });
        let shape: Vec<_> = [(0.0, 0.0)]
            .into_iter()
            .chain(circle)
            .chain([(-300.0, 120.0)])
            .collect();
        let points = path(&shape);
        let exit_m = 100.0 + 20.0 * arc.to_radians();
        let turn = Turn::Roundabout {
            exit: None,
            degrees: Some(-90),
            clockwise: false,
        };
        let after = exit_m as f32 + 100.0;
        let plan = Plan::new(&route(
            &points,
            &[(100.0, turn, ""), (after, Turn::Left, "")],
        ));
        let next = |along| plan.outlook(along, TOWN).next.unwrap().maneuver.turn;
        assert_eq!(next(exit_m - 12.0), turn, "side {side}");
        assert_eq!(next(exit_m + 30.0), Turn::Left, "side {side}");
    }
}

#[test]
fn the_road_beside_the_route_is_noticed() {
    let mut cell = empty_cell();
    let shared = [(0.0, 0.0), (300.0, 0.0)];
    let beside = [(300.0, 0.0), (400.0, 18.0), (2000.0, 18.0)];
    add_road(&mut cell, "main", &[(0.0, 0.0), (2000.0, 0.0)]).oneway = true;
    add_road(&mut cell, "service", &beside).oneway = true;
    let route = route(&path(&[(0.0, 0.0), (2000.0, 0.0)]), &[]);
    let left = |ridden: &[(f64, f64)]| {
        let ride = ride(&path(ridden), TOWN, &[]);
        let mut navigator = Navigator::default();
        navigator.set_route(&route);
        let mut left = false;
        for (at, fix) in fixes(&ride, 4.0, &mut Noise::new(3)) {
            let roads = roads_near([&cell], fix.position.to_world(), 300.0);
            navigator.on_fix(&fix, &roads);
            left |= navigator.guidance(at).route == Some(RouteState::OffRoute);
        }
        left
    };
    assert!(left(&[&shared[..], &beside[1..]].concat()));
    assert!(!left(&[(0.0, 0.0), (2000.0, 0.0)]));
}

#[test]
fn a_long_tunnel_goes_on_along_the_map_without_a_route() {
    let bends = [(0.0, 0.0), (1500.0, 0.0), (2500.0, 700.0), (4500.0, 700.0)];
    let mut cell = empty_cell();
    for (ends, kmh) in bends.windows(2).zip([90, 80, 70]) {
        let limit = SpeedLimit {
            kmh: Some(kmh),
            assumed: false,
        };
        // As in the map, a long road has a point now and then.
        let [(x, y), (to_x, to_y)] = [ends[0], ends[1]];
        let point = |i| {
            let share = f64::from(i) / 10.0;
            (x + (to_x - x) * share, y + (to_y - y) * share)
        };
        let points: Vec<_> = (0..=10).map(point).collect();
        add_road(&mut cell, "tunnel", &points).limits = [Some(limit); 2];
    }
    let ride = ride(&path(&bends), 25.0, &[]);
    let fixes = fixes(&ride, 4.0, &mut Noise::new(4));
    let mut fixes = fixes.into_iter().peekable();
    let mut navigator = Navigator::default();
    for moment in ride.iter().filter(|moment| moment.along_m < 4000.0) {
        let now_ms = moment.time_ms;
        while let Some((_, fix)) = fixes.next_if(|(at, _)| *at <= now_ms) {
            if moment.along_m < 800.0 {
                let roads = roads_near([&cell], fix.position.to_world(), 400.0);
                navigator.on_fix(&fix, &roads);
            }
        }
        if now_ms % 1000 == 0 {
            navigator.on_bike_speed(now_ms, (moment.speed * 3.6) as f32);
            if let Some(place) = navigator.estimate(now_ms) {
                let roads = roads_near([&cell], place, 400.0);
                navigator.on_estimate(now_ms, &roads);
            }
        }
        if let Some(pose) = navigator.pose(now_ms) {
            let error = pose.position.distance_to(moment.position);
            assert!(error < 50.0, "{error} m off at {}", moment.along_m);
        }
    }
    let end = ride.last().unwrap().time_ms;
    assert_eq!(navigator.guidance(end).limit_kmh, Some(70));
}

#[test]
fn a_rider_who_wants_few_words_in_miles_gets_them_and_news_wait_for_the_turn() {
    let points = path(&[(0.0, 0.0), (0.0, 3000.0), (1000.0, 3000.0)]);
    let mut navigator = Navigator::new(Lang::En);
    navigator.set_options(Options {
        units: Units::Feet,
        directions: Directions::Brief,
        speak_streets: false,
        alert_sound: AlertSound::VoiceAndTone,
        ..Options::default()
    });
    navigator.set_route(&route(&points, &[(3000.0, Turn::SlightRight, "Main St")]));
    let ride = ride(&points, MOTORWAY, &[]);
    let fixes = fixes(&ride, 4.0, &mut Noise::new(3));
    let mut news = Some("From here on I know no speed limits or fixed cameras");
    let mut said = vec![];
    play(&mut navigator, &ride, &fixes, |navigator, moment, _| {
        if let Some(news) = news.take_if(|_| moment.along_m > 2750.0) {
            navigator.tell(news);
        }
        if let Some(sentence) = navigator.next_announcement(moment.time_ms) {
            said.push((moment.along_m, sentence.text));
        }
    });
    let texts: Vec<_> = said.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "In half a mile, bear right",
            "Now, slightly to the right",
            "From here on I know no speed limits or fixed cameras",
            "You have arrived",
        ]
    );
}
