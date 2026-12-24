//! What Waze's own app and its server say to each other, limited to reading reports.
//! Ported from SABRE Plus (MIT), with field names checked against waze-stuff (MIT).

use super::proto::{Message, Writer};
use super::server::Server;
use crate::alert::{Alert, AlertKind};
use crate::geo::LatLon;
use crate::http::{Failure, Request, Response};

const APP_VERSION: &str = "5.17.1.0";
/// The server holds a request for up to 11 seconds when it has no news.
const TIMEOUT_MS: u32 = 15_000;
const PROTOCOL: u64 = 234;
/// As opposed to a comment, or to another driver's report of the same thing.
const PRIMARY: u64 = 0;

pub struct Account {
    pub installation: [u8; 16],
    /// Name and password of the anonymous user each server gave us.
    pub users: [Option<(String, String)>; Server::COUNT],
}

pub struct Session {
    server: Server,
    id: u64,
    key: String,
    cookies: String,
}

/// Degrees: west, south, east, north.
#[derive(Clone, Copy)]
pub struct Area(pub [f64; 4]);

/// What an answer holds that matters here.
#[derive(Default)]
pub struct News {
    pub user: Option<(String, String)>,
    pub session: Option<(u64, String)>,
    pub added: Vec<Alert>,
    /// Reports that are over, but also those the last question left out of view.
    pub removed: Vec<u64>,
}

pub enum Problem {
    /// The session is over: log in again.
    Expired,
    /// The anonymous user does not exist any more.
    UnknownUser,
    Other(Failure),
}

impl Account {
    pub fn load(saved: &[u8]) -> Option<Self> {
        let saved = Message::parse(saved)?;
        let user = |field| Some((saved.text(field)?.into(), saved.text(field + 1)?.into()));
        Some(Self {
            installation: saved.bytes(1)?.try_into().ok()?,
            users: [user(2), user(4), user(6)],
        })
    }

    pub fn save(&self) -> Option<Vec<u8>> {
        let mut saved = Writer::default().bytes(1, self.installation);
        for (user, field) in self.users.iter().zip([2, 4, 6]) {
            if let Some((name, password)) = user {
                saved = saved.bytes(field, name).bytes(field + 1, password);
            }
        }
        self.users
            .iter()
            .any(Option::is_some)
            .then(|| saved.finish())
    }

    pub fn register(&self, near: LatLon) -> Request {
        let register = line(2219, Writer::default());
        let body = format!("{}\n{register}", self.introduction(near));
        request(Server::at(near), "static", APP_VERSION, 1, body)
    }

    pub fn log_in(&self, near: LatLon) -> Option<Request> {
        let server = Server::at(near);
        let (name, password) = self.users[server as usize].as_ref()?;
        let user = Writer::default().bytes(1, name).bytes(2, password);
        let login = Writer::default().bytes(1, user.finish()).number(3, 0);
        let body = format!("{}\n{}", self.introduction(near), line(2744, login));
        let mut request = request(server, "login", &format!("waze/{APP_VERSION}"), 1, body);
        request
            .headers
            .push(("x-waze-wait-timeout".into(), "8500".into()));
        Some(request)
    }

    fn introduction(&self, near: LatLon) -> String {
        let id = u128::from_be_bytes(self.installation);
        let id = format!(
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            id >> 96,
            id >> 80 & 0xffff,
            id >> 64 & 0xffff,
            id >> 48 & 0xffff,
            id & 0xffff_ffff_ffff
        );
        let micro = |degrees: f64| (blur(degrees) * 1e6).round() as i64 as u64;
        let position = Writer::default()
            .number(101, micro(near.lon))
            .number(102, micro(near.lat));
        let client = Writer::default()
            .number(1, PROTOCOL)
            .bytes(3, APP_VERSION)
            .bytes(4, position.finish())
            .bytes(16, "en")
            .bytes(17, id)
            .number(18, 21) // iPhone
            .number(19, 1); // the main app
        line(2184, client)
    }
}

