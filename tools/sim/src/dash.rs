//! The bike's side of the link: handshake, picture checks and answers as slow as the real ones.

use std::collections::{BTreeSet, HashMap, VecDeque};

use mapache_core::link::{Decoder, encode};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;

const WIDTH: usize = 480;
const HEIGHT: usize = 240;
const LONGEST_PICTURE: usize = 64 * 1024;

/// How long a picture takes: a fixed part, a part per byte, and the wait for the answer.
#[derive(Clone, Copy)]
pub struct LinkModel {
    fixed_ms: f32,
    ms_per_kb: f32,
    delay_ms: f32,
    /// With the stalls, slow spells and losses of a real ride.
    troubled: bool,
}

impl LinkModel {
    /// The best second seen on an MT-07: 25 pictures of 1.6 KB.
    pub const QUICK: Self = Self {
        fixed_ms: 22.0,
        ms_per_kb: 8.0,
        delay_ms: 30.0,
        troubled: false,
    };
    /// As two rides on an MT-07: half of the stretches of ten seconds with a picture above 400 ms,
    /// one in six with one above 1200 ms, and some spells of three pictures a second. Answers get
    /// lost more often than there, so that a short ride has one.
    pub const RIDE: Self = Self {
        troubled: true,
        ..Self::QUICK
    };
    /// Half an hour of riding with an app that also recorded the phone's screen. Which part of it
    /// was the dash's is not known.
    pub const BUSY: Self = Self {
        fixed_ms: 56.0,
        ms_per_kb: 4.4,
        delay_ms: 37.0,
        troubled: false,
    };

    /// What a picture costs at this time without counting its bytes.
    fn fixed_ms(&self, now_ms: u64) -> f32 {
        const SPELL_EVERY_MS: u64 = 200_000;
        const SPELL_MS: u64 = 20_000;
        let since_spell_ms = (now_ms + SPELL_EVERY_MS / 2) % SPELL_EVERY_MS;
        if !self.troubled || since_spell_ms >= SPELL_MS {
            self.fixed_ms
        } else if (now_ms / SPELL_EVERY_MS).is_multiple_of(2) {
            300.0
        } else {
            100.0
        }
    }

    /// The next time that everything stands still, and for how long.
    fn stall_after(&self, now_ms: u64) -> (u64, f32) {
        const EVERY_MS: u64 = 17_000;
        if !self.troubled {
            return (u64::MAX, 0.0);
        }
        let number = now_ms / EVERY_MS + 1;
        let is_long = number.is_multiple_of(4);
        (number * EVERY_MS, if is_long { 1300.0 } else { 450.0 })
    }

    fn loses(&self, picture: usize) -> bool {
        self.troubled && picture % 1500 == 1499
    }
}

pub struct Picture {
    pub at_ms: u64,
    pub bytes: usize,
    pub jpeg: Vec<u8>,
}

pub struct Dash {
    model: LinkModel,
    decoder: Decoder,
    answers: VecDeque<(u64, Vec<u8>)>,
    /// The phone has the right key.
    greeted: bool,
    hidden_ms: Option<u64>,
    link_free_ms: f32,
    last_picture_ms: u64,
    stall: (u64, f32),
    pub pictures: Vec<Picture>,
    /// The latest text, limit and so on, by command.
    pub shown: HashMap<u8, Vec<u8>>,
    pub problems: BTreeSet<String>,
}

impl Dash {
    pub fn switched_on(now_ms: u64, model: LinkModel) -> Self {
        let mut dash = Self {
            model,
            decoder: Decoder::new(LONGEST_PICTURE),
            answers: VecDeque::new(),
            greeted: false,
            hidden_ms: None,
            link_free_ms: 0.0,
            last_picture_ms: 0,
            stall: model.stall_after(now_ms),
            pictures: vec![],
            shown: HashMap::new(),
            problems: BTreeSet::new(),
        };
        dash.restart(now_ms);
        dash
    }

    /// A new session: whatever was on its way is lost.
    pub fn restart(&mut self, now_ms: u64) {
        self.decoder = Decoder::new(LONGEST_PICTURE);
        self.answers.clear();
        (self.greeted, self.hidden_ms) = (false, None);
        self.link_free_ms = 0.0;
        self.say(now_ms + 60, 66, b"0000000000");
    }

    pub fn say(&mut self, at_ms: u64, command: u8, payload: &[u8]) {
        self.answers
            .push_back((at_ms, encode(command, false, &[payload])));
    }

    /// The rider opens another page of the dash, or comes back to the map.
    pub fn show_map(&mut self, now_ms: u64, shown: bool) {
        self.hidden_ms = (!shown).then_some(now_ms);
        self.say(now_ms, if shown { 55 } else { 56 }, &[1, 0]);
    }

