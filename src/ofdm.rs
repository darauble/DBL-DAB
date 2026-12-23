//! The OFDM receiver (EN 300 401 clause 14, mode I): finds the frames by the
//! null symbol, corrects the frequency (fine from the guard intervals,
//! whole carriers from the phase reference symbol) and the timing (the
//! channel's impulse response from the PRS), and turns each frame's 75 data
//! symbols into soft bits (DQPSK, frequency deinterleaved).

use std::sync::Arc;

use num_complex::{Complex32, Complex64};
use rustfft::{Fft, FftPlanner};

use crate::prs::{self, FRAME, K, RATE, SYMBOL_BITS, SYMBOLS, TG, TNULL, TS, TU};

/// The FFT window starts this many samples into the guard interval before
/// the useful part, so echoes arriving early stay inside the window.
const EARLY: usize = 32;
/// The largest frequency error searched at acquisition, in carriers (kHz).
const MAX_CARRIERS: i32 = 40;
/// A frame's soft bits: 75 symbols (3 FIC, 72 MSC) of 3072 each; positive
/// is a 0 bit, negative a 1, 0 nothing known.
pub struct FrameBits {
    pub soft: Vec<i8>,
    /// Signal to noise (from the null symbol), dB.
    pub snr_db: f32,
    /// The null symbol (for the transmitter identification), as received.
    pub null: Vec<Complex32>,
}

impl FrameBits {
    /// Soft bits of data symbol `l` (0..75: 0..3 FIC, 3..75 MSC).
    pub fn symbol(&self, l: usize) -> &[i8] {
        &self.soft[l * SYMBOL_BITS..(l + 1) * SYMBOL_BITS]
    }
}

/// The receiver's state for the UI.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OfdmState {
    pub synced: bool,
    /// The frequency correction applied, Hz.
    pub freq_hz: f64,
    pub snr_db: f32,
    /// Frames since sync.
    pub frames: u64,
}

pub struct Ofdm {
    fft: Arc<dyn Fft<f32>>,
    ifft: Arc<dyn Fft<f32>>,
    reference: Vec<Complex32>,
    carriers: Vec<usize>,
    buf: Vec<Complex32>,
    /// Absolute index of `buf[0]`.
    base: u64,
    /// Absolute index of the next frame's null symbol, when synced.
    next: Option<u64>,
    freq_hz: f64,
    /// The oscillator's phase at absolute sample `nco_n0`.
    nco_n0: u64,
    nco_ph0: f64,
    /// Frames in a row whose null symbol was not quiet.
    bad_nulls: u32,
    state: OfdmState,
    scratch: Vec<Complex32>,
}

impl Default for Ofdm {
    fn default() -> Self {
        Self::new()
    }
}

impl Ofdm {
    pub fn new() -> Self {
        let mut p = FftPlanner::new();
        Self {
            fft: p.plan_fft_forward(TU),
            ifft: p.plan_fft_inverse(TU),
            reference: prs::reference(),
            carriers: prs::carriers().into_iter().map(prs::bin).collect(),
            buf: Vec::new(),
            base: 0,
            next: None,
            freq_hz: 0.0,
            nco_n0: 0,
            nco_ph0: 0.0,
            bad_nulls: 0,
            state: OfdmState::default(),
            scratch: Vec::new(),
        }
    }

    pub fn state(&self) -> OfdmState {
        self.state
    }

    /// Forget the sync (a gap in the input, a retune).
    pub fn reset(&mut self) {
        self.base += self.buf.len() as u64;
        self.buf.clear();
        self.next = None;
        self.state.synced = false;
        self.state.frames = 0;
        self.bad_nulls = 0;
    }

    /// Search again for the frames, keeping the input (the FIC failed).
    pub fn resync(&mut self) {
        self.next = None;
        self.state.synced = false;
        self.state.frames = 0;
    }

    /// Samples at 2.048 MHz in; the frames completed.
    pub fn push(&mut self, x: &[Complex32]) -> Vec<FrameBits> {
        self.buf.extend_from_slice(x);
        let mut out = Vec::new();
        loop {
            match self.next {
                None => {
                    if self.buf.len() < 2 * FRAME + TS {
                        break;
                    }
                    self.acquire();
                }
                Some(f) => {
                    let end = f + (FRAME + TS) as u64;
                    if end > self.base + self.buf.len() as u64 {
                        break;
                    }
                    if let Some(b) = self.frame(f) {
                        out.push(b);
                    }
                }
            }
        }
        self.trim();
        out
    }