impl Session {
    pub fn new(server: Server, id: u64, key: String, login: &Response) -> Self {
        // iOS joins repeated headers with commas.
        let headers = login
            .headers
            .iter()
            .filter(|(name, _)| name == "set-cookie");
        let cookies: Vec<_> = headers
            .flat_map(|(_, cookies)| cookies.split(','))
            .filter_map(|cookie| cookie.split(';').next())
            .map(str::trim)
            .filter(|cookie| cookie.contains('='))
            .collect();
        let cookies = cookies.join("; ");
        Self {
            server,
            id,
            key,
            cookies,
        }
    }

    /// Asks for the reports in `area`. The first question of a session also says where we are.
    pub fn ask(&self, sequence: u32, area: Area, from: Option<LatLon>) -> Request {
        let mut body = String::new();
        if let Some(LatLon { lat, lon }) = from {
            let (lat, lon) = (blur(lat), blur(lon));
            body = format!("SeeMe,1,2,T,T,T,1,-1,1,7\nSetMood,1\nLocation,{lon},{lat}\n");
        }
        let [west, south, east, north] = area.0;
        let (lon, lat) = ((west + east) / 2.0, (south + north) / 2.0);
        let corners = format!(
            "{west:.6},{north:.6},{east:.6},{north:.6},{east:.6},{south:.6},{west:.6},{south:.6}"
        );
        body += &format!("MapDisplayed,{corners},{lon:.6},{lat:.6},67186,{corners}");

        let uid = Writer::default().number(1, self.id).bytes(2, &self.key);
        let mut request = request(self.server, "command", APP_VERSION, sequence, body);
        request.headers.extend([
            ("x-waze-wait-timeout".into(), "10500".into()),
            ("uid".into(), base64(&uid.finish())),
        ]);
        if !self.cookies.is_empty() {
            request
                .headers
                .push(("cookie".into(), self.cookies.clone()));
        }
        request
    }
}

fn request(server: Server, path: &str, agent: &str, sequence: u32, body: String) -> Request {
    let headers = [
        ("user-agent", agent),
        ("content-type", "binary/octet-stream"),
        ("cache-control", "no-cache"),
        ("x-waze-network-version", "3"),
        ("sequence-number", &sequence.to_string()),
    ];
    Request {
        url: format!("{}{path}", server.address()),
        headers: headers.map(|(k, v)| (k.into(), v.into())).into(),
        body: Some(body.into_bytes()),
        timeout_ms: Some(TIMEOUT_MS),
    }
}

/// About a hundred metres: enough to find what is around without giving the exact place away.
pub fn blur(degrees: f64) -> f64 {
    (degrees * 1e3).round() / 1e3
}

fn line(field: u64, content: Writer) -> String {
    let element = Writer::default().bytes(field, content.finish());
    let batch = Writer::default().bytes(1001, element.finish());
    format!("ProtoBase64,{}", base64(&batch.finish()))
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk
            .iter()
            .fold(0, |group, byte| group << 8 | usize::from(*byte))
            << (8 * (3 - chunk.len()));
        for digit in 0..4 {
            text.push(if digit <= chunk.len() {
                DIGITS[group >> (18 - 6 * digit) & 63].into()
            } else {
                '='
            });
        }
    }
    text
}

