//! The Main Service Channel (EN 300 401 clauses 5.3, 11.3 and 12): a
//! sub-channel's capacity units cut out of each CIF, time deinterleaved
//! over 16 CIFs, depunctured (UEP or EEP), Viterbi decoded and the energy
//! dispersal removed: one logical frame (24 ms) per CIF.

use crate::coding::{Depuncture, pack, prbs, viterbi};
use crate::fig::{Protection, SubChannel};
use crate::prs::SYMBOL_BITS;

/// MSC symbols per CIF in mode I (four CIFs per frame).
pub const CIF_SYMBOLS: usize = 18;
pub const CIF_BITS: usize = CIF_SYMBOLS * SYMBOL_BITS;
/// Bits of a capacity unit.
pub const CU_BITS: usize = 64;

/// The interleaver's delays (12.2, table 32), by bit index mod 16.
const DELAY: [usize; 16] = [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15];

/// UEP profiles (table 15): L1..L4 and PI1..PI4 for each index of the
/// UEP table (`fig::UEP`). Each entry's blocks and kept bits add up to its
/// capacity (checked by a test).
const UEP_PROFILES: [([u16; 4], [u8; 4]); 64] = [
    ([3, 4, 17, 0], [5, 3, 2, 0]),
    ([3, 3, 18, 0], [11, 6, 5, 0]),
    ([3, 4, 14, 3], [15, 9, 6, 8]),
    ([3, 4, 14, 3], [22, 13, 8, 13]),
    ([3, 5, 13, 3], [24, 17, 12, 17]),
    ([4, 3, 26, 3], [5, 4, 2, 3]),
    ([3, 4, 26, 3], [9, 6, 4, 6]),
    ([3, 4, 26, 3], [15, 10, 6, 9]),
    ([3, 4, 26, 3], [24, 14, 8, 15]),
    ([3, 5, 25, 3], [24, 18, 13, 18]),
    ([6, 10, 23, 3], [5, 4, 2, 3]),
    ([6, 10, 23, 3], [9, 6, 4, 5]),
    ([6, 12, 21, 3], [16, 7, 6, 9]),
    ([6, 10, 23, 3], [23, 13, 8, 13]),
    ([6, 9, 31, 2], [5, 3, 2, 3]),
    ([6, 9, 33, 0], [11, 6, 5, 0]),
    ([6, 12, 27, 3], [16, 8, 6, 9]),
    ([6, 10, 29, 3], [23, 13, 8, 13]),
    ([6, 11, 28, 3], [24, 18, 12, 18]),
    ([6, 10, 41, 3], [6, 3, 2, 3]),
    ([6, 10, 41, 3], [11, 6, 5, 6]),
    ([6, 11, 40, 3], [16, 8, 6, 7]),
    ([6, 10, 41, 3], [23, 13, 8, 13]),
    ([6, 10, 41, 3], [24, 17, 12, 18]),
    ([7, 9, 53, 3], [5, 4, 2, 4]),
    ([7, 10, 52, 3], [9, 6, 4, 6]),
    ([6, 12, 51, 3], [16, 9, 6, 10]),
    ([6, 10, 53, 3], [22, 12, 9, 12]),
    ([6, 13, 50, 3], [24, 18, 13, 19]),
    ([14, 17, 50, 3], [5, 4, 2, 5]),
    ([11, 21, 49, 3], [9, 6, 4, 8]),
    ([11, 23, 47, 3], [16, 8, 6, 9]),
    ([11, 21, 49, 3], [23, 12, 9, 14]),
    ([12, 19, 62, 3], [5, 3, 2, 4]),
    ([11, 21, 61, 3], [11, 6, 5, 7]),
    ([11, 22, 60, 3], [16, 9, 6, 10]),
    ([11, 21, 61, 3], [22, 12, 9, 14]),
    ([11, 20, 62, 3], [24, 17, 13, 19]),
    ([11, 19, 87, 3], [5, 4, 2, 4]),
    ([11, 23, 83, 3], [11, 6, 5, 9]),
    ([11, 24, 82, 3], [16, 8, 6, 11]),
    ([11, 21, 85, 3], [22, 11, 9, 13]),
    ([11, 22, 84, 3], [24, 18, 12, 19]),
    ([11, 20, 110, 3], [6, 4, 2, 5]),
    ([11, 22, 108, 3], [10, 6, 4, 9]),
    ([11, 24, 106, 3], [16, 10, 6, 11]),
    ([11, 20, 110, 3], [22, 13, 9, 13]),
    ([11, 21, 109, 3], [24, 20, 13, 24]),
    ([12, 22, 131, 3], [8, 6, 2, 6]),
    ([12, 26, 127, 3], [12, 8, 4, 11]),
    ([11, 20, 134, 3], [16, 10, 7, 9]),
    ([11, 22, 132, 3], [24, 16, 10, 15]),
    ([11, 24, 130, 3], [24, 20, 12, 20]),
    ([11, 24, 154, 3], [6, 5, 2, 5]),
    ([11, 24, 154, 3], [12, 9, 5, 10]),
    ([11, 27, 151, 3], [16, 10, 7, 10]),
    ([11, 22, 156, 3], [24, 14, 10, 13]),
    ([11, 26, 152, 3], [24, 19, 14, 18]),
    ([11, 26, 200, 3], [8, 5, 2, 6]),
    ([11, 25, 201, 3], [13, 9, 5, 10]),
    ([11, 26, 200, 3], [24, 17, 9, 17]),
    ([11, 27, 247, 3], [8, 6, 2, 7]),
    ([11, 24, 250, 3], [16, 9, 7, 10]),
    ([12, 28, 245, 3], [24, 20, 14, 23]),
];

