use std::collections::VecDeque;

use super::{Decoder, Frame, Pace, encode};

/// Messages from the phone.
mod to_dash {
    pub const PICTURE: u8 = 0;
    pub const GUIDING: u8 = 2;
    pub const STREET: u8 = 3;
    pub const FAVOURITE_COUNT: u8 = 7;
    pub const FUEL_COUNT: u8 = 8;
    pub const HOME_SAVED: u8 = 10;
    pub const WORK_SAVED: u8 = 11;
    pub const READY: u8 = 12;
    pub const HAS_POSITION: u8 = 13;
    pub const ZOOM: u8 = 14;
    pub const SPEED_LIMIT: u8 = 17;
    pub const GUIDANCE: u8 = 19;
    pub const PAUSED: u8 = 20;
    pub const NIGHT: u8 = 31;
    pub const APP_VERSION: u8 = 33;
    pub const HELLO: u8 = 81;
    pub const KEY: u8 = 84;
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
/// Every picture is answered, so a long silence means that the link is dead.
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
    night: bool,
    home_saved: bool,
    work_saved: bool,
    guidance: Option<Vec<u8>>,
}

/// One connection to the dash, from the opening of the accessory to its loss.
pub struct Session {
    decoder: Decoder,
    outgoing: VecDeque<Vec<u8>>,
    events: VecDeque<Event>,
    pub pace: Pace,
    shown: Shown,
    ready: bool,
    hidden: bool,
    has_answered: bool,
    sequence: u16,
    last_heard_ms: u64,
}

impl Session {
    pub fn new(now_ms: u64) -> Self {
        Self {
            decoder: Decoder::default(),
            outgoing: VecDeque::new(),
            events: VecDeque::new(),
            pace: Pace::default(),
            shown: Shown {
                street: String::new(),
                limit_kmh: None,
                night: true,
                home_saved: false,
                work_saved: false,
                guidance: None,
            },
            ready: false,
            hidden: false,
            has_answered: false,
            sequence: 0,
            last_heard_ms: now_ms,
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
        self.pace.sent(now_ms, self.sequence);
        // Mode 0 leaves room for the dash's own turn panel, mode 3 is a plain map.
        let mode = if self.shown.guidance.is_some() { 0 } else { 3 };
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
        let patience_ms = if self.has_answered {
            DEAD_AFTER_MS
        } else {
            NEVER_ALIVE_AFTER_MS
        };
        // Nothing is sent to a hidden map, so nothing has to come back.
        !self.hidden && now_ms.saturating_sub(self.last_heard_ms) > patience_ms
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

    pub fn set_night(&mut self, night: bool) {
        if self.shown.night != night {
            self.shown.night = night;
            self.when_ready(|session| session.send_flag(to_dash::NIGHT, session.shown.night));
        }
    }

    pub fn set_saved_places(&mut self, home: bool, work: bool) {
        if (self.shown.home_saved, self.shown.work_saved) != (home, work) {
            (self.shown.home_saved, self.shown.work_saved) = (home, work);
            self.when_ready(Self::send_saved_places);
        }
    }

    /// Shows the dash's own turn panel with an already encoded message, or hides it.
    pub fn set_guidance(&mut self, guidance: Option<Vec<u8>>) {
        if self.shown.guidance != guidance {
            let toggled = self.shown.guidance.is_some() != guidance.is_some();
            self.shown.guidance = guidance;
            self.when_ready(|session| session.send_guidance(toggled));
        }
    }

    /// Fills one of the dash's lists. The dash shows at most 30 entries.
    pub fn show_list<'a>(
        &mut self,
        list: ListKind,
        entries: impl IntoIterator<Item = (&'a str, f32)>,
    ) {
        let (count, item, id) = match list {
            ListKind::Favourites => (to_dash::FAVOURITE_COUNT, to_dash::FAVOURITE, 3u16),
            ListKind::Fuel => (to_dash::FUEL_COUNT, to_dash::FUEL, 4),
        };
        let entries: Vec<_> = entries.into_iter().take(30).collect();
        self.send_data(count, &[&[entries.len() as u8, 0, 0]]);
        for (index, (name, distance_km)) in entries.into_iter().enumerate() {
            let name = cut(name, 64);
            let unit = "km";
            self.send_data(
                item,
                &[
                    &(index as u16).to_le_bytes(),
                    &id.to_le_bytes(),
                    &[0, name.len() as u8, unit.len() as u8],
                    &distance_km.to_le_bytes(),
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
                self.has_answered = true;
                let sequence = u16::from_le_bytes([low, high]);
                match self.pace.acknowledged(now_ms, sequence) {
                    Some(took_ms) => Event::PictureShown { took_ms },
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
                    (self.hidden, self.has_answered) = (false, false);
                    self.set_up();
                    Event::Shown
                }
                _ => Event::Unknown {
                    command: frame.command,
                    payload: frame.payload,
                },
            },
            (from_dash::HIDE, _) => match first {
                Some(content) if content != 1 => return,
                _ => {
                    self.hidden = true;
                    self.outgoing.clear();
                    self.outgoing.push_back(encode(to_dash::PAUSED, false, &[]));
                    Event::Hidden
                }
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
    fn set_up(&mut self) {
        self.send_flag(to_dash::GUIDING, self.shown.guidance.is_some());
        self.send_flag(to_dash::NIGHT, self.shown.night);
        self.send_saved_places();
        self.send_flag(to_dash::HAS_POSITION, true);
        self.send_flag(to_dash::READY, false);
        self.send_data(to_dash::ZOOM, &[&ZOOM_ANSWER]);
        self.send_street();
        self.send_limit();
        self.send_guidance(false);
        self.send_flag(to_dash::READY, true);
    }

    fn when_ready(&mut self, send: impl FnOnce(&mut Self)) {
        if self.is_shown() {
            send(self);
        }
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
        let limit = f32::from(self.shown.limit_kmh.unwrap_or(0));
        self.send_data(to_dash::SPEED_LIMIT, &[&limit.to_le_bytes(), &[4], b"km/h"]);
    }

    fn send_guidance(&mut self, toggled: bool) {
        if toggled {
            self.send_flag(to_dash::GUIDING, self.shown.guidance.is_some());
        }
        if let Some(guidance) = &self.shown.guidance {
            let message = encode(to_dash::GUIDANCE, true, &[guidance]);
            self.outgoing.push_back(message);
        }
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

/// The longest start of `text` that fits in `max` bytes without splitting a character.
fn cut(text: &str, max: usize) -> &str {
    &text[..text.floor_char_boundary(max)]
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
        let mut session = Session::new(0);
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
        assert_eq!(sent(&mut session).len(), 1, "only the answer to the pause");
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
}
