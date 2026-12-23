//! Channel coding (EN 300 401 clause 11 and 12): the rate 1/4 convolutional
//! code and its Viterbi decoder, the puncturing vectors, the energy
//! dispersal and the CRCs.

/// The mother code: K = 7, generators 133, 171, 145, 133 (octal), the most
/// significant bit the newest input.
const GEN: [u8; 4] = [0o133, 0o171, 0o145, 0o133];
const STATES: usize = 64;

fn parity(x: u8) -> u8 {
    (x.count_ones() & 1) as u8
}

/// The four output bits for input `b` with the shift register `state` (the
/// last six inputs, the newest in bit 5).
fn outputs(state: usize, b: u8) -> [u8; 4] {
    let reg = (b << 6) | state as u8;
    GEN.map(|g| parity(reg & g))
}

/// Encode `bits` (then six zero tail bits): 4 output bits per input bit.
pub fn encode(bits: &[u8]) -> Vec<u8> {
    let mut state = 0usize;
    let mut out = Vec::with_capacity(4 * (bits.len() + 6));
    for &b in bits.iter().chain(&[0u8; 6]) {
        out.extend(outputs(state, b));
        state = ((usize::from(b) << 5) | (state >> 1)) & 63;
    }
    out
}

/// The puncturing vector PI_n (n 1..=24, table 29): 32 bits, 8 + n of them
/// kept. The groups of four gain a bit in the order 0 4 2 6 1 5 3 7.
pub fn pi(n: usize) -> [bool; 32] {
    let order = [0, 4, 2, 6, 1, 5, 3, 7];
    let level = (n - 1) / 8;
    let extra = (n - 1) % 8 + 1;
    let mut v = [false; 32];
    for g in 0..8 {
        let ones = 1 + level + usize::from(order[..extra].contains(&g));
        for j in 0..ones {
            v[4 * g + j] = true;
        }
    }
    v
}

/// The tail's vector PI_X (24 bits, 12 kept).
pub const PI_X: [bool; 24] = [
    true, true, false, false, true, true, false, false, true, true, false, false, true, true,
    false, false, true, true, false, false, true, true, false, false,
];

/// A depuncturer: puts the received soft bits back where the code put them,
/// with 0 (unknown) where bits were left out.
#[derive(Default)]
pub struct Depuncture {
    pub out: Vec<i8>,
    at: usize,
}

impl Depuncture {
    /// `blocks` blocks of 128 coded bits with PI_n, taken from `input`.
    pub fn blocks(&mut self, input: &[i8], blocks: usize, n: usize) {
        let v = pi(n);
        for _ in 0..blocks * 4 {
            for &keep in &v {
                if keep {
                    self.out.push(input.get(self.at).copied().unwrap_or(0));
                    self.at += 1;
                } else {
                    self.out.push(0);
                }
            }
        }
    }

    /// The tail (24 coded bits, PI_X).
    pub fn tail(&mut self, input: &[i8]) {
        for &keep in &PI_X {
            if keep {
                self.out.push(input.get(self.at).copied().unwrap_or(0));
                self.at += 1;
            } else {
                self.out.push(0);
            }
        }
    }

    /// Received bits taken so far.
    pub fn taken(&self) -> usize {
        self.at
    }
}

