//! Converts a DAB baseband recording into a WAV that ShellSDR plays: 16-bit
//! I/Q with the center frequency and `rec_type=baseband` in the ICMT comment
//! (ShellSDR's own baseband format), named `<name>_<center>Hz.wav` as SDR++
//! names its recordings.
//!
//!   dab-raw2wav <in.raw | in.wav> [--center <Hz | MHz | channel>] [out.wav]
//!
//! The input: rtl_sdr's raw unsigned 8-bit I/Q at 2.048 MS/s (welle.io's and
//! DAB-Radio's `.raw`, `.iq`, `.bin`), or a WAV (8/16-bit, float; SDR#'s and
//! SDR++'s `auxi` chunk gives its center). The center: `--center` (Hz, MHz
//! with a point, or a Band III channel such as `12B`), else `fHz<n>` in the
//! name, else a channel's name in it (`baseband_9A_0.raw`), else the WAV's
//! `auxi` chunk.

use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use dbl_dab::plugin::CHANNELS;
use dbl_dab::wav::IqWav;

fn channel_hz(name: &str) -> Option<f64> {
    CHANNELS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, k)| f64::from(*k) * 1000.0)
}

/// The center given on the command line: Hz, MHz (with a point) or a channel.
fn parse_center(v: &str) -> Option<f64> {
    if let Some(hz) = channel_hz(v) {
        return Some(hz);
    }
    let x: f64 = v.trim_end_matches("Hz").parse().ok()?;
    Some(if v.contains('.') && x < 1000.0 { x * 1e6 } else { x })
}

/// The center in a file name: `fHz<n>`, else a Band III channel as a word
/// of its own (between `_`, `-`, `.` or the ends).
fn center_in_name(name: &str) -> Option<f64> {
    if let Some(t) = name.split("fHz").nth(1) {
        let d: String = t.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(hz) = d.parse() {
            return Some(hz);
        }
    }
    name.split(['_', '-', '.', ' ']).find_map(channel_hz)
}

fn header(w: &mut impl Write, rate: u32, frames: u64) -> std::io::Result<()> {
    let data = (frames * 4).min(u64::from(u32::MAX)) as u32;
    w.write_all(b"RIFF")?;
    w.write_all(&0u32.to_le_bytes())?; // patched at the end
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?;
    w.write_all(&2u16.to_le_bytes())?;
    w.write_all(&rate.to_le_bytes())?;
    w.write_all(&(rate * 4).to_le_bytes())?;
    w.write_all(&4u16.to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data.to_le_bytes())
}

/// The ICMT comment after the data, and the RIFF size.
fn finish(path: &Path, comment: &str) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
    f.seek(SeekFrom::End(0))?;
    let mut text = comment.as_bytes().to_vec();
    text.push(0);
    let icmt = text.len() as u32;
    if text.len() % 2 == 1 {
        text.push(0);
    }
    f.write_all(b"LIST")?;
    f.write_all(&(4 + 8 + text.len() as u32).to_le_bytes())?;
    f.write_all(b"INFO")?;
    f.write_all(b"ICMT")?;
    f.write_all(&icmt.to_le_bytes())?;
    f.write_all(&text)?;
    let total = f.stream_position()?;
    f.seek(SeekFrom::Start(4))?;
    f.write_all(&((total - 8).min(u64::from(u32::MAX)) as u32).to_le_bytes())?;
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut input = None;
    let mut output = None;
    let mut center = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--center" => {
                i += 1;
                center = args.get(i).and_then(|v| parse_center(v));
                if center.is_none() {
                    die("--center wants Hz, MHz with a point (225.648) or a channel (12B)");
                }
            }
            "-h" | "--help" => {
                println!("usage: dab-raw2wav <in.raw | in.wav> [--center <Hz | MHz | channel>] [out.wav]");
                return;
            }
            a if input.is_none() => input = Some(PathBuf::from(a)),
            a => output = Some(PathBuf::from(a)),
        }
        i += 1;
    }
    let input = input.unwrap_or_else(|| die("usage: dab-raw2wav <in.raw | in.wav> [--center ...] [out.wav]"));
    let name = input.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let is_wav = {
        let mut m = [0u8; 12];
        std::fs::File::open(&input)
            .and_then(|mut f| f.read_exact(&mut m))
            .map(|()| &m[..4] == b"RIFF" && &m[8..] == b"WAVE")
            .unwrap_or_else(|e| die(&format!("{}: {e}", input.display())))
    };
    let wav = is_wav.then(|| IqWav::open(input.to_str().unwrap()).unwrap_or_else(|e| die(&e)));
    let center = center
        .or_else(|| center_in_name(&name))
        .or_else(|| wav.as_ref().and_then(|w| w.center_hz))
        .unwrap_or_else(|| die("the center frequency is not in the name: give --center (e.g. --center 12B)"));
    let rate = wav.as_ref().map_or(2_048_000, |w| w.rate);
    let output = output.unwrap_or_else(|| {
        let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // drop the numbers that would be taken for the center
        let stem = stem.replace("fHz", "f");
        input.with_file_name(format!("{stem}_{center:.0}Hz.wav"))
    });
    if output == input {
        die("the output would overwrite the input");
    }
    let mut w = BufWriter::with_capacity(1 << 20, std::fs::File::create(&output).unwrap_or_else(|e| die(&e.to_string())));
    let frames: u64;
    match &wav {
        None => {
            // raw u8 I/Q, streamed
            let len = std::fs::metadata(&input).map(|m| m.len()).unwrap_or(0);
            frames = len / 2;
            header(&mut w, rate, frames).unwrap();
            let mut f = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(&input).unwrap());
            let mut buf = vec![0u8; 1 << 20];
            let mut out = Vec::with_capacity(2 << 20);
            loop {
                let n = f.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                out.clear();
                for &b in &buf[..n] {
                    out.extend_from_slice(&((i16::from(b) - 128) * 256).to_le_bytes());
                }
                w.write_all(&out).unwrap();
            }
        }
        Some(wv) => {
            let x = wv.samples();
            frames = x.len() as u64;
            header(&mut w, rate, frames).unwrap();
            for z in x {
                let q = |v: f32| ((v * 32768.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes();
                w.write_all(&q(z.re)).unwrap();
                w.write_all(&q(z.im)).unwrap();
            }
        }
    }
    w.flush().unwrap();
    drop(w);
    let comment = format!("rec_type=baseband\ncenter_freq={center:.0}\nsample_rate={rate}\nsource={name}");
    finish(&output, &comment).unwrap_or_else(|e| die(&e.to_string()));
    println!(
        "{}: {:.1} s at {rate} Hz, center {:.3} MHz",
        output.display(),
        frames as f64 / f64::from(rate),
        center / 1e6
    );
}

fn die(msg: &str) -> ! {
    eprintln!("dab-raw2wav: {msg}");
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centers_from_names_and_arguments() {
        assert_eq!(center_in_name("2024_10_11_18_49_27_2048000_11D_fHz222064000.raw"), Some(222_064_000.0));
        assert_eq!(center_in_name("baseband_9A_0.raw"), Some(202_928_000.0));
        assert_eq!(center_in_name("dab.2021-12-16T14_26_44_664.wav"), None);
        assert_eq!(parse_center("12B"), Some(225_648_000.0));
        assert_eq!(parse_center("225.648"), Some(225_648_000.0));
        assert_eq!(parse_center("225648000"), Some(225_648_000.0));
    }
}
