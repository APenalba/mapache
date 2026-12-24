use std::collections::VecDeque;

use super::guidance::{Guidance, ListedTurn, encode_list, list_covers};
use super::{Decoder, Frame, Pace, Quality, cut, encode};
use crate::units::Units;

/// Messages from the phone.
mod to_dash {
    pub const PICTURE: u8 = 0;
    pub const ARRIVAL: u8 = 1;
    pub const GUIDING: u8 = 2;
    pub const STREET: u8 = 3;
    pub const TURN_COUNT: u8 = 5;
    pub const ACTIVE_TURN: u8 = 6;
    pub const FAVOURITE_COUNT: u8 = 7;
    pub const FUEL_COUNT: u8 = 8;
    pub const HOME_SAVED: u8 = 10;
    pub const WORK_SAVED: u8 = 11;
    pub const READY: u8 = 12;
    pub const HAS_POSITION: u8 = 13;
    pub const ZOOM: u8 = 14;
    pub const CALCULATED: u8 = 15;
    pub const SPEED_LIMIT: u8 = 17;
    pub const STOPS: u8 = 18;
    pub const NEXT_TURN: u8 = 19;
    pub const PAUSED: u8 = 20;
    pub const NIGHT: u8 = 31;
    pub const APP_VERSION: u8 = 33;
    pub const HELLO: u8 = 81;
    pub const KEY: u8 = 84;
    pub const TURN: u8 = 97;
    pub const FAVOURITE: u8 = 98;
    pub const FUEL: u8 = 99;
}

/// Messages from the dash.
mod from_dash {
    pub const LIST_CHOICE: u8 = 48;
    pub const STOP_ROUTE: u8 = 49;
    pub const ZOOM_IN: u8 = 51;
    pub const ZOOM_OUT: u8 = 52;
    pub const GO_HOME: u8 = 53;
    pub const GO_WORK: u8 = 54;
    pub const SHOW: u8 = 55;
    pub const HIDE: u8 = 56;
    pub const SPEED: u8 = 65;
    pub const SERIAL: u8 = 66;
    pub const PICTURE_SHOWN: u8 = 80;
    pub const CHALLENGE: u8 = 83;
}

/// Every byte of the challenge is masked with this.
const CHALLENGE_MASK: u8 = 0x0A;
const PART_NUMBER: usize = 12;
/// Zoom level 7 of 26 and an empty scale text. The dash repeats a handlebar press only after this.
const ZOOM_ANSWER: [u8; 4] = [7, 26, 0, 0];
const DAY: u8 = 1;
const NIGHT: u8 = 2;
/// The dash expects the next turn again and again, also when nothing changed.
const REPEAT_TURN_MS: u64 = 1000;
const TURN_EVERY_MS: u64 = 500;
/// Every picture is answered, so a long silence means that the link is dead. The bike's speed keeps
/// coming also when the map stands still, so it proves nothing.
const DEAD_AFTER_MS: u64 = 8000;
/// Before the first answer the dash may still be starting, or be on another page.
const NEVER_ALIVE_AFTER_MS: u64 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Favourites,
    Fuel,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The dash accepted us. Pictures may go out.
    Ready {
        part_number: String,
    },
    /// The rider opened the map page.
    Shown,
    /// The rider left the map page, or the ignition is going off.
    Hidden,
    PictureShown {
        took_ms: u64,
        bytes: usize,
    },
    BikeSpeed {
        kmh: f32,
    },
    ZoomIn,
    ZoomOut,
    GoHome,
    GoWork,
    StopRoute,
    ListOpened(ListKind),
    ListChoice {
        list: ListKind,
        index: usize,
    },
    /// A message nobody has described yet.
    Unknown {
        command: u8,
        payload: Vec<u8>,
    },
}

/// What the dash can show by itself. Kept here because it forgets all of it on every pause.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    street: String,
    limit_kmh: Option<u8>,
    units: Units,
    night: bool,
    has_position: bool,
    home_saved: bool,
    work_saved: bool,
}

/// What the dash knows of the route.
#[derive(Default)]
struct Told {
    guiding: bool,
    /// The first turn of the list it has.
    list_from: Option<usize>,
    index: Option<usize>,
    arrival: Option<(u8, u8)>,
    next: Vec<u8>,
    next_ms: Option<u64>,
}

