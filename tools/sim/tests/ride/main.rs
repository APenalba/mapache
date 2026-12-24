//! Rides through the same door as the app, with a simulated dash: what a rider would notice.

mod phone;
mod world;

use mapache_ffi::TripPhase;
use mapache_sim::dash::LinkModel;
use phone::Phone;
use world::*;

const HOME_BUTTON: u8 = 53;
const STOP_BUTTON: u8 = 49;

fn median(mut values: Vec<usize>) -> usize {
    values.sort_unstable();
    values[values.len() / 2]
}

fn ride_home() -> Phone {
    let mut phone = Phone::new("es", LinkModel::RIDE);
    phone.ride(TO_HOME.points, 58.0);
    phone.wait(2);
    phone.go("Casa", HOME);
    // Between houses, right after the roundabout was announced.
    phone.ride_to(CAMERA_M - 60.0);
    phone.next_fix_off_m = (-90.0, 90.0);
    assert!(phone.shows_camera() && phone.shows_too_fast());
    phone.ride_to(CAMERA_M + 50.0);
    assert!(!phone.shows_camera());
    phone.arrive();
    phone
}

#[test]
fn a_ride_home() {
    let mut phone = ride_home();
    let arrived_ms = phone.now_ms;
    assert_eq!(phone.dash.problems.len(), 0, "{:?}", phone.dash.problems);
    assert!((17..=25).contains(&median(phone.pace(5000))));
    // The time on the rider's watch: it was 12:00 at the start.
    let [low, high, ..] = phone.dash.shown[&1][..] else {
        panic!("no arrival time");
    };
    let minutes = u64::from(u16::from_le_bytes([low, high]));
    assert_eq!(minutes, 12 * 60 + arrived_ms / 60_000);

    phone.wait(40);
    assert_eq!(
        phone.said_since(0),
        [
            "Radar de 50 a 300 metros",
            "En 300 metros, en la rotonda, toma la segunda salida, hacia la Avenida del Faro",
            "En la rotonda, toma la segunda salida",
            "En 300 metros, gira a la derecha por la Calle del Molino",
            "Ahora, a la derecha",
            "En 300 metros, llegarás a tu destino",
            "Has llegado",
        ]
    );
    let [chime_m] = phone.chimes_m[..] else {
        panic!("not one tone: {:?}", phone.chimes_m);
    };
    assert!((80.0..200.0).contains(&(CAMERA_M - chime_m)), "{chime_m}");
    // A roundabout, then a right turn until the bike is through it, and then the end.
    let icons: Vec<_> = phone.icons.iter().map(|(icon, _)| *icon).collect();
    assert_eq!(icons, [18, 35, 0]);
    let turned_m = phone.icons[2].1 - 1172.0;
    assert!((5.0..45.0).contains(&turned_m), "{turned_m}");
    // Once more when it was in doubt, which nobody hears of.
    assert!(phone.asked_ms.len() <= 2, "{:?}", phone.asked_ms);
    assert!(phone.trip().is_none(), "the trip goes on after the arrival");
    // Nothing moves any more.
    assert!(median(phone.pace(arrived_ms + 5000)) <= 2);
}

#[test]
fn the_same_ride_is_the_same() {
    let (a, b) = (ride_home(), ride_home());
    assert_eq!(a.said, b.said);
    let pictures = |phone: &Phone| -> Vec<_> {
        let pictures = phone.dash.pictures.iter();
        pictures.map(|p| (p.at_ms, p.jpeg.clone())).collect()
    };
    assert!(pictures(&a) == pictures(&b), "other pictures");
}

#[test]
fn a_missed_turn() {
    let mut phone = Phone::new("en", LinkModel::QUICK);
    phone.ride(PAST_MILL.points, 27.0);
    phone.wait(2);
    phone.go("Mill", MILL);
    phone.ride_to(360.0);
    let missed_ms = phone.now_ms;
    assert_eq!(phone.said_since(0).len(), 2, "{:?}", phone.said);
    assert!(phone.said_since(0)[0].ends_with("turn left onto Mill Lane"));
    assert!(!phone.shows_too_fast());
    phone.arrive();
    phone.wait(1);

    let asked_ms = phone.asked_ms[1] - missed_ms;
    assert!(asked_ms < 15_000, "asked after {asked_ms} ms");
    assert!(phone.asked_ms.len() <= 3, "{:?}", phone.asked_ms);
    assert_eq!(
        phone.said_since(missed_ms),
        [
            "In 200 metres, turn left onto Hill Road",
            "Now, to the left",
            "In 300 metres, turn left onto Hill Road",
            "Now, to the left",
            "In 300 metres, you will reach your destination",
            "You have arrived",
        ]
    );
}

