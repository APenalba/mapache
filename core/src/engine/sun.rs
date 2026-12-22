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
    fn knows_dusk_in_summer_and_winter() {
        let luxembourg = LatLon::new(49.61, 6.13);
        // 2026-12-21: the sun sets at 15:37 UTC. 2026-06-21: at 19:41 UTC.
        assert!(!is_night(luxembourg, 1_797_866_400)); // 15:20
        assert!(is_night(luxembourg, 1_797_870_000)); // 16:20
        assert!(!is_night(luxembourg, 1_782_069_600)); // 19:20
        assert!(is_night(luxembourg, 1_782_073_800)); // 20:30
    }
}
