//! The map itself: few flat colours, because every edge costs bytes on the way to the dash.

use std::collections::BTreeMap;
use std::sync::Arc;

use tiny_skia::{Path, PathBuilder, Transform};

use super::canvas::{Canvas, Colour, HEIGHT, WIDTH};
use super::hud::alert_icon;
use crate::alert::AlertKind;
use crate::geo::World;
use crate::map::{AreaKind, Cell, CellId, Level, RoadClass};
use crate::route::{Route, Traffic};

/// Where the rider is on the picture: low, to see far ahead, and in the middle of what the dash's
/// zoom buttons leave free.
pub const RIDER: (f32, f32) = (256.0, 208.0);
/// Detailed cells are too many beyond this scale.
const OVERVIEW_FROM: f64 = 7.0;
/// With a route to follow, small streets get thinner from the first scale and are gone at the
/// second: at speed they are only noise, and their bytes make the rest sharper.
const STREETS_FADE: (f64, f64) = (2.2, 2.8);

pub struct Palette {
    ground: Colour,
    water: Colour,
    forest: Colour,
    minor: Colour,
    middle: Colour,
    major: Colour,
    motorway: Colour,
    tunnel: Colour,
    route: Colour,
    slow: Colour,
    jam: Colour,
    rider: Colour,
    /// The rider without GPS.
    estimated: Colour,
    outline: Colour,
}

// Y, Cb and Cr of every colour are multiples of 4, which the encoder keeps exact at any strength.
// Roads have no hue of their own: it would cost bytes, and only the route and the alerts need one.

/// The more important a road, the lighter.
pub const NIGHT: Palette = Palette {
    ground: Colour(0x0E151B),
    water: Colour(0x132740),
    forest: Colour(0x121B18),
    minor: Colour(0x2E353B),
    middle: Colour(0x565D63),
    major: Colour(0x82898F),
    motorway: Colour(0x9EA5AB),
    tunnel: Colour(0x2E353B),
    route: Colour(0x3EF0B4),
    slow: Colour(0xFBA118),
    jam: Colour(0xE73A2D),
    rider: Colour(0xFFFFFF),
    estimated: Colour(0x7D8B97),
    outline: Colour(0x000000),
};

/// The more important a road, the darker. Pale roads on a grey ground vanish in sunlight.
pub const DAY: Palette = Palette {
    ground: Colour(0xFFFFFF),
    water: Colour(0x99CBF2),
    forest: Colour(0xCBE8C7),
    minor: Colour(0xD0D0D0),
    middle: Colour(0xA8A8A8),
    major: Colour(0x8C8C8C),
    motorway: Colour(0x747474),
    tunnel: Colour(0xE0E0E0),
    // Not green: to some eyes that is too close to a jam.
    route: Colour(0x1562D8),
    slow: Colour(0xF18703),
    jam: Colour(0xD0201B),
    rider: Colour(0x0E151B),
    estimated: Colour(0x7D8B97),
    outline: Colour(0xFFFFFF),
};

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub position: World,
    pub heading_deg: f64,
    pub metres_per_pixel: f64,
}

impl Camera {
    /// The cells the view touches.
    pub fn cells(&self) -> Vec<CellId> {
        let level = if self.metres_per_pixel > OVERVIEW_FROM {
            Level::Overview
        } else {
            Level::Detail
        };
        let corners = [
            (0.0, 0.0),
            (WIDTH as f32, 0.0),
            (0.0, HEIGHT as f32),
            (WIDTH as f32, HEIGHT as f32),
        ]
        .map(|corner| CellId::at(level, self.world_at(corner)));
        // Counted from the middle, which may be beside the line of 180 degrees.
        let across = 1 << level.zoom();
        let middle = CellId::at(level, self.position);
        let from = [middle.x, middle.y].map(|at| at + across / 2);
        let range = |axis: usize| {
            let values = corners
                .iter()
                .map(|cell| ([cell.x, cell.y][axis] + across - from[axis] % across) % across);
            values.clone().min().unwrap_or(0)..=values.max().unwrap_or(0)
        };
        let back = |at: u32, axis: usize| (at + from[axis]) % across;
        range(1)
            .flat_map(|y| range(0).map(move |x| (x, y)))
            .map(|(x, y)| CellId {
                level,
                x: back(x, 0),
                y: back(y, 1),
            })
            .collect()
    }

