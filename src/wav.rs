//! Reading a baseband WAV (16-bit or float I/Q, as SDR++ and ShellSDR write
//! them) or rtl_sdr's raw unsigned 8-bit file, for the tools and the tests.

use std::io::Read;

use num_complex::Complex32;

/// A baseband recording: its rate, center (from SDR#/SDR++'s `auxi` chunk,
/// when there) and samples in blocks.
pub struct IqWav {
    pub rate: u32,
    pub center_hz: Option<f64>,
    bits: u16,
    float: bool,
    data: Vec<u8>,
}

impl IqWav {
    pub fn open(path: &str) -> Result<Self, String> {
        let mut f = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
        let mut all = Vec::new();
        f.read_to_end(&mut all).map_err(|e| e.to_string())?;
        if all.len() < 12 || &all[..4] != b"RIFF" || &all[8..12] != b"WAVE" {
            // rtl_sdr's raw file (welle.io, DAB-Radio): unsigned 8-bit I/Q at
            // 2.048 MS/s, the center from a `fHz<n>` in the name if there
            let center = path
                .split("fHz")
                .nth(1)
                .map(|t| t.chars().take_while(char::is_ascii_digit).collect::<String>())
                .and_then(|d| d.parse().ok());
            return Ok(Self { rate: 2_048_000, center_hz: center, bits: 8, float: false, data: all });
        }
        let (mut i, mut rate, mut bits, mut float, mut ch, mut center) = (12, 0, 0, false, 0, None);
        while i + 8 <= all.len() {
            let id = &all[i..i + 4];
            let n = u32::from_le_bytes(all[i + 4..i + 8].try_into().unwrap()) as usize;
            let body = i + 8;
            match id {
                b"fmt " => {
                    let fmt = u16::from_le_bytes([all[body], all[body + 1]]);
                    ch = u16::from_le_bytes([all[body + 2], all[body + 3]]);
                    rate = u32::from_le_bytes(all[body + 4..body + 8].try_into().unwrap());
                    bits = u16::from_le_bytes([all[body + 14], all[body + 15]]);
                    float = fmt == 3;
                }
                b"auxi" if n >= 36 => {
                    let hz = u32::from_le_bytes(all[body + 32..body + 36].try_into().unwrap());
                    center = (hz > 0).then_some(f64::from(hz));
                }
                b"data" => {
                    if ch != 2 {
                        return Err(format!("{path}: {ch} channels, not I/Q"));
                    }
                    let end = (body + n).min(all.len());
                    let data = all[body..end].to_vec();
                    return Ok(Self { rate, center_hz: center, bits, float, data });
                }
                _ => {}
            }
            i = body + n + (n & 1);
        }
        Err(format!("{path}: no data"))
    }

    /// All samples.
    pub fn samples(&self) -> Vec<Complex32> {
        match (self.bits, self.float) {
            (16, false) => self
                .data
                .as_chunks::<4>().0.iter()
                .map(|c| {
                    let i = i16::from_le_bytes([c[0], c[1]]);
                    let q = i16::from_le_bytes([c[2], c[3]]);
                    Complex32::new(f32::from(i) / 32768.0, f32::from(q) / 32768.0)
                })
                .collect(),
            (32, true) => self
                .data
                .as_chunks::<8>().0.iter()
                .map(|c| {
                    Complex32::new(
                        f32::from_le_bytes(c[..4].try_into().unwrap()),
                        f32::from_le_bytes(c[4..].try_into().unwrap()),
                    )
                })
                .collect(),
            (8, false) => self
                .data
                .as_chunks::<2>().0.iter()
                .map(|c| Complex32::new((f32::from(c[0]) - 127.5) / 128.0, (f32::from(c[1]) - 127.5) / 128.0))
                .collect(),
            _ => Vec::new(),
        }
    }
}
