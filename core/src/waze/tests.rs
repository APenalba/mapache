use super::proto::Writer;
use super::*;
use crate::alert::AlertKind;

/// Six reports from the centres of Paris and Luxembourg, without names, streets or real numbers.
const ANSWER: &[u8] = include_bytes!("sample.bin");
const SECOND: u64 = 1000;

fn fix() -> Fix {
    Fix {
        position: LatLon::new(48.8606, 2.3376),
        speed_mps: Some(14.0),
        course_deg: Some(90.0),
        ..Fix::default()
    }
}

fn answer(status: u16, body: Vec<u8>) -> Response {
    Response {
        status,
        body,
        ..Response::default()
    }
}

fn element(field: u64, content: impl AsRef<[u8]>) -> Vec<u8> {
    let element = Writer::default().bytes(field, content).finish();
    Writer::default().bytes(1001, element).finish()
}

fn registered() -> Response {
    let user = Writer::default().bytes(1, "someone").bytes(2, "secret");
    answer(200, element(2220, user.finish()))
}

fn logged_in() -> Response {
    let session = Writer::default().number(1, 7).bytes(3, "key").finish();
    answer(
        200,
        element(2745, Writer::default().bytes(1, session).finish()),
    )
}

fn error(code: u64, text: &str) -> Response {
    let error = Writer::default().number(10101, code).bytes(10102, text);
    answer(200, element(2003, error.finish()))
}

/// Which of the three requests goes out now.
fn asks(waze: &mut Waze, now_ms: u64) -> Option<String> {
    let request = waze.poll(now_ms, &fix())?;
    request.url.rsplit('/').next().map(String::from)
}

fn reading() -> Waze {
    let mut waze = Waze::new([1; 16], None);
    for (path, response) in [
        ("static", registered()),
        ("login", logged_in()),
        ("command", answer(200, ANSWER.to_vec())),
    ] {
        assert_eq!(asks(&mut waze, 0).as_deref(), Some(path));
        waze.on_response(0, &response);
    }
    waze
}

#[test]
fn reads_a_real_answer() {
    let waze = reading();
    let read: Vec<_> = waze
        .alerts()
        .iter()
        .map(|a| (a.id, a.kind, a.heading_deg, a.confirmations))
        .collect();
    // 104 repeats 105, and the heading of 103 is unknown.
    let expected = [
        (101, AlertKind::MobileCamera, Some(87.0), 4),
        (102, AlertKind::Police, Some(344.0), 5),
        (103, AlertKind::Police, None, 4),
        (105, AlertKind::Jam, Some(296.0), 0),
        (106, AlertKind::RoadClosed, Some(115.0), 4),
    ];
    assert_eq!(read, expected);
    let place = waze.alerts()[1].position.to_lat_lon();
    assert!(place.distance_to(LatLon::new(48.84464, 2.320019)) < 1.0);
}

#[test]
fn a_report_out_of_view_is_over_only_when_the_other_view_misses_it_too() {
    let mut waze = reading();
    let removal = answer(200, element(2001, "RmAlert,102\n"));
    asks(&mut waze, SECOND).unwrap();
    waze.on_response(SECOND, &removal);
    assert_eq!(waze.alerts().len(), 5);

    asks(&mut waze, 31 * SECOND).unwrap();
    waze.on_response(31 * SECOND, &removal);
    assert!(waze.alerts().iter().all(|alert| alert.id != 102));
    assert_eq!(waze.alerts().len(), 4);
}

#[test]
fn logs_in_again_once_when_the_session_expires() {
    let mut waze = reading();
    let expired = error(500, "Session invalid, please relogin");
    asks(&mut waze, SECOND).unwrap();
    waze.on_response(SECOND, &expired);
    assert_eq!(asks(&mut waze, SECOND).as_deref(), Some("login"));
    assert_eq!(waze.alerts().len(), 5);

    // A session that expires at once is a refusal, not a reason to log in for ever.
    waze.on_response(SECOND, &logged_in());
    asks(&mut waze, SECOND).unwrap();
    waze.on_response(SECOND, &expired);
    assert_eq!(asks(&mut waze, 60 * SECOND), None);
}

