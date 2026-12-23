//! DAB+ (ETSI TS 102 563): five logical frames make an audio superframe
//! (120 ms), protected by Reed-Solomon and found by its Fire code; its
//! access units (AUs) are HE-AAC v2 frames, each with a CRC. The PAD rides in
//! a data stream element at an AU's start.

use crate::aac::{Aac, AacParams};
use crate::coding::crc16;
use crate::rs;

/// The Fire code of the superframe header: g(x) = (x^11 + 1)(x^5 + x^3 +
/// x^2 + x + 1), over bytes 2..11, in bytes 0..2.
pub fn fire_ok(sf: &[u8]) -> bool {
    if sf.len() < 11 {
        return false;
    }
    let mut c: u16 = 0;
    for &b in &sf[2..11] {
        for i in (0..8).rev() {
            let bit = (b >> i) & 1;
            let top = ((c >> 15) & 1) as u8;
            c <<= 1;
            if top ^ bit != 0 {
                c ^= 0x782F;
            }
        }
    }
    c == u16::from_be_bytes([sf[0], sf[1]])
}

/// Output of one superframe.
pub struct SuperOut {
    /// Interleaved stereo and its rate, per AU.
    pub audio: Vec<(Vec<f32>, u32)>,
    /// PAD of each AU that carried one (X-PAD in sending order, F-PAD).
    pub pads: Vec<Vec<u8>>,
    pub aus_ok: usize,
    pub aus_bad: usize,
}

pub struct DabPlus {
    /// Bytes per logical frame (3 * bit rate).
    frame_bytes: usize,
    frames: Vec<Vec<u8>>,
    synced: bool,
    misses: u32,
    aac: Option<Aac>,
    pub params: Option<AacParams>,
    pub rs_fixed: u64,
    pub rs_failed: u64,
    pub aus_ok: u64,
    pub aus_bad: u64,
}

impl DabPlus {
    pub fn new(frame_bytes: usize) -> Self {
        Self {
            frame_bytes,
            frames: Vec::new(),
            synced: false,
            misses: 0,
            aac: None,
            params: None,
            rs_fixed: 0,
            rs_failed: 0,
            aus_ok: 0,
            aus_bad: 0,
        }
    }

    pub fn synced(&self) -> bool {
        self.synced
    }

    /// A logical frame in; a superframe's audio when five have come.
    pub fn push(&mut self, lf: &[u8]) -> Option<SuperOut> {
        if lf.len() != self.frame_bytes {
            return None;
        }
        self.frames.push(lf.to_vec());
        if self.frames.len() < 5 {
            return None;
        }
        let mut sf: Vec<u8> = self.frames.concat();
        let s = sf.len() / 120;
        // Reed-Solomon over the s interleaved codewords
        let mut fixed = 0;
        let mut failed = 0;
        for i in 0..s {
            let mut cw: Vec<u8> = (0..120).map(|j| sf[i + j * s]).collect();
            match rs::correct(&mut cw) {
                Some(n) => {
                    fixed += n;
                    for (j, &b) in cw.iter().enumerate() {
                        sf[i + j * s] = b;
                    }
                }
                None => failed += 1,
            }
        }
        if !fire_ok(&sf) {
            if self.synced {
                self.misses += 1;
                if self.misses > 3 {
                    self.synced = false;
                }
            }
            // not a superframe start: slide by one logical frame
            self.frames.remove(0);
            if self.synced {
                // keep the rhythm while synced: drop the rest as lost
                self.frames.clear();
            }
            return None;
        }
        self.synced = true;
        self.misses = 0;
        self.frames.clear();
        self.rs_fixed += fixed as u64;
        self.rs_failed += failed as u64;
        Some(self.superframe(&sf[..110 * s]))
    }

    fn superframe(&mut self, sf: &[u8]) -> SuperOut {
        let b = sf[2];
        let params = AacParams {
            dac_48: b & 0x40 != 0,
            sbr: b & 0x20 != 0,
            stereo: b & 0x10 != 0,
            ps: b & 0x08 != 0,
        };
        let n = match (params.dac_48, params.sbr) {
            (false, true) => 2,
            (true, true) => 3,
            (false, false) => 4,
            (true, false) => 6,
        };
        let mut starts = vec![match n {
            2 => 5,
            3 => 6,
            4 => 8,
            _ => 11,
        }];
        let mut bit = 24;
        for _ in 1..n {
            let get = |at: usize| (sf[at / 8] >> (7 - at % 8)) & 1;
            let v = (0..12).fold(0usize, |a, k| (a << 1) | usize::from(get(bit + k)));
            starts.push(v);
            bit += 12;
        }
        starts.push(sf.len());
        if self.params != Some(params) || self.aac.is_none() {
            self.aac = Aac::new(params);
            self.params = Some(params);
        }
        let mut out = SuperOut { audio: Vec::new(), pads: Vec::new(), aus_ok: 0, aus_bad: 0 };
        for w in starts.windows(2) {
            let (a, e) = (w[0], w[1]);
            if a + 2 >= e || e > sf.len() {
                out.aus_bad += 1;
                continue;
            }
            let au = &sf[a..e];
            let n = au.len();
            if crc16(&au[..n - 2]) != u16::from_be_bytes([au[n - 2], au[n - 1]]) {
                out.aus_bad += 1;
                continue;
            }
            let au = &au[..n - 2];
            if let Some(p) = dse_pad(au) {
                out.pads.push(p);
            }
            if let Some(d) = &mut self.aac {
                match d.decode(au) {
                    Ok(a) => {
                        out.audio.push(a);
                        out.aus_ok += 1;
                    }
                    Err(_) => out.aus_bad += 1,
                }
            }
        }
        self.aus_ok += out.aus_ok as u64;
        self.aus_bad += out.aus_bad as u64;
        out
    }
}

/// The PAD in a data stream element at an AU's start: as an MPEG frame's,
/// X-PAD reversed then F-PAD; returned as X-PAD in sending order, F-PAD.
pub fn dse_pad(au: &[u8]) -> Option<Vec<u8>> {
    if au.len() < 3 || au[0] >> 5 != 4 {
        return None;
    }
    let mut count = usize::from(au[1]);
    let mut at = 2;
    if count == 255 {
        count += usize::from(*au.get(2)?);
        at = 3;
    }
    let d = au.get(at..at + count)?;
    if d.len() < 2 {
        return None;
    }
    let n = d.len();
    let mut v: Vec<u8> = d[..n - 2].iter().rev().copied().collect();
    v.extend_from_slice(&d[n - 2..]);
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fire_code_of_a_header() {
        let mut sf = vec![0u8; 20];
        sf[2..11].copy_from_slice(&[0x5C, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0]);
        // compute and store, then check
        let mut c: u16 = 0;
        for &b in &sf[2..11] {
            for i in (0..8).rev() {
                let bit = (b >> i) & 1;
                let top = ((c >> 15) & 1) as u8;
                c <<= 1;
                if top ^ bit != 0 {
                    c ^= 0x782F;
                }
            }
        }
        sf[..2].copy_from_slice(&c.to_be_bytes());
        assert!(fire_ok(&sf));
        sf[5] ^= 4;
        assert!(!fire_ok(&sf));
    }

    #[test]
    fn a_dse_gives_its_pad() {
        // DSE: id 4, tag 0, align 0; count 4: reversed X-PAD [b a] then F-PAD
        let au = [0x80, 4, b'b', b'a', 0x20, 0x02, 9, 9];
        assert_eq!(dse_pad(&au).unwrap(), vec![b'a', b'b', 0x20, 0x02]);
    }
}
