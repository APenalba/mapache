//! Merges forests and towns into a few plain shapes.
//!
//! On the ground they are thousands of parcels with roads and hedges between them. Drawn as they
//! are, every gap is a line that says nothing and costs bytes in the picture. So each cell is
//! painted on a coarse grid, gaps are closed, specks removed, and what is left is outlined.

use trazada_core::map::shape::{Point, Rect, clip_ring, doubled_area, simplify_ring};

/// Squares beyond each side of the cell, so that neighbours reach the same result at the border.
const MARGIN: usize = 8;

pub struct Cover {
    /// Squares along the side of a cell.
    pub squares: usize,
    /// Half the width, in squares, of the gaps to close.
    pub gap: usize,
    /// Smallest patch or clearing worth keeping, in squares.
    pub smallest: f64,
}

impl Cover {
    /// Beyond the cell, how much of the shapes `outline` needs to see, for a cell `side` wide.
    pub fn margin(&self, side: i32) -> i32 {
        MARGIN as i32 * side / self.squares as i32
    }

    /// The outline of all `shapes`, each a set of even-odd rings, `overlap` past the cell.
    pub fn outline(&self, shapes: &[Vec<Vec<Point>>], side: i32, overlap: i32) -> Vec<Vec<Point>> {
        let square = side / self.squares as i32;
        let width = self.squares + 2 * MARGIN;
        let mut grid = Grid {
            width,
            filled: vec![false; width * width],
        };
        for rings in shapes {
            grid.paint(rings, square);
        }
        let grid = grid.spread(self.gap, true).spread(self.gap + 1, false);
        let grid = grid.spread(1, true);

        let cell = Rect {
            min: [0, 0],
            max: [side, side],
        };
        let rings = grid.outlines().into_iter().filter_map(|ring| {
            if doubled_area(&ring).abs() / 8.0 < self.smallest {
                return None;
            }
            // Outlines are in half squares.
            let ring = simplify_ring(&ring, 2.0);
            let to_cell = |v: i32| (v - 2 * MARGIN as i32) * square / 2;
            let ring: Vec<Point> = ring.into_iter().map(|point| point.map(to_cell)).collect();
            let ring = clip_ring(&ring, &cell.grown(overlap));
            (!ring.is_empty()).then_some(ring)
        });
        rings.collect()
    }
}

struct Grid {
    width: usize,
    filled: Vec<bool>,
}

impl Grid {
    /// Fills the squares whose centre is inside.
    fn paint(&mut self, rings: &[Vec<Point>], square: i32) {
        let to_grid = |v: i32| f64::from(v) / f64::from(square) + MARGIN as f64;
        for row in 0..self.width {
            let y = row as f64 + 0.5;
            let mut crossings = Vec::new();
            for ring in rings {
                for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                    let ([ax, ay], [bx, by]) = (a.map(to_grid), b.map(to_grid));
                    if (ay > y) != (by > y) {
                        crossings.push(ax + (bx - ax) * (y - ay) / (by - ay));
                    }
                }
            }
            crossings.sort_by(f64::total_cmp);
            for span in crossings.as_chunks::<2>().0 {
                let [from, to] = span.map(|x| (x - 0.5).ceil().max(0.0) as usize);
                let to = to.min(self.width);
                if from < to {
                    self.filled[row * self.width + from..row * self.width + to].fill(true);
                }
            }
        }
    }

    /// Grows what is `filled`, or what is not, by some squares in every direction.
    fn spread(mut self, by: usize, filled: bool) -> Self {
        for (along, across) in [(1, self.width), (self.width, 1)] {
            let before = self.filled.clone();
            for line in 0..self.width {
                for at in 0..self.width {
                    if before[line * across + at * along] == filled {
                        for near in at.saturating_sub(by)..=(at + by).min(self.width - 1) {
                            self.filled[line * across + near * along] = filled;
                        }
                    }
                }
            }
        }
        self
    }

    fn at(&self, x: i32, y: i32) -> bool {
        let inside = |v: i32| (0..self.width as i32).contains(&v);
        inside(x) && inside(y) && self.filled[y as usize * self.width + x as usize]
    }

    /// Rings through the middle of every side between a filled square and an empty one, which
    /// makes diagonals of staircases. In half squares.
    fn outlines(&self) -> Vec<Vec<Point>> {
        const STEPS: [Point; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];
        // Walks along the sides with the filled square on the right.
        let side = |corner: Point, step: usize| {
            let [x, y] = corner;
            let (right, left) = match step {
                0 => ([x, y], [x, y - 1]),
                1 => ([x - 1, y], [x, y]),
                2 => ([x - 1, y - 1], [x - 1, y]),
                _ => ([x, y - 1], [x - 1, y - 1]),
            };
            self.at(right[0], right[1]) && !self.at(left[0], left[1])
        };
        let mut seen = vec![false; self.width * (self.width + 1)];
        let mut rings = Vec::new();
        for y in 0..self.width as i32 {
            for x in 0..self.width as i32 {
                // Every ring has a side that runs east along the top of a square.
                if !side([x, y], 0) || seen[y as usize * self.width + x as usize] {
                    continue;
                }
                let (mut corner, mut step) = ([x, y], 0);
                let mut ring = Vec::new();
                loop {
                    if step == 0 {
                        seen[corner[1] as usize * self.width + corner[0] as usize] = true;
                    }
                    let [dx, dy] = STEPS[step];
                    ring.push([2 * corner[0] + dx, 2 * corner[1] + dy]);
                    corner = [corner[0] + dx, corner[1] + dy];
                    let turns = [step + 1, step, step + 3].map(|step| step % 4);
                    step = turns
                        .into_iter()
                        .find(|step| side(corner, *step))
                        .unwrap_or(step);
                    if corner == [x, y] && step == 0 {
                        break;
                    }
                }
                rings.push(ring);
            }
        }
        rings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle(from: Point, to: Point) -> Vec<Vec<Point>> {
        vec![vec![from, [to[0], from[1]], to, [from[0], to[1]]]]
    }

    #[test]
    fn a_road_through_a_forest_leaves_no_gap() {
        let cover = Cover {
            squares: 128,
            gap: 1,
            smallest: 10.0,
        };
        let halves = [
            rectangle([200, 200], [495, 800]),
            rectangle([505, 200], [800, 800]),
        ];
        let rings = cover.outline(&halves, 1024, 2);
        assert_eq!(rings.len(), 1);
        let area = doubled_area(&rings[0]).abs() / 2.0;
        assert!((area / 360_000.0 - 1.0).abs() < 0.02, "{area}");
    }
}