#[test]
fn waits_longer_after_each_refusal_and_keeps_its_user() {
    let mut waze = reading();
    let user = waze.saved_account();
    asks(&mut waze, 0).unwrap();
    waze.on_response(0, &answer(429, Vec::new()));
    let mut now = 0;
    for minutes in [5, 15, 45] {
        let until = now + minutes * MINUTE_MS;
        let waiting = Status::Waiting {
            until_ms: until,
            reason: Failure::Refused,
        };
        assert_eq!(*waze.status(), waiting);
        assert_eq!(asks(&mut waze, until - 1), None);
        now = until;
        // Moving on, or it would count as parked.
        waze.moved = None;
        assert_eq!(asks(&mut waze, now).as_deref(), Some("login"));
        waze.on_response(now, &error(403, "forbidden"));
    }
    assert_eq!(waze.saved_account(), user);
    assert!(waze.alerts().is_empty(), "too old to be shown");
}

#[test]
fn a_registration_that_never_arrived_is_soon_repeated() {
    let mut waze = Waze::new([2; 16], None);
    assert_eq!(asks(&mut waze, 0).as_deref(), Some("static"));
    waze.on_response(0, &answer(0, Vec::new()));
    assert_eq!(
        *waze.status(),
        Status::Waiting {
            until_ms: 15 * SECOND,
            reason: Failure::Unreachable,
        }
    );
    assert_eq!(asks(&mut waze, 15 * SECOND - 1), None);
    assert_eq!(asks(&mut waze, 15 * SECOND).as_deref(), Some("static"));
}

#[test]
fn stale_alerts_expire_without_polling_waze() {
    let mut waze = reading();
    let revision = waze.revision();
    waze.tick(FORGET_AFTER_MS + 1);
    assert!(waze.alerts().is_empty());
    assert_eq!(waze.revision(), revision + 1);
    waze.tick(FORGET_AFTER_MS + 2);
    assert_eq!(waze.revision(), revision + 1);
}

#[test]
fn survives_damaged_answers() {
    for end in 0..ANSWER.len() {
        let mut waze = reading();
        asks(&mut waze, 0).unwrap();
        waze.on_response(0, &answer(200, ANSWER[..end].to_vec()));
        let mut flipped = ANSWER.to_vec();
        flipped[end] ^= 0xff;
        let _ = wire::read(&answer(200, flipped));
    }

    let mut waze = reading();
    asks(&mut waze, 0).unwrap();
    waze.on_response(0, &answer(200, b"<html>".to_vec()));
    assert_eq!(waze.alerts().len(), 5);
    assert_eq!(asks(&mut waze, 14 * SECOND), None);
    assert_eq!(asks(&mut waze, 15 * SECOND).as_deref(), Some("login"));
}

#[test]
fn the_view_does_not_give_the_exact_place_away() {
    let view = |lat, lon| {
        let standing = Fix {
            position: LatLon::new(lat, lon),
            ..Fix::default()
        };
        area(&standing, false).0
    };
    assert_eq!(view(48.86062, 2.33761), view(48.86138, 2.33839));
}

#[test]
fn crossing_to_another_server_starts_over_there_and_keeps_both_users() {
    let mut waze = reading();
    waze.next_ms = 0;
    let mut away = fix();
    away.position = LatLon::new(40.71, -74.0);
    let request = waze.poll(SECOND, &away).unwrap();
    assert_eq!(
        request.url,
        "https://rt-xlb-am.waze.com/rtserver/distrib/static"
    );
    waze.on_response(SECOND, &registered());

    let saved = waze.saved_account().unwrap();
    let mut waze = Waze::new([2; 16], Some(&saved));
    assert_eq!(asks(&mut waze, 0).as_deref(), Some("login"));
    waze.on_response(0, &answer(0, Vec::new()));
    let request = waze.poll(MINUTE_MS, &away).unwrap();
    assert_eq!(
        request.url,
        "https://rt-xlb-am.waze.com/rtserver/distrib/login"
    );
}