    /// Drop input that no frame needs.
    fn trim(&mut self) {
        let keep_from = match self.next {
            Some(f) => f.saturating_sub(TS as u64),
            None => {
                let n = self.buf.len().saturating_sub(2 * FRAME + TS);
                self.base + n as u64
            }
        };
        if keep_from > self.base {
            let n = ((keep_from - self.base) as usize).min(self.buf.len());
            self.buf.drain(..n);
            self.base += n as u64;
        }
    }

    fn set_freq(&mut self, at: u64, hz: f64) {
        self.nco_ph0 = self.phase_at(at);
        self.nco_n0 = at;
        self.freq_hz = hz;
        self.state.freq_hz = hz;
    }

    fn phase_at(&self, n: u64) -> f64 {
        let w = -std::f64::consts::TAU * self.freq_hz / RATE;
        let d = n as f64 - self.nco_n0 as f64;
        (self.nco_ph0 + w * d).rem_euclid(std::f64::consts::TAU)
    }

    /// `len` samples from absolute `at`, mixed by the frequency correction.
    fn mixed(&self, at: u64, len: usize) -> Vec<Complex32> {
        let i = (at - self.base) as usize;
        let src = &self.buf[i..i + len];
        let w = -std::f64::consts::TAU * self.freq_hz / RATE;
        let step = Complex64::from_polar(1.0, w);
        let mut rot = Complex64::from_polar(1.0, self.phase_at(at));
        let mut out = Vec::with_capacity(len);
        for (j, &s) in src.iter().enumerate() {
            out.push(s * Complex32::new(rot.re as f32, rot.im as f32));
            rot *= step;
            if j % 1024 == 1023 {
                rot /= rot.norm();
            }
        }
        out
    }

    fn spectrum(&mut self, seg: &[Complex32]) -> Vec<Complex32> {
        let mut y = seg[..TU].to_vec();
        let mut sc = self.scratch_for_fft();
        self.fft.process_with_scratch(&mut y, &mut sc);
        self.scratch = sc;
        y
    }

    fn scratch_for_fft(&mut self) -> Vec<Complex32> {
        let n = self.fft.get_inplace_scratch_len();
        if self.scratch.len() < n {
            self.scratch.resize(n, Complex32::new(0.0, 0.0));
        }
        std::mem::take(&mut self.scratch)
    }

    /// Find the null symbol in the buffer, then the frequency.
    fn acquire(&mut self) {
        let n = 2 * FRAME;
        let mut acc = vec![0f64; n + 1];
        for i in 0..n {
            acc[i + 1] = acc[i] + f64::from(self.buf[i].norm_sqr());
        }
        let mean = acc[n] / n as f64 * TNULL as f64;
        let (mut p, mut low) = (0usize, f64::MAX);
        for i in 0..FRAME {
            let e = acc[i + TNULL] - acc[i];
            if e < low {
                low = e;
                p = i;
            }
        }
        if mean <= 0.0 || low > 0.4 * mean {
            // no null symbol: drop a frame of input and look again
            self.base += FRAME as u64;
            self.buf.drain(..FRAME);
            return;
        }
        let f = self.base + p as u64;
        // fine frequency from the guard intervals (the error from before)
        self.set_freq(f, self.freq_hz);
        let err = self.guard_error(f);
        let hz = self.freq_hz + err;
        self.set_freq(f, hz);
        // whole carriers from the PRS's differential pattern
        let seg = self.mixed(f + (TNULL + TG - EARLY) as u64, TU);
        let y = self.spectrum(&seg);
        let s = self.coarse(&y);
        let hz = self.freq_hz + f64::from(s) * RATE / TU as f64;
        self.set_freq(f, hz);
        self.next = Some(f);
        self.bad_nulls = 0;
        self.state.synced = true;
        self.state.frames = 0;
    }

