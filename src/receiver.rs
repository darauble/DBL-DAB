//! The receiver: OFDM, the FIC (the ensemble), one service's audio (DAB or
//! DAB+) at 48 kHz stereo, its PAD (label, tags, slides), the signal and
//! the transmitters heard (TII). Free of ShellSDR: the plugin and the
//! `dab-wav` tool both use it.

use std::sync::Arc;

use num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

use crate::dabplus::DabPlus;
use crate::fic;
use crate::fig::{Ensemble, SubChannel};
use crate::mp2::Mp2;
use crate::msc::{CIF_BITS, SubChannelDecoder};
use crate::ofdm::{FrameBits, Ofdm};
use crate::pad::{Pad, PadEvent, Tag};
use crate::prs::{FIC_SYMBOLS, K, SYMBOL_BITS, TU};

/// What the receiver found.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The service's label changed (DLS), with its DL Plus tags.
    Label { sid: u32, text: String, tags: Vec<Tag> },
    /// The service cleared its label.
    Clear { sid: u32 },
    /// A slideshow picture.
    Slide { sid: u32, name: String, mime: &'static str, data: Vec<u8> },
    /// Transmitters heard: (main id, sub id, level dB over the noise).
    Tii(Vec<(u8, u8, f32)>),
}

/// The signal and the decoding, for the status line.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Signal {
    pub synced: bool,
    pub snr_db: f32,
    pub freq_hz: f64,
    /// FIBs with a good CRC of the last 100 frames, 0..1.
    pub fic_ok: f32,
    /// The service decoding: its codec label ("DAB+ HE-AAC v2 48 kHz
    /// stereo", "MP2 128 kbit/s stereo"), audio frames good and bad.
    pub codec: String,
    pub audio_ok: u64,
    pub audio_bad: u64,
    pub stereo: bool,
}

#[allow(clippy::large_enum_variant)]
enum Audio {
    Mp2(Mp2),
    Plus(DabPlus),
}

/// Audio to 48 kHz by linear interpolation (DAB+ at 32 kHz, half-rate MP2).
#[derive(Default)]
struct Resample {
    pos: f64,
    last: [f32; 2],
}

impl Resample {
    fn run(&mut self, lr: &[f32], rate: u32, out: &mut Vec<f32>) {
        if rate == 48_000 || rate == 0 {
            out.extend_from_slice(lr);
            return;
        }
        let step = f64::from(rate) / 48_000.0;
        let n = lr.len() / 2;
        if n == 0 {
            return;
        }
        // x(0) is the last frame of the previous call, x(i) = lr frame i - 1
        let x = |i: usize, c: usize| if i == 0 { self.last[c] } else { lr[2 * (i - 1) + c] };
        let mut pos = self.pos;
        while pos + 1.0 <= n as f64 {
            let i = pos.floor() as usize;
            let f = (pos - pos.floor()) as f32;
            for c in 0..2 {
                let (a, b) = (x(i, c), x(i + 1, c));
                out.push(a + (b - a) * f);
            }
            pos += step;
        }
        self.pos = pos - n as f64;
        self.last = [lr[2 * (n - 1)], lr[2 * (n - 1) + 1]];
    }
}

pub struct Receiver {
    ofdm: Ofdm,
    pub ensemble: Ensemble,
    /// The service listened to (None: the first radio service).
    wanted: Option<u32>,
    sid: Option<u32>,
    sub: Option<SubChannelDecoder>,
    audio: Option<Audio>,
    pad: Pad,
    resample: Resample,
    /// Decoded audio at 48 kHz, interleaved stereo, not yet taken.
    pub out: Vec<f32>,
    fib_hist: Vec<(u16, u16)>,
    signal: Signal,
    tii: Tii,
    events: Vec<Event>,
    /// The ensemble changed since `take_ensemble_changed`.
    changed: bool,
    fig_rev: u64,
}

impl Default for Receiver {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Receiver {
    pub fn new(service: Option<u32>) -> Self {
        Self {
            ofdm: Ofdm::new(),
            ensemble: Ensemble::default(),
            wanted: service,
            sid: None,
            sub: None,
            audio: None,
            pad: Pad::default(),
            resample: Resample::default(),
            out: Vec::new(),
            fib_hist: Vec::new(),
            signal: Signal::default(),
            tii: Tii::new(),
            events: Vec::new(),
            changed: false,
            fig_rev: 0,
        }
    }

    /// The service listened to now.
    pub fn service(&self) -> Option<u32> {
        self.sid
    }

    /// Listen to another service of the ensemble (None: the first).
    pub fn set_service(&mut self, sid: Option<u32>) {
        if sid != self.wanted {
            self.wanted = sid;
            self.sid = None;
            self.sub = None;
            self.audio = None;
            self.pad = Pad::default();
        }
    }

    /// A gap in the input or a retune: start again.
    pub fn reset(&mut self) {
        self.ofdm.reset();
        self.ensemble = Ensemble::default();
        self.sid = None;
        self.sub = None;
        self.audio = None;
        self.pad = Pad::default();
        self.fib_hist.clear();
        self.tii = Tii::new();
        self.changed = true;
    }

