//! The Fast Information Channel (EN 300 401 clause 5.2 and 11.2): mode I
//! carries it in the three symbols after the PRS, as four blocks of 2304
//! bits, each three FIBs (Fast Information Blocks) of 30 bytes and a CRC.

use crate::coding::{Depuncture, crc16_ok, pack, prbs, viterbi};
use crate::prs::{FIC_SYMBOLS, SYMBOL_BITS};

/// Coded bits of one FIC block in mode I.
const BLOCK: usize = 2304;
/// Data bits of one block: three FIBs.
const BLOCK_BITS: usize = 768;

/// The FIBs of a frame: each 30 bytes of FIGs (or None: CRC failed).
pub fn fibs(fic_soft: &[i8]) -> Vec<Option<[u8; 30]>> {
    debug_assert_eq!(fic_soft.len(), FIC_SYMBOLS * SYMBOL_BITS);
    let dispersal = prbs(BLOCK_BITS);
    let mut out = Vec::with_capacity(12);
    for b in fic_soft.chunks(BLOCK) {
        let mut d = Depuncture::default();
        d.blocks(b, 21, 16);
        d.blocks(b, 3, 15);
        d.tail(b);
        debug_assert_eq!(d.taken(), BLOCK);
        let mut bits = viterbi(&d.out);
        for (x, p) in bits.iter_mut().zip(&dispersal) {
            *x ^= p;
        }
        let bytes = pack(&bits);
        for fib in bytes.chunks(32) {
            out.push(crc16_ok(fib).then(|| {
                let mut f = [0u8; 30];
                f.copy_from_slice(&fib[..30]);
                f
            }));
        }
    }
    out
}