    /// What the phone can read by now.
    pub fn read(&mut self, now_ms: u64) -> Vec<u8> {
        let mut bytes = vec![];
        self.answers.retain(|(at_ms, message)| {
            let due = *at_ms <= now_ms;
            if due {
                bytes.extend_from_slice(message);
            }
            !due
        });
        bytes
    }

    pub fn write(&mut self, now_ms: u64, bytes: &[u8]) {
        self.decoder.push(bytes);
        while let Some(frame) = self.decoder.next_frame() {
            match frame.command {
                0 => self.picture(now_ms, &frame.payload),
                81 => {
                    let part: Vec<u8> = b"006-B4160-00\x11\x22\x33\x44"
                        .iter()
                        .map(|byte| byte ^ 10)
                        .collect();
                    self.say(now_ms + 70, 83, &part);
                }
                84 => {
                    self.greeted = frame.payload == [0x11, 0x22, 0x33, 0x44];
                    if !self.greeted {
                        self.problems.insert("wrong key".into());
                    }
                }
                command => {
                    if !has_right_length(command, &frame.payload) {
                        self.problems.insert(format!("message {command} is cut"));
                    }
                    self.shown.insert(command, frame.payload);
                }
            }
        }
        if self.decoder.damaged > 0 {
            self.problems.insert("damaged frame".into());
        }
    }

    fn picture(&mut self, now_ms: u64, payload: &[u8]) {
        let Some((&[_, low, high], jpeg)) = payload.split_first_chunk() else {
            self.problems.insert("picture without a header".into());
            return;
        };
        if !self.greeted {
            self.problems.insert("picture before the greeting".into());
            return;
        }
        // Those on their way when the map was left are fine.
        if self.hidden_ms.is_some_and(|since| now_ms > since + 100) {
            self.problems.insert("picture for a hidden map".into());
        }
        if let Err(problem) = check(jpeg) {
            self.problems.insert(problem);
        }
        let start = if now_ms.saturating_sub(self.last_picture_ms) > 1000 {
            now_ms as f32 + 300.0
        } else {
            self.link_free_ms.max(now_ms as f32)
        };
        self.last_picture_ms = now_ms;
        let kb = payload.len() as f32 / 1024.0;
        self.link_free_ms = start + self.model.fixed_ms(now_ms) + self.model.ms_per_kb * kb;
        let (stall_ms, lasts_ms) = self.stall;
        if now_ms >= stall_ms {
            self.link_free_ms += lasts_ms;
            self.stall = self.model.stall_after(now_ms);
        }
        let answer_ms = (self.link_free_ms + self.model.delay_ms) as u64;
        if !self.model.loses(self.pictures.len()) {
            self.say(answer_ms, 80, &[low, high]);
        }
        self.pictures.push(Picture {
            at_ms: answer_ms,
            bytes: jpeg.len(),
            jpeg: jpeg.to_vec(),
        });
    }
}

/// Whether the lengths a message gives for its texts add up to its own.
fn has_right_length(command: u8, payload: &[u8]) -> bool {
    let texts = |places: &[usize]| -> usize {
        let length = |place: &usize| payload.get(*place).map_or(0, |length| (*length).into());
        places.iter().map(length).sum()
    };
    let right = match command {
        1 => 4,
        17 => 5 + texts(&[4]),
        19 => 17 + texts(&[5, 6, 11, 16]),
        31 => 2,
        97 => 9 + texts(&[3, 4]),
        98 | 99 => 11 + texts(&[5, 6]),
        _ => return true,
    };
    payload.len() == right
}

/// Everything the real dash is known to insist on, and a decoder that did not come from us.
fn check(jpeg: &[u8]) -> Result<(), String> {
    if !jpeg.starts_with(&[0xFF, 0xD8]) || !jpeg.ends_with(&[0xFF, 0xD9]) {
        return Err("not a whole JPEG".into());
    }
    let mut rest = &jpeg[2..];
    while let [0xFF, marker, high, low, ..] = *rest {
        let length = usize::from(u16::from_be_bytes([high, low])) + 2;
        let segment = rest.get(..length).ok_or("segment too long")?;
        match marker {
            0xC0 => {
                let expected = [8, 0, 240, 1, 224, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1];
                if segment[4..] != expected {
                    return Err(format!("frame header {:?}", &segment[4..]));
                }
            }
            0xC4 | 0xDB | 0xE0 => {}
            0xDA => break,
            _ => return Err(format!("marker {marker:02X}")),
        }
        rest = &rest[length..];
    }
    decode(jpeg).map(|_| ())
}

/// RGB pixels.
pub fn decode(jpeg: &[u8]) -> Result<Vec<u8>, String> {
    let mut decoder = JpegDecoder::new(ZCursor::new(jpeg));
    let pixels = decoder.decode().map_err(|error| format!("{error:?}"))?;
    if pixels.len() != WIDTH * HEIGHT * 3 {
        return Err("wrong picture size".into());
    }
    Ok(pixels)
}