    /// The frequency error from the guard intervals of a frame at `f`, Hz.
    fn guard_error(&self, f: u64) -> f64 {
        let seg = self.mixed(f, FRAME);
        let mut c = Complex64::new(0.0, 0.0);
        for l in 0..SYMBOLS {
            let s = TNULL + l * TS;
            for j in 0..TG {
                let a = seg[s + j];
                let b = seg[s + j + TU];
                let p = a * b.conj();
                c += Complex64::new(f64::from(p.re), f64::from(p.im));
            }
        }
        -c.arg() * RATE / (std::f64::consts::TAU * TU as f64)
    }

    /// The whole-carrier offset of the PRS spectrum `y`.
    fn coarse(&self, y: &[Complex32]) -> i32 {
        let mut best = (0i32, 0f32);
        for s in -MAX_CARRIERS..=MAX_CARRIERS {
            let mut c = Complex32::new(0.0, 0.0);
            for k in -767..=768i32 {
                if k == 0 || k == 1 {
                    continue;
                }
                let r = self.reference[prs::bin(k)] * self.reference[prs::bin(k - 1)].conj();
                let v = y[prs::bin(k + s)] * y[prs::bin(k - 1 + s)].conj();
                c += v * r.conj();
            }
            if c.norm() > best.1 {
                best = (s, c.norm());
            }
        }
        best.0
    }

    /// Decode the frame whose null symbol starts at absolute `f`.
    fn frame(&mut self, f: u64) -> Option<FrameBits> {
        let mut seg = self.mixed(f, FRAME + TS);
        // timing from the PRS's impulse response
        let prs_at = TNULL + TG - EARLY;
        let y0 = self.spectrum(&seg[prs_at..]);
        let mut h: Vec<Complex32> = y0
            .iter()
            .zip(&self.reference)
            .map(|(a, r)| a * r.conj())
            .collect();
        let mut sc = self.scratch_for_fft();
        self.ifft.process_with_scratch(&mut h, &mut sc);
        self.scratch = sc;
        let (m, _) = h
            .iter()
            .enumerate()
            .map(|(i, z)| (i, z.norm_sqr()))
            .fold((0, 0f32), |b, x| if x.1 > b.1 { x } else { b });
        let mut d = m as i64 - EARLY as i64;
        if d > (TU / 2) as i64 {
            d -= TU as i64;
        }
        if d.abs() > 8 {
            // too far off for this frame: move and decode it again
            let nf = (f as i64 + d) as u64;
            if nf < self.base || nf + (FRAME + TS) as u64 > self.base + self.buf.len() as u64 {
                self.next = Some(nf.max(self.base));
                return None;
            }
            self.next = Some(nf);
            seg = self.mixed(nf, FRAME + TS);
            return self.decode(nf, seg, 0);
        }
        self.decode(f, seg, d)
    }

