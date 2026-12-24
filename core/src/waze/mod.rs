//! What other drivers report around the rider, read from Waze with an anonymous user.

mod proto;
mod server;
mod wire;

use crate::alert::Alert;
use crate::geo::{Fix, LatLon};
use crate::http::{Failure, Request, Response};
use server::Server;
use std::collections::HashSet;
use wire::{Account, Area, News, Problem, Session, blur};

const MINUTE_MS: u64 = 60_000;
const ASK_EVERY_MS: u64 = 30_000;
/// The server forgets a session that has been quiet for longer.
const SESSION_IDLE_MS: u64 = 100_000;
/// How far ahead to look, in time.
const AHEAD_S: f64 = 300.0;
/// A traffic light is shorter.
const PARKED_AFTER_MS: u64 = 3 * MINUTE_MS;
const PARKED_WITHIN_M: f64 = 100.0;
/// Old warnings shown as current are worse than none.
const FORGET_AFTER_MS: u64 = 10 * MINUTE_MS;

const NOTHING_GIVEN: Problem = Problem::Other(Failure::Unexpected("answer without what was asked"));

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Connecting,
    Reading,
    /// Standing still, so nothing is asked.
    Parked,
    Waiting {
        until_ms: u64,
        reason: Failure,
    },
}

#[derive(Clone, Copy)]
enum Step {
    Register,
    LogIn,
    Ask,
}

struct Live {
    server: Server,
    session: Session,
    started_ms: u64,
    asked: u32,
    /// The server only sends what changes from one view to the next.
    in_view: HashSet<u64>,
}

pub struct Waze {
    account: Account,
    /// The one for where the rider is.
    server: Server,
    live: Option<Live>,
    in_flight: Option<Step>,
    alerts: Vec<Alert>,
    previous_view: HashSet<u64>,
    revision: u64,
    status: Status,
    next_ms: u64,
    answered_ms: u64,
    /// Where and when the rider last was somewhere new.
    moved: Option<(LatLon, u64)>,
    /// Failures in a row.
    unreachable: u32,
    refused: u32,
    expired: u32,
}

impl Waze {
    /// `random` identifies this installation when there is no saved account.
    pub fn new(random: [u8; 16], saved_account: Option<&[u8]>) -> Self {
        Self {
            account: saved_account.and_then(Account::load).unwrap_or(Account {
                installation: random,
                users: Default::default(),
            }),
            server: Server::default(),
            live: None,
            in_flight: None,
            alerts: Vec::new(),
            previous_view: HashSet::new(),
            revision: 0,
            status: Status::Connecting,
            next_ms: 0,
            answered_ms: 0,
            moved: None,
            unreachable: 0,
            refused: 0,
            expired: 0,
        }
    }

    pub fn alerts(&self) -> &[Alert] {
        &self.alerts
    }

    /// Changes whenever the alerts do.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// The anonymous user, to be kept across starts and as private as a password.
    pub fn saved_account(&self) -> Option<Vec<u8>> {
        self.account.save()
    }

    /// Drops the reports that are too old to show. Call it also while nothing is asked.
    pub fn tick(&mut self, now_ms: u64) {
        if now_ms.saturating_sub(self.answered_ms) > FORGET_AFTER_MS && !self.alerts.is_empty() {
            self.alerts.clear();
            self.revision += 1;
        }
    }

    /// Call it about once a second. Every request must be answered through
    /// [`Waze::on_response`], also when it fails. The server may take 11 seconds.
    pub fn poll(&mut self, now_ms: u64, fix: &Fix) -> Option<Request> {
        self.tick(now_ms);
        let moved_ms = match self.moved {
            Some((place, since)) if place.distance_to(fix.position) < PARKED_WITHIN_M => since,
            _ => {
                self.moved = Some((fix.position, now_ms));
                now_ms
            }
        };
        if self.in_flight.is_some() || now_ms < self.next_ms {
            return None;
        }
        if now_ms.saturating_sub(moved_ms) > PARKED_AFTER_MS {
            self.status = Status::Parked;
            return None;
        }

        self.server = Server::at(fix.position);
        self.live.take_if(|live| live.server != self.server);
        let answered_ms = self.answered_ms;
        self.live.take_if(|live| {
            now_ms.saturating_sub(answered_ms.max(live.started_ms)) > SESSION_IDLE_MS
        });
        let (step, request) = match &mut self.live {
            Some(live) => {
                self.status = Status::Reading;
                let first = live.asked == 0;
                live.asked += 1;
                let area = area(fix, live.asked.is_multiple_of(2));
                let from = first.then_some(fix.position);
                (Step::Ask, live.session.ask(live.asked + 1, area, from))
            }
            None => {
                self.status = Status::Connecting;
                match self.account.log_in(fix.position) {
                    Some(request) => (Step::LogIn, request),
                    None => (Step::Register, self.account.register(fix.position)),
                }
            }
        };
        self.in_flight = Some(step);
        Some(request)
    }