    fn world_at(&self, (x, y): (f32, f32)) -> World {
        let (dx, dy) = (f64::from(x - RIDER.0), f64::from(y - RIDER.1));
        let (sin, cos) = self.heading_deg.to_radians().sin_cos();
        let k = self.metres_per_pixel;
        self.position
            .moved_by((dx * cos - dy * sin) * k, (dx * sin + dy * cos) * k)
    }

    /// Turns world positions into pixels.
    fn projection(&self) -> impl Fn(World) -> (f32, f32) + use<> {
        let origin = self.position;
        let scale = (origin.metres_per_unit() / self.metres_per_pixel) as f32;
        let (sin, cos) = (self.heading_deg.to_radians() as f32).sin_cos();
        let (sin, cos) = (sin * scale, cos * scale);
        move |point| {
            let east = point.x.wrapping_sub(origin.x) as i32 as f32;
            let south = point.y.wrapping_sub(origin.y) as i32 as f32;
            (
                RIDER.0 + east * cos + south * sin,
                RIDER.1 - east * sin + south * cos,
            )
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub position: World,
    pub kind: AlertKind,
}

pub struct MapView {
    pub camera: Camera,
    pub cells: Vec<Arc<Cell>>,
    /// The route and how much of it is behind.
    pub route: Option<(Arc<Route>, f32)>,
    pub markers: Vec<Marker>,
    /// The position is a guess, as in a tunnel.
    pub estimated: bool,
}

pub fn draw(canvas: &mut Canvas, view: &MapView, palette: &Palette) {
    canvas.clear(palette.ground);
    let project = view.camera.projection();
    areas(canvas, view, palette, &project);
    roads(canvas, view, palette, &project);
    if let Some((route, passed_m)) = &view.route {
        draw_route(canvas, route, *passed_m, view, palette, &project);
    }
    for marker in &view.markers {
        let (x, y) = project(marker.position);
        if (-12.0..WIDTH as f32 + 12.0).contains(&x) && (-12.0..HEIGHT as f32).contains(&y) {
            alert_icon(canvas, marker.kind, x, y, 13.0);
        }
    }
    rider(canvas, view.estimated, palette);
}

/// Builds one path out of many lines, leaving out what cannot be seen.
#[derive(Default)]
struct Lines {
    path: PathBuilder,
    points: Vec<(f32, f32)>,
}

impl Lines {
    fn add(&mut self, line: &[World], closed: bool, project: &impl Fn(World) -> (f32, f32)) {
        self.points.clear();
        let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (index, point) in line.iter().enumerate() {
            let (x, y) = project(*point);
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
            // Points closer than this change nothing that can be seen.
            let is_last = index + 1 == line.len();
            if let Some((px, py)) = self.points.last()
                && (x - px).abs() + (y - py).abs() < 1.5
                && !is_last
            {
                continue;
            }
            self.points.push((x, y));
        }
        const MARGIN: f32 = 12.0;
        if bounds[0] > WIDTH as f32 + MARGIN
            || bounds[1] > HEIGHT as f32 + MARGIN
            || bounds[2] < -MARGIN
            || bounds[3] < -MARGIN
        {
            return;
        }
        let [first, rest @ ..] = &self.points[..] else {
            return;
        };
        self.path.move_to(first.0, first.1);
        for (x, y) in rest {
            self.path.line_to(*x, *y);
        }
        if closed {
            self.path.close();
        }
    }

    fn finish(self) -> Option<Path> {
        self.path.finish()
    }
}

fn areas(
    canvas: &mut Canvas,
    view: &MapView,
    palette: &Palette,
    project: &impl Fn(World) -> (f32, f32),
) {
    for (kind, colour) in [
        (AreaKind::Forest, palette.forest),
        (AreaKind::Water, palette.water),
    ] {
        for cell in &view.cells {
            // One path per shape: overlapping shapes in one path would cancel out.
            for area in cell.areas.iter().filter(|area| area.kind == kind) {
                let mut lines = Lines::default();
                for ring in cell.rings_of(area) {
                    lines.add(ring, true, project);
                }
                if let Some(path) = lines.finish() {
                    canvas.fill(&path, colour, Transform::identity());
                }
            }
        }
    }
}

/// Colour, and width in pixels at two metres per pixel.
fn road_style(class: RoadClass, palette: &Palette) -> Option<(Colour, f32)> {
    Some(match class {
        RoadClass::Service => return None,
        RoadClass::Minor => (palette.minor, 3.5),
        RoadClass::Tertiary => (palette.middle, 5.0),
        RoadClass::Secondary => (palette.middle, 6.0),
        RoadClass::Primary => (palette.major, 7.0),
        RoadClass::Trunk => (palette.major, 7.5),
        RoadClass::Motorway => (palette.motorway, 8.0),
    })
}

fn roads(
    canvas: &mut Canvas,
    view: &MapView,
    palette: &Palette,
    project: &impl Fn(World) -> (f32, f32),
) {
    let metres_per_pixel = view.camera.metres_per_pixel;
    let zoom = zoom_factor(metres_per_pixel);
    let (whole, gone) = STREETS_FADE;
    let streets = match &view.route {
        Some(_) => ((gone - metres_per_pixel) / (gone - whole)).clamp(0.0, 1.0) as f32,
        None => 1.0,
    };
    // Roads of the same look go into one path, least important first and tunnels below them all.
    let mut looks: BTreeMap<(bool, RoadClass, bool), Lines> = BTreeMap::new();
    for cell in &view.cells {
        for road in &cell.roads {
            let look = (!road.tunnel, road.class, !road.link);
            let lines = looks.entry(look).or_default();
            lines.add(cell.line(road), false, project);
        }
    }
    for ((is_open, class, is_main), lines) in looks {
        let share = if class == RoadClass::Minor {
            streets
        } else {
            1.0
        };
        if share > 0.0
            && let Some((colour, width)) = road_style(class, palette)
            && let Some(path) = lines.finish()
        {
            let colour = if is_open { colour } else { palette.tunnel };
            let width = if is_main { width } else { width * 0.7 };
            canvas.stroke(&path, colour, width * share * zoom, Transform::identity());
        }
    }
}

fn zoom_factor(metres_per_pixel: f64) -> f32 {
    (2.0 / metres_per_pixel).sqrt().clamp(0.55, 1.5) as f32
}

fn draw_route(
    canvas: &mut Canvas,
    route: &Route,
    passed_m: f32,
    view: &MapView,
    palette: &Palette,
    project: &impl Fn(World) -> (f32, f32),
) {
    let zoom = zoom_factor(view.camera.metres_per_pixel).max(1.0);
    let width = 10.0 * zoom;
    // Far enough for the picture's corners even if the route winds a little.
    let ahead_m = passed_m + (700.0 * view.camera.metres_per_pixel) as f32;
    let mut stroke = |from: f32, to: f32, colour, width| {
        let mut lines = Lines::default();
        lines.add(&route.stretch(from, to), false, project);
        if let Some(path) = lines.finish() {
            canvas.stroke(&path, colour, width, Transform::identity());
        }
    };
    stroke(passed_m, ahead_m, palette.outline, width + 5.0);
    stroke(passed_m, ahead_m, palette.route, width);
    for span in &route.traffic {
        let (from, to) = (span.from_m.max(passed_m), span.to_m.min(ahead_m));
        if from < to {
            let colour = match span.level {
                Traffic::Slow => palette.slow,
                Traffic::Jam => palette.jam,
            };
            stroke(from, to, colour, width);
        }
    }
}

fn rider(canvas: &mut Canvas, estimated: bool, palette: &Palette) {
    let (x, y) = RIDER;
    let mut arrow = PathBuilder::new();
    arrow.move_to(x, y - 18.0);
    arrow.line_to(x + 14.0, y + 14.0);
    arrow.line_to(x, y + 7.0);
    arrow.line_to(x - 14.0, y + 14.0);
    arrow.close();
    if let Some(arrow) = arrow.finish() {
        let inside = if estimated {
            palette.estimated
        } else {
            palette.rider
        };
        canvas.stroke(&arrow, palette.outline, 7.0, Transform::identity());
        canvas.fill(&arrow, inside, Transform::identity());
    }
}