    pub fn signal(&self) -> Signal {
        let mut s = self.signal.clone();
        let st = self.ofdm.state();
        s.synced = st.synced && s.fic_ok > 0.5;
        s.snr_db = st.snr_db;
        s.freq_hz = st.freq_hz;
        s
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Whether the ensemble changed since the last call.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Samples at 2.048 MHz in.
    pub fn push(&mut self, iq: &[Complex32]) {
        for f in self.ofdm.push(iq) {
            self.frame(&f);
        }
    }

    fn frame(&mut self, f: &FrameBits) {
        let fibs = fic::fibs(&f.soft[..FIC_SYMBOLS * SYMBOL_BITS]);
        let good = fibs.iter().filter(|b| b.is_some()).count();
        self.fib_hist.push((good as u16, fibs.len() as u16));
        if self.fib_hist.len() > 100 {
            self.fib_hist.remove(0);
        }
        let (g, t) = self.fib_hist.iter().fold((0u32, 0u32), |a, x| (a.0 + u32::from(x.0), a.1 + u32::from(x.1)));
        self.signal.fic_ok = if t > 0 { g as f32 / t as f32 } else { 0.0 };
        // lost: no good FIB in the last 20 frames
        if self.fib_hist.len() >= 20 && self.fib_hist.iter().rev().take(20).all(|x| x.0 == 0) {
            self.ofdm.resync();
            self.fib_hist.clear();
            return;
        }
        let before = self.ensemble.clone();
        for fib in fibs.iter().flatten() {
            self.ensemble.fib(fib);
        }
        if self.ensemble.services != before.services
            || self.ensemble.label != before.label
            || self.ensemble.subchannels != before.subchannels
        {
            self.changed = true;
            self.fig_rev += 1;
        }
        if let Some(t) = self.tii.frame(&f.null) {
            self.events.push(Event::Tii(t));
        }
        self.choose();
        self.msc(f);
    }

    /// Pick the service and build its decoders when the FIC tells enough.
    fn choose(&mut self) {
        let sid = match self.wanted {
            Some(s) if self.ensemble.services.contains_key(&s) => Some(s),
            Some(_) => None,
            None => self.ensemble.radio_services().first().map(|s| s.sid),
        };
        let Some(sid) = sid else { return };
        let Some((sc, ascty)) = self.ensemble.audio_of(sid) else { return };
        let same = self.sid == Some(sid) && self.sub.as_ref().is_some_and(|d| d.sub == sc);
        if same {
            return;
        }
        self.sid = Some(sid);
        let d = SubChannelDecoder::new(sc);
        let bytes = d.frame_bytes();
        self.audio = Some(if ascty == 63 { Audio::Plus(DabPlus::new(bytes)) } else { Audio::Mp2(Mp2::new()) });
        self.sub = Some(d);
        self.pad = Pad::default();
        self.signal.codec = codec_label(&sc, ascty);
        self.signal.audio_ok = 0;
        self.signal.audio_bad = 0;
        self.changed = true;
    }

    fn msc(&mut self, f: &FrameBits) {
        let (Some(d), Some(a)) = (&mut self.sub, &mut self.audio) else { return };
        let sid = self.sid.unwrap_or(0);
        let msc = &f.soft[FIC_SYMBOLS * SYMBOL_BITS..];
        let mut pads = Vec::new();
        for cif in msc.chunks(CIF_BITS) {
            let Some(lf) = d.cif(cif) else { continue };
            match a {
                Audio::Mp2(m) => {
                    for o in m.push(&lf) {
                        self.resample.run(&o.lr, o.rate, &mut self.out);
                        pads.push(o.pad);
                    }
                    self.signal.audio_ok = m.frames_ok;
                    self.signal.audio_bad = m.frames_bad;
                    if let Some(h) = m.last {
                        self.signal.stereo = h.stereo;
                        self.signal.codec = format!("MP2 {} kbit/s {} kHz {}", h.kbps, h.rate / 1000, if h.stereo { "stereo" } else { "mono" });
                    }
                }
                Audio::Plus(p) => {
                    if let Some(o) = p.push(&lf) {
                        for (lr, rate) in &o.audio {
                            self.resample.run(lr, *rate, &mut self.out);
                        }
                        // lost audio is not filled here: the plugin's proc
                        // plays silence while none is decoded
                        pads.extend(o.pads);
                    }
                    self.signal.audio_ok = p.aus_ok;
                    self.signal.audio_bad = p.aus_bad;
                    if let Some(pp) = p.params {
                        self.signal.stereo = pp.stereo || pp.ps;
                        self.signal.codec = format!("DAB+ {} {} kbit/s", pp.label(), d.sub.kbps());
                    }
                }
            }
        }
        for p in pads {
            for e in self.pad.push(&p) {
                self.events.push(match e {
                    PadEvent::Label { text, tags } => Event::Label { sid, text, tags },
                    PadEvent::Clear => Event::Clear { sid },
                    PadEvent::Slide { name, mime, data } => Event::Slide { sid, name, mime, data },
                });
            }
        }
        // a backlog is latency: keep at most a second
        if self.out.len() > 2 * 48_000 {
            let cut = self.out.len() - 2 * 24_000;
            self.out.drain(..cut);
        }
    }
}

fn codec_label(sc: &SubChannel, ascty: u8) -> String {
    let kind = if ascty == 63 { "DAB+" } else { "MP2" };
    format!("{kind} {} kbit/s", sc.kbps())
}

/// Transmitter identification (EN 300 401 clause 14.8): in mode I, a
/// transmitter sends pairs of carriers in the null symbol; the pair within
/// each 48-carrier block is the sub identifier c (0..23), the four blocks of
/// eight that carry it the main identifier p (0..69).
struct Tii {
    fft: Arc<dyn Fft<f32>>,
    power: Vec<f32>,
    frames: u32,
}

/// Frames averaged before a TII report.
const TII_FRAMES: u32 = 16;

/// The main identifiers' patterns (table 26): the 70 eight-bit values with
/// four bits set, in rising order; bit b is block b.
pub fn tii_patterns() -> Vec<u8> {
    (0u16..256).filter(|v| v.count_ones() == 4).map(|v| v as u8).collect()
}

impl Tii {
    fn new() -> Self {
        Self {
            fft: FftPlanner::new().plan_fft_forward(TU),
            power: vec![0.0; K],
            frames: 0,
        }
    }