/// One connection to the dash, from the opening of the accessory to its loss.
pub struct Session {
    decoder: Decoder,
    outgoing: VecDeque<Vec<u8>>,
    events: VecDeque<Event>,
    pub pace: Pace,
    shown: Shown,
    /// The turns of the route with this number.
    route: Option<u32>,
    turns: Vec<ListedTurn>,
    told: Told,
    ready: bool,
    hidden: bool,
    has_answered: bool,
    /// The rider opened the map page, so pictures have to be answered.
    is_opened: bool,
    sequence: u16,
    last_heard_ms: u64,
    /// When the first picture since the last answer went out.
    unanswered_since_ms: Option<u64>,
}

impl Session {
    pub fn new(now_ms: u64, quality: Quality) -> Self {
        Self {
            decoder: Decoder::default(),
            outgoing: VecDeque::new(),
            events: VecDeque::new(),
            pace: Pace::new(quality),
            shown: Shown {
                street: String::new(),
                limit_kmh: None,
                units: Units::default(),
                night: true,
                has_position: false,
                home_saved: false,
                work_saved: false,
            },
            route: None,
            turns: vec![],
            told: Told::default(),
            ready: false,
            hidden: false,
            has_answered: false,
            is_opened: false,
            sequence: 0,
            last_heard_ms: now_ms,
            unanswered_since_ms: None,
        }
    }

    pub fn receive(&mut self, now_ms: u64, bytes: &[u8]) {
        self.last_heard_ms = now_ms;
        self.decoder.push(bytes);
        while let Some(frame) = self.decoder.next_frame() {
            self.handle(now_ms, frame);
        }
    }

    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// The next message to write, other than pictures.
    pub fn next_message(&mut self) -> Option<Vec<u8>> {
        self.outgoing.pop_front()
    }

    pub fn is_shown(&self) -> bool {
        self.ready && !self.hidden
    }

    pub fn wants_picture(&mut self, now_ms: u64) -> bool {
        self.is_shown() && self.pace.has_room(now_ms)
    }