/// The puncturing of a sub-channel: (blocks of 128 coded bits, PI) runs.
pub fn profile(s: &SubChannel) -> Vec<(usize, usize)> {
    match s.protection {
        Protection::Uep { index } => {
            let (l, p) = UEP_PROFILES[usize::from(index)];
            l.iter()
                .zip(p)
                .filter(|(l, _)| **l > 0)
                .map(|(&l, p)| (usize::from(l), usize::from(p)))
                .collect()
        }
        Protection::Eep { level, b: false } => {
            let size = usize::from(s.size);
            match level {
                1 => {
                    let n = size / 12;
                    vec![(6 * n - 3, 24), (3, 23)]
                }
                2 => {
                    let n = size / 8;
                    if n == 1 {
                        vec![(5, 13), (1, 12)]
                    } else {
                        vec![(2 * n - 3, 14), (4 * n + 3, 13)]
                    }
                }
                3 => {
                    let n = size / 6;
                    vec![(6 * n - 3, 8), (3, 7)]
                }
                _ => {
                    let n = size / 4;
                    vec![(4 * n - 3, 3), (2 * n + 3, 2)]
                }
            }
        }
        Protection::Eep { level, b: true } => {
            let (div, p1) = [(27, 10), (21, 6), (18, 4), (15, 2)][usize::from(level - 1)];
            let n = usize::from(s.size) / div;
            vec![(24 * n - 3, p1), (3, p1 - 1)]
        }
    }
}

/// One sub-channel's decoder.
pub struct SubChannelDecoder {
    pub sub: SubChannel,
    runs: Vec<(usize, usize)>,
    /// The last 16 CIFs' bits of the sub-channel (oldest first).
    history: Vec<Vec<i8>>,
    dispersal: Vec<u8>,
}

impl SubChannelDecoder {
    pub fn new(sub: SubChannel) -> Self {
        let runs = profile(&sub);
        let data_bits = runs.iter().map(|r| r.0).sum::<usize>() * 32;
        Self {
            sub,
            runs,
            history: Vec::new(),
            dispersal: prbs(data_bits),
        }
    }

    /// The bytes of a logical frame.
    pub fn frame_bytes(&self) -> usize {
        self.dispersal.len() / 8
    }

    /// Forget the interleaver (a gap).
    pub fn reset(&mut self) {
        self.history.clear();
    }

    /// One CIF's soft bits in; a logical frame out once 16 have come.
    pub fn cif(&mut self, cif: &[i8]) -> Option<Vec<u8>> {
        let a = usize::from(self.sub.start) * CU_BITS;
        let b = a + usize::from(self.sub.size) * CU_BITS;
        if b > cif.len() {
            return None;
        }
        self.history.push(cif[a..b].to_vec());
        if self.history.len() > 16 {
            self.history.remove(0);
        }
        if self.history.len() < 16 {
            return None;
        }
        let n = b - a;
        let mut x = vec![0i8; n];
        for (i, v) in x.iter_mut().enumerate() {
            *v = self.history[DELAY[i % 16]][i];
        }
        let mut d = Depuncture::default();
        for &(blocks, pi) in &self.runs {
            d.blocks(&x, blocks, pi);
        }
        d.tail(&x);
        let mut bits = viterbi(&d.out);
        for (v, p) in bits.iter_mut().zip(&self.dispersal) {
            *v ^= p;
        }
        Some(pack(&bits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fig::UEP;

    fn sub(size: u16, protection: Protection) -> SubChannel {
        SubChannel {
            id: 1,
            start: 0,
            size,
            protection,
        }
    }

    #[test]
    fn every_profile_fills_its_capacity_and_carries_its_bit_rate() {
        let check = |s: SubChannel, kbps: usize| {
            let runs = profile(&s);
            let blocks: usize = runs.iter().map(|r| r.0).sum();
            assert_eq!(blocks * 32, kbps * 24, "{s:?}");
            let coded: usize = runs.iter().map(|&(l, p)| 4 * l * (8 + p)).sum::<usize>() + 12;
            let cap = usize::from(s.size) * CU_BITS;
            assert!(coded <= cap && cap - coded < 32, "{s:?}: {coded} of {cap}");
        };
        for (i, &(size, _, kbps)) in UEP.iter().enumerate() {
            check(sub(size, Protection::Uep { index: i as u8 }), usize::from(kbps));
        }
        for level in 1..=4u8 {
            let per8 = [12, 8, 6, 4][usize::from(level - 1)];
            for n in 1..=8u16 {
                check(sub(per8 * n, Protection::Eep { level, b: false }), 8 * usize::from(n));
            }
            let per32 = [27, 21, 18, 15][usize::from(level - 1)];
            for n in 1..=4u16 {
                check(sub(per32 * n, Protection::Eep { level, b: true }), 32 * usize::from(n));
            }
        }
    }
}
