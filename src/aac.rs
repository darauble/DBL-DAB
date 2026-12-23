//! HE-AAC v2 decoding with faad2 (built into the plugin by `build.rs`).

use std::os::raw::{c_uchar, c_ulong, c_void};

#[repr(C)]
struct Config {
    def_object_type: c_uchar,
    def_sample_rate: c_ulong,
    output_format: c_uchar,
    down_matrix: c_uchar,
    use_old_adts_format: c_uchar,
    dont_up_sample_implicit_sbr: c_uchar,
}

#[repr(C)]
struct FrameInfo {
    bytesconsumed: c_ulong,
    samples: c_ulong,
    channels: c_uchar,
    error: c_uchar,
    samplerate: c_ulong,
    sbr: c_uchar,
    object_type: c_uchar,
    header_type: c_uchar,
    num_front_channels: c_uchar,
    num_side_channels: c_uchar,
    num_back_channels: c_uchar,
    num_lfe_channels: c_uchar,
    channel_position: [c_uchar; 64],
    ps: c_uchar,
}

unsafe extern "C" {
    fn NeAACDecOpen() -> *mut c_void;
    fn NeAACDecGetCurrentConfiguration(h: *mut c_void) -> *mut Config;
    fn NeAACDecSetConfiguration(h: *mut c_void, c: *mut Config) -> c_uchar;
    // C `char`, read as signed: faad2 returns -1 on failure, and on aarch64 `char` (c_char) is
    // unsigned, so `< 0` on a c_char never saw it there.
    fn NeAACDecInit2(h: *mut c_void, asc: *mut c_uchar, n: c_ulong, rate: *mut c_ulong, ch: *mut c_uchar) -> i8;
    fn NeAACDecDecode(h: *mut c_void, info: *mut FrameInfo, buf: *mut c_uchar, n: c_ulong) -> *mut c_void;
    fn NeAACDecClose(h: *mut c_void);
}

const FAAD_FMT_FLOAT: c_uchar = 4;

/// The audio parameters of a DAB+ superframe header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AacParams {
    /// 48 kHz (true) or 32 kHz output.
    pub dac_48: bool,
    pub sbr: bool,
    pub stereo: bool,
    pub ps: bool,
}

impl AacParams {
    pub fn label(&self) -> String {
        let codec = match (self.sbr, self.ps) {
            (true, true) => "HE-AAC v2",
            (true, false) => "HE-AAC",
            _ => "AAC-LC",
        };
        let ch = if self.stereo || self.ps { "stereo" } else { "mono" };
        format!("{codec} {} kHz {ch}", if self.dac_48 { 48 } else { 32 })
    }

    /// The AudioSpecificConfig (ISO 14496-3) faad2 is started with: AAC-LC
    /// with 960-sample frames, and SBR and PS signalled explicitly.
    pub fn asc(&self) -> Vec<u8> {
        let out_rate = if self.dac_48 { 48_000 } else { 32_000 };
        let core = if self.sbr { out_rate / 2 } else { out_rate };
        let idx = |r: u32| match r {
            48_000 => 3,
            32_000 => 5,
            24_000 => 6,
            _ => 8,
        };
        let mut w = BitWriter::default();
        w.put(2, 5); // AAC LC
        w.put(idx(core), 4);
        w.put(if self.stereo { 2 } else { 1 }, 4);
        w.put(1, 1); // frameLengthFlag: 960
        w.put(0, 1); // dependsOnCoreCoder
        w.put(0, 1); // extensionFlag
        if self.sbr {
            w.put(0x2B7, 11);
            w.put(5, 5); // SBR
            w.put(1, 1);
            w.put(idx(out_rate), 4);
            if self.ps {
                w.put(0x548, 11);
                w.put(1, 1);
            }
        }
        w.bytes()
    }
}

#[derive(Default)]
struct BitWriter {
    v: Vec<u8>,
    n: usize,
}

impl BitWriter {
    fn put(&mut self, x: u32, bits: usize) {
        for i in (0..bits).rev() {
            if self.n.is_multiple_of(8) {
                self.v.push(0);
            }
            let b = ((x >> i) & 1) as u8;
            let last = self.v.len() - 1;
            self.v[last] |= b << (7 - self.n % 8);
            self.n += 1;
        }
    }
    fn bytes(self) -> Vec<u8> {
        self.v
    }
}

/// A faad2 decoder for one stream.
pub struct Aac {
    h: *mut c_void,
    pub params: AacParams,
    pub rate: u32,
}

// SAFETY: the handle is used by one thread at a time (the owner's).
unsafe impl Send for Aac {}

impl Aac {
    pub fn new(params: AacParams) -> Option<Self> {
        // SAFETY: plain C calls on a handle we own; the config pointer is
        // faad2's own and valid while the handle is.
        unsafe {
            let h = NeAACDecOpen();
            if h.is_null() {
                return None;
            }
            let c = NeAACDecGetCurrentConfiguration(h);
            if !c.is_null() {
                (*c).output_format = FAAD_FMT_FLOAT;
                (*c).dont_up_sample_implicit_sbr = 0;
                NeAACDecSetConfiguration(h, c);
            }
            let mut asc = params.asc();
            let (mut rate, mut ch): (c_ulong, c_uchar) = (0, 0);
            if NeAACDecInit2(h, asc.as_mut_ptr(), asc.len() as c_ulong, &mut rate, &mut ch) < 0 {
                NeAACDecClose(h);
                return None;
            }
            Some(Self { h, params, rate: rate as u32 })
        }
    }

    /// One access unit; interleaved stereo out (mono doubled), and its rate.
    pub fn decode(&mut self, au: &[u8]) -> Result<(Vec<f32>, u32), String> {
        let mut buf = au.to_vec();
        // SAFETY: faad2 reads `buf` and returns its own buffer of
        // `info.samples` floats, valid until the next call.
        unsafe {
            let mut info: FrameInfo = std::mem::zeroed();
            let p = NeAACDecDecode(self.h, &mut info, buf.as_mut_ptr(), buf.len() as c_ulong);
            if info.error != 0 || p.is_null() {
                return Err(format!("AAC error {}", info.error));
            }
            let n = info.samples as usize;
            let s = std::slice::from_raw_parts(p as *const f32, n);
            let rate = info.samplerate as u32;
            let lr = if info.channels == 1 {
                s.iter().flat_map(|&v| [v, v]).collect()
            } else {
                s.to_vec()
            };
            Ok((lr, rate))
        }
    }
}

impl Drop for Aac {
    fn drop(&mut self) {
        // SAFETY: our handle, closed once.
        unsafe { NeAACDecClose(self.h) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_asc_of_he_aac_v2_and_faad2_takes_it() {
        let p = AacParams { dac_48: true, sbr: true, stereo: false, ps: true };
        let asc = p.asc();
        // AOT 2, index 6 (24 kHz core), mono, 960
        assert_eq!(&asc[..2], &[0x13, 0x0C]);
        assert_eq!(&asc[2..4], &[0x56, 0xE5]);
        let a = Aac::new(p).expect("faad2 accepts it");
        assert_eq!(a.rate, 48_000);
        let lc = Aac::new(AacParams { dac_48: false, sbr: false, stereo: true, ps: false }).unwrap();
        assert_eq!(lc.rate, 32_000);
    }
}
