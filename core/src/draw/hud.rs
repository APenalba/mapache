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
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hud {
    /// The turn right after the next one, when there is no time to look twice, and the word for it.
    pub then: Option<(&'static str, Turn)>,
    /// Inside a stretch where the average speed is measured.
    pub section: Option<SectionCard>,
    pub alert: Option<AlertCard>,
    /// Over the limit: shown as a red frame, seen without reading.
    pub speeding: bool,
    /// Something the rider should know, such as a lost GPS signal.
    pub notice: Option<String>,
}

/// Speeds are in the rider's own unit.
#[derive(Clone, Debug, PartialEq)]
pub struct AlertCard {
    pub kind: AlertKind,
    pub distance: String,
    pub limit: Option<u16>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SectionCard {
    pub average: u16,
    pub limit: Option<u16>,
    /// To its end, when that is known.
    pub distance: Option<String>,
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
        let width = ((canvas.text_width(word, 24.0) + 74.0) / 16.0).ceil() * 16.0;
        canvas.rect(0.0, 0.0, width, CARD_HEIGHT, CARD);
        canvas.text(word, 10.0, 40.0, 24.0, Align::Left, INK);
        turn_arrow(canvas, turn, width - 32.0, 32.0, 1.1);
    }
    let mut top = 0.0;
    if let Some(card) = &hud.section {
        section_card(canvas, card);
        top += CARD_HEIGHT;
    }
    if let Some(card) = &hud.alert {
        alert_card(canvas, card, top);
        top += CARD_HEIGHT;
    }
    if let Some(notice) = &hud.notice {
        let width = canvas.text_width(notice, 26.0) + 24.0;
        // Beside the road ahead, not over it.
        let top = top.max(CARD_HEIGHT) + 16.0;
        canvas.rect(464.0 - width, top, width, 32.0, AMBER);
        canvas.text(notice, 452.0, top + 25.0, 26.0, Align::Right, CARD);
    }
}

fn alert_card(canvas: &mut Canvas, card: &AlertCard, top: f32) {
    let limit = card.limit.filter(|_| is_camera(card.kind));
    let left = card_ground(canvas, card.kind, limit, top);
    // As large as fits, whatever the digits: the size must not change with each of them.
    let widest = card
        .distance
        .replace(|character: char| character.is_ascii_digit(), "0");
    let size = (78.0 / canvas.text_width(&widest, 1.0)).min(36.0);
    let baseline = top + 32.0 + size * 0.36;
    canvas.text(&card.distance, left, baseline, size, Align::Left, INK);
}

fn section_card(canvas: &mut Canvas, card: &SectionCard) {
    let left = card_ground(canvas, AlertKind::SectionEnd, card.limit, 0.0);
    let average = format!("Ø {}", card.average);
    if card.limit.is_some_and(|limit| card.average > limit) {
        canvas.rect(left - 4.0, 0.0, 88.0, 32.0, RED);
    }
    canvas.text(&average, left, 27.0, 30.0, Align::Left, INK);
    if let Some(distance) = &card.distance {
        canvas.text(distance, left, 56.0, 26.0, Align::Left, INK);
    }
}

/// What the cards on the right share. Returns where their text starts.
fn card_ground(canvas: &mut Canvas, kind: AlertKind, limit: Option<u16>, top: f32) -> f32 {
    let width = if limit.is_some() { 208.0 } else { 160.0 };
    let left = WIDTH as f32 - width;
    canvas.rect(left, top, width, CARD_HEIGHT, CARD);
    alert_icon(canvas, kind, left + 34.0, top + 32.0, 26.0);
    if let Some(limit) = limit {
        limit_sign(canvas, WIDTH as f32 - 30.0, top + 32.0, 22.0, limit);
    }
    left + 68.0
}

fn is_camera(kind: AlertKind) -> bool {
    use AlertKind::*;
    matches!(
        kind,
        SpeedCamera | RedLightCamera | SectionStart | SectionEnd | MobileCamera
    )
}

fn limit_sign(canvas: &mut Canvas, x: f32, y: f32, radius: f32, limit: u16) {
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
        Accident | RoadClosed => RED,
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
        SpeedCamera | SectionStart | SectionEnd => {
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
        // The same on its tripod.
        MobileCamera => {
            polygon(&[(-14.0, -15.0), (4.0, -15.0), (4.0, 0.0), (-14.0, 0.0)]);
            polygon(&[(6.0, -10.0), (14.0, -15.0), (14.0, 0.0), (6.0, -5.0)]);
            polygon(&[(-7.0, 2.0), (-3.0, 2.0), (-9.0, 17.0), (-14.0, 17.0)]);
            polygon(&[(-3.0, 2.0), (1.0, 2.0), (8.0, 17.0), (3.0, 17.0)]);
        }
        // A cap. A letter P would be a car park.
        Police => {
            polygon(&[
                (-20.0, -6.0),
                (-11.0, -14.0),
                (0.0, -17.0),
                (11.0, -14.0),
                (20.0, -6.0),
                (13.0, 1.0),
                (-13.0, 1.0),
            ]);
            // Its badge is a hole.
            polygon(&[(0.0, -12.0), (4.0, -8.0), (0.0, -4.0), (-4.0, -8.0)]);
            polygon(&[
                (-13.0, 4.0),
                (13.0, 4.0),
                (17.0, 10.0),
                (0.0, 14.0),
                (-17.0, 10.0),
            ]);
        }
        RoadClosed => polygon(&[(-14.0, -5.0), (14.0, -5.0), (14.0, 5.0), (-14.0, 5.0)]),
        // One car behind the other.
        Jam => {
            for (dx, dy) in [(-7.0, -4.0), (7.0, 12.0)] {
                polygon(&car(dx, dy, 0.72));
            }
        }
        // The star of a crash.
        Accident => {
            let points: Vec<_> = (0..16)
                .map(|corner| {
                    let angle = (corner as f32 * 22.5).to_radians();
                    let reach = if corner % 2 == 0 { 19.0 } else { 9.0 };
                    (reach * angle.sin(), -reach * angle.cos())
                })
                .collect();
            polygon(&points);
        }
        // A cone.
        RoadWorks => {
            polygon(&[(-3.0, -16.0), (3.0, -16.0), (5.5, -6.0), (-5.5, -6.0)]);
            polygon(&[(-6.5, -2.0), (6.5, -2.0), (8.5, 6.0), (-8.5, 6.0)]);
            polygon(&[(-15.0, 9.0), (15.0, 9.0), (15.0, 14.0), (-15.0, 14.0)]);
        }
        StoppedVehicle => polygon(&car(0.0, 8.0, 1.0)),
        _ => {
            polygon(&[(-3.5, -15.0), (3.5, -15.0), (2.2, 4.0), (-2.2, 4.0)]);
            polygon(&[(-3.0, 8.0), (3.0, 8.0), (3.0, 14.0), (-3.0, 14.0)]);
        }
    }
    if let Some(path) = path.finish() {
        canvas.fill(&path, INK, Transform::identity());
    }
}

/// From the side, standing on (`x`, `y`).
fn car(x: f32, y: f32, scale: f32) -> [(f32, f32); 8] {
    [
        (-16.0, 0.0),
        (-16.0, -8.0),
        (-9.0, -10.0),
        (-5.0, -17.0),
        (7.0, -17.0),
        (11.0, -10.0),
        (16.0, -8.0),
        (16.0, 0.0),
    ]
    .map(|(dx, dy)| (x + dx * scale, y + dy * scale))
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
    if let Turn::Roundabout {
        exit,
        degrees,
        clockwise,
    } = turn
    {
        return match degrees {
            Some(degrees) => roundabout(canvas, degrees.into(), clockwise, place),
            None => roundabout_exit(canvas, exit, x, y, scale),
        };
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
            let reach = if degrees.abs() > 100.0 { 24.0 } else { 17.0 };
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
        canvas.stroke(&shaft, INK, 8.0, place);
    }
    arrow_head(canvas, tip, direction, place);
}

/// The way round and out. The rest of the ring would only fill the gaps that make it readable.
fn roundabout(canvas: &mut Canvas, out: f32, clockwise: bool, place: Transform) {
    const RADIUS: f32 = 11.0;
    // From the bottom, by the right unless clockwise, to the way out.
    let side = if clockwise { -1.0 } else { 1.0 };
    // Going back is all the way round, and drawn a little apart from the way in.
    let out = match out {
        ..=-170.0 | 170.0.. => -135.0 * side,
        _ => out.clamp(-135.0, 135.0),
    };
    let sweep = 180.0 - side * out;
    let mut path = PathBuilder::new();
    path.move_to(0.0, 24.0);
    let steps = 24;
    for step in 0..=steps {
        let angle = (sweep * step as f32 / steps as f32).to_radians();
        path.line_to(side * RADIUS * angle.sin(), RADIUS * angle.cos());
    }
    let (dx, dy) = (out.to_radians().sin(), -out.to_radians().cos());
    let reach = if out.abs() > 100.0 { 25.0 } else { 20.0 };
    let tip = (dx * reach, dy * reach);
    path.line_to(tip.0, tip.1);
    if let Some(path) = path.finish() {
        canvas.stroke(&path, INK, 6.0, place);
    }
    arrow_head(canvas, tip, out, place);
}

/// Where the way out leads is not known, only which one it is.
fn roundabout_exit(canvas: &mut Canvas, exit: Option<u8>, x: f32, y: f32, scale: f32) {
    canvas.disc(x, y, 22.0 * scale, INK);
    canvas.disc(x, y, 17.0 * scale, CARD);
    if let Some(exit) = exit {
        let (exit, size) = (exit.to_string(), 26.0 * scale);
        canvas.text(&exit, x, y + size * 0.36, size, Align::Centre, INK);
    }
}

fn arrow_head(canvas: &mut Canvas, tip: (f32, f32), degrees: f32, place: Transform) {
    let mut head = PathBuilder::new();
    head.move_to(0.0, -9.0);
    head.line_to(10.0, 4.0);
    head.line_to(-10.0, 4.0);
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
