//! Finds which filled shapes contain a position.

use mapache_core::geo::World;

/// Rows of about 400 m, each with the edges that cross it.
const ROW_SHIFT: u32 = 16;

pub struct Regions<T> {
    first_row: u32,
    rows: Vec<Vec<Edge>>,
    values: Vec<T>,
}

struct Edge {
    a: World,
    b: World,
    shape: u32,
}

impl<T: Copy> Regions<T> {
    pub fn new(shapes: Vec<(T, Vec<Vec<World>>)>) -> Self {
        let ys = || {
            let points = shapes.iter().flat_map(|(_, rings)| rings.iter().flatten());
            points.map(|point| point.y >> ROW_SHIFT)
        };
        let (first_row, last_row) = (ys().min().unwrap_or(0), ys().max().unwrap_or(0));
        let mut rows: Vec<Vec<Edge>> = Vec::new();
        rows.resize_with((last_row - first_row + 1) as usize, Vec::new);
        for (index, (_, rings)) in shapes.iter().enumerate() {
            for ring in rings {
                for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                    let (top, bottom) = (a.y.min(b.y) >> ROW_SHIFT, a.y.max(b.y) >> ROW_SHIFT);
                    for row in top..=bottom {
                        rows[(row - first_row) as usize].push(Edge {
                            a,
                            b,
                            shape: index as u32,
                        });
                    }
                }
            }
        }
        Self {
            first_row,
            rows,
            values: shapes.into_iter().map(|(value, _)| value).collect(),
        }
    }

    /// The value of the first of the shapes there.
    pub fn at(&self, position: World) -> Option<T> {
        let row = (position.y >> ROW_SHIFT).checked_sub(self.first_row)?;
        // A shape contains the position if an odd number of its edges lie to the east.
        let mut crossed: Vec<u32> = Vec::new();
        for edge in self.rows.get(row as usize)? {
            let (a, b) = (edge.a, edge.b);
            if (a.y > position.y) == (b.y > position.y) {
                continue;
            }
            let [ax, ay, bx, by] = [a.x, a.y, b.x, b.y].map(f64::from);
            let x = ax + (bx - ax) * (f64::from(position.y) - ay) / (by - ay);
            if x > f64::from(position.x) {
                match crossed.iter().position(|shape| *shape == edge.shape) {
                    Some(index) => drop(crossed.swap_remove(index)),
                    None => crossed.push(edge.shape),
                }
            }
        }
        crossed
            .iter()
            .min()
            .map(|shape| self.values[*shape as usize])
    }
}