    fn decode(&mut self, f: u64, seg: Vec<Complex32>, d: i64) -> Option<FrameBits> {
        // the null symbol must be quiet
        let p_null = seg[..TNULL - 64].iter().map(|z| z.norm_sqr()).sum::<f32>() / (TNULL - 64) as f32;
        let p_sig = seg[TNULL..TNULL + 4 * TS]
            .iter()
            .map(|z| z.norm_sqr())
            .sum::<f32>()
            / (4 * TS) as f32;
        if p_null > 0.5 * p_sig {
            self.bad_nulls += 1;
            if self.bad_nulls >= 3 {
                self.resync();
                return None;
            }
        } else {
            self.bad_nulls = 0;
        }
        let snr_db = 10.0 * ((p_sig - p_null).max(1e-12) / p_null.max(1e-12)).log10();
        let mut prev = self.spectrum(&seg[TNULL + TG - EARLY..]);
        let mut soft = Vec::with_capacity((SYMBOLS - 1) * SYMBOL_BITS);
        let mut z = vec![Complex32::new(0.0, 0.0); TU];
        for l in 1..SYMBOLS {
            let at = TNULL + l * TS + TG - EARLY;
            let y = self.spectrum(&seg[at..]);
            let mut mean = 0f32;
            for &b in &self.carriers {
                z[b] = y[b] * prev[b].conj();
                mean += z[b].norm();
            }
            let scale = if mean > 0.0 { 80.0 * K as f32 / mean } else { 0.0 };
            let q = |v: f32| (v * scale).clamp(-127.0, 127.0) as i8;
            let base = soft.len();
            soft.resize(base + SYMBOL_BITS, 0);
            for (n, &b) in self.carriers.iter().enumerate() {
                soft[base + n] = q(z[b].re);
                soft[base + K + n] = q(z[b].im);
            }
            prev = y;
        }
        // follow the frequency and the timing
        let err = {
            let mut c = Complex64::new(0.0, 0.0);
            for l in 0..SYMBOLS {
                let s = TNULL + l * TS;
                for j in 0..TG {
                    let p = seg[s + j] * seg[s + j + TU].conj();
                    c += Complex64::new(f64::from(p.re), f64::from(p.im));
                }
            }
            -c.arg() * RATE / (std::f64::consts::TAU * TU as f64)
        };
        let next = (f as i64 + FRAME as i64 + d.signum() * d.abs().min(2)) as u64;
        let hz = self.freq_hz + 0.3 * err;
        self.set_freq(next, hz);
        self.next = Some(next);
        self.state.frames += 1;
        self.state.snr_db = snr_db;
        Some(FrameBits {
            soft,
            snr_db,
            null: seg[..TNULL].to_vec(),
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A frame of random DQPSK data after a null symbol, as a transmitter
    /// sends it; and the data bits.
    pub fn transmit(frames: usize, seed: u64) -> (Vec<Complex32>, Vec<Vec<u8>>) {
        let mut p = FftPlanner::<f32>::new();
        let ifft = p.plan_fft_inverse(TU);
        let r = prs::reference();
        let carriers: Vec<usize> = prs::carriers().into_iter().map(prs::bin).collect();
        let mut s = seed;
        let mut rnd = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s & 1) as u8
        };
        let mut out = Vec::new();
        let mut bits_all = Vec::new();
        for _ in 0..frames {
            out.extend(std::iter::repeat_n(Complex32::new(0.0, 0.0), TNULL));
            let mut cur = r.clone();
            let mut bits = Vec::new();
            for l in 0..SYMBOLS {
                if l > 0 {
                    let b: Vec<u8> = (0..SYMBOL_BITS).map(|_| rnd()).collect();
                    let mut next = cur.clone();
                    for (n, &k) in carriers.iter().enumerate() {
                        let q = Complex32::new(
                            1.0 - 2.0 * f32::from(b[n]),
                            1.0 - 2.0 * f32::from(b[K + n]),
                        ) / std::f32::consts::SQRT_2;
                        next[k] = cur[k] * q;
                    }
                    cur = next;
                    bits.extend(b);
                }
                let mut t = cur.clone();
                ifft.process(&mut t);
                let g = 0.02f32;
                out.extend(t[TU - TG..].iter().map(|z| z * g));
                out.extend(t.iter().map(|z| z * g));
            }
            bits_all.push(bits);
        }
        (out, bits_all)
    }

    #[test]
    fn frames_come_out_with_their_bits_despite_a_frequency_error() {
        let (mut x, bits) = transmit(5, 7);
        // 3.3 carriers off and a delay
        let off = 3_300.0f64;
        for (i, z) in x.iter_mut().enumerate() {
            let ph = std::f64::consts::TAU * off * i as f64 / RATE;
            *z *= Complex32::new(ph.cos() as f32, ph.sin() as f32);
        }
        let mut input = vec![Complex32::new(0.001, 0.0); 12_345];
        input.extend(x);
        let mut o = Ofdm::new();
        let mut got = Vec::new();
        for c in input.chunks(50_000) {
            got.extend(o.push(c));
        }
        assert!(got.len() >= 2, "{} frames", got.len());
        assert!((o.state().freq_hz - off).abs() < 20.0, "{}", o.state().freq_hz);
        let last = got.last().unwrap();
        // which transmitted frame is it: compare with each
        let best = bits
            .iter()
            .map(|b| {
                b.iter()
                    .zip(&last.soft)
                    .filter(|(b, s)| (**b == 0) == (**s > 0))
                    .count()
            })
            .max()
            .unwrap();
        assert_eq!(best, bits[0].len(), "every bit right");
    }
}
