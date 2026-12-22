//! Rate-distortion optimised quantisation: a coefficient is kept only if it is worth its bits.
//!
//! Both searches minimise `squared error + lambda * bits`, as trellis quantisers do.

use super::dct::Block;
use super::huffman::Counts;

pub const END_OF_BLOCK: u8 = 0x00;
pub const SIXTEEN_ZEROS: u8 = 0xF0;

/// Bits each symbol is expected to take, including the raw bits that follow it.
pub struct Costs([f32; 256]);

impl Costs {
    /// Learns from how often each symbol was used in the last picture.
    pub fn learn(counts: &Counts) -> Self {
        let total = counts.iter().sum::<u32>().max(1) as f32;
        Self(std::array::from_fn(|symbol| {
            let count = counts[symbol] as f32;
            let code = (total / (count + 0.5)).log2().clamp(1.0, 16.0);
            // A symbol also costs a byte in the table, shared among its uses.
            code + 8.0 / (count + 1.0) + (symbol & 15) as f32
        }))
    }

    /// A rough guess for the very first picture.
    pub fn guess() -> Self {
        Self(std::array::from_fn(|symbol| {
            2.0 + 0.6 * (symbol >> 4) as f32 + 2.0 * (symbol & 15) as f32
        }))
    }

    fn of(&self, symbol: u8) -> f32 {
        self.0[usize::from(symbol)]
    }
}

/// Number of raw bits a value needs.
pub fn size(value: i32) -> u8 {
    (32 - value.unsigned_abs().leading_zeros()) as u8
}

/// A coefficient that may be kept, with the cheapest way of getting to it.
#[derive(Clone, Copy, Default)]
struct Step {
    at: usize,
    level: i32,
    previous: usize,
    cost: f32,
    /// Error of dropping every coefficient up to and including this one.
    dropped: f32,
}

/// Chooses the AC levels of a block and fills `kept` with the `(position, level)` of the nonzero ones.
pub fn ac(
    coefs: &[f32; 64],
    table: &[f32; 64],
    lambda: f32,
    costs: &Costs,
    kept: &mut Vec<(usize, i32)>,
) {
    kept.clear();
    let mut steps = [Step::default(); 64];
    let mut count = 1;
    let mut dropped = 0.0;
    for at in 1..64 {
        let magnitude = coefs[at].abs();
        let dropped_before = dropped;
        dropped += magnitude * magnitude;
        let nearest = (magnitude / table[at] + 0.5) as i32;
        if nearest == 0 {
            continue;
        }
        let mut best = Step {
            at,
            cost: f32::INFINITY,
            dropped,
            ..Step::default()
        };
        for level in (nearest - 1).max(1)..=nearest {
            let error = magnitude - level as f32 * table[at];
            let fixed = dropped_before + error * error;
            for (previous, step) in steps[..count].iter().enumerate() {
                let run = at - step.at - 1;
                let bits = costs.of((run % 16) as u8 * 16 + size(level))
                    + (run / 16) as f32 * costs.of(SIXTEEN_ZEROS);
                let cost = step.cost - step.dropped + fixed + lambda * bits;
                if cost < best.cost {
                    best.cost = cost;
                    best.level = level;
                    best.previous = previous;
                }
            }
        }
        steps[count] = best;
        count += 1;
    }

    let mut last = 0;
    let mut least = f32::INFINITY;
    for (i, step) in steps[..count].iter().enumerate() {
        let end = if step.at < 63 {
            costs.of(END_OF_BLOCK)
        } else {
            0.0
        };
        let cost = step.cost - step.dropped + dropped + lambda * end;
        if cost < least {
            least = cost;
            last = i;
        }
    }
    while last > 0 {
        let step = steps[last];
        let level = if coefs[step.at] < 0.0 {
            -step.level
        } else {
            step.level
        };
        kept.push((step.at, level));
        last = step.previous;
    }
    kept.reverse();
}

/// Chooses the DC levels of one component, whose blocks are at `places` in scan order.
///
/// Each may move one level away from the nearest if that makes the differences cheaper. Blocks
/// of one colour may not: a flat background must not change shade.
pub fn dc(
    blocks: &[Block],
    places: impl DoubleEndedIterator<Item = usize> + Clone,
    step: f32,
    lambda: f32,
    costs: &Costs,
    levels: &mut [i32],
    trail: &mut Vec<[usize; 3]>,
) {
    trail.clear();
    let options = |place: usize| {
        let nearest = (blocks[place].coefs[0] / step).round() as i32;
        [nearest - 1, nearest, nearest + 1]
    };
    let mut before = [0; 3];
    let mut totals = [0.0; 3];
    for place in places.clone() {
        let block = &blocks[place];
        let now = options(place);
        let mut from = [0; 3];
        let mut next = [f32::INFINITY; 3];
        for (i, &level) in now.iter().enumerate() {
            if block.activity == 0.0 && i != 1 {
                continue;
            }
            let error = block.coefs[0] - level as f32 * step;
            for j in 0..3 {
                let total = totals[j] + error * error + lambda * costs.of(size(level - before[j]));
                if total < next[i] {
                    next[i] = total;
                    from[i] = j;
                }
            }
        }
        trail.push(from);
        before = now;
        totals = next;
    }

    let mut choice = (0..3).fold(1, |a, b| if totals[b] < totals[a] { b } else { a });
    for (place, from) in places.rev().zip(trail.iter().rev()) {
        levels[place] = options(place)[choice];
        choice = from[choice];
    }
}