    pub fn on_response(&mut self, now_ms: u64, response: &Response) {
        let Some(step) = self.in_flight.take() else {
            return;
        };
        let outcome = match (step, response.status) {
            (Step::Ask, 400..=428 | 430..=499) => Err(Problem::Expired),
            (Step::LogIn, 401) => Err(Problem::UnknownUser),
            _ => wire::read(response),
        };
        let done = outcome.and_then(|news| match step {
            Step::Register => self.keep_user(news),
            Step::LogIn => self.start_session(now_ms, news, response),
            Step::Ask => self.merge(now_ms, news),
        });
        if let Err(problem) = done {
            self.fail(now_ms, step, response.status != 0, problem);
        }
    }

    fn keep_user(&mut self, news: News) -> Result<(), Problem> {
        self.account.users[self.server as usize] = Some(news.user.ok_or(NOTHING_GIVEN)?);
        Ok(())
    }

    fn start_session(
        &mut self,
        now_ms: u64,
        news: News,
        response: &Response,
    ) -> Result<(), Problem> {
        let (id, key) = news.session.ok_or(NOTHING_GIVEN)?;
        self.live = Some(Live {
            server: self.server,
            session: Session::new(self.server, id, key, response),
            started_ms: now_ms,
            asked: 0,
            in_view: HashSet::new(),
        });
        Ok(())
    }

    fn merge(&mut self, now_ms: u64, news: News) -> Result<(), Problem> {
        let Some(live) = &mut self.live else {
            return Ok(());
        };
        let before = self.alerts.clone();
        for id in news.removed {
            live.in_view.remove(&id);
        }
        for alert in news.added {
            live.in_view.insert(alert.id);
            match self.alerts.iter_mut().find(|known| known.id == alert.id) {
                Some(known) => *known = alert,
                None => self.alerts.push(alert),
            }
        }
        // Two views take turns, so a report is over when it is missing from both.
        self.alerts.retain(|alert| {
            live.in_view.contains(&alert.id) || self.previous_view.contains(&alert.id)
        });
        self.previous_view.clone_from(&live.in_view);
        // A new session looks at both views in a row.
        if live.asked > 1 {
            self.next_ms = now_ms + ASK_EVERY_MS;
        }
        self.revision += u64::from(self.alerts != before);
        self.answered_ms = now_ms;
        (self.unreachable, self.refused, self.expired) = (0, 0, 0);
        Ok(())
    }

    fn fail(&mut self, now_ms: u64, step: Step, is_answered: bool, problem: Problem) {
        // The server believes we got the lost answer. Only a new session repeats it.
        self.live = None;
        let reason = match problem {
            Problem::Expired => {
                self.expired += 1;
                if self.expired == 1 {
                    return;
                }
                Failure::Refused
            }
            Problem::UnknownUser => {
                self.account.users[self.server as usize] = None;
                Failure::Refused
            }
            Problem::Other(reason) => reason,
        };
        // A failed registration may still have made a user: trying again soon would pile them up. With no
        // answer at all, most likely the request never got there.
        let is_registering = matches!(step, Step::Register) && is_answered;
        let wait_ms = if reason == Failure::Refused || is_registering {
            self.refused += 1;
            5 * MINUTE_MS * 3u64.pow(self.refused.min(5) - 1)
        } else {
            self.unreachable += 1;
            MINUTE_MS / 4 * 2u64.pow(self.unreachable.min(5) - 1)
        };
        self.next_ms = now_ms + wait_ms;
        self.status = Status::Waiting {
            until_ms: self.next_ms,
            reason,
        };
    }
}

/// The surroundings, or the stretch to be ridden in the next minutes. The server thins out the
/// reports of a large view, so two small ones show more than one that holds both.
fn area(fix: &Fix, far: bool) -> Area {
    let speed = f64::from(fix.speed_mps.unwrap_or_default()).max(0.0);
    let (from_m, to_m) = if far {
        (2_500.0, (speed * AHEAD_S).clamp(7_500.0, 15_000.0))
    } else {
        (-1_000.0, 3_000.0)
    };
    let half = (to_m - from_m) / 2.0;
    let (east, north) = match fix.course_deg {
        Some(course) => f64::from(course).to_radians().sin_cos(),
        None => (0.0, 0.0),
    };
    let shift = (from_m + to_m) / 2.0;
    let centre = fix
        .position
        .to_world()
        .moved_by(east * shift, -north * shift)
        .to_lat_lon();
    // Standing still, the middle of the view is the rider.
    let centre = LatLon::new(blur(centre.lat), blur(centre.lon)).to_world();
    let north_west = centre.moved_by(-half, -half).to_lat_lon();
    let south_east = centre.moved_by(half, half).to_lat_lon();
    Area([
        north_west.lon,
        south_east.lat,
        south_east.lon,
        north_west.lat,
    ])
}

#[cfg(test)]
mod tests;
