use super::Level;
use crate::geo::World;

const ZOOM: u32 = 9;

/// A square of the map in a file of its own, a [`Pack`](super::Pack), small enough to download on
/// the way: some 50 km a side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockId {
    pub x: u32,
    pub y: u32,
}

impl BlockId {
    /// Blocks along each side of the world.
    pub const ACROSS: u32 = 1 << ZOOM;

    pub fn at(position: World) -> Self {
        let shift = 32 - ZOOM;
        Self {
            x: position.x >> shift,
            y: position.y >> shift,
        }
    }

    /// Those within some metres, also across the line of 180 degrees.
    pub fn around(position: World, metres: f64) -> impl Iterator<Item = Self> {
        let [first, last] = [-metres, metres].map(|m| Self::at(position.moved_by(m, m)));
        let columns = last.x.wrapping_sub(first.x) % Self::ACROSS;
        (first.y..=last.y).flat_map(move |y| {
            (0..=columns).map(move |column| Self {
                x: (first.x + column) % Self::ACROSS,
                y,
            })
        })
    }

    /// Its first cell of the overview, and the one after the last.
    pub fn cells(self) -> [(u32, u32); 2] {
        let shift = Level::Overview.zoom() - ZOOM;
        [0, 1].map(|end| ((self.x + end) << shift, (self.y + end) << shift))
    }

    pub fn file_name(self) -> String {
        format!("{ZOOM}-{}-{}.pack", self.x, self.y)
    }

    pub fn from_file_name(name: &str) -> Option<Self> {
        let mut numbers = name.strip_suffix(".pack")?.split('-').map(str::parse);
        let (ZOOM, x, y) = (
            numbers.next()?.ok()?,
            numbers.next()?.ok()?,
            numbers.next()?.ok()?,
        ) else {
            return None;
        };
        Some(Self { x, y })
    }

    /// Metres to the nearest point of the block, zero inside.
    pub fn distance_to(self, position: World) -> f64 {
        let last = (1 << (32 - ZOOM)) - 1;
        let (x, y) = (self.x << (32 - ZOOM), self.y << (32 - ZOOM));
        // East of the block, going round the world.
        let east = position.x.wrapping_sub(x);
        let is_beyond = east > last;
        let is_west = is_beyond && east > last + (u32::MAX - last) / 2;
        let nearest = World {
            x: match (is_beyond, is_west) {
                (false, _) => position.x,
                (_, true) => x,
                _ => x + last,
            },
            y: position.y.clamp(y, y + last),
        };
        position.distance_to(nearest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::LatLon;

    #[test]
    fn blocks_go_round_the_world() {
        let fiji = LatLon::new(-16.8, 179.99).to_world();
        let around: Vec<u32> = BlockId::around(fiji, 15_000.0).map(|id| id.x).collect();
        assert!(around.contains(&511) && around.contains(&0));
        let y = BlockId::at(fiji).y;
        assert_eq!(BlockId { x: 511, y }.distance_to(fiji), 0.0);
        let across = BlockId { x: 0, y }.distance_to(fiji);
        assert!((900.0..1200.0).contains(&across), "{across}");
        for lat in [-90.0, 90.0] {
            let pole = LatLon::new(lat, 180.0).to_world();
            assert!(BlockId::around(pole, 15_000.0).count() < 5);
        }
    }
}
