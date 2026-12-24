use crate::geo::LatLon;

/// Waze keeps North America and Israel apart from the rest of the world, each with its own reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Server {
    #[default]
    World,
    NorthAmerica,
    Israel,
}

impl Server {
    pub const COUNT: usize = 3;

    pub fn at(place: LatLon) -> Self {
        if [&UNITED_STATES_AND_CANADA[..], &HAWAII, &PUERTO_RICO]
            .iter()
            .any(|area| holds(area, place))
        {
            Self::NorthAmerica
        } else if holds(&ISRAEL, place) {
            Self::Israel
        } else {
            Self::World
        }
    }

    pub fn address(self) -> &'static str {
        match self {
            Self::World => "https://rt-xlb-row.waze.com/rtserver/distrib/",
            Self::NorthAmerica => "https://rt-xlb-am.waze.com/rtserver/distrib/",
            Self::Israel => "https://rt-xlb-il.waze.com/rtserver/distrib/",
        }
    }
}

/// Latitude and longitude. Follows the border with Mexico and is generous out at sea.
const UNITED_STATES_AND_CANADA: [(f64, f64); 29] = [
    (32.53, -125.0),
    (32.53, -117.12),
    (32.72, -114.72),
    (32.49, -114.81),
    (31.33, -111.07),
    (31.33, -108.21),
    (31.78, -108.21),
    (31.76, -106.49),
    (31.28, -105.85),
    (30.63, -104.98),
    (29.56, -104.39),
    (28.98, -103.15),
    (29.75, -102.55),
    (29.78, -101.40),
    (29.33, -100.93),
    (28.70, -100.51),
    (27.50, -99.51),
    (26.40, -99.08),
    (26.07, -98.28),
    (25.88, -97.50),
    (25.95, -97.15),
    (24.2, -83.0),
    (24.2, -80.2),
    (27.0, -79.7),
    (43.0, -52.5),
    (60.0, -52.5),
    (84.0, -60.0),
    (72.0, -169.0),
    (50.0, -180.0),
];
const HAWAII: [(f64, f64); 4] = [
    (18.0, -161.0),
    (18.0, -154.0),
    (23.0, -154.0),
    (23.0, -161.0),
];
const PUERTO_RICO: [(f64, f64); 4] = [(17.6, -68.0), (17.6, -64.5), (18.6, -64.5), (18.6, -68.0)];
const ISRAEL: [(f64, f64); 13] = [
    (31.6, 34.0),
    (31.22, 34.27),
    (29.49, 34.90),
    (29.54, 34.97),
    (30.5, 35.17),
    (31.0, 35.42),
    (31.76, 35.55),
    (32.7, 35.57),
    (32.74, 35.76),
    (33.3, 35.8),
    (33.28, 35.6),
    (33.09, 35.5),
    (33.09, 34.9),
];

/// Whether a line due east from `place` crosses the outline an odd number of times.
fn holds(outline: &[(f64, f64)], place: LatLon) -> bool {
    let ends = outline.iter().cycle().skip(1);
    let crossings = outline
        .iter()
        .zip(ends)
        .filter(|((lat, lon), (to_lat, to_lon))| {
            (*lat > place.lat) != (*to_lat > place.lat)
                && place.lon < lon + (to_lon - lon) * (place.lat - lat) / (to_lat - lat)
        });
    crossings.count() % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn towns_on_both_sides_of_a_border_have_their_own_server() {
        for (lat, lon, server) in [
            (32.72, -117.16, Server::NorthAmerica), // San Diego
            (32.51, -117.02, Server::World),        // Tijuana
            (31.85, -106.44, Server::NorthAmerica), // El Paso
            (31.65, -106.43, Server::World),        // Ciudad Juárez
            (25.76, -80.19, Server::NorthAmerica),  // Miami
            (23.11, -82.37, Server::World),         // Havana
            (45.50, -73.57, Server::NorthAmerica),  // Montreal
            (61.22, -149.90, Server::NorthAmerica), // Anchorage
            (21.31, -157.86, Server::NorthAmerica), // Honolulu
            (-23.55, -46.63, Server::World),        // São Paulo
            (35.68, 139.69, Server::World),         // Tokyo
            (32.08, 34.78, Server::Israel),         // Tel Aviv
            (29.56, 34.95, Server::Israel),         // Eilat
            (31.95, 35.93, Server::World),          // Amman
            (33.27, 35.20, Server::World),          // Tyre
        ] {
            assert_eq!(Server::at(LatLon::new(lat, lon)), server, "{lat},{lon}");
        }
    }
}