#[test]
fn the_wrong_way() {
    let mut phone = Phone::new("es", LinkModel::QUICK);
    let back = [&[(450.0, 0.0), (0.0, 0.0)], &TO_HOME.points[1..]].concat();
    phone.ride(&back, 40.0);
    phone.wait(5);
    phone.go("Casa", HOME);
    phone.ride_to(440.0);
    assert_eq!(
        phone.said_since(0),
        ["Radar de 50 a 80 metros", "Da la vuelta cuando puedas"]
    );
    assert!(phone.asked_ms.len() <= 2, "{:?}", phone.asked_ms);
    let turned_ms = phone.now_ms;
    phone.arrive();
    phone.wait(1);
    let said = phone.said_since(turned_ms);
    assert!(!said.iter().any(|text| text.contains("vuelta")), "{said:?}");
    assert_eq!(said.last(), Some(&"Has llegado"));
}

#[test]
fn the_link_lost_and_back() {
    let mut phone = Phone::new("es", LinkModel::QUICK);
    phone.ride(TO_HOME.points, 45.0);
    phone.wait(2);
    phone.go("Casa", HOME);
    // Right after the camera and the roundabout were announced.
    phone.ride_to(CAMERA_M - 20.0);
    phone.lose_link(4);
    phone.wait(7);
    assert!(median(phone.pace(phone.now_ms - 2000)) >= 15);
    // Still the turn, in a dash that forgot it.
    assert_eq!(phone.dash.shown[&19][0], 18);

    phone.ride_to(1000.0);
    phone.is_frozen = true;
    phone.wait(15);
    assert_eq!(phone.opened, 3, "a dash that says nothing stays so");
    assert!(median(phone.pace(phone.now_ms - 2000)) >= 15);

    // Another page of the dash is no reason to open the link again.
    let left_ms = phone.now_ms;
    phone.dash.show_map(left_ms, false);
    phone.wait(15);
    phone.dash.show_map(phone.now_ms, true);
    assert!(phone.pace(left_ms + 1000).iter().all(|count| *count == 0));
    phone.arrive();
    phone.wait(1);
    assert_eq!(phone.opened, 3);
    assert_eq!(phone.dash.problems.len(), 0, "{:?}", phone.dash.problems);
    let said = phone.said_since(0);
    let is_new = |(index, text): (usize, &&str)| !said[..index].contains(text);
    assert!(said.iter().enumerate().all(is_new), "{said:?}");
    assert_eq!(said.len(), 7, "{said:?}");
}

/// From the first metres of the tunnel to the last ones.
fn cross_tunnel(phone: &mut Phone) {
    phone.ride_to(210.0);
    phone.has_gps = false;
    let in_ms = phone.now_ms;
    phone.ride_to(1200.0);
    assert!(median(phone.pace(in_ms)) >= 17, "the map stands still");
    assert_eq!(phone.streets.last().unwrap(), "Túnel del Cabo");
}

