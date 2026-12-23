//! The ShellSDR plugin (SPECIFICATION.md section 3): the `DAB` VFO type, its
//! DSP half ([`proc`]) and its service half ([`service`]).

pub mod image;
pub mod msg;
pub mod proc;
pub mod service;

use shellsdr_plugin::serde_json::{Value, json};
use shellsdr_plugin::{
    ChannelWant, Column, Describe, Facts, Grant, Host, Native, Plan, Plugin, RecordLayout,
    Settings, Tuning, export_plugin,
};

use crate::prs::RATE;

/// The setting: the service listened to, its SId in hex ("" the first).
pub const SERVICE: &str = "service";
/// The signal's width (1.536 MHz of carriers).
pub const BANDWIDTH_HZ: f64 = 1_536_000.0;

/// Band III channels (EN 50248 / the usual table): name and center, kHz.
pub const CHANNELS: &[(&str, u32)] = &[
    ("5A", 174_928),
    ("5B", 176_640),
    ("5C", 178_352),
    ("5D", 180_064),
    ("6A", 181_936),
    ("6B", 183_648),
    ("6C", 185_360),
    ("6D", 187_072),
    ("7A", 188_928),
    ("7B", 190_640),
    ("7C", 192_352),
    ("7D", 194_064),
    ("8A", 195_936),
    ("8B", 197_648),
    ("8C", 199_360),
    ("8D", 201_072),
    ("9A", 202_928),
    ("9B", 204_640),
    ("9C", 206_352),
    ("9D", 208_064),
    ("10A", 209_936),
    ("10N", 210_096),
    ("10B", 211_648),
    ("10C", 213_360),
    ("10D", 215_072),
    ("11A", 216_928),
    ("11N", 217_088),
    ("11B", 218_640),
    ("11C", 220_352),
    ("11D", 222_064),
    ("12A", 223_936),
    ("12N", 224_096),
    ("12B", 225_648),
    ("12C", 227_360),
    ("12D", 229_072),
    ("13A", 230_784),
    ("13B", 232_496),
    ("13C", 234_208),
    ("13D", 235_776),
    ("13E", 237_488),
    ("13F", 239_200),
];

/// The channel at `hz` (within 10 kHz), by name.
pub fn channel_of(hz: f64) -> Option<&'static str> {
    CHANNELS
        .iter()
        .find(|(_, k)| (f64::from(*k) * 1000.0 - hz).abs() < 10_000.0)
        .map(|(n, _)| *n)
}

/// The service setting as an SId.
pub fn service(s: &Settings) -> Option<u32> {
    let t = s.get(SERVICE).and_then(Value::as_str).unwrap_or("").trim();
    u32::from_str_radix(t.trim_start_matches("0x"), 16).ok()
}

/// The type.
pub struct Dab;

impl Plugin for Dab {
    const ID: &'static str = "DAB";
    type Proc = proc::DabProc;
    type Service = service::DabService;

    fn describe() -> Describe {
        let col = Column::new;
        let f = |k: &str, l: &str| (k.to_string(), l.to_string());
        Describe {
            name: "DAB / DAB+ digital radio".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            author: "DBL-DAB".into(),
            url: "https://github.com/darauble/DBL-DAB".into(),
            schema: vec![json!({"key": SERVICE, "label": "Service (SId)", "kind": "text",
                "default": "", "max_len": 8, "bookmark": true})],
            native: Native::Audio,
            token: "dab".into(),
            plays_audio: Some(true),
            stereo: true,
            help: vec![
                ("Enter".into(), "Listen to the service (Services, Scan: tune there)".into()),
                ("F4 or s".into(), "Scan Band III for ensembles; again stops".into()),
                ("F6 or c".into(), "Copy the song (artist and title) or the label".into()),
                ("n / p".into(), "The next / previous service of the ensemble".into()),
                ("F2".into(), "Save the service's log as Markdown".into()),
                ("t or F3".into(), "The next tab".into()),
            ],
            records: Some(RecordLayout {
                columns: vec![
                    col("utc", "Time", 8),
                    col("channel", "Ch", 4),
                    col("ensemble", "Ensemble", 16),
                    col("service", "Service", 16),
                    col("sid", "SId", 8),
                    col("type", "Type", 5),
                    col("kbps", "kbit/s", 6).right(),
                    col("pty", "PTY", 14),
                    col("snr", "SNR", 5).right(),
                ],
                detail: vec![
                    f("utc", "Time"),
                    f("channel", "Channel"),
                    f("mhz", "MHz"),
                    f("ensemble", "Ensemble"),
                    f("eid", "EId"),
                    f("service", "Service"),
                    f("short", "Short label"),
                    f("sid", "SId"),
                    f("type", "Type"),
                    f("kbps", "kbit/s"),
                    f("pty", "Programme type"),
                    f("fm", "FM (RDS PI)"),
                    f("snr", "SNR dB"),
                    f("tii", "Transmitters (TII)"),
                ],
                filters: vec!["channel".into(), "ensemble".into(), "type".into()],
            }),
            plots: Vec::new(),
        }
    }

    fn facts(s: &Settings) -> Facts {
        let summary = match service(s) {
            Some(sid) => format!("DAB {sid:04X}"),
            None => "DAB".into(),
        };
        Facts {
            bandwidth_hz: BANDWIDTH_HZ,
            snap_hz: 16_000,
            mode_label: "DAB".into(),
            summary,
            min_baseband_hz: RATE,
            native_always_on: false,
        }
    }

    fn plan(_: &Settings, at: &Tuning) -> Plan {
        Plan {
            channels: vec![ChannelWant::new("dab", at.vfo_hz, RATE, BANDWIDTH_HZ).exact()],
            wideband: false,
            audio: true,
            stereo: true,
        }
    }

    fn create_proc(s: &Settings, grant: &Grant) -> Result<proc::DabProc, String> {
        if grant.channels.is_empty() {
            let why: Vec<String> =
                grant.refused.iter().map(|r| format!("{}: {}", r.key, r.reason)).collect();
            return Err(format!("the DAB channel is not granted ({})", why.join("; ")));
        }
        Ok(proc::DabProc::new(s, grant))
    }

    fn create_service(host: Host) -> Result<service::DabService, String> {
        Ok(service::DabService::new(host))
    }
}

export_plugin!(Dab);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_and_the_plan() {
        assert_eq!(channel_of(225_648_000.0), Some("12B"));
        assert_eq!(channel_of(100_000_000.0), None);
        let mut s = Settings::new();
        s.insert(SERVICE.into(), json!("c221"));
        assert_eq!(service(&s), Some(0xC221));
        let at = Tuning { vfo_hz: 225_648_000.0, center_hz: 225_000_000.0, source_rate_hz: 8_192_000.0, band_hz: 7_372_800.0 };
        let p = Dab::plan(&s, &at);
        assert!(p.audio && p.stereo);
        assert_eq!(p.channels[0].rate_hz, 2_048_000.0);
        assert!(p.channels[0].exact);
    }
}
