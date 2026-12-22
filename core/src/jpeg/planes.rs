use super::{HEIGHT, WIDTH};

const LUMA: usize = WIDTH * HEIGHT;
const CHROMA: usize = LUMA / 4;

/// A picture as full-range BT.601 planes, chroma halved both ways.
pub struct Planes {
    pub y: Box<[u8; LUMA]>,
    pub cb: Box<[u8; CHROMA]>,
    pub cr: Box<[u8; CHROMA]>,
}

impl Default for Planes {
    fn default() -> Self {
        Self {
            y: Box::new([0; LUMA]),
            cb: Box::new([128; CHROMA]),
            cr: Box::new([128; CHROMA]),
        }
    }
}

impl Planes {
    /// Converts an opaque RGBA picture of `WIDTH` by `HEIGHT`.
    pub fn fill_from_rgba(&mut self, rgba: &[u8]) {
        debug_assert_eq!(rgba.len(), LUMA * 4);

        for (y, &[r, g, b, _]) in self.y.iter_mut().zip(rgba.as_chunks().0) {
            let luma = 19595 * u32::from(r) + 38470 * u32::from(g) + 7471 * u32::from(b);
            *y = ((luma + (1 << 15)) >> 16) as u8;
        }

        // Each chroma sample is the plain mean of four pixels. Rounding down at one half keeps
        // the largest value at 255.
        const OFFSET: i32 = (128 << 18) + (1 << 17) - 1;
        let chroma_rows = (self.cb.as_chunks_mut::<{ WIDTH / 2 }>().0.iter_mut())
            .zip(self.cr.as_chunks_mut::<{ WIDTH / 2 }>().0)
            .zip(rgba.as_chunks::<{ WIDTH * 8 }>().0);
        for ((cb, cr), rows) in chroma_rows {
            let (top, bottom) = rows.split_at(WIDTH * 4);
            let squares = top.as_chunks::<8>().0.iter().zip(bottom.as_chunks::<8>().0);
            for ((cb, cr), (t, u)) in cb.iter_mut().zip(cr).zip(squares) {
                let [r, g, b] = [0, 1, 2].map(|i| {
                    i32::from(t[i]) + i32::from(t[i + 4]) + i32::from(u[i]) + i32::from(u[i + 4])
                });
                *cb = ((OFFSET - 11059 * r - 21709 * g + 32768 * b) >> 18) as u8;
                *cr = ((OFFSET + 32768 * r - 27439 * g - 5329 * b) >> 18) as u8;
            }
        }
    }
}
