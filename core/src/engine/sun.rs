use std::f64::consts::TAU;

use crate::geo::LatLon;

/// Whether the sun is below the horizon, to about a degree.
pub fn is_night(at: LatLon, unix_s: i64) -> bool {
    let days = unix_s as f64 / 86_400.0 - 10_957.5; // since noon of 2000-01-01
    let anomaly = (357.529 + 0.985_600_28 * days).to_radians();
    let longitude =
        (280.459 + 0.985_647_36 * days + 1.915 * anomaly.sin() + 0.02 * (2.0 * anomaly).sin())
            .to_radians();
    let tilt = 23.439_f64.to_radians();
    let declination = (tilt.sin() * longitude.sin()).asin();
    let ascension = (tilt.cos() * longitude.sin()).atan2(longitude.cos());
    let sidereal = (18.697_374_558 + 24.065_709_824_419_08 * days).rem_euclid(24.0) / 24.0 * TAU;
    let hour_angle = sidereal + at.lon.to_radians() - ascension;
    let latitude = at.lat.to_radians();
    let height =
        latitude.sin() * declination.sin() + latitude.cos() * declination.cos() * hour_angle.cos();
    height < (-3.0_f64).to_radians().sin()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_dusk_in_both_halves_of_the_world() {
        let december = 1_797_811_200; // 2026-12-21 at 0:00 UTC
        let june = 1_782_000_000; // 2026-06-21 at 0:00 UTC
        for (place, day, sunset_h) in [
            (LatLon::new(49.61, 6.13), december, 15.6),
            (LatLon::new(49.61, 6.13), june, 19.7),
            (LatLon::new(-33.87, 151.21), december, 9.1),
            (LatLon::new(-33.87, 151.21), june, 6.9),
            (LatLon::new(35.68, 139.76), december, 7.5),
        ] {
            let sunset = day + (sunset_h * 3600.0) as i64;
            assert!(!is_night(place, sunset - 900), "{place:?} {sunset_h}");
            assert!(is_night(place, sunset + 2700), "{place:?} {sunset_h}");
        }
    }
}
