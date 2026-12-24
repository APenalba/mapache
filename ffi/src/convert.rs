//! Between the core's types and the plain ones Swift gets.

use mapache_core::alert::{Alert, AlertKind};
use mapache_core::engine::{self, Engine, SearchState, TripState};
use mapache_core::geo::{Fix, LatLon, World};
use mapache_core::http::{self, Response};
use mapache_core::link;
use mapache_core::map::{Ground, RegionState};
use mapache_core::nav::{self, RouteState};
use mapache_core::options;
use mapache_core::route::{Avoid, Place, Route, Traffic};
use mapache_core::units;
use mapache_core::waze;

use crate::*;

impl From<Options> for engine::Options {
    fn from(options: Options) -> Self {
        Self {
            avoid: Avoid {
                tolls: options.avoid_tolls,
                motorways: options.avoid_motorways,
                ferries: options.avoid_ferries,
            },
            change_route_from_min: options.change_route_from_min,
            units: match options.units {
                Units::Metric => units::Units::Metric,
                Units::Feet => units::Units::Feet,
                Units::Yards => units::Units::Yards,
            },
            directions: match options.directions {
                Directions::All => options::Directions::All,
                Directions::Brief => options::Directions::Brief,
                Directions::Off => options::Directions::Off,
            },
            speak_streets: options.speak_streets,
            alert_cameras: options.alert_cameras,
            alert_police: options.alert_police,
            alert_hazards: options.alert_hazards,
            alert_jams: options.alert_jams,
            alert_sound: match options.alert_sound {
                AlertSound::VoiceAndTone => options::AlertSound::VoiceAndTone,
                AlertSound::Tone => options::AlertSound::Tone,
                AlertSound::Silent => options::AlertSound::Silent,
            },
            alert_timing: match options.alert_timing {
                AlertTiming::Early => options::AlertTiming::Early,
                AlertTiming::Normal => options::AlertTiming::Normal,
                AlertTiming::Late => options::AlertTiming::Late,
            },
            beep_over_kmh: options.beep_over_kmh,
            quality: match options.quality {
                Quality::Smooth => link::Quality::Smooth,
                Quality::Balanced => link::Quality::Balanced,
                Quality::Sharp => link::Quality::Sharp,
            },
            appearance: match options.appearance {
                Appearance::Automatic => options::Appearance::Automatic,
                Appearance::Day => options::Appearance::Day,
                Appearance::Night => options::Appearance::Night,
            },
            zoom: options.zoom,
            unconfirmed_limits: options.unconfirmed_limits,
        }
    }
}

impl From<Connection> for http::Connection {
    fn from(connection: Connection) -> Self {
        match connection {
            Connection::Offline => Self::Offline,
            Connection::Metered => Self::Metered,
            Connection::Free => Self::Free,
        }
    }
}

impl From<PlaceInfo> for Place {
    fn from(place: PlaceInfo) -> Self {
        Self {
            name: place.name,
            detail: place.detail,
            position: LatLon::new(place.latitude, place.longitude),
        }
    }
}

impl From<Place> for PlaceInfo {
    fn from(place: Place) -> Self {
        Self {
            name: place.name,
            detail: place.detail,
            latitude: place.position.lat,
            longitude: place.position.lon,
        }
    }
}