    /// Wraps a JPEG for the dash and counts it as sent. Header and picture have to go out in one
    /// write: split, the link gets noticeably slower.
    pub fn picture(&mut self, now_ms: u64, jpeg: &[u8]) -> Vec<u8> {
        self.sequence = self.sequence.checked_add(1).unwrap_or(1);
        self.unanswered_since_ms.get_or_insert(now_ms);
        self.pace.sent(now_ms, self.sequence, jpeg.len());
        let mode = 3;
        let [low, high] = self.sequence.to_le_bytes();
        encode(to_dash::PICTURE, true, &[&[mode, low, high], jpeg])
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub fn is_dead(&self, now_ms: u64) -> bool {
        let silent_ms = now_ms.saturating_sub(self.last_heard_ms);
        let unanswered_ms = self
            .unanswered_since_ms
            .filter(|_| self.has_answered || self.is_opened)
            .map_or(0, |since_ms| now_ms.saturating_sub(since_ms));
        let patience_ms = if self.has_answered {
            DEAD_AFTER_MS
        } else {
            NEVER_ALIVE_AFTER_MS
        };
        // Nothing is sent to a hidden map, so nothing has to come back.
        !self.hidden && silent_ms.max(unanswered_ms) > patience_ms
    }

    pub fn damaged_frames(&self) -> u32 {
        self.decoder.damaged
    }

    pub fn set_street(&mut self, street: &str) {
        if self.shown.street != street {
            self.shown.street = street.into();
            self.when_ready(Self::send_street);
        }
    }

    pub fn set_limit(&mut self, limit_kmh: Option<u8>) {
        if self.shown.limit_kmh != limit_kmh {
            self.shown.limit_kmh = limit_kmh;
            self.when_ready(Self::send_limit);
        }
    }

    pub fn set_units(&mut self, units: Units) {
        if self.shown.units != units {
            self.shown.units = units;
            self.told.list_from = None;
            self.when_ready(Self::send_limit);
        }
    }

    pub fn set_night(&mut self, night: bool) {
        if self.shown.night != night {
            self.shown.night = night;
            self.when_ready(Self::send_night);
        }
    }

    pub fn set_has_position(&mut self, has_position: bool) {
        if self.shown.has_position != has_position {
            self.shown.has_position = has_position;
            self.when_ready(Self::send_has_position);
        }
    }

    pub fn set_saved_places(&mut self, home: bool, work: bool) {
        if (self.shown.home_saved, self.shown.work_saved) != (home, work) {
            (self.shown.home_saved, self.shown.work_saved) = (home, work);
            self.when_ready(Self::send_saved_places);
        }
    }

    /// The number of the route whose turns the dash gets.
    pub fn route(&self) -> Option<u32> {
        self.route
    }

    pub fn set_turns(&mut self, route: u32, turns: Vec<ListedTurn>) {
        self.route = Some(route);
        // The same roads with newer traffic need no new list.
        if self.turns != turns {
            self.turns = turns;
            self.told.list_from = None;
        }
    }

    /// Keeps the dash's own directions up to date, also while the map is hidden.
    pub fn guide(&mut self, now_ms: u64, guidance: Option<&Guidance>) {
        if !self.ready {
            return;
        }
        if self.told.guiding != guidance.is_some() {
            self.told.guiding = guidance.is_some();
            if self.told.guiding {
                const FINISHED: u8 = 255;
                self.send_value(to_dash::CALCULATED, FINISHED);
            }
            self.send_flag(to_dash::GUIDING, self.told.guiding);
        }
        let Some(guidance) = guidance else {
            // The dash forgets the route now, so it needs all of the next one.
            self.told = Told::default();
            return;
        };
        let knows_turn = |from| list_covers(from, guidance.index);
        if !self.told.list_from.is_some_and(knows_turn) {
            self.told.list_from = Some(guidance.index);
            self.told.index = None;
            self.send_turns(guidance.index);
        }
        if self.told.index != Some(guidance.index) {
            self.told.index = Some(guidance.index);
            let index = (guidance.index as u16).to_le_bytes();
            self.outgoing
                .push_back(encode(to_dash::ACTIVE_TURN, false, &[&index]));
        }
        if let Some((hour, minute)) = guidance.arrival
            && self.told.arrival != guidance.arrival
        {
            self.told.arrival = guidance.arrival;
            let minutes = u32::from(hour) * 60 + u32::from(minute);
            self.send_data(to_dash::ARRIVAL, &[&minutes.to_le_bytes()]);
            self.send_value(to_dash::STOPS, 0);
        }
        let next = guidance.encode(self.shown.units);
        let patience_ms = if next == self.told.next {
            REPEAT_TURN_MS
        } else {
            TURN_EVERY_MS
        };
        let last_ms = self.told.next_ms;
        if last_ms.is_none_or(|last_ms| now_ms >= last_ms + patience_ms) {
            self.send_data(to_dash::NEXT_TURN, &[&next]);
            (self.told.next, self.told.next_ms) = (next, Some(now_ms));
        }
    }

    /// Fills one of the dash's lists with names and metres. The dash shows at most 30 entries.
    pub fn show_list<'a>(
        &mut self,
        list: ListKind,
        entries: impl IntoIterator<Item = (&'a str, f64)>,
    ) {
        let (count, item, id) = match list {
            ListKind::Favourites => (to_dash::FAVOURITE_COUNT, to_dash::FAVOURITE, 3u16),
            ListKind::Fuel => (to_dash::FUEL_COUNT, to_dash::FUEL, 4),
        };
        let entries: Vec<_> = entries.into_iter().take(30).collect();
        self.send_data(count, &[&[entries.len() as u8, 0, 0]]);
        for (index, (name, distance_m)) in entries.into_iter().enumerate() {
            let name = cut(name, 64);
            let (distance, unit) = self.shown.units.distance(distance_m);
            self.send_data(
                item,
                &[
                    &(index as u16).to_le_bytes(),
                    &id.to_le_bytes(),
                    &[0, name.len() as u8, unit.len() as u8],
                    &distance.to_le_bytes(),
                    unit.as_bytes(),
                    name.as_bytes(),
                ],
            );
        }
    }

    fn handle(&mut self, now_ms: u64, frame: Frame) {
        let first = frame.payload.first().copied();
        let event = match (frame.command, &frame.payload[..]) {
            (from_dash::SERIAL, _) => {
                // Also a dash that greets again: until it has the new key it takes no pictures.
                (self.ready, self.has_answered, self.is_opened) = (false, false, false);
                self.unanswered_since_ms = None;
                self.pace.forget_pictures();
                self.send_value(to_dash::HELLO, 1);
                self.send_data(to_dash::APP_VERSION, &[&[0x1C, 7, 0, 1, 0, 0, 0, 0]]);
                return;
            }
            (from_dash::CHALLENGE, challenge) => {
                let clear: Vec<u8> = challenge.iter().map(|b| b ^ CHALLENGE_MASK).collect();
                let Some((part_number, key)) = clear.split_at_checked(PART_NUMBER) else {
                    return;
                };
                self.send_data(to_dash::KEY, &[key]);
                (self.ready, self.hidden) = (true, false);
                self.set_up();
                Event::Ready {
                    part_number: String::from_utf8_lossy(part_number)
                        .trim_end_matches('\0')
                        .into(),
                }
            }
            (from_dash::PICTURE_SHOWN, &[low, high, ..]) => {
                (self.has_answered, self.unanswered_since_ms) = (true, None);
                let sequence = u16::from_le_bytes([low, high]);
                match self.pace.acknowledged(now_ms, sequence) {
                    Some((took_ms, bytes)) => Event::PictureShown { took_ms, bytes },
                    None => return,
                }
            }
            (from_dash::SPEED, &[unit, low, high, ..]) => {
                let speed = f32::from(u16::from_le_bytes([low, high]));
                let kmh = if unit == 1 { speed * 1.609_34 } else { speed };
                Event::BikeSpeed { kmh }
            }
            (from_dash::SHOW, _) => match first {
                Some(3) => Event::ListOpened(ListKind::Favourites),
                Some(4) => Event::ListOpened(ListKind::Fuel),
                Some(1) | None if self.ready => {
                    (self.hidden, self.has_answered, self.is_opened) = (false, false, true);
                    self.unanswered_since_ms = None;
                    self.pace.forget_pictures();
                    self.set_up();
                    Event::Shown
                }
                _ => Event::Unknown {
                    command: frame.command,
                    payload: frame.payload,
                },
            },
            (from_dash::HIDE, _) => match first {
                Some(1) | None => {
                    self.hidden = true;
                    self.outgoing.push_back(encode(to_dash::PAUSED, false, &[]));
                    Event::Hidden
                }
                _ => Event::Unknown {
                    command: frame.command,
                    payload: frame.payload,
                },
            },
            (command @ (from_dash::ZOOM_IN | from_dash::ZOOM_OUT), _) => {
                self.send_data(to_dash::ZOOM, &[&ZOOM_ANSWER]);
                if command == from_dash::ZOOM_IN {
                    Event::ZoomIn
                } else {
                    Event::ZoomOut
                }
            }
            (from_dash::LIST_CHOICE, &[low, high, list, ..]) => Event::ListChoice {
                list: if list == 4 {
                    ListKind::Fuel
                } else {
                    ListKind::Favourites
                },
                index: u16::from_le_bytes([low, high]).into(),
            },
            (from_dash::GO_HOME, _) => Event::GoHome,
            (from_dash::GO_WORK, _) => Event::GoWork,
            (from_dash::STOP_ROUTE, _) => Event::StopRoute,
            (82, _) => return,
            (command, _) => Event::Unknown {
                command,
                payload: frame.payload,
            },
        };
        self.events.push_back(event);
    }

    /// The order this dash accepted on every try.
    pub fn set_up(&mut self) {
        self.send_flag(to_dash::GUIDING, self.told.guiding);
        self.told = Told {
            guiding: self.told.guiding,
            ..Told::default()
        };
        self.send_night();
        self.send_saved_places();
        self.send_has_position();
        self.send_flag(to_dash::READY, false);
        self.send_data(to_dash::ZOOM, &[&ZOOM_ANSWER]);
        self.send_street();
        self.send_limit();
        self.send_flag(to_dash::READY, true);
    }

    /// Also while the map is hidden: the dash has other views that show the street and the turns.
    fn when_ready(&mut self, send: impl FnOnce(&mut Self)) {
        if self.ready {
            send(self);
        }
    }

    fn send_night(&mut self) {
        let light = if self.shown.night { NIGHT } else { DAY };
        self.send_value(to_dash::NIGHT, light);
    }

    fn send_has_position(&mut self) {
        self.send_flag(to_dash::HAS_POSITION, self.shown.has_position);
    }

    fn send_saved_places(&mut self) {
        self.send_flag(to_dash::HOME_SAVED, self.shown.home_saved);
        self.send_flag(to_dash::WORK_SAVED, self.shown.work_saved);
    }

    fn send_street(&mut self) {
        let street = match cut(&self.shown.street, 64) {
            // An empty text brings back the dash's own word "Road".
            "" => " ",
            street => street,
        };
        let message = encode(to_dash::STREET, true, &[street.as_bytes()]);
        self.outgoing.push_back(message);
    }

    fn send_limit(&mut self) {
        let units = self.shown.units;
        let limit = f32::from(units.speed(self.shown.limit_kmh.unwrap_or(0).into()));
        let unit = units.speed_unit();
        self.send_data(
            to_dash::SPEED_LIMIT,
            &[&limit.to_le_bytes(), &[unit.len() as u8], unit.as_bytes()],
        );
    }

    /// In one write, as the dash is used to.
    fn send_turns(&mut self, from: usize) {
        let (header, turns) = encode_list(&self.turns, from, self.shown.units);
        let mut list = encode(to_dash::TURN_COUNT, true, &[&header]);
        for turn in turns {
            list.extend(encode(to_dash::TURN, true, &[&turn]));
        }
        self.outgoing.push_back(list);
    }

    fn send_flag(&mut self, command: u8, on: bool) {
        self.send_value(command, on.into());
    }

    fn send_value(&mut self, command: u8, value: u8) {
        self.outgoing
            .push_back(encode(command, false, &[&[value, 0]]));
    }

    fn send_data(&mut self, command: u8, payload: &[&[u8]]) {
        self.outgoing.push_back(encode(command, true, payload));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message as the dash would send it.
    fn dash(command: u8, payload: &[u8]) -> Vec<u8> {
        encode(command, false, &[payload])
    }

    fn sent(session: &mut Session) -> Vec<Frame> {
        let mut decoder = Decoder::default();
        while let Some(message) = session.next_message() {
            decoder.push(&message);
        }
        std::iter::from_fn(|| decoder.next_frame()).collect()
    }

    fn connected() -> Session {
        let mut session = Session::new(0, Quality::Balanced);
        session.receive(0, &dash(66, b"0000000000"));
        let challenge: Vec<u8> = b"006-B4160-00\x01\x02\x03\x04"
            .iter()
            .map(|b| b ^ 10)
            .collect();
        session.receive(10, &dash(83, &challenge));
        session
    }

    #[test]
    fn shakes_hands_and_restores_the_dash_after_a_pause() {
        let mut session = connected();
        session.set_street("Rue de l'Église");
        session.set_limit(Some(50));
        let first = sent(&mut session);
        assert_eq!(first[0].command, 81);
        assert_eq!(
            (first[2].command, &first[2].payload[..]),
            (84, &[1, 2, 3, 4][..])
        );
        assert_eq!(
            session.next_event(),
            Some(Event::Ready {
                part_number: "006-B4160-00".into()
            })
        );
        assert!(session.wants_picture(20));

        session.receive(30, &dash(56, &[1, 0]));
        assert!(!session.wants_picture(40));
        session.set_limit(Some(30));
        let hidden: Vec<_> = sent(&mut session).iter().map(|f| f.command).collect();
        assert_eq!(hidden, [20, 17]);
        assert!(
            !session.is_dead(600_000),
            "a hidden map is allowed to be silent"
        );

        session.receive(50, &dash(55, &[1, 0]));
        let restored = sent(&mut session);
        let payload_of = |command| {
            let frame = restored.iter().find(|frame| frame.command == command);
            frame.unwrap().payload.clone()
        };
        assert_eq!(payload_of(3), "Rue de l'Église".as_bytes());
        assert_eq!(
            payload_of(17),
            [&30f32.to_le_bytes()[..], b"\x04km/h"].concat()
        );
        assert!(session.wants_picture(60));
    }

    #[test]
    fn turns_go_on_while_the_map_is_hidden() {
        let mut session = connected();
        let turn = ListedTurn {
            icon: 35,
            text: "Calle Mayor".into(),
            leg_m: 200.0,
        };
        session.set_turns(1, vec![turn; 3]);
        let mut guidance = Guidance {
            icon: 35,
            distance_m: 200.0,
            road: "Calle Mayor".into(),
            remaining_m: 900.0,
            remaining_min: 2,
            arrival: Some((18, 45)),
            index: 0,
        };
        let told = |session: &mut Session, now_ms, guidance: &Guidance| {
            session.guide(now_ms, Some(guidance));
            sent(session).iter().map(|f| f.command).collect::<Vec<_>>()
        };
        sent(&mut session);
        let all = [15, 2, 5, 97, 97, 97, 6, 1, 18, 19];
        assert_eq!(told(&mut session, 0, &guidance), all);
        session.receive(30, &dash(56, &[1, 0]));
        sent(&mut session);
        guidance.index = 1;
        assert_eq!(told(&mut session, 100, &guidance), [6]);
        assert_eq!(told(&mut session, 1000, &guidance), [19]);
        assert!(!session.wants_picture(1000));

        session.receive(1100, &dash(55, &[1, 0]));
        sent(&mut session);
        assert_eq!(told(&mut session, 1100, &guidance)[0], 5);
        session.guide(1200, None);
        assert_eq!(sent(&mut session)[0].payload, [0, 0]);
    }

    #[test]
    fn answers_every_button_and_cuts_names_between_characters() {
        let mut session = connected();
        sent(&mut session);
        for command in [51, 52, 51] {
            session.receive(100, &dash(command, &[]));
        }
        let answers = sent(&mut session);
        assert!(
            answers
                .iter()
                .all(|a| a.command == 14 && a.payload == [7, 26, 0, 0])
        );
        assert_eq!(answers.len(), 3);

        session.set_street(&"é".repeat(40));
        session.set_street(&format!("a{}", "é".repeat(40)));
        let streets = sent(&mut session);
        assert_eq!(streets[0].payload.len(), 64);
        assert_eq!(streets[1].payload.len(), 63);
        assert!(std::str::from_utf8(&streets[1].payload).is_ok());
    }

    #[test]
    fn picture_numbers_skip_zero_when_they_wrap() {
        let mut session = connected();
        session.sequence = u16::MAX - 1;
        assert_eq!(session.picture(0, b"jpeg")[16..19], [3, 0xFF, 0xFF]);
        assert_eq!(session.picture(0, b"jpeg")[16..19], [3, 1, 0]);
    }

    #[test]
    fn a_change_of_units_reaches_the_dash() {
        let mut session = connected();
        session.set_limit(Some(48));
        sent(&mut session);
        session.set_units(Units::Feet);
        let messages = sent(&mut session);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].command, to_dash::SPEED_LIMIT);
        assert_eq!(messages[0].payload[..], *b"\0\0\xF0\x41\x03mph");
    }

