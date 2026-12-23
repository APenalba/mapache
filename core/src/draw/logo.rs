//! The logo, shown until there is a position to draw a map around.

use std::sync::LazyLock;

use tiny_skia::{Path, PathBuilder, Transform};

use super::canvas::{Align, Canvas, Colour};

/// Also the source of the app's icon, see `scripts/build-icon.sh`.
const LOGO: &str = include_str!("../../images/logo.svg");
const SIDE: f32 = 1024.0;

const GROUND: Colour = Colour(0x0E1329);
const FACE: Colour = Colour(0xD4D0E9);
const GLOW: Colour = Colour(0x3EF0B4);

/// The face and what glows in it. The first shape of the file is the background.
static SHAPES: LazyLock<[Option<Path>; 2]> = LazyLock::new(|| {
    let mut shapes = LOGO.split(" d=\"").skip(2).map(path);
    [(); 2].map(|()| shapes.next().flatten())
});

/// Clear of the dash's own buttons and street bar, and of the notice on the right.
pub fn draw(canvas: &mut Canvas) {
    canvas.clear(GROUND);
    let scale = 192.0 / SIDE;
    let place = Transform::from_row(scale, 0.0, 0.0, scale, 80.0, 0.0);
    for (shape, colour) in SHAPES.iter().zip([FACE, GLOW]) {
        if let Some(shape) = shape {
            canvas.fill(shape, colour, place);
        }
    }
    canvas.text("Mapache", 464.0, 64.0, 48.0, Align::Right, GLOW);
}

/// Reads the few commands the file uses: M, L, H, C and Z, with absolute coordinates.
fn path(data: &str) -> Option<Path> {
    let mut rest = data.split('"').next()?;
    let mut path = PathBuilder::new();
    while !rest.is_empty() {
        let (command, after) = rest.split_at_checked(1)?;
        let end = after.find(|c: char| c.is_ascii_alphabetic());
        let (numbers, next) = after.split_at(end.unwrap_or(after.len()));
        let numbers: Vec<f32> = numbers
            .split_whitespace()
            .filter_map(|number| number.parse().ok())
            .collect();
        match (command, &numbers[..]) {
            ("M", &[x, y]) => path.move_to(x, y),
            ("L", &[x, y]) => path.line_to(x, y),
            ("H", &[x]) => path.line_to(x, path.last_point()?.y),
            ("C", &[x1, y1, x2, y2, x, y]) => path.cubic_to(x1, y1, x2, y2, x, y),
            ("Z", []) => path.close(),
            _ => return None,
        }
        rest = next;
    }
    path.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_shape_of_the_file() {
        assert!(SHAPES.iter().all(Option::is_some));
    }
}
