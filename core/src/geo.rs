//! Positions on the ground and on the Web Mercator plane.

use std::f64::consts::PI;

const EARTH_CIRCUMFERENCE_M: f64 = 40_075_016.686;
const EARTH_RADIUS_M: f64 = 6_371_008.8;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LatLon {
    pub lat: f64,
    pub lon: f64,
}

/// A Web Mercator position where the whole world spans `u32`, so one unit is at most 9 mm.
/// `x` grows east and `y` grows south.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct World {
    pub x: u32,
    pub y: u32,
}

impl LatLon {
    pub const fn new(lat: f64, lon: f64) -> Self {
        Self { lat, lon }
    }

    pub fn to_world(self) -> World {
        let span = 2f64.powi(32);
        let y = (1.0 - self.lat.to_radians().tan().asinh() / PI) / 2.0;
        World {
            x: ((self.lon + 180.0) / 360.0 * span) as u32,
            y: (y * span) as u32,
        }
    }

    /// Great-circle distance in metres.
    pub fn distance_to(self, other: Self) -> f64 {
        let (a, b) = (self.lat.to_radians(), other.lat.to_radians());
        let half_lat = ((b - a) / 2.0).sin();
        let half_lon = ((other.lon - self.lon).to_radians() / 2.0).sin();
        let h = half_lat * half_lat + a.cos() * b.cos() * half_lon * half_lon;
        2.0 * EARTH_RADIUS_M * h.sqrt().min(1.0).asin()
    }
}

impl World {
    pub fn to_lat_lon(self) -> LatLon {
        let span = 2f64.powi(32);
        LatLon {
            lat: (PI * (1.0 - 2.0 * f64::from(self.y) / span))
                .sinh()
                .atan()
                .to_degrees(),
            lon: f64::from(self.x) / span * 360.0 - 180.0,
        }
    }

    /// Ground metres per unit here. Mercator stretches distances away from the equator.
    pub fn metres_per_unit(self) -> f64 {
        let mercator = PI * (1.0 - 2.0 * f64::from(self.y) / 2f64.powi(32));
        EARTH_CIRCUMFERENCE_M / 2f64.powi(32) / mercator.cosh()
    }

    /// Metres east and south from `origin`. Meant for places within some tens of kilometres.
    pub fn offset_from(self, origin: Self) -> (f64, f64) {
        let k = origin.metres_per_unit();
        (
            f64::from(self.x.wrapping_sub(origin.x) as i32) * k,
            f64::from(self.y.wrapping_sub(origin.y) as i32) * k,
        )
    }

    /// The inverse of [`World::offset_from`].
    pub fn moved_by(self, east_m: f64, south_m: f64) -> Self {
        let k = self.metres_per_unit();
        Self {
            x: self.x.wrapping_add_signed((east_m / k) as i32),
            y: self.y.wrapping_add_signed((south_m / k) as i32),
        }
    }

    pub fn distance_to(self, other: Self) -> f64 {
        let (east, south) = other.offset_from(self);
        east.hypot(south)
    }

    /// Compass bearing towards `other`, in degrees from north, clockwise.
    pub fn bearing_to(self, other: Self) -> f64 {
        let (east, south) = other.offset_from(self);
        east.atan2(-south).to_degrees().rem_euclid(360.0)
    }
}

/// How far two compass bearings are apart, 0 to 180 degrees.
pub fn bearing_difference(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// One reading of the phone's position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fix {
    /// Same clock as every other `now_ms` given to the core.
    pub time_ms: u64,
    pub position: LatLon,
    pub accuracy_m: f32,
    pub speed_mps: Option<f32>,
    /// Compass bearing of the movement, absent when standing still.
    pub course_deg: Option<f32>,
}