#[test]
fn a_tunnel_with_a_route() {
    let mut phone = Phone::new("es", LinkModel::QUICK);
    phone.ride(TO_CAPE.points, 70.0);
    phone.wait(2);
    phone.go("Cabo", CAPE);
    cross_tunnel(&mut phone);
    let trip = phone.trip().expect("a trip");
    assert!(matches!(trip.phase, TripPhase::OnTheWay));
    // The end of the tunnel, where the road forks.
    let (shown_m, true_m) = (phone.turn_in_m(), 1221.0 - phone.along_m());
    assert!((shown_m - true_m).abs() < 60.0, "{shown_m} m, not {true_m}");
    phone.ride_to(1240.0);
    phone.has_gps = true;
    phone.arrive();
    phone.wait(1);
    assert_eq!(phone.asked_ms.len(), 1, "the route was lost");
    let icons: Vec<_> = phone.icons.iter().map(|(icon, _)| *icon).collect();
    assert_eq!(icons, [7, 11, 0]);
    assert_eq!(
        phone.said_since(0),
        [
            "En 600 metros, mantente a la derecha, hacia la Avenida del Cabo",
            "Mantente a la derecha",
            "En 250 metros, toma la salida, hacia la Calle de la Playa",
            "Toma la salida",
            "En 300 metros, llegarás a tu destino",
            "Has llegado",
        ]
    );
}

#[test]
fn a_tunnel_without_a_route() {
    let mut phone = Phone::new("es", LinkModel::QUICK);
    phone.ride(TO_CAPE.points, 70.0);
    cross_tunnel(&mut phone);
    phone.ride_to(1240.0);
    phone.has_gps = true;
    phone.ride_to(1400.0);
    assert_eq!(phone.streets.last().unwrap(), "Avenida del Cabo");
    assert_eq!(phone.said_since(0), [""; 0]);
    assert!(phone.trip().is_none());
}

#[test]
fn the_last_wish_wins() {
    const LINK: &str = "https://maps.app.goo.gl/AbCdEf";
    let mut phone = Phone::new("es", LinkModel::QUICK);
    phone.link_takes_ms = 4000;
    phone.ride(TO_HOME.points, 20.0);
    phone.wait(3);
    let destination = |phone: &Phone| {
        let place = phone.trip()?.destination;
        Some((place.latitude, place.longitude))
    };
    let [home, work] = [HOME, WORK].map(|at| {
        let at = place(at).to_lat_lon();
        Some((at.lat, at.lon))
    });
    let is_near = |a: Option<(f64, f64)>, b: Option<(f64, f64)>| {
        a.zip(b)
            .is_some_and(|(a, b)| (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1e-5)
    };

    assert!(phone.core.go_to_link(phone.now_ms, LINK.into()));
    phone.wait(1);
    phone.press(HOME_BUTTON);
    phone.wait(6);
    assert!(is_near(destination(&phone), home), "the link won over Home");
    assert_eq!(phone.said_since(0), ["Ruta a casa"]);

    assert!(phone.core.go_to_link(phone.now_ms, LINK.into()));
    phone.wait(1);
    phone.press(STOP_BUTTON);
    phone.wait(6);
    assert!(phone.trip().is_none(), "the link began a trip after Stop");
    assert_eq!(phone.said_since(0), ["Ruta a casa", "Ruta terminada"]);

    // The route itself may also come too late.
    phone.press(HOME_BUTTON);
    phone.wait(1);
    phone.press(STOP_BUTTON);
    phone.wait(3);
    assert!(phone.trip().is_none());

    phone.press(HOME_BUTTON);
    phone.wait(1);
    assert!(phone.core.go_to_link(phone.now_ms, LINK.into()));
    phone.wait(6);
    assert!(is_near(destination(&phone), work), "Home won over the link");
}

#[test]
fn a_night_with_a_trip_open() {
    for is_awake in [true, false] {
        let mut phone = Phone::new("es", LinkModel::QUICK);
        phone.ride(&TO_HOME.points[..7], 45.0);
        phone.wait(2);
        phone.go("Casa", HOME);
        phone.arrive();
        phone.wait(5);
        let parked_ms = phone.now_ms;
        if is_awake {
            phone.park(9);
            assert!(phone.trip().is_none(), "the trip outlives the night");
            let status = phone.core.status(phone.now_ms);
            assert!(!status.wants_position, "the GPS was on all night");
        } else {
            // The phone put the app to sleep as well.
            phone.lose_link(0);
            phone.now_ms += 9 * 3_600_000;
        }
        let morning_ms = phone.now_ms;
        phone.wait(20);
        assert_eq!(phone.said_since(parked_ms), [""; 0], "awake: {is_awake}");
        assert!(phone.trip().is_none());
        assert!(!phone.pace(morning_ms + 5000).contains(&0));
    }
}
