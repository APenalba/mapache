use super::Scene;
use crate::draw::canvas::Canvas;
use crate::draw::{hud, map, trial};
use crate::jpeg::{Encoder, Planes};

/// A still picture gets one sharp version after this long, and then one a second so that the dash
/// and the link stay awake.
const SHARPEN_AFTER_MS: u64 = 350;
const REPEAT_EVERY_MS: u64 = 1000;
const SHARP_BYTES: usize = 9000;

/// Draws and packs pictures. It keeps the last one, to send nothing when nothing changed.
#[derive(Default)]
pub struct Painter {
    canvas: Canvas,
    planes: Planes,
    /// One for each kind of picture, because each goes on from the strength of the last one.
    moving: Encoder,
    sharp: Encoder,
    last: Vec<u8>,
    changed_ms: u64,
    sent_ms: u64,
    is_sharp: bool,
    jpeg: Vec<u8>,
}

impl Painter {
    /// The picture to send now, or `None` when the dash already shows it.
    pub fn next(&mut self, now_ms: u64, scene: &Scene) -> Option<&[u8]> {
        self.draw(now_ms, scene);
        let is_test = scene.trial.is_some();
        if self.canvas.rgba() != self.last {
            self.last.clear();
            self.last.extend_from_slice(self.canvas.rgba());
            self.changed_ms = now_ms;
            self.is_sharp = false;
        } else if !is_test {
            let is_still = now_ms >= self.changed_ms + SHARPEN_AFTER_MS;
            let is_due = now_ms >= self.sent_ms + REPEAT_EVERY_MS;
            if !is_still || (self.is_sharp && !is_due) {
                return None;
            }
            self.is_sharp = true;
        }
        self.sent_ms = now_ms;
        self.planes.fill_from_rgba(self.canvas.rgba());
        let (encoder, target) = if self.is_sharp {
            (&mut self.sharp, SHARP_BYTES)
        } else {
            (&mut self.moving, scene.target)
        };
        encoder.encode_to_size(&self.planes, target, &mut self.jpeg);
        Some(&self.jpeg)
    }

    /// A sharp picture for the phone's own screen.
    pub fn preview(&mut self, now_ms: u64, scene: &Scene) -> &[u8] {
        self.draw(now_ms, scene);
        self.planes.fill_from_rgba(self.canvas.rgba());
        self.sharp
            .encode_to_size(&self.planes, SHARP_BYTES, &mut self.jpeg);
        &self.jpeg
    }

    /// The last picture sent.
    pub fn shown(&self) -> &[u8] {
        &self.jpeg
    }

    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    fn draw(&mut self, now_ms: u64, scene: &Scene) {
        let palette = if scene.night { &map::NIGHT } else { &map::DAY };
        match (&scene.trial, &scene.map) {
            (Some(card), _) => return trial::draw(&mut self.canvas, card, now_ms),
            (None, Some(view)) => map::draw(&mut self.canvas, view, palette),
            (None, None) => map::blank(&mut self.canvas, palette),
        }
        hud::draw(&mut self.canvas, &scene.hud);
    }
}
