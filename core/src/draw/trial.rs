//! The pictures of the guided test.

use tiny_skia::{PathBuilder, Transform};

use super::canvas::{Align, Canvas, Colour, HEIGHT, WIDTH};

const GROUND: Colour = Colour(0x101418);
const INK: Colour = Colour(0xFFFFFF);
const DIM: Colour = Colour(0x46515C);
const BLUE: Colour = Colour(0x2F9BFF);

#[derive(Clone, Debug, PartialEq)]
pub struct TrialCard {
    pub number: usize,
    pub count: usize,
    pub text: String,
    pub remaining_s: u32,
    pub grid: bool,
    /// What the zoom buttons mean, during a question.
    pub answers: &'static str,
}

pub fn draw(canvas: &mut Canvas, card: &TrialCard, moment: u64) {
    canvas.clear(GROUND);
    if card.grid {
        grid(canvas);
    } else {
        bends(canvas, moment);
    }
    canvas.rect(64.0, 40.0, 352.0, 144.0, Colour(0x000000));
    let number = card.number.to_string();
    canvas.text(&number, 76.0, 104.0, 72.0, Align::Left, BLUE);
    let of = match card.remaining_s {
        0 => format!("/{}", card.count),
        seconds => format!("/{}  {seconds} s", card.count),
    };
    let width = canvas.text_width(&number, 72.0);
    canvas.text(&of, 80.0 + width, 104.0, 24.0, Align::Left, DIM);
    canvas.text(card.answers, 404.0, 72.0, 22.0, Align::Right, INK);
    for (index, line) in wrap(canvas, &card.text, 20.0, 330.0)
        .iter()
        .take(3)
        .enumerate()
    {
        let y = 128.0 + index as f32 * 23.0;
        canvas.text(line, 76.0, y, 20.0, Align::Left, INK);
    }
}

/// Lines every 20 pixels, with their numbers along the edges.
fn grid(canvas: &mut Canvas) {
    for x in (0..WIDTH).step_by(20) {
        let colour = if x % 100 == 0 { INK } else { DIM };
        canvas.rect(x as f32, 0.0, 1.0, HEIGHT as f32, colour);
    }
    for y in (0..HEIGHT).step_by(20) {
        let colour = if y % 100 == 0 { INK } else { DIM };
        canvas.rect(0.0, y as f32, WIDTH as f32, 1.0, colour);
    }
    for x in (40..WIDTH).step_by(80) {
        let text = x.to_string();
        canvas.text(&text, x as f32 + 3.0, 16.0, 16.0, Align::Left, INK);
        canvas.text(&text, x as f32 + 3.0, 237.0, 16.0, Align::Left, INK);
    }
    for y in (40..HEIGHT - 20).step_by(40) {
        let text = y.to_string();
        canvas.text(&text, 3.0, y as f32 + 16.0, 16.0, Align::Left, INK);
        canvas.text(&text, 477.0, y as f32 + 16.0, 16.0, Align::Right, INK);
    }
}

/// Lines that move like a map does, to have something to compress.
fn bends(canvas: &mut Canvas, moment: u64) {
    let shift = (moment / 25 % 160) as f32;
    for index in -1..8 {
        let x = index as f32 * 80.0 + shift / 2.0;
        let mut path = PathBuilder::new();
        path.move_to(x, 0.0);
        path.cubic_to(x + 90.0, 80.0, x - 90.0, 160.0, x + 20.0, 240.0);
        if let Some(path) = path.finish() {
            canvas.stroke(&path, DIM, 5.0, Transform::identity());
        }
        let y = index as f32 * 80.0 + shift;
        canvas.rect(0.0, y, WIDTH as f32, 4.0, DIM);
    }
}

fn wrap(canvas: &mut Canvas, text: &str, size: f32, width: f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let line = lines.last_mut().expect("starts with one line");
        let longer = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if canvas.text_width(&longer, size) <= width {
            *line = longer;
        } else {
            lines.push(word.into());
        }
    }
    lines
}