/// Viterbi decoding of the rate 1/4 code with its six tail bits: `soft`
/// holds 4 * (n + 6) values (positive: 0); returns the n data bits.
pub fn viterbi(soft: &[i8]) -> Vec<u8> {
    let steps = soft.len() / 4;
    if steps < 6 {
        return Vec::new();
    }
    // branch tables: for each state and input, the next state and outputs
    let mut next = [[0usize; 2]; STATES];
    let mut sign = [[[0i32; 4]; 2]; STATES];
    for s in 0..STATES {
        for b in 0..2u8 {
            next[s][usize::from(b)] = ((usize::from(b) << 5) | (s >> 1)) & 63;
            let o = outputs(s, b);
            for j in 0..4 {
                sign[s][usize::from(b)][j] = if o[j] == 0 { 1 } else { -1 };
            }
        }
    }
    const NEG: i32 = i32::MIN / 2;
    let mut metric = [NEG; STATES];
    metric[0] = 0;
    let mut decisions = vec![[0u8; STATES]; steps];
    for t in 0..steps {
        let r = &soft[4 * t..4 * t + 4];
        let mut new = [NEG; STATES];
        let mut dec = [0u8; STATES];
        for s in 0..STATES {
            let m = metric[s];
            if m == NEG {
                continue;
            }
            for b in 0..2 {
                let sg = &sign[s][b];
                let bm: i32 = (0..4).map(|j| sg[j] * i32::from(r[j])).sum();
                let ns = next[s][b];
                let v = m + bm;
                if v > new[ns] {
                    new[ns] = v;
                    // which predecessor: its lowest bit (shifted out)
                    dec[ns] = (s & 1) as u8;
                }
            }
        }
        metric = new;
        decisions[t] = dec;
    }
    // trace back from state 0 (the tail ends there)
    let mut s = 0usize;
    let mut bits = vec![0u8; steps];
    for t in (0..steps).rev() {
        let b = (s >> 5) as u8;
        bits[t] = b;
        let low = usize::from(decisions[t][s]);
        s = ((s << 1) & 63) | low;
    }
    bits.truncate(steps - 6);
    bits
}

/// The energy dispersal sequence (12.1: x^9 + x^5 + 1, all ones at first).
pub fn prbs(n: usize) -> Vec<u8> {
    let mut r: u16 = 0x1FF;
    (0..n)
        .map(|_| {
            let b = (((r >> 8) ^ (r >> 4)) & 1) as u8;
            r = ((r << 1) | u16::from(b)) & 0x1FF;
            b
        })
        .collect()
}

/// Bits (MSB first) to bytes.
pub fn pack(bits: &[u8]) -> Vec<u8> {
    bits.chunks(8)
        .map(|c| c.iter().fold(0u8, |a, &b| (a << 1) | (b & 1)))
        .collect()
}

/// CRC-16 (CCITT, x^16 + x^12 + x^5 + 1, preset ones, sent inverted): true
/// when the last two bytes of `data` are its CRC.
pub fn crc16_ok(data: &[u8]) -> bool {
    if data.len() < 3 {
        return false;
    }
    let n = data.len() - 2;
    let c = crc16(&data[..n]);
    c == u16::from_be_bytes([data[n], data[n + 1]])
}

pub fn crc16(data: &[u8]) -> u16 {
    let mut c: u16 = 0xFFFF;
    for &b in data {
        c ^= u16::from(b) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x1021
            } else {
                c << 1
            };
        }
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_puncturing_vectors_keep_eight_plus_n() {
        for n in 1..=24 {
            assert_eq!(pi(n).iter().filter(|&&b| b).count(), 8 + n, "PI_{n}");
        }
        let s = |v: [bool; 32]| v.iter().map(|&b| if b { '1' } else { '0' }).collect::<String>();
        assert_eq!(s(pi(1)), "11001000100010001000100010001000");
        assert_eq!(s(pi(16)), "11101110111011101110111011101110");
        assert_eq!(s(pi(24)), "11111111111111111111111111111111");
    }

    #[test]
    fn the_prbs_starts_as_the_standard_says() {
        let p = prbs(16);
        let s: String = p.iter().map(|b| char::from(b'0' + b)).collect();
        assert_eq!(s, "0000011110111110");
    }

    #[test]
    fn viterbi_corrects_errors_and_erasures() {
        let mut s = 99u64;
        let bits: Vec<u8> = (0..768)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
                (s >> 40) as u8 & 1
            })
            .collect();
        let coded = encode(&bits);
        let mut soft: Vec<i8> = coded.iter().map(|&b| if b == 0 { 60 } else { -60 }).collect();
        // puncture to PI_16 for the most, as the FIC, and flip some bits
        for (i, v) in soft.iter_mut().enumerate() {
            if !pi(16)[i % 32] {
                *v = 0;
            }
            if i % 97 == 0 {
                *v = -*v;
            }
        }
        assert_eq!(viterbi(&soft), bits);
    }

    #[test]
    fn crc_of_a_fib() {
        let mut fib = vec![0u8; 32];
        fib[0] = 0xFF;
        let c = crc16(&fib[..30]);
        fib[30..].copy_from_slice(&c.to_be_bytes());
        assert!(crc16_ok(&fib));
        fib[3] ^= 1;
        assert!(!crc16_ok(&fib));
    }
}
