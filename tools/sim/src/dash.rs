//! The bike's side of the link: handshake, picture checks and answers as slow as the real ones.

use std::collections::{BTreeSet, HashMap, VecDeque};

use trazada_core::link::{Decoder, encode};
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
}

impl LinkModel {
    /// The best second seen on an MT-07: 25 pictures of 1.6 KB.
    pub const QUICK: Self = Self {
        fixed_ms: 22.0,
        ms_per_kb: 8.0,
        delay_ms: 30.0,
    };
    /// Half an hour of riding with an app that also recorded the phone's screen. Which part of it
    /// was the dash's is not known.
    pub const BUSY: Self = Self {
        fixed_ms: 56.0,
        ms_per_kb: 4.4,
        delay_ms: 37.0,
    };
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
    link_free_ms: f32,
    last_picture_ms: u64,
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
            link_free_ms: 0.0,
            last_picture_ms: 0,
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
        self.link_free_ms = 0.0;
        self.say(now_ms + 60, 66, b"0000000000");
    }

    pub fn say(&mut self, at_ms: u64, command: u8, payload: &[u8]) {
        self.answers
            .push_back((at_ms, encode(command, false, &[payload])));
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
                84 if frame.payload != [0x11, 0x22, 0x33, 0x44] => {
                    self.problems.insert("wrong key".into());
                }
                command => {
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
        self.link_free_ms = start + self.model.fixed_ms + self.model.ms_per_kb * kb;
        let answer_ms = (self.link_free_ms + self.model.delay_ms) as u64;
        self.say(answer_ms, 80, &[low, high]);
        self.pictures.push(Picture {
            at_ms: answer_ms,
            bytes: jpeg.len(),
            jpeg: jpeg.to_vec(),
        });
    }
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
