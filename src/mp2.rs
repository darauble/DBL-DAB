//! DAB audio (EN 300 401 clause 7): MPEG-1/2 Layer II frames in a
//! sub-channel's logical frames, decoded by symphonia; the PAD (programme
//! associated data) at each frame's end.

use symphonia_bundle_mp3::MpaDecoder;
use symphonia_core::codecs::audio::well_known::CODEC_ID_MP2;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::packet::PacketRef;
use symphonia_core::units::{Duration, Timestamp};

/// What a frame says about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub rate: u32,
    pub kbps: u32,
    pub stereo: bool,
    pub bytes: usize,
}

const KBPS_MPEG1: [u32; 15] = [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384];
const KBPS_MPEG2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

/// A Layer II header at the start of `b`.
pub fn header(b: &[u8]) -> Option<Header> {
    if b.len() < 4 || b[0] != 0xFF || b[1] & 0xF0 != 0xF0 {
        return None;
    }
    let mpeg1 = b[1] & 0x08 != 0;
    if (b[1] >> 1) & 3 != 2 {
        return None; // not Layer II
    }
    let bi = usize::from(b[2] >> 4);
    let si = (b[2] >> 2) & 3;
    if bi == 0 || bi == 15 || si == 3 {
        return None;
    }
    let rate = if mpeg1 { [44_100, 48_000, 32_000][usize::from(si)] } else { [22_050, 24_000, 16_000][usize::from(si)] };
    let kbps = if mpeg1 { KBPS_MPEG1[bi] } else { KBPS_MPEG2[bi] };
    let pad = usize::from((b[2] >> 1) & 1);
    let bytes = 144 * kbps as usize * 1000 / rate as usize + pad;
    Some(Header { rate, kbps, stereo: b[3] >> 6 != 3, bytes })
}

/// Decodes the frames of an MP2 sub-channel.
pub struct Mp2 {
    dec: Option<MpaDecoder>,
    buf: Vec<u8>,
    pub last: Option<Header>,
    pub frames_ok: u64,
    pub frames_bad: u64,
}

impl Default for Mp2 {
    fn default() -> Self {
        Self::new()
    }
}

/// Decoded audio: interleaved stereo at `rate`, and the frame's PAD.
pub struct Mp2Out {
    pub rate: u32,
    pub lr: Vec<f32>,
    pub pad: Vec<u8>,
}

impl Mp2 {
    pub fn new() -> Self {
        let mut p = AudioCodecParameters::new();
        p.for_codec(CODEC_ID_MP2);
        Self {
            dec: MpaDecoder::try_new(&p, &AudioDecoderOptions::default()).ok(),
            buf: Vec::new(),
            last: None,
            frames_ok: 0,
            frames_bad: 0,
        }
    }

    /// A logical frame's bytes in; the decoded frames.
    pub fn push(&mut self, lf: &[u8]) -> Vec<Mp2Out> {
        self.buf.extend_from_slice(lf);
        let mut out = Vec::new();
        loop {
            let Some(s) = (0..self.buf.len().saturating_sub(3)).find(|&i| header(&self.buf[i..]).is_some()) else {
                let keep = self.buf.len().min(3);
                self.buf.drain(..self.buf.len() - keep);
                break;
            };
            self.buf.drain(..s);
            let h = header(&self.buf).expect("found");
            if self.buf.len() < h.bytes {
                break;
            }
            let frame: Vec<u8> = self.buf.drain(..h.bytes).collect();
            self.last = Some(h);
            if let Some(o) = self.decode(&frame, h) {
                out.push(o);
            }
        }
        out
    }

    fn decode(&mut self, frame: &[u8], h: Header) -> Option<Mp2Out> {
        let pad = pad_of(frame, h);
        let dec = self.dec.as_mut()?;
        let pkt = PacketRef::new(0, Timestamp::new(0), Duration::new(1152), frame);
        let lr = match dec.decode_ref(&pkt) {
            Ok(buf) => {
                let mut v: Vec<f32> = Vec::new();
                buf.copy_to_vec_interleaved(&mut v);
                if buf.num_planes() == 1 {
                    v.iter().flat_map(|&s| [s, s]).collect()
                } else {
                    v
                }
            }
            Err(_) => {
                self.frames_bad += 1;
                dec.reset();
                return Some(Mp2Out { rate: h.rate, lr: vec![0.0; 2 * 1152], pad });
            }
        };
        self.frames_ok += 1;
        Some(Mp2Out { rate: h.rate, lr, pad })
    }
}

/// The PAD of a DAB MPEG frame: [X-PAD (reversed) | ScF-CRC | F-PAD (2)],
/// returned as X-PAD in sending order followed by the two F-PAD bytes.
pub fn pad_of(frame: &[u8], h: Header) -> Vec<u8> {
    let scf = if h.rate == 48_000 && h.kbps >= 56 { 4 } else { 2 };
    let n = frame.len();
    if n < 2 + scf + 1 {
        return Vec::new();
    }
    let fpad = [frame[n - 2], frame[n - 1]];
    // X-PAD bytes, at most what F-PAD allows, read backwards
    let room = n - 2 - scf;
    let xpad: Vec<u8> = frame[..room].iter().rev().take(196).copied().collect();
    let mut v = xpad;
    v.extend(fpad);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dab_header() {
        // MPEG-1 Layer II, 128 kbit/s, 48 kHz, joint stereo
        let h = header(&[0xFF, 0xFD, 0x84, 0x40]).unwrap();
        assert_eq!(h, Header { rate: 48_000, kbps: 128, stereo: true, bytes: 384 });
        // MPEG-2 (24 kHz) 64 kbit/s mono: two logical frames of 192 bytes
        let h = header(&[0xFF, 0xF5, 0x84, 0xC0]).unwrap();
        assert_eq!((h.rate, h.kbps, h.stereo, h.bytes), (24_000, 64, false, 384));
        assert!(header(&[0xFF, 0xFB, 0x84, 0x40]).is_none(), "Layer III");
    }
}
