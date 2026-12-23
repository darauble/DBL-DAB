//! The DSP half: one receiver per VFO, on the VFO's thread. The channel
//! comes at exactly 2.048 MHz; the audio goes out paced to the input (as
//! many samples at 48 kHz as the input lasted), stereo when granted.

use shellsdr_plugin::{Block, DecoderMeter, Frame, FrameKind, Grant, Meters, Proc, Settings};

use super::msg::{Msg, slide_id};
use crate::receiver::{Event, Receiver};

/// Signal reports every this many seconds of input.
const SIGNAL_S: f64 = 0.5;
/// The ensemble again every this many seconds (and at once when it changes).
const ENSEMBLE_S: f64 = 5.0;
/// Audio held back at most before the excess is dropped, and the target.
const MAX_BACKLOG_S: f64 = 0.6;
const TARGET_BACKLOG_S: f64 = 0.3;

pub struct DabProc {
    rx: Receiver,
    stereo: bool,
    /// Fractional output frames owed to real time.
    debt: f64,
    since_signal: f64,
    since_ensemble: f64,
    out: Vec<Frame>,
    level_db: f32,
    t: f64,
}

impl DabProc {
    pub fn new(s: &Settings, grant: &Grant) -> Self {
        Self {
            rx: Receiver::new(super::service(s)),
            stereo: grant.stereo,
            debt: 0.0,
            since_signal: 0.0,
            since_ensemble: 0.0,
            out: Vec::new(),
            level_db: -120.0,
            t: 0.0,
        }
    }

    fn send(&mut self, m: &Msg) {
        if let Ok(v) = serde_json::to_vec(m) {
            self.out.push(Frame::data(v, self.t));
        }
    }

    fn events(&mut self) {
        for e in self.rx.take_events() {
            match e {
                Event::Label { sid, text, tags } => self.send(&Msg::Label { sid, text, tags }),
                Event::Clear { sid } => self.send(&Msg::Clear { sid }),
                Event::Tii(tii) => self.send(&Msg::Tii { tii }),
                Event::Slide { sid, name, mime, data } => self.out.push(Frame {
                    kind: FrameKind::Data,
                    id: slide_id(sid, mime, &name),
                    data,
                    t: self.t,
                }),
            }
        }
        if self.rx.take_changed() || self.since_ensemble >= ENSEMBLE_S {
            self.since_ensemble = 0.0;
            let m = Msg::Ensemble { ensemble: Box::new(self.rx.ensemble.clone()), service: self.rx.service() };
            self.send(&m);
        }
        if self.since_signal >= SIGNAL_S {
            self.since_signal = 0.0;
            let m = Msg::Signal { signal: self.rx.signal(), service: self.rx.service() };
            self.send(&m);
        }
    }
}

impl Proc for DabProc {
    fn process(&mut self, blocks: &[Block<'_>], audio: &mut Vec<f32>) {
        let Some(b) = blocks.first() else { return };
        if b.gap {
            self.rx.reset();
        }
        self.t = b.t0;
        if !b.iq.is_empty() {
            let p = b.iq.iter().map(|z| z.norm_sqr()).sum::<f32>() / b.iq.len() as f32;
            self.level_db = 10.0 * p.max(1e-20).log10();
        }
        self.rx.push(b.iq);
        let secs = b.iq.len() as f64 / b.rate_hz.max(1.0);
        self.since_signal += secs;
        self.since_ensemble += secs;
        self.events();
        // audio paced to the input
        self.debt += secs * 48_000.0;
        let want = self.debt as usize;
        self.debt -= want as f64;
        let have = self.rx.out.len() / 2;
        if have as f64 > MAX_BACKLOG_S * 48_000.0 {
            let drop = have - (TARGET_BACKLOG_S * 48_000.0) as usize;
            self.rx.out.drain(..2 * drop);
        }
        let take = want.min(self.rx.out.len() / 2);
        let got: Vec<f32> = self.rx.out.drain(..2 * take).collect();
        if self.stereo {
            audio.extend_from_slice(&got);
            audio.resize(audio.len() + 2 * (want - take), 0.0);
        } else {
            audio.extend(got.chunks(2).map(|f| 0.5 * (f[0] + f[1])));
            audio.resize(audio.len() + (want - take), 0.0);
        }
    }

    fn update(&mut self, s: &Settings) -> bool {
        self.rx.set_service(super::service(s));
        true
    }

    fn take(&mut self) -> Vec<Frame> {
        std::mem::take(&mut self.out)
    }

    fn meters(&self) -> Meters {
        let s = self.rx.signal();
        Meters {
            level_db: self.level_db,
            agc_gain_db: None,
            decoder: Some(DecoderMeter { level: s.fic_ok, decoding: s.synced && s.audio_ok > 0 }),
        }
    }
}
