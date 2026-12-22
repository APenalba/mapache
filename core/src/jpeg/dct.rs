//! Forward DCT of 8x8 blocks, coefficients in zigzag order.

/// Raster index of each coefficient, in the order JPEG sends them.
pub const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

type Lanes = [f32; 8];

fn map(a: &Lanes, b: &Lanes, f: impl Fn(f32, f32) -> f32) -> Lanes {
    std::array::from_fn(|i| f(a[i], b[i]))
}

/// One 8-point orthonormal DCT down the columns, eight columns at a time.
fn columns(m: &mut [Lanes; 8]) {
    let add = |a: &Lanes, b: &Lanes| map(a, b, |a, b| a + b);
    let sub = |a: &Lanes, b: &Lanes| map(a, b, |a, b| a - b);
    let turn = |a: &Lanes, ca: f32, b: &Lanes, cb: f32| map(a, b, |a, b| a * ca + b * cb);

    // cos(k * pi / 16) / 2
    const C1: f32 = 0.490_392_64;
    const C2: f32 = 0.461_939_77;
    const C3: f32 = 0.415_734_8;
    const C4: f32 = 0.353_553_38;
    const C5: f32 = 0.277_785_12;
    const C6: f32 = 0.191_341_71;
    const C7: f32 = 0.097_545_16;

    let sums: [Lanes; 4] = std::array::from_fn(|i| add(&m[i], &m[7 - i]));
    let [d0, d1, d2, d3]: [Lanes; 4] = std::array::from_fn(|i| sub(&m[i], &m[7 - i]));

    let (outer, inner) = (add(&sums[0], &sums[3]), add(&sums[1], &sums[2]));
    m[0] = turn(&outer, C4, &inner, C4);
    m[4] = turn(&outer, C4, &inner, -C4);
    let (outer, inner) = (sub(&sums[0], &sums[3]), sub(&sums[1], &sums[2]));
    m[2] = turn(&outer, C2, &inner, C6);
    m[6] = turn(&outer, C6, &inner, -C2);

    m[1] = add(&turn(&d0, C1, &d1, C3), &turn(&d2, C5, &d3, C7));
    m[3] = add(&turn(&d0, C3, &d1, -C7), &turn(&d2, -C1, &d3, -C5));
    m[5] = add(&turn(&d0, C5, &d1, -C1), &turn(&d2, C7, &d3, C3));
    m[7] = add(&turn(&d0, C7, &d1, -C5), &turn(&d2, C3, &d3, -C1));
}

fn transpose(m: &[Lanes; 8]) -> [Lanes; 8] {
    std::array::from_fn(|r| std::array::from_fn(|c| m[c][r]))
}

/// Lets white and black shapes overshoot what the screen can show. The decoder clips the excess,
/// and the rounder profile spares the ringing that sharp edges leave around text.
fn overshoot(m: &mut [Lanes; 8]) {
    const PER_NEIGHBOUR: f32 = 2.0;
    for (limit, push) in [(127.0, PER_NEIGHBOUR), (-128.0, -PER_NEIGHBOUR)] {
        let clipped = m.map(|row| row.map(|v| v == limit));
        if !clipped.as_flattened().contains(&true) {
            continue;
        }
        for r in 0..8 {
            for c in 0..8 {
                if clipped[r][c] {
                    let around = [
                        clipped[r.max(1) - 1][c],
                        clipped[r.min(6) + 1][c],
                        clipped[r][c.max(1) - 1],
                        clipped[r][c.min(6) + 1],
                    ];
                    let neighbours = around.iter().filter(|&&hit| hit).count();
                    m[r][c] += push * (1 + neighbours) as f32;
                }
            }
        }
    }
}

pub struct Block {
    /// DC first, then AC in zigzag order.
    pub coefs: [f32; 64],
    /// Sum of the squared AC coefficients: zero for a block of one colour.
    pub activity: f32,
}

impl Block {
    pub const EMPTY: Self = Self {
        coefs: [0.0; 64],
        activity: 0.0,
    };

    /// Transforms the block of `plane` whose top left sample is at `at`.
    pub fn read(&mut self, plane: &[u8], at: usize, stride: usize) {
        let mut m = [[0.0; 8]; 8];
        for (row, line) in m.iter_mut().zip(plane[at..].chunks(stride)) {
            for (lane, &sample) in row.iter_mut().zip(line) {
                *lane = f32::from(sample) - 128.0;
            }
        }
        if m.as_flattened().iter().all(|&v| v == m[0][0]) {
            *self = Self::EMPTY;
            self.coefs[0] = m[0][0] * 8.0;
            return;
        }
        overshoot(&mut m);
        columns(&mut m);
        m = transpose(&m);
        columns(&mut m);
        m = transpose(&m);
        for (coef, &from) in self.coefs.iter_mut().zip(&ZIGZAG) {
            *coef = m[from / 8][from % 8];
        }
        self.activity = self.coefs[1..].iter().map(|c| c * c).sum();
    }
}
