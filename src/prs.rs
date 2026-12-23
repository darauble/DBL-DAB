//! Transmission mode I (EN 300 401 clause 14) and its phase reference symbol
//! (14.3.2, tables 23 and 24), and the frequency interleaving (14.6).

use num_complex::Complex32;

/// Samples per second (the system clock).
pub const RATE: f64 = 2_048_000.0;
/// Useful part of a symbol (the FFT size).
pub const TU: usize = 2048;
/// Guard interval.
pub const TG: usize = 504;
/// A whole symbol.
pub const TS: usize = TU + TG;
/// The null symbol.
pub const TNULL: usize = 2656;
/// Symbols in a frame after the null symbol (PRS, 3 FIC, 72 MSC).
pub const SYMBOLS: usize = 76;
/// A transmission frame: 96 ms.
pub const FRAME: usize = TNULL + SYMBOLS * TS;
/// Carriers used (-768..=768 without 0).
pub const K: usize = 1536;
/// FIC symbols (after the PRS).
pub const FIC_SYMBOLS: usize = 3;
/// Bits per OFDM symbol.
pub const SYMBOL_BITS: usize = 2 * K;

/// Table 23: for each run of 32 carriers k' .. k'+31: (k', i, n).
const ROWS: [(i32, usize, u8); 48] = [
    (-768, 0, 1),
    (-736, 1, 2),
    (-704, 2, 0),
    (-672, 3, 1),
    (-640, 0, 3),
    (-608, 1, 2),
    (-576, 2, 2),
    (-544, 3, 3),
    (-512, 0, 2),
    (-480, 1, 1),
    (-448, 2, 2),
    (-416, 3, 3),
    (-384, 0, 1),
    (-352, 1, 2),
    (-320, 2, 3),
    (-288, 3, 3),
    (-256, 0, 2),
    (-224, 1, 2),
    (-192, 2, 2),
    (-160, 3, 1),
    (-128, 0, 1),
    (-96, 1, 3),
    (-64, 2, 1),
    (-32, 3, 2),
    (1, 0, 3),
    (33, 3, 1),
    (65, 2, 1),
    (97, 1, 1),
    (129, 0, 2),
    (161, 3, 2),
    (193, 2, 1),
    (225, 1, 0),
    (257, 0, 2),
    (289, 3, 2),
    (321, 2, 3),
    (353, 1, 3),
    (385, 0, 0),
    (417, 3, 2),
    (449, 2, 1),
    (481, 1, 3),
    (513, 0, 3),
    (545, 3, 3),
    (577, 2, 3),
    (609, 1, 0),
    (641, 0, 3),
    (673, 3, 0),
    (705, 2, 1),
    (737, 1, 1),
];

/// Table 24: h(i, j).
const H: [[u8; 32]; 4] = [
    [
        0, 2, 0, 0, 0, 0, 1, 1, 2, 0, 0, 0, 2, 2, 1, 1, 0, 2, 0, 0, 0, 0, 1, 1, 2, 0, 0, 0, 2, 2, 1,
        1,
    ],
    [
        0, 3, 2, 3, 0, 1, 3, 0, 2, 1, 2, 3, 2, 3, 3, 0, 0, 3, 2, 3, 0, 1, 3, 0, 2, 1, 2, 3, 2, 3, 3,
        0,
    ],
    [
        0, 0, 0, 2, 0, 2, 1, 3, 2, 2, 0, 2, 2, 0, 1, 3, 0, 0, 0, 2, 0, 2, 1, 3, 2, 2, 0, 2, 2, 0, 1,
        3,
    ],
    [
        0, 1, 2, 1, 0, 3, 3, 2, 2, 3, 2, 1, 2, 1, 3, 2, 0, 1, 2, 1, 0, 3, 3, 2, 2, 3, 2, 1, 2, 1, 3,
        2,
    ],
];

/// The FFT bin of carrier `k` (-1024..1024).
pub fn bin(k: i32) -> usize {
    k.rem_euclid(TU as i32) as usize
}

/// The PRS in the frequency domain: unit phasors at the carriers' bins.
pub fn reference() -> Vec<Complex32> {
    let mut r = vec![Complex32::new(0.0, 0.0); TU];
    for &(k0, i, n) in &ROWS {
        for (j, &h) in H[i].iter().enumerate() {
            let k = k0 + j as i32;
            let q = (h + n) % 4;
            let ph = std::f32::consts::FRAC_PI_2 * f32::from(q);
            r[bin(k)] = Complex32::from_polar(1.0, ph);
        }
    }
    r
}

/// The frequency interleaving (14.6.1): for each of the K bit pairs, its
/// carrier k.
pub fn carriers() -> Vec<i32> {
    let mut out = Vec::with_capacity(K);
    let mut p = 0usize;
    for _ in 0..TU {
        p = (13 * p + 511) % TU;
        if (256..=1792).contains(&p) && p != 1024 {
            out.push(p as i32 - 1024);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prs_covers_the_carriers_and_the_interleaving_is_a_permutation() {
        let r = reference();
        let used = r.iter().filter(|z| z.norm() > 0.5).count();
        assert_eq!(used, K);
        assert!(r[0].norm() < 0.5, "no DC carrier");
        let c = carriers();
        assert_eq!(c.len(), K);
        let mut s = c.clone();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), K);
        assert!(s.iter().all(|&k| k != 0 && (-768..=768).contains(&k)));
        // the generator's first value, 511, is kept: carrier -513
        assert_eq!(c[0], -513);
        assert_eq!(FRAME, 196_608);
    }
}
