//! What is written over the map: only what the dash does not say by itself.
//!
//! With a route the dash puts a panel with the next turn and the arrival on the left of the picture,
//! and it always writes the street below. All it covers are the zoom buttons: x 3 to 45, y 98 to 193.

use tiny_skia::{PathBuilder, Transform};

use super::canvas::{Align, Canvas, Colour, HEIGHT, WIDTH};
use crate::alert::AlertKind;
use crate::route::Turn;

const CARD: Colour = Colour(0x000000);
const INK: Colour = Colour(0xFFFFFF);
const RED: Colour = Colour(0xD8232A);
const BLUE: Colour = Colour(0x1E63D0);
const AMBER: Colour = Colour(0xF0A000);
const CARD_HEIGHT: f32 = 64.0;
const RULE: Colour = Colour(0x5A646E);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hud {
    /// The turn right after the next one, when there is no time to look twice, and the word for it.
    pub then: Option<(&'static str, Turn)>,
    pub alert: Option<AlertCard>,
    /// Over the limit: shown as a red frame, seen without reading.
    pub speeding: bool,
    /// Something the rider should know, such as a lost GPS signal.
    pub notice: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AlertCard {
    pub kind: AlertKind,
    pub distance: String,
    pub limit_kmh: Option<u8>,
    /// Average speed so far inside a controlled section.
    pub average_kmh: Option<u16>,
}

pub fn draw(canvas: &mut Canvas, hud: &Hud) {
    if hud.speeding {
        // Whole blocks of the JPEG, which stay sharp and cost next to nothing.
        let (width, height) = (WIDTH as f32, HEIGHT as f32);
        canvas.rect(0.0, 0.0, width, 8.0, RED);
        canvas.rect(0.0, 0.0, 8.0, height, RED);
        canvas.rect(width - 8.0, 0.0, 8.0, height, RED);
        canvas.rect(0.0, height - 8.0, width, 8.0, RED);
    }
    if let Some((word, turn)) = hud.then {
        // Whole blocks of the JPEG, which stay flat and cost next to nothing.
        let width = ((canvas.text_width(word, 26.0) + 68.0) / 16.0).ceil() * 16.0;
        canvas.rect(0.0, 0.0, width, CARD_HEIGHT, CARD);
        canvas.text(word, 12.0, 41.0, 26.0, Align::Left, INK);
        turn_arrow(canvas, turn, width - 30.0, 32.0, 0.9);
    }
    if let Some(card) = &hud.alert {
        alert_card(canvas, card);
    }
    if let Some(notice) = &hud.notice {
        let notice = canvas.fitting(notice, 22.0, 330.0);
        let width = canvas.text_width(&notice, 22.0) + 24.0;
        // Beside the road ahead, not over it.
        canvas.rect(464.0 - width, 80.0, width, 32.0, AMBER);
        canvas.text(&notice, 452.0, 104.0, 22.0, Align::Right, CARD);
    }
}

fn alert_card(canvas: &mut Canvas, card: &AlertCard) {
    let limit = card.limit_kmh.filter(|_| is_camera(card.kind));
    let width = if limit.is_some() { 208.0 } else { 160.0 };
    let left = WIDTH as f32 - width;
    let is_too_fast = card
        .average_kmh
        .zip(limit)
        .is_some_and(|(average, limit)| average > limit.into());
    let ground = if is_too_fast { RED } else { CARD };
    canvas.rect(left, 0.0, width, CARD_HEIGHT, ground);
    alert_icon(canvas, card.kind, left + 34.0, 32.0, 26.0);
    if let Some(limit) = limit {
        limit_sign(canvas, WIDTH as f32 - 30.0, 32.0, 22.0, limit);
    }
    let x = left + 68.0;
    match card.average_kmh {
        Some(average) => {
            canvas.text(&average.to_string(), x, 32.0, 32.0, Align::Left, INK);
            canvas.text(&card.distance, x, 55.0, 20.0, Align::Left, INK);
        }
        None => {
            // As large as the space before the sign or the edge allows.
            let size = (78.0 / canvas.text_width(&card.distance, 1.0)).min(36.0);
            let baseline = 32.0 + size * 0.36;
            canvas.text(&card.distance, x, baseline, size, Align::Left, INK);
        }
    }
}

fn is_camera(kind: AlertKind) -> bool {
    use AlertKind::*;
    matches!(
        kind,
        SpeedCamera | RedLightCamera | SectionStart | SectionEnd | MobileCamera
    )
}

fn limit_sign(canvas: &mut Canvas, x: f32, y: f32, radius: f32, limit: u8) {
    canvas.disc(x, y, radius, RED);
    canvas.disc(x, y, radius * 0.76, INK);
    let size = if limit < 100 { radius * 1.25 } else { radius };
    let baseline = y + size * 0.36;
    canvas.text(&limit.to_string(), x, baseline, size, Align::Centre, CARD);
}

/// A round sign for `kind`, also used as a marker on the map.
pub fn alert_icon(canvas: &mut Canvas, kind: AlertKind, x: f32, y: f32, radius: f32) {
    use AlertKind::*;
    let ground = match kind {
        Police => BLUE,
        kind if is_camera(kind) => RED,
        Accident | RoadClosed | Jam => RED,
        _ => AMBER,
    };
    canvas.disc(x, y, radius, INK);
    canvas.disc(x, y, radius * 0.86, ground);
    let k = radius / 26.0;
    let mut path = PathBuilder::new();
    let mut polygon = |points: &[(f32, f32)]| {
        for (i, (dx, dy)) in points.iter().enumerate() {
            let (px, py) = (x + dx * k, y + dy * k);
            if i == 0 {
                path.move_to(px, py);
            } else {
                path.line_to(px, py);
            }
        }
        path.close();
    };
    match kind {
        // A camera seen from the side: body and lens.
        SpeedCamera | SectionStart | SectionEnd | MobileCamera => {
            polygon(&[(-14.0, -9.0), (6.0, -9.0), (6.0, 9.0), (-14.0, 9.0)]);
            polygon(&[(8.0, -3.0), (16.0, -9.0), (16.0, 9.0), (8.0, 3.0)]);
        }
        RedLightCamera => {
            canvas.rect(x - 8.0 * k, y - 18.0 * k, 16.0 * k, 36.0 * k, INK);
            for lamp in [-11.0, 0.0, 11.0] {
                canvas.disc(x, y + lamp * k, 4.4 * k, ground);
            }
            return;
        }
        Police => {
            canvas.text("P", x, y + 13.0 * k, 38.0 * k, Align::Centre, INK);
            return;
        }
        RoadClosed => polygon(&[(-14.0, -5.0), (14.0, -5.0), (14.0, 5.0), (-14.0, 5.0)]),
        // Two cars, one behind the other.
        Jam | Accident | StoppedVehicle => {
            polygon(&[
                (-16.0, 8.0),
                (-16.0, 0.0),
                (-9.0, -2.0),
                (-5.0, -9.0),
                (7.0, -9.0),
                (11.0, -2.0),
                (16.0, 0.0),
                (16.0, 8.0),
            ]);
        }
        _ => {
            polygon(&[(-3.5, -15.0), (3.5, -15.0), (2.2, 4.0), (-2.2, 4.0)]);
            polygon(&[(-3.0, 8.0), (3.0, 8.0), (3.0, 14.0), (-3.0, 14.0)]);
        }
    }
    if let Some(path) = path.finish() {
        canvas.fill(&path, INK, Transform::identity());
    }
}

/// An arrow about 48 pixels tall at scale 1, centred on (`x`, `y`).
fn turn_arrow(canvas: &mut Canvas, turn: Turn, x: f32, y: f32, scale: f32) {
    let place = Transform::from_translate(x, y).pre_scale(scale, scale);
    if let Turn::Arrive = turn {
        canvas.disc(x, y, 20.0 * scale, INK);
        canvas.disc(x, y, 12.0 * scale, CARD);
        canvas.disc(x, y, 6.0 * scale, INK);
        return;
    }
    if let Turn::Roundabout { degrees, .. } = turn {
        return roundabout(canvas, degrees, place);
    }
    let degrees = angle(turn);
    let side = if degrees < 0.0 { -1.0 } else { 1.0 };
    let mut shaft = PathBuilder::new();
    let tip = match turn {
        Turn::UTurnLeft | Turn::UTurnRight => {
            shaft.move_to(-11.0 * side, 22.0);
            shaft.line_to(-11.0 * side, -6.0);
            shaft.cubic_to(-11.0 * side, -24.0, 11.0 * side, -24.0, 11.0 * side, -6.0);
            shaft.line_to(11.0 * side, 2.0);
            (11.0 * side, 4.0)
        }
        _ => {
            // Turns start from the far side, so that the arrow stays centred.
            let sideways = degrees.to_radians().sin();
            let foot = -9.0 * sideways;
            let bend = (foot, if degrees.abs() > 100.0 { -14.0 } else { 0.0 });
            let (dx, dy) = (sideways, -degrees.to_radians().cos());
            let reach = if degrees.abs() > 100.0 { 22.0 } else { 17.0 };
            let tip = (bend.0 + dx * reach, bend.1 + dy * reach);
            shaft.move_to(foot, 22.0);
            shaft.line_to(bend.0, bend.1 + 5.0);
            shaft.quad_to(bend.0, bend.1, bend.0 + dx * 5.0, bend.1 + dy * 5.0);
            shaft.line_to(tip.0, tip.1);
            tip
        }
    };
    let direction = if matches!(turn, Turn::UTurnLeft | Turn::UTurnRight) {
        180.0
    } else {
        degrees
    };
    if let Some(shaft) = shaft.finish() {
        canvas.stroke(&shaft, INK, 9.0, place);
    }
    arrow_head(canvas, tip, direction, place);
}

fn roundabout(canvas: &mut Canvas, degrees: Option<i16>, place: Transform) {
    let out = f32::from(degrees.unwrap_or(0));
    let radius = 13.0;
    if let Some(ring) = PathBuilder::from_circle(0.0, 0.0, radius) {
        canvas.stroke(&ring, RULE, 6.0, place);
    }
    // Traffic goes round counter-clockwise: from the bottom, by the right, to the way out.
    let sweep = (180.0 - out).clamp(20.0, 340.0);
    let mut path = PathBuilder::new();
    path.move_to(0.0, 25.0);
    let steps = 24;
    for step in 0..=steps {
        let angle = (sweep * step as f32 / steps as f32).to_radians();
        path.line_to(radius * angle.sin(), radius * angle.cos());
    }
    let (dx, dy) = (out.to_radians().sin(), -out.to_radians().cos());
    let tip = (dx * 19.0, dy * 19.0);
    path.line_to(tip.0, tip.1);
    if let Some(path) = path.finish() {
        canvas.stroke(&path, INK, 7.0, place);
    }
    arrow_head(canvas, tip, out, place);
}

fn arrow_head(canvas: &mut Canvas, tip: (f32, f32), degrees: f32, place: Transform) {
    let mut head = PathBuilder::new();
    head.move_to(0.0, -12.0);
    head.line_to(14.0, 5.0);
    head.line_to(-14.0, 5.0);
    head.close();
    if let Some(head) = head.finish() {
        let turned = place.pre_translate(tip.0, tip.1).pre_rotate(degrees);
        canvas.fill(&head, INK, turned);
    }
}

fn angle(turn: Turn) -> f32 {
    match turn {
        Turn::SharpLeft => -135.0,
        Turn::Left => -90.0,
        Turn::SlightLeft | Turn::KeepLeft | Turn::ExitLeft => -40.0,
        Turn::SlightRight | Turn::KeepRight | Turn::ExitRight => 40.0,
        Turn::Right => 90.0,
        Turn::SharpRight => 135.0,
        Turn::UTurnLeft => -180.0,
        Turn::UTurnRight => 180.0,
        _ => 0.0,
    }
}
