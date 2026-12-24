//! Distances and speeds as the rider reads them. Everything inside stays metric.

pub const METRES_IN_MILE: f64 = 1609.344;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Units {
    #[default]
    Metric,
    /// Miles and feet.
    Feet,
    /// Miles and yards.
    Yards,
}

impl Units {
    /// The number to show and its unit, as the dash writes it: "m", "km", "ft", "yds" or "mi".
    pub fn distance(self, metres: f64) -> (f32, &'static str) {
        let (small, small_until, unit) = match self {
            Self::Metric => return rounded(metres),
            Self::Feet => (metres / 0.3048, 1000.0, "ft"),
            Self::Yards => (metres / 0.9144, 500.0, "yds"),
        };
        let miles = metres / METRES_IN_MILE;
        if small < small_until + 25.0 {
            (((small / 50.0).round() * 50.0) as f32, unit)
        } else if miles < 9.5 {
            ((miles * 10.0).round() as f32 / 10.0, "mi")
        } else {
            (miles.round() as f32, "mi")
        }
    }

    /// In km/h or mph. Limits come back exact, because on signs in miles they are multiples of five.
    pub fn speed(self, kmh: f64) -> u16 {
        match self {
            Self::Metric => kmh.round() as u16,
            Self::Feet | Self::Yards => (kmh * 1000.0 / METRES_IN_MILE).round() as u16,
        }
    }

    pub fn speed_unit(self) -> &'static str {
        match self {
            Self::Metric => "km/h",
            Self::Feet | Self::Yards => "mph",
        }
    }
}

fn rounded(metres: f64) -> (f32, &'static str) {
    let to = |step: f64| ((metres / step).round() * step) as f32;
    match metres {
        ..15.5 => (to(1.0), "m"),
        ..155.0 => (to(10.0), "m"),
        ..950.0 => (to(50.0), "m"),
        ..9500.0 => ((metres / 100.0).round() as f32 / 10.0, "km"),
        _ => ((metres / 1000.0).round() as f32, "km"),
    }
}

#[cfg(test)]
mod tests {
    use super::Units;

    #[test]
    fn miles_come_back_as_on_the_signs() {
        assert_eq!(
            [48.0, 80.0, 97.0, 113.0].map(|speed| Units::Feet.speed(speed)),
            [30, 50, 60, 70]
        );
        assert_eq!(Units::Feet.distance(304.8), (1000.0, "ft"));
        assert_eq!(Units::Feet.distance(321.9), (0.2, "mi"));
        assert_eq!(Units::Feet.distance(40.0), (150.0, "ft"));
        assert_eq!(Units::Yards.distance(457.2), (500.0, "yds"));
        assert_eq!(Units::Yards.distance(804.672), (0.5, "mi"));
    }
}
