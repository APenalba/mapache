//! Optimal Huffman tables under JPEG's rules, and the bit stream they fill.

/// How often each symbol occurs.
pub type Counts = [u32; 256];

pub struct Table {
    /// Number of codes of each length, 1 to 16.
    pub lengths: [u8; 16],
    /// Symbols from the shortest code to the longest.
    pub symbols: Vec<u8>,
    codes: [(u16, u8); 256],
}

impl Table {
    pub fn new(counts: &Counts) -> Self {
        let mut used: Vec<(u32, u16)> = (0u16..256)
            .filter(|&s| counts[usize::from(s)] > 0)
            .map(|s| (counts[usize::from(s)], s))
            .collect();
        used.sort_unstable_by_key(|&(n, s)| (std::cmp::Reverse(n), s));

        let mut lengths = code_lengths(&used);
        // The all-ones code is not allowed. It belongs to the reserved symbol, the last one.
        if let Some(longest) = lengths.iter().rposition(|&n| n > 0) {
            lengths[longest] -= 1;
        }

        let mut codes = [(0, 0); 256];
        let mut symbols = Vec::with_capacity(used.len());
        let mut left = used.iter().map(|&(_, s)| s as u8);
        let mut code = 0u16;
        for (length, &n) in (1u8..).zip(&lengths) {
            code <<= 1;
            for symbol in left.by_ref().take(n.into()) {
                codes[usize::from(symbol)] = (code, length);
                symbols.push(symbol);
                code += 1;
            }
        }
        Self {
            lengths,
            symbols,
            codes,
        }
    }

    pub fn code(&self, symbol: u8) -> (u16, u8) {
        self.codes[usize::from(symbol)]
    }
}

/// Package-merge: the best code lengths with none over 16 bits, for symbols sorted by falling
/// count plus one reserved symbol that never occurs. Returns how many codes have each length.
fn code_lengths(used: &[(u32, u16)]) -> [u8; 16] {
    // A package is its weight and how many of the leaves it holds sit at each rank.
    let leaves: Vec<u32> = std::iter::once(0)
        .chain(used.iter().rev().map(|&(n, _)| n))
        .collect();
    // Each level records, in merged order, whether an entry is a leaf.
    let mut levels: Vec<Vec<bool>> = Vec::with_capacity(16);
    let mut packages: Vec<u32> = Vec::new();
    for _ in 0..16 {
        let mut merged: Vec<u32> = Vec::with_capacity(leaves.len() + packages.len());
        let mut kinds = Vec::with_capacity(merged.capacity());
        let (mut a, mut b) = (leaves.iter().peekable(), packages.iter().peekable());
        loop {
            let leaf = match (a.peek(), b.peek()) {
                (Some(x), Some(y)) => x <= y,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            merged.extend(if leaf { a.next() } else { b.next() });
            kinds.push(leaf);
        }
        packages = merged.as_chunks().0.iter().map(|[a, b]| a + b).collect();
        levels.push(kinds);
    }

    // Walk back: the leaves taken at each level each get one bit longer.
    let mut depth = vec![0usize; leaves.len()];
    let mut take = 2 * (leaves.len() - 1);
    for kinds in levels.iter().rev() {
        let taken = kinds[..take].iter().filter(|&&leaf| leaf).count();
        depth[..taken].iter_mut().for_each(|d| *d += 1);
        take = 2 * (take - taken);
    }
    let mut lengths = [0; 16];
    for d in depth {
        // A lone symbol shares the first level with the reserved one, so no depth is zero.
        lengths[d.max(1) - 1] += 1;
    }
    lengths
}

/// Packs bits, stuffing a zero after every 0xFF byte.
pub struct BitWriter<'a> {
    out: &'a mut Vec<u8>,
    bits: u64,
    count: u32,
}

impl<'a> BitWriter<'a> {
    pub fn new(out: &'a mut Vec<u8>) -> Self {
        Self {
            out,
            bits: 0,
            count: 0,
        }
    }

    pub fn put(&mut self, value: u32, length: u32) {
        self.bits = self.bits << length | u64::from(value);
        self.count += length;
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.bits >> self.count) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0);
            }
        }
    }

    /// Fills the last byte with ones, as the standard asks.
    pub fn finish(mut self) {
        self.put(0x7F, 7);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skewed_counts_stay_within_sixteen_bits() {
        // Fibonacci counts would need codes of up to 30 bits.
        let mut counts = [0; 256];
        let (mut a, mut b) = (1, 1);
        for count in &mut counts[..30] {
            *count = a;
            (a, b) = (b, a + b);
        }
        let table = Table::new(&counts);
        assert_eq!(table.symbols.len(), 30);
        let used: u32 = (1..)
            .zip(table.lengths)
            .map(|(length, n)| u32::from(n) << (16 - length))
            .sum();
        assert_eq!(used, (1 << 16) - 1, "only the all-ones code is left over");
    }
}
