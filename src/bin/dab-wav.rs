//! Decodes a DAB baseband recording (2.048 MHz I/Q WAV) without ShellSDR:
//! prints the ensemble, the chosen service's labels, slides and the
//! transmitters heard, and writes its audio to a WAV.
//!
//!   dab-wav <baseband.wav or rtl_sdr .raw> [SId (hex)] [audio.wav]
//!
//! With an audio file, the slides are written beside it (`<SId>-<name>`).

use dbl_dab::fig::{self, Ensemble};
use dbl_dab::pad::tag_name;
use dbl_dab::receiver::{Event, Receiver};
use dbl_dab::wav::IqWav;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: dab-wav <baseband.wav> [SId] [audio.wav]");
    let sid = args.next().and_then(|s| u32::from_str_radix(&s, 16).ok());
    let audio_out = args.next();
    // slides go beside the audio file
    let slides = audio_out.as_ref().map(|a| {
        std::path::Path::new(a).parent().map_or(".".into(), |p| p.display().to_string())
    });
    let w = IqWav::open(&path).unwrap_or_else(|e| panic!("{e}"));
    if w.rate != 2_048_000 {
        eprintln!("the recording is at {} Hz; DAB needs 2048000", w.rate);
        std::process::exit(1);
    }
    let x = w.samples();
    let t0 = std::time::Instant::now();
    let mut r = Receiver::new(sid);
    let mut pcm: Vec<f32> = Vec::new();
    for (i, c) in x.chunks(65_536).enumerate() {
        r.push(c);
        pcm.append(&mut r.out);
        let t = (i * 65_536) as f64 / 2.048e6;
        for e in r.take_events() {
            match e {
                Event::Label { sid, text, tags } => {
                    let tags: Vec<String> =
                        tags.iter().map(|t| format!("{}: {}", tag_name(t.content_type), t.text)).collect();
                    println!("{t:6.1} s  {sid:04X} label {text:?} {tags:?}");
                }
                Event::Clear { sid } => println!("{t:6.1} s  {sid:04X} label cleared"),
                Event::Slide { sid, name, mime, data } => {
                    println!("{t:6.1} s  {sid:04X} slide {name:?} {mime} {} bytes", data.len());
                    if let Some(dir) = &slides {
                        let safe: String =
                            name.chars().map(|c| if c.is_alphanumeric() || c == '.' { c } else { '_' }).collect();
                        let _ = std::fs::write(format!("{dir}/{sid:04X}-{safe}"), &data);
                    }
                }
                Event::Tii(v) => {
                    let s: Vec<String> = v.iter().map(|(p, c, db)| format!("{p:02}-{c:02} ({db:.0} dB)")).collect();
                    println!("{t:6.1} s  TII {}", if s.is_empty() { "none".into() } else { s.join(", ") });
                }
            }
        }
    }
    let secs = x.len() as f64 / 2.048e6;
    let sig = r.signal();
    print_ensemble(&r.ensemble, r.service());
    println!(
        "{secs:.1} s of signal in {:.1} s; SNR {:.1} dB, frequency {:+.0} Hz, FIC {:.0}%; {}: audio frames {} good, {} bad",
        t0.elapsed().as_secs_f64(),
        sig.snr_db,
        sig.freq_hz,
        100.0 * sig.fic_ok,
        sig.codec,
        sig.audio_ok,
        sig.audio_bad
    );
    if let Some(out) = audio_out {
        write_wav(&out, &pcm);
        println!("audio: {out} ({:.1} s)", pcm.len() as f64 / 96_000.0);
    }
}

fn print_ensemble(e: &Ensemble, now: Option<u32>) {
    println!(
        "Ensemble {:04X} {:?} ({:?}), ECC {}, local time offset {} h, time {}",
        e.eid.unwrap_or(0),
        e.label,
        e.short,
        e.ecc.map_or("-".into(), |x| format!("{x:02X}")),
        e.lto.map_or("-".into(), |h| format!("{:+.1}", f32::from(h) / 2.0)),
        e.time_text().unwrap_or_else(|| "-".into())
    );
    for s in e.services.values() {
        let mark = if Some(s.sid) == now { '>' } else { ' ' };
        let links: Vec<String> = s
            .links
            .iter()
            .map(|l| match l.what {
                1 => format!("FM PI {:04X}", l.id),
                0 => format!("DAB {:04X}", l.id),
                _ => format!("{:X}", l.id),
            })
            .collect();
        println!(
            "{mark} {:08X} {:<16} {:<8} {:5} PTY {:<16} {}",
            s.sid,
            s.label,
            s.short,
            s.kind_label(),
            s.pty.map_or("-", |p| fig::PTY[usize::from(p) & 31]),
            links.join(" ")
        );
        for c in &s.components {
            let sc = c.subch.and_then(|i| e.subchannels.get(&i));
            println!(
                "      {:?} sub-channel {:?}: {} kbit/s {} apps {:?} {}",
                c.kind,
                c.subch,
                sc.map_or(0, |s| s.kbps()),
                sc.map_or(String::new(), |s| format!("{} CU {}+{}", s.protection.label(), s.start, s.size)),
                c.apps.iter().map(|&a| fig::app_name(a)).collect::<Vec<_>>(),
                c.label
            );
        }
    }
    for f in &e.other_freqs {
        println!("  other frequencies of {:04X}: {} {:?} kHz", f.id, f.kind, f.khz);
    }
}

fn write_wav(path: &str, pcm: &[f32]) {
    let n = pcm.len() * 2;
    let mut w = Vec::with_capacity(44 + n);
    w.extend(b"RIFF");
    w.extend(((36 + n) as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(48_000u32.to_le_bytes());
    w.extend((48_000u32 * 4).to_le_bytes());
    w.extend(4u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend((n as u32).to_le_bytes());
    for v in pcm {
        w.extend(((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, w).expect("write");
}
