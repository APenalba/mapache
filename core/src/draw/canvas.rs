//! Shapes and text in plain colours on a picture of the dash's size.

use std::collections::HashMap;

use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

pub const WIDTH: u32 = 480;
pub const HEIGHT: u32 = 240;

const FONT: &[u8] = include_bytes!("../../fonts/BarlowSemiCondensed-SemiBold.ttf");

/// `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour(pub u32);

impl From<Colour> for tiny_skia::Color {
    fn from(Colour(rgb): Colour) -> Self {
        let [_, r, g, b] = rgb.to_be_bytes();
        Self::from_rgba8(r, g, b, 255)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

pub struct Canvas {
    pixels: Pixmap,
    font: Face<'static>,
    glyphs: HashMap<char, Glyph>,
}

/// An outline in font units, `y` up.
struct Glyph {
    outline: Option<Path>,
    advance: f32,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            pixels: Pixmap::new(WIDTH, HEIGHT).expect("the size is not zero"),
            font: Face::parse(FONT, 0).expect("the font is part of the program"),
            glyphs: HashMap::new(),
        }
    }
}

impl Canvas {
    pub fn rgba(&self) -> &[u8] {
        self.pixels.data()
    }

    pub fn clear(&mut self, colour: Colour) {
        self.pixels.fill(colour.into());
    }

    pub fn fill(&mut self, path: &Path, colour: Colour, transform: Transform) {
        self.pixels
            .fill_path(path, &paint(colour), FillRule::EvenOdd, transform, None);
    }

    /// Strokes with round joins. `width` is in the path's own units.
    pub fn stroke(&mut self, path: &Path, colour: Colour, width: f32, transform: Transform) {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        self.pixels
            .stroke_path(path, &paint(colour), &stroke, transform, None);
    }

    pub fn rect(&mut self, x: f32, y: f32, width: f32, height: f32, colour: Colour) {
        if let Some(rect) = Rect::from_xywh(x, y, width, height) {
            self.pixels
                .fill_rect(rect, &paint(colour), Transform::identity(), None);
        }
    }

    pub fn disc(&mut self, x: f32, y: f32, radius: f32, colour: Colour) {
        if let Some(circle) = PathBuilder::from_circle(x, y, radius) {
            self.fill(&circle, colour, Transform::identity());
        }
    }

    /// Writes a line of text with its baseline at `y`.
    pub fn text(&mut self, text: &str, x: f32, y: f32, size: f32, align: Align, colour: Colour) {
        let scale = size / f32::from(self.font.units_per_em());
        let mut pen = match align {
            Align::Left => x,
            Align::Centre => x - self.text_width(text, size) / 2.0,
            Align::Right => x - self.text_width(text, size),
        };
        let paint = paint(colour);
        for character in text.chars() {
            let glyph = glyph(&mut self.glyphs, &self.font, character);
            if let Some(outline) = &glyph.outline {
                let place = Transform::from_row(scale, 0.0, 0.0, -scale, pen, y);
                self.pixels
                    .fill_path(outline, &paint, FillRule::Winding, place, None);
            }
            pen += glyph.advance * scale;
        }
    }

    pub fn text_width(&mut self, text: &str, size: f32) -> f32 {
        let scale = size / f32::from(self.font.units_per_em());
        let advance = |c| glyph(&mut self.glyphs, &self.font, c).advance;
        text.chars().map(advance).sum::<f32>() * scale
    }

    /// `text`, or as much of its start as fits in `width`, ending in an ellipsis.
    pub fn fitting(&mut self, text: &str, size: f32, width: f32) -> String {
        if self.text_width(text, size) <= width {
            return text.into();
        }
        let mut short = text.to_string();
        while short.pop().is_some() {
            let candidate = format!("{}…", short.trim_end());
            if self.text_width(&candidate, size) <= width {
                return candidate;
            }
        }
        short
    }
}

fn paint(colour: Colour) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(colour.into());
    paint
}

fn glyph<'a>(
    cache: &'a mut HashMap<char, Glyph>,
    font: &Face<'static>,
    character: char,
) -> &'a Glyph {
    cache.entry(character).or_insert_with(|| {
        let id = font.glyph_index(character).unwrap_or(GlyphId(0));
        let mut pen = Pen(PathBuilder::new());
        font.outline_glyph(id, &mut pen);
        Glyph {
            outline: pen.0.finish(),
            advance: font.glyph_hor_advance(id).unwrap_or(0).into(),
        }
    })
}

struct Pen(PathBuilder);

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}
