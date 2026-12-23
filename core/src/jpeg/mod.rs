//! Baseline JPEG for one job: small, flat-coloured maps over a slow link.
//!
//! Every choice serves size: quantisation weighs each coefficient against its real cost in bits,
//! Huffman tables are made for each picture, and all components share the same quantisation steps.
//!
//! Flat areas come out exact, whatever the strength, if Y, Cb and Cr of their colour are
//! multiples of 4. Shapes in pure white or black get cleaner edges than in near-white or near-black.

mod dct;
mod huffman;
mod planes;
mod quantise;

use dct::Block;
use huffman::{BitWriter, Counts, Table};
pub use planes::Planes;
use quantise::{Costs, END_OF_BLOCK, SIXTEEN_ZEROS};

pub const WIDTH: usize = 480;
pub const HEIGHT: usize = 240;

/// The range of compression strengths, from nearly clean to barely readable.
pub const STRENGTH: std::ops::RangeInclusive<f32> = 0.2..=8.0;

const MCUS_PER_ROW: usize = WIDTH / 16;
const MCUS: usize = MCUS_PER_ROW * (HEIGHT / 16);
/// Four luma blocks, one Cb and one Cr.
const BLOCKS_PER_MCU: usize = 6;

/// Table ids as in the DHT segments, in the order of `Encoder::counts`.
const HUFFMAN_IDS: [u8; 4] = [0x00, 0x10, 0x01, 0x11];

/// A Huffman symbol and the raw bits after it, whose number is the low half of the symbol.
struct Token {
    table: usize,
    symbol: u8,
    bits: u16,
}

/// Keeps its buffers, and what it learnt from the last picture, from one picture to the next.
pub struct Encoder {
    blocks: Vec<Block>,
    dc_levels: Vec<i32>,
    dc_trail: Vec<[usize; 3]>,
    ac_levels: Vec<(usize, i32)>,
    tokens: Vec<Token>,
    counts: Option<[Counts; 4]>,
    strength: f32,
}

impl Default for Encoder {
    fn default() -> Self {
        let blocks = MCUS * BLOCKS_PER_MCU;
        Self {
            blocks: std::iter::repeat_with(|| Block::EMPTY)
                .take(blocks)
                .collect(),
            dc_levels: vec![0; blocks],
            dc_trail: Vec::new(),
            ac_levels: Vec::new(),
            tokens: Vec::new(),
            counts: None,
            strength: 1.5,
        }
    }
}

impl Encoder {
    /// The strength that `encode_to_size` has arrived at.
    pub fn strength(&self) -> f32 {
        self.strength
    }

    /// Replaces `out` with the picture at a given strength, kept within `STRENGTH`.
    pub fn encode(&mut self, planes: &Planes, strength: f32, out: &mut Vec<u8>) {
        let strength = strength.clamp(*STRENGTH.start(), *STRENGTH.end());
        self.transform(planes);
        if self.counts.is_none() {
            self.quantise(strength);
        }
        self.quantise(strength);
        self.write(strength, out);
    }

    /// Replaces `out` with the picture in about `target` bytes, header included.
    ///
    /// Starts from the strength of the last picture. A size a little off is accepted and only
    /// steers the next one, so that the strength drifts instead of jumping.
    pub fn encode_to_size(&mut self, planes: &Planes, target: usize, out: &mut Vec<u8>) {
        const PASSES: usize = 5;
        self.transform(planes);
        if self.counts.is_none() {
            self.quantise(self.strength);
        }
        for _ in 0..PASSES {
            self.quantise(self.strength);
            self.write(self.strength, out);
            let excess = out.len() as f32 / target as f32;
            let close = (0.88..=1.08).contains(&excess);
            // Size falls roughly as strength to the power of -0.7.
            let correction = excess.powf(if close { 0.3 } else { 1.4 });
            let strength = (self.strength * correction).clamp(*STRENGTH.start(), *STRENGTH.end());
            let settled = close || strength == self.strength;
            self.strength = strength;
            if settled {
                break;
            }
        }
    }

    fn transform(&mut self, planes: &Planes) {
        for (i, mcu) in self
            .blocks
            .as_chunks_mut::<BLOCKS_PER_MCU>()
            .0
            .iter_mut()
            .enumerate()
        {
            let (x, y) = (i % MCUS_PER_ROW * 8, i / MCUS_PER_ROW * 8);
            for (b, block) in mcu[..4].iter_mut().enumerate() {
                let (x, y) = (2 * x + b % 2 * 8, 2 * y + b / 2 * 8);
                block.read(&planes.y[..], y * WIDTH + x, WIDTH);
            }
            let at = y * (WIDTH / 2) + x;
            mcu[4].read(&planes.cb[..], at, WIDTH / 2);
            mcu[5].read(&planes.cr[..], at, WIDTH / 2);
        }
    }