    #[test]
    fn speed_does_not_keep_a_frozen_map_alive() {
        let mut session = connected();
        session.picture(100, b"jpeg");
        session.receive(150, &dash(80, &[1, 0]));
        session.picture(200, b"jpeg");
        session.receive(8000, &dash(65, &[0, 80, 0]));
        assert!(!session.is_dead(8200));
        assert!(session.is_dead(8201));
        session.receive(8300, &dash(80, &[2, 0]));
        assert!(!session.is_dead(8300));
    }

    #[test]
    fn a_map_that_never_moves_after_coming_back_is_dead() {
        let is_dead = |is_opened: bool| {
            let mut session = connected();
            if is_opened {
                session.receive(100, &dash(55, &[1, 0]));
            }
            session.picture(200, b"jpeg");
            session.receive(20_000, &dash(65, &[0, 80, 0]));
            assert!(!session.is_dead(20_200));
            session.is_dead(20_201)
        };
        assert!(is_dead(true));
        assert!(!is_dead(false), "the dash may be on another page");
    }

    #[test]
    fn a_new_handshake_and_show_forget_old_pictures() {
        let mut session = connected();
        session.picture(20, b"jpeg");
        session.receive(30, &dash(55, &[1, 0]));
        assert!(session.pace.is_idle());
        assert!(session.wants_picture(31));

        session.receive(40, &dash(66, b"0000000000"));
        assert!(!session.is_ready());
        assert!(session.pace.is_idle());
        assert!(!session.wants_picture(41));
    }
}