impl From<SavedPlaces> for engine::SavedPlaces {
    fn from(places: SavedPlaces) -> Self {
        Self {
            home: places.home.map(Into::into),
            work: places.work.map(Into::into),
            favourites: places.favourites.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Location> for Fix {
    fn from(location: Location) -> Self {
        Self {
            time_ms: location.time_ms,
            position: LatLon::new(location.latitude, location.longitude),
            accuracy_m: location.accuracy_m,
            speed_mps: location.speed_mps,
            course_deg: location.course_deg,
        }
    }
}

impl From<engine::Call> for HttpCall {
    fn from(call: engine::Call) -> Self {
        let headers = call.request.headers.into_iter();
        Self {
            id: call.id,
            url: call.request.url,
            headers: headers
                .map(|(name, value)| Header { name, value })
                .collect(),
            body: call.request.body,
            follow_redirects: call.follow_redirects,
            timeout_ms: call.request.timeout_ms,
        }
    }
}

impl From<HttpAnswer> for Response {
    fn from(answer: HttpAnswer) -> Self {
        let headers = answer.headers.into_iter();
        Self {
            status: answer.status,
            headers: headers
                .map(|header| (header.name.to_lowercase(), header.value))
                .collect(),
            body: answer.body,
            url: answer.url,
        }
    }
}

impl From<engine::Effect> for Effect {
    fn from(effect: engine::Effect) -> Self {
        match effect {
            engine::Effect::Speak(parts) => Self::Speak {
                parts: parts
                    .into_iter()
                    .map(|(text, language)| Spoken {
                        text,
                        language: language.map(Into::into),
                    })
                    .collect(),
            },
            engine::Effect::Chime => Self::Chime,
            engine::Effect::Save(data) => Self::Save { data },
            engine::Effect::Remember(place) => Self::Remember {
                place: place.into(),
            },
            engine::Effect::LinkFailed(problem) => Self::LinkFailed {
                reason: match problem {
                    engine::LinkProblem::NotUnderstood => LinkProblem::NotUnderstood,
                    engine::LinkProblem::NoConnection => LinkProblem::NoConnection,
                    engine::LinkProblem::NoPlace => LinkProblem::NoPlace,
                    engine::LinkProblem::SeveralPlaces => LinkProblem::SeveralPlaces,
                },
            },
            engine::Effect::Log(line) => Self::Log { line },
        }
    }
}

impl From<SearchState<'_>> for SearchResults {
    fn from(state: SearchState) -> Self {
        Self {
            text: state.text.into(),
            places: state.places.iter().cloned().map(Into::into).collect(),
            searching: state.searching,
            failed: state.failed,
        }
    }
}

impl From<RegionState> for Region {
    fn from(region: RegionState) -> Self {
        Self {
            id: region.id,
            country: region.countries.first().cloned().unwrap_or_default(),
            countries: region.countries,
            is_whole: region.is_whole,
            name: region.name,
            bytes: region.bytes,
            kept: region.kept as u32,
            count: region.count as u32,
            is_downloading: region.is_downloading,
        }
    }
}

pub fn status(engine: &Engine, now_ms: u64) -> Status {
    let guidance = engine.navigator().guidance(now_ms);
    let (lang, units) = (engine.lang(), engine.options().units);
    Status {
        dash: match engine.dash_state(now_ms) {
            engine::DashState::Absent => DashState::Absent,
            engine::DashState::Connecting => DashState::Connecting,
            engine::DashState::Waiting => DashState::Waiting,
            engine::DashState::Showing => DashState::Showing,
            engine::DashState::Contested => DashState::Contested,
        },
        has_position: engine.has_position(now_ms),
        wants_position: engine.wants_position(now_ms),
        alert: guidance
            .alert
            .map(|alert| nav::describe_alert(lang, units, alert)),
        traffic: match engine.trip() {
            None => ServiceState::Off,
            Some(trip) if trip.route().is_none() && trip.state != TripState::Failed => {
                ServiceState::Off
            }
            Some(trip) if trip.state == TripState::Failed => ServiceState::Failing,
            Some(trip) if trip.has_traffic(now_ms) => ServiceState::Working,
            Some(_) => ServiceState::Limited,
        },
        waze: match engine.waze_status() {
            None => ServiceState::Off,
            Some(waze::Status::Waiting { .. }) => ServiceState::Failing,
            Some(_) => ServiceState::Working,
        },
        map: engine.ground(now_ms).map(|ground| match ground {
            Ground::Complete => MapState::Complete,
            Ground::Coming => MapState::Coming,
            Ground::RoadsOnly => MapState::RoadsOnly,
            Ground::Unknown => MapState::Unknown,
        }),
        opening_link: engine.is_opening_link(),
        trip: engine.trip().map(|trip| {
            let route = trip.route();
            let has_arrived = guidance.route == Some(RouteState::Arrived);
            let outlook = guidance.outlook.as_ref();
            let outlook = outlook.filter(|_| route.is_some() && !has_arrived);
            let remaining_s = outlook.map(|outlook| outlook.remaining_s as u32);
            let left = outlook.map(|outlook| (outlook.remaining_m, outlook.remaining_s));
            let next = outlook.and_then(|outlook| outlook.next.as_ref());
            Trip {
                destination: trip.destination.clone().into(),
                phase: match trip.state {
                    _ if has_arrived => TripPhase::Arrived,
                    _ if guidance.route == Some(RouteState::WrongWay) => TripPhase::WrongWay,
                    TripState::Failed => TripPhase::Failed,
                    _ if !engine.has_position(now_ms) && route.is_none() => {
                        TripPhase::WaitingForPosition
                    }
                    TripState::Calculating => TripPhase::Calculating,
                    TripState::Ready if guidance.route == Some(RouteState::OffRoute) => {
                        TripPhase::Calculating
                    }
                    TripState::Ready => TripPhase::OnTheWay,
                },
                remaining_m: outlook.map(|outlook| outlook.remaining_m as u32),
                remaining_s,
                arrival_unix_s: (engine.unix_s(now_ms).zip(remaining_s))
                    .map(|(now_s, remaining_s)| now_s + i64::from(remaining_s)),
                next: if has_arrived {
                    Some(lang.pick("You have arrived", "Has llegado").into())
                } else {
                    next.map(|step| nav::describe_step(lang, units, step))
                },
                has_traffic: trip.has_traffic(now_ms),
                routes_id: trip.routes_id,
                routes: trip
                    .routes
                    .iter()
                    .enumerate()
                    .map(choice(trip, left))
                    .collect(),
            }
        }),
        overview_revision: engine.overview_revision(),
    }
}

pub fn overview(overview: &engine::Overview, lang: Lang, units: units::Units) -> Overview {
    let signs = overview.signs();
    let lines = overview.lines().into_iter().zip(&overview.routes);
    let route = |(index, (line, route)): (usize, (engine::RouteLine, &Arc<Route>))| RouteLine {
        duration_s: route.duration_s,
        chosen: index == overview.chosen,
        points: coordinates(&line.points),
        slow: line
            .traffic
            .iter()
            .map(|(level, points)| SlowStretch {
                is_jam: *level == Traffic::Jam,
                points: coordinates(points),
            })
            .collect(),
        label: line.apart.map(Into::into),
    };
    Overview {
        routes: lines.enumerate().map(route).collect(),
        sections: signs.sections.iter().map(|s| coordinates(s)).collect(),
        alerts: signs
            .alerts
            .iter()
            .map(|alert| sign(alert, lang, units))
            .collect(),
    }
}

fn sign(alert: &Alert, lang: Lang, units: units::Units) -> AlertSign {
    AlertSign {
        id: alert.id,
        kind: match alert.kind {
            AlertKind::SpeedCamera | AlertKind::MobileCamera | AlertKind::RedLightCamera => {
                SignKind::Camera
            }
            AlertKind::SectionStart | AlertKind::SectionEnd => SignKind::AverageSpeed,
            AlertKind::Police => SignKind::Police,
            AlertKind::Accident => SignKind::Accident,
            AlertKind::Jam => SignKind::Jam,
            AlertKind::RoadClosed => SignKind::RoadClosed,
            AlertKind::RoadWorks => SignKind::RoadWorks,
            AlertKind::StoppedVehicle
            | AlertKind::ObjectOnRoad
            | AlertKind::BadSurface
            | AlertKind::Weather
            | AlertKind::Hazard => SignKind::Hazard,
        },
        name: nav::name_alert(lang, units, alert),
        position: alert.position.into(),
    }
}

impl From<World> for Coordinate {
    fn from(position: World) -> Self {
        let position = position.to_lat_lon();
        Self {
            latitude: position.lat,
            longitude: position.lon,
        }
    }
}

fn coordinates(line: &[World]) -> Vec<Coordinate> {
    line.iter().copied().map(Into::into).collect()
}

/// `left`: metres and seconds that remain on the chosen one, when they are known. All routes share
/// what was ridden so far, or they would not be offered any more.
fn choice(
    trip: &engine::Trip,
    left: Option<(f64, f64)>,
) -> impl Fn((usize, &Arc<Route>)) -> RouteChoice {
    let chosen = trip.chosen;
    let (whole_m, whole_s) = trip.route().map_or((0.0, 0.0), |route| {
        (f64::from(route.length_m()), f64::from(route.duration_s))
    });
    let (left_m, left_s) = left.unwrap_or((whole_m, whole_s));
    move |(index, route)| {
        let extra_s = f64::from(route.duration_s) - whole_s;
        RouteChoice {
            summary: route.summary.clone(),
            length_m: (left_m + f64::from(route.length_m()) - whole_m) as u32,
            duration_s: (left_s + extra_s) as u32,
            extra_s: extra_s as i32,
            chosen: index == chosen,
        }
    }
}