    /// Turns the coefficients into tokens, at the prices of the symbols counted the last time.
    fn quantise(&mut self, strength: f32) {
        let table = quantisation_table(strength).map(f32::from);
        let lambda = 0.13 * (38.0 * strength).powi(2);
        let costs: [Costs; 4] = match &self.counts {
            Some(counts) => counts.each_ref().map(Costs::learn),
            None => std::array::from_fn(|_| Costs::guess()),
        };

        let blocks = 0..self.blocks.len();
        let components = [0..4, 4..5, 5..6];
        for (members, costs) in components.iter().zip([&costs[0], &costs[2], &costs[2]]) {
            quantise::dc(
                &self.blocks,
                blocks
                    .clone()
                    .filter(|i| members.contains(&(i % BLOCKS_PER_MCU))),
                table[0],
                0.4 * lambda,
                costs,
                &mut self.dc_levels,
                &mut self.dc_trail,
            );
        }

        let mut counts = [[0; 256]; 4];
        self.tokens.clear();
        let mut push = |table: usize, symbol: u8, value: i32| {
            counts[table][usize::from(symbol)] += 1;
            // Negative values are sent as their ones' complement.
            let bits = (value + (value >> 31)) as u16 & ((1 << (symbol & 15)) - 1);
            self.tokens.push(Token {
                table,
                symbol,
                bits,
            });
        };
        let mut last_dc = [0; 3];
        for (i, (block, &dc)) in self.blocks.iter().zip(&self.dc_levels).enumerate() {
            let component = (i % BLOCKS_PER_MCU).saturating_sub(3);
            let (dc_table, ac_table) = if component == 0 { (0, 1) } else { (2, 3) };

            let difference = dc - std::mem::replace(&mut last_dc[component], dc);
            push(dc_table, quantise::size(difference), difference);

            // Busy blocks hide errors, faint roads on a flat ground do not. A steeper rule than
            // the square root pleases the metrics more, but eats into small text.
            let masking = match component {
                0 => ((block.activity + 2000.0) / 40000.0).sqrt(),
                _ => 1.0,
            };
            let lambda = lambda * masking * neglect(i / BLOCKS_PER_MCU);
            quantise::ac(
                &block.coefs,
                &table,
                lambda,
                &costs[ac_table],
                &mut self.ac_levels,
            );
            let mut end = 0;
            for &(at, level) in &self.ac_levels {
                let run = at - end - 1;
                for _ in 0..run / 16 {
                    push(ac_table, SIXTEEN_ZEROS, 0);
                }
                push(
                    ac_table,
                    (run % 16) as u8 * 16 + quantise::size(level),
                    level,
                );
                end = at;
            }
            if end < 63 {
                push(ac_table, END_OF_BLOCK, 0);
            }
        }
        self.counts = Some(counts);
    }

    fn write(&self, strength: f32, out: &mut Vec<u8>) {
        let Some(counts) = &self.counts else { return };
        let tables = counts.each_ref().map(Table::new);

        out.clear();
        out.extend([0xFF, 0xD8]);
        segment(out, 0xE0, |out| {
            out.extend(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0")
        });
        // One table would do, and one segment for all the Huffman tables, but this is the layout the
        // real dash is known to accept. It costs some 80 bytes.
        for id in 0..2 {
            segment(out, 0xDB, |out| {
                out.push(id);
                out.extend(quantisation_table(strength));
            });
        }
        segment(out, 0xC0, |out| {
            out.push(8);
            out.extend((HEIGHT as u16).to_be_bytes());
            out.extend((WIDTH as u16).to_be_bytes());
            out.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        });
        for (id, table) in HUFFMAN_IDS.iter().zip(&tables) {
            segment(out, 0xC4, |out| {
                out.push(*id);
                out.extend(table.lengths);
                out.extend(&table.symbols);
            });
        }
        segment(out, 0xDA, |out| {
            out.extend([3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0])
        });

        let mut bits = BitWriter::new(out);
        for token in &self.tokens {
            let (code, length) = tables[token.table].code(token.symbol);
            let raw = u32::from(token.symbol & 15);
            let value = u32::from(code) << raw | u32::from(token.bits);
            bits.put(value, u32::from(length) + raw);
        }
        bits.finish();
        out.extend([0xFF, 0xD9]);
    }
}

/// How little errors matter in a block of 16x16 pixels: bytes go where the rider looks, to the
/// cards on top and the road ahead.
fn neglect(mcu: usize) -> f32 {
    let (x, y) = (mcu % MCUS_PER_ROW, mcu / MCUS_PER_ROW);
    if y < 4 || (y < 12 && (10..22).contains(&x)) {
        0.6
    } else {
        1.0
    }
}

/// Appends a marker segment, filling in its length.
fn segment(out: &mut Vec<u8>, marker: u8, body: impl FnOnce(&mut Vec<u8>)) {
    out.extend([0xFF, marker, 0, 0]);
    let start = out.len() - 2;
    body(out);
    let length = (out.len() - start) as u16;
    out[start..start + 2].copy_from_slice(&length.to_be_bytes());
}

/// The table for all components, in zigzag order: steps grow with frequency.
fn quantisation_table(strength: f32) -> [u8; 64] {
    let mut table = dct::ZIGZAG.map(|place| {
        let frequency = ((place % 8) as f32).hypot((place / 8) as f32);
        (38.0 * strength * (1.0 + 0.2 * frequency))
            .round()
            .clamp(1.0, 255.0) as u8
    });
    // Powers of two that do not follow the strength, for flat colours to stay put.
    table[0] = if strength < 0.7 { 16 } else { 32 };
    table
}