pub fn read(response: &Response) -> Result<News, Problem> {
    let body = response.success().map_err(Problem::Other)?;
    let damaged = || Problem::Other(Failure::Unexpected("damaged answer"));
    if body.is_empty() {
        return Err(Problem::Other(Failure::Unexpected("empty answer")));
    }
    let batch = Message::parse(body).ok_or_else(damaged)?;
    let mut news = News::default();
    for element in batch.all(1001) {
        let element = Message::parse(element).ok_or_else(damaged)?;
        if let Some(error) = element.message(2003) {
            check_server_error(&error)?;
        }
        if let Some(error) = element.message(2224) {
            return Err(login_problem(&error));
        }
        if let Some(user) = element.message(2220) {
            news.user = user
                .text(1)
                .zip(user.text(2))
                .map(|(name, password)| (name.into(), password.into()));
        }
        if let Some(login) = element.message(2745) {
            if let Some(error) = login.message(2) {
                return Err(login_problem(&error));
            }
            news.session = login
                .message(1)
                .and_then(|session| Some((session.number(1)?, session.text(3)?.into())));
        }
        if let Some(action) = element.message(2708) {
            news.added.extend(action.message(1).and_then(report));
        }
        let command = element.text(2001).unwrap_or_default();
        if let Some(id) = command.strip_prefix("RmAlert,") {
            news.removed.extend(id.trim().parse::<u64>());
        }
    }
    Ok(news)
}

/// Errors that arrive inside a successful answer.
fn check_server_error(error: &Message) -> Result<(), Problem> {
    let text = error.text(10102).unwrap_or_default().to_lowercase();
    let expired = [
        "relogin",
        "unknown userid",
        "secretkey missing",
        "secret key missing",
    ];
    if expired.iter().any(|reason| text.contains(reason)) {
        return Err(Problem::Expired);
    }
    match error.number(10101) {
        Some(400..=499) => Err(Problem::Other(Failure::Refused)),
        // Negative codes read as huge numbers and are only informative, like those under 400.
        Some(500..=599) => Err(Problem::Other(Failure::Unreachable)),
        _ => Ok(()),
    }
}

fn login_problem(error: &Message) -> Problem {
    match error.number(2) {
        Some(1) => Problem::UnknownUser,
        None | Some(0 | 2) => Problem::Other(Failure::Unreachable),
        _ => Problem::Other(Failure::Refused),
    }
}

fn report(report: Message) -> Option<Alert> {
    let info = report.message(2)?;
    let details = report.message(3);
    let detail = |field| details.as_ref()?.number(field);
    if detail(2).is_some_and(|kind| kind != PRIMARY) {
        return None;
    }
    let position = info.message(3)?;
    let degrees = |field| Some(f64::from(position.number(field)? as i32) / 1e6);
    let position = LatLon::new(degrees(102)?, degrees(101)?);
    if position.lat.abs() > 85.0 || position.lon.abs() > 180.0 {
        return None;
    }
    let kind = kind(
        info.number(1).unwrap_or_default(),
        info.number(2).unwrap_or_default(),
    )?;
    // The road's bearing in the direction of the traffic concerned, or -1.
    let heading = info.number(6).filter(|degrees| *degrees < 360);
    Some(Alert {
        id: report.number(1)?,
        kind,
        position: position.to_world(),
        heading_deg: heading.map(|degrees| degrees as f32),
        limit_kmh: None,
        confirmations: detail(9).unwrap_or_default().min(u16::MAX.into()) as u16,
    })
}

/// `None` for what is not a report about the road, for speed bumps and the like, and for fixed
/// cameras, which come from our own list.
fn kind(kind: u64, detail: u64) -> Option<AlertKind> {
    Some(match (kind, detail) {
        (2, 203) => AlertKind::MobileCamera,
        (2, _) => AlertKind::Police,
        (3, _) => AlertKind::Accident,
        (4, _) => AlertKind::Jam,
        (13 | 14 | 19, _) => AlertKind::RoadClosed,
        (8, _) | (6, 623) => AlertKind::RoadWorks,
        (16, _) | (6, 607 | 624) => AlertKind::StoppedVehicle,
        (6, 604 | 606) => AlertKind::ObjectOnRoad,
        (6, 605 | 621 | 622) | (100, 2001) => AlertKind::BadSurface,
        (100, _) | (6, 603 | 610..=619) => AlertKind::Weather,
        (6 | 101, _) => AlertKind::Hazard,
        _ => return None,
    })
}