    fn frame(&mut self, null: &[Complex32]) -> Option<Vec<(u8, u8, f32)>> {
        if null.len() < 504 + TU {
            return None;
        }
        let mut y = null[504..504 + TU].to_vec();
        self.fft.process(&mut y);
        for (n, p) in self.power.iter_mut().enumerate() {
            let k = if n < 768 { n as i32 - 768 } else { n as i32 - 767 };
            *p += y[k.rem_euclid(TU as i32) as usize].norm_sqr();
        }
        self.frames += 1;
        if self.frames < TII_FRAMES {
            return None;
        }
        let found = tii_find(&self.power);
        self.power.iter_mut().for_each(|p| *p = 0.0);
        self.frames = 0;
        Some(found)
    }
}

/// The transmitters in averaged carrier powers (index n: carrier n - 768,
/// or n - 767 above zero).
pub fn tii_find(power: &[f32]) -> Vec<(u8, u8, f32)> {
    let mut sorted: Vec<f32> = power.to_vec();
    sorted.sort_by(f32::total_cmp);
    let noise = sorted[sorted.len() / 2].max(1e-20);
    let patterns = tii_patterns();
    let mut out = Vec::new();
    for c in 0..24usize {
        let mut e = [0f32; 8];
        for (b, eb) in e.iter_mut().enumerate() {
            for q in 0..4 {
                let n = 384 * q + 48 * b + 2 * c;
                *eb += power[n] + power[n + 1];
            }
            *eb /= 8.0 * noise;
        }
        let mut idx: Vec<usize> = (0..8).collect();
        idx.sort_by(|a, b| e[*b].total_cmp(&e[*a]));
        let fourth = e[idx[3]];
        let fifth = e[idx[4]];
        if fourth > 6.0 && fifth < fourth / 3.0 {
            let bits = idx[..4].iter().fold(0u8, |a, &b| a | (1 << b));
            if let Some(p) = patterns.iter().position(|&v| v == bits) {
                let level = 10.0 * (idx[..4].iter().map(|&b| e[b]).sum::<f32>() / 4.0).log10();
                out.push((p as u8, c as u8, level));
            }
        }
    }
    out.sort_by(|a, b| b.2.total_cmp(&a.2));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transmitter_s_carriers_give_its_ids() {
        let mut p = vec![1.0f32; K];
        let patterns = tii_patterns();
        assert_eq!(patterns.len(), 70);
        let (main, sub) = (12u8, 5usize);
        let bits = patterns[usize::from(main)];
        for b in 0..8 {
            if bits & (1 << b) != 0 {
                for q in 0..4 {
                    let n = 384 * q + 48 * b + 2 * sub;
                    p[n] = 40.0;
                    p[n + 1] = 40.0;
                }
            }
        }
        let t = tii_find(&p);
        assert_eq!(t.len(), 1);
        assert_eq!((t[0].0, usize::from(t[0].1)), (main, sub));
        assert!(tii_find(&vec![1.0; K]).is_empty());
    }

    #[test]
    fn resampling_keeps_the_time() {
        let mut r = Resample::default();
        let mut out = Vec::new();
        for _ in 0..10 {
            r.run(&vec![0.5; 2 * 3200], 32_000, &mut out);
        }
        // 10 x 100 ms at 32 kHz = 1 s at 48 kHz
        assert!((out.len() as i64 / 2 - 48_000).abs() <= 2, "{}", out.len() / 2);
    }
}
