//! The service half (on ShellSDR's UI thread): what the receivers found, as
//! a view with tabs (Services, Now, Slide, Ensemble, Scan, Heard), the
//! service's log in Markdown, the slides as pictures, a record of every
//! service heard, and the Band III scan.

use std::collections::{BTreeMap, BTreeSet};

use shellsdr_plugin::serde_json::json;
use shellsdr_plugin::view::Level;
use shellsdr_plugin::{
    Banner, Column, Command, Detail, Effect, Frame, Host, LogLevel, Menu, MenuItem, Row, Rows,
    Service, Tab, TabKind, VfoInfo, View, Viewport,
};

use super::msg::{Msg, parse_slide_id};
use super::{CHANNELS, SERVICE, channel_of};
use crate::fig::{self, Ensemble, Kind, Service as DabSvc};
use crate::pad::{Tag, tag_name};
use crate::receiver::Signal;

/// A service is recorded as heard at most this often (as FM Regulars).
const AGAIN_S: f64 = 600.0;
/// Lines of each service's log kept.
const LOG_LINES: usize = 2000;
/// Scan: seconds (ticks) on a channel without sync before the next, and
/// at most on one.
const SCAN_NO_SIGNAL: u32 = 3;
const SCAN_MAX: u32 = 10;

/// One ensemble the scan found.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub channel: &'static str,
    pub hz: f64,
    pub label: String,
    pub eid: u16,
    pub services: usize,
    pub snr: f32,
    pub tii: String,
}

struct Scan {
    /// Index into the channels scanned.
    at: usize,
    channels: Vec<(&'static str, f64)>,
    ticks: u32,
    back_hz: f64,
}

pub struct DabService {
    host: Host,
    /// The VFO's frequency the last frame came from.
    vfo_hz: f64,
    vfo_name: String,
    ens: Ensemble,
    service: Option<u32>,
    signal: Signal,
    /// The frequency the signal report was for.
    signal_hz: f64,
    tii: Vec<(u8, u8, f32)>,
    /// The current label and its tags, per service.
    labels: BTreeMap<u32, (String, Vec<Tag>)>,
    /// The song (artist, title) last logged, per service.
    songs: BTreeMap<u32, String>,
    logs: BTreeMap<u32, Vec<String>>,
    slides: BTreeMap<u32, BTreeSet<u64>>,
    slide_title: String,
    heard: BTreeMap<(u16, u32), f64>,
    scan: Option<Scan>,
    found: Vec<Found>,
    alarm_seen: bool,
}

/// UTC seconds as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn iso(t: f64) -> String {
    let s = t.floor() as i64;
    let days = s.div_euclid(86_400);
    let r = s.rem_euclid(86_400);
    let (y, m, d) = fig::mjd_to_date((days + 40_587) as u32);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", r / 3600, r / 60 % 60, r % 60)
}

fn hash(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| (h ^ u64::from(x)).wrapping_mul(0x100_0000_01b3))
}

fn pty_name(s: &DabSvc) -> String {
    s.pty.map_or(String::new(), |p| fig::PTY[usize::from(p) & 31].to_string())
}

/// "Artist — Title" from DL Plus tags.
pub fn song(tags: &[Tag]) -> Option<String> {
    let get = |ct: u8| tags.iter().find(|t| t.content_type == ct).map(|t| t.text.clone());
    match (get(4).or_else(|| get(9)), get(1)) {
        (Some(a), Some(t)) => Some(format!("{a} — {t}")),
        (None, Some(t)) => Some(t),
        _ => None,
    }
}

impl DabService {
    pub fn new(host: Host) -> Self {
        Self {
            host,
            vfo_hz: 0.0,
            vfo_name: String::new(),
            ens: Ensemble::default(),
            service: None,
            signal: Signal::default(),
            signal_hz: 0.0,
            tii: Vec::new(),
            labels: BTreeMap::new(),
            songs: BTreeMap::new(),
            logs: BTreeMap::new(),
            slides: BTreeMap::new(),
            slide_title: String::new(),
            heard: BTreeMap::new(),
            scan: None,
            found: Vec::new(),
            alarm_seen: false,
        }
    }

    fn now(&self) -> f64 {
        self.host.clock()
    }

    fn label_of(&self, sid: u32) -> String {
        self.ens
            .services
            .get(&sid)
            .map(|s| s.label.clone())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| format!("{sid:04X}"))
    }

    fn where_text(&self) -> String {
        let ch = channel_of(self.vfo_hz).unwrap_or("");
        format!("{ch} {:.3} MHz", self.vfo_hz / 1e6).trim().to_string()
    }

    /// A line of a service's log; the heading first.
    fn log(&mut self, sid: u32, line: String) {
        if !self.logs.contains_key(&sid) {
            let s = self.ens.services.get(&sid).cloned().unwrap_or_default();
            let mut head = vec![format!("# {}", self.label_of(sid))];
            let mut sub = vec![self.where_text()];
            if !self.ens.label.is_empty() {
                sub.push(self.ens.label.clone());
            }
            sub.push(format!("SId {sid:04X}"));
            if s.pty.is_some() {
                sub.push(pty_name(&s));
            }
            for l in s.links.iter().filter(|l| l.what == 1) {
                sub.push(format!("FM PI {:04X}", l.id));
            }
            head.push(format!("## {}", sub.join(" · ")));
            self.logs.insert(sid, head);
        }
        let v = self.logs.get_mut(&sid).expect("made above");
        v.push(line);
        if v.len() > LOG_LINES {
            v.drain(2..v.len() - LOG_LINES + 2);
        }
    }

    fn label(&mut self, sid: u32, text: String, tags: Vec<Tag>) {
        let t = self.now();
        let changed = self.labels.get(&sid).map(|l| &l.0) != Some(&text);
        if changed {
            self.log(sid, format!("{} {text}", iso(t)));
        }
        if let Some(s) = song(&tags)
            && self.songs.get(&sid) != Some(&s)
        {
            self.log(sid, format!("## {} {s}", iso(t)));
            self.songs.insert(sid, s);
        }
        self.labels.insert(sid, (text, tags));
    }

    fn slide(&mut self, sid: u32, mime: &str, name: &str, data: &[u8]) {
        let h = hash(data);
        if !self.slides.entry(sid).or_default().insert(h) || Some(sid) != self.service {
            return;
        }
        match super::image::decode(mime, data) {
            Ok(p) => {
                let title = format!("{} {}", self.label_of(sid), name).trim().to_string();
                let ok = self
                    .host
                    .picture_begin("slide", p.width, shellsdr_plugin::PictureFormat::Rgb24, &title)
                    .and_then(|_| self.host.picture_rows("slide", &p.data))
                    .and_then(|_| self.host.picture_end("slide"));
                match ok {
                    Ok(()) => {
                        self.slide_title = title;
                        self.host.count("slides", 1);
                    }
                    Err(e) => self.host.log(LogLevel::Warning, &e),
                }
            }
            Err(e) => self.host.log(LogLevel::Info, &format!("slide {name}: {e}")),
        }
    }

    /// Every radio service heard goes to the records (at most once in 10
    /// minutes each).
    fn record_heard(&mut self) {
        let Some(eid) = self.ens.eid else { return };
        if self.ens.label.is_empty() {
            return;
        }
        let t = self.now();
        let tii = self.tii_text();
        let ch = channel_of(self.vfo_hz).unwrap_or("");
        let mut recs = Vec::new();
        for s in self.ens.radio_services() {
            let key = (eid, s.sid);
            if self.heard.get(&key).is_some_and(|&last| t - last < AGAIN_S) {
                continue;
            }
            self.heard.insert(key, t);
            let kbps = self.ens.audio_of(s.sid).map_or(0, |(sc, _)| sc.kbps());
            let fm: Vec<String> = s.links.iter().filter(|l| l.what == 1).map(|l| format!("{:04X}", l.id)).collect();
            recs.push(json!({
                "channel": ch,
                "mhz": format!("{:.3}", self.vfo_hz / 1e6),
                "ensemble": self.ens.label,
                "eid": format!("{eid:04X}"),
                "service": s.label,
                "short": s.short,
                "sid": format!("{:04X}", s.sid),
                "type": s.kind_label(),
                "kbps": kbps,
                "pty": pty_name(s),
                "fm": fm.join(" "),
                "snr": format!("{:.0}", self.signal.snr_db),
                "tii": tii,
            }));
        }
        for r in recs {
            if let Err(e) = self.host.emit_record(&r) {
                self.host.log(LogLevel::Warning, &e);
            }
        }
    }

    fn tii_text(&self) -> String {
        self.tii.iter().map(|(p, c, db)| format!("{p:02}-{c:02} ({db:.0} dB)")).collect::<Vec<_>>().join(", ")
    }

    /// The announcements on now, and whether one is an alarm.
    fn announcing(&self) -> Option<(String, bool)> {
        if self.ens.announcing.is_empty() {
            return None;
        }
        let mut alarm = false;
        let parts: Vec<String> = self
            .ens
            .announcing
            .iter()
            .map(|a| {
                alarm |= a.flags & 1 != 0;
                let who: Vec<String> = self
                    .ens
                    .services
                    .values()
                    .filter(|s| s.components.iter().any(|c| c.subch == Some(a.subch)))
                    .map(|s| s.label.clone())
                    .collect();
                let on = if who.is_empty() { format!("sub-channel {}", a.subch) } else { who.join(", ") };
                format!("{} on {on}", fig::announcement_names(a.flags).join(", "))
            })
            .collect();
        Some((parts.join("; "), alarm))
    }

    fn scan_step(&mut self) -> Vec<Effect> {
        let tii = self.tii_text();
        let Some(sc) = &mut self.scan else { return Vec::new() };
        sc.ticks += 1;
        let (name, hz) = sc.channels[sc.at];
        let here = (self.signal_hz - hz).abs() < 1.0;
        let synced = here && self.signal.synced;
        let named = here && !self.ens.label.is_empty() && (self.vfo_hz - hz).abs() < 1.0;
        let enough = named && sc.ticks >= 4;
        if !(enough || sc.ticks >= SCAN_MAX || (sc.ticks >= SCAN_NO_SIGNAL && !synced)) {
            return Vec::new();
        }
        if named {
            let f = Found {
                channel: name,
                hz,
                label: self.ens.label.clone(),
                eid: self.ens.eid.unwrap_or(0),
                services: self.ens.radio_services().len(),
                snr: self.signal.snr_db,
                tii,
            };
            self.found.retain(|x| x.channel != name);
            self.found.push(f);
            self.found.sort_by(|a, b| a.hz.total_cmp(&b.hz));
        }
        sc.at += 1;
        sc.ticks = 0;
        if sc.at >= sc.channels.len() {
            let back = sc.back_hz;
            self.scan = None;
            let n = self.found.len();
            self.host.report(LogLevel::Info, &format!("Band III scan: {n} ensembles"));
            return vec![
                Effect::Tune { hz: back, settings: None },
                Effect::Notice { text: format!("scan done: {n} ensembles (tab Scan)") },
            ];
        }
        let hz = sc.channels[sc.at].1;
        vec![Effect::Tune { hz, settings: Some(json!({ SERVICE: "" })) }]
    }

    fn scan_toggle(&mut self) -> Vec<Effect> {
        if let Some(sc) = self.scan.take() {
            return vec![
                Effect::Tune { hz: sc.back_hz, settings: None },
                Effect::Notice { text: "scan stopped".into() },
            ];
        }
        if self.host.abi_minor() < 1 {
            return vec![Effect::Notice { text: "the scan needs ShellSDR 0.6.13-b or newer".into() }];
        }
        let channels: Vec<(&'static str, f64)> = CHANNELS
            .iter()
            .filter(|(n, _)| !n.ends_with('N'))
            .map(|(n, k)| (*n, f64::from(*k) * 1000.0))
            .collect();
        let first = channels[0].1;
        self.scan = Some(Scan { at: 0, channels, ticks: 0, back_hz: self.vfo_hz });
        vec![
            Effect::Tune { hz: first, settings: Some(json!({ SERVICE: "" })) },
            Effect::Notice { text: "scanning Band III (s stops)".into() },
        ]
    }

    /// Listen to `sid` (the VFO stays).
    fn listen(&self, sid: u32) -> Vec<Effect> {
        vec![Effect::Tune { hz: self.vfo_hz, settings: Some(json!({ SERVICE: format!("{sid:04X}") })) }]
    }

    fn step_service(&self, by: i32) -> Vec<Effect> {
        let list: Vec<u32> = self.ens.radio_services().iter().map(|s| s.sid).collect();
        if list.is_empty() {
            return vec![Effect::Notice { text: "no services yet".into() }];
        }
        let at = self.service.and_then(|s| list.iter().position(|&x| x == s)).unwrap_or(0) as i32;
        let n = list.len() as i32;
        self.listen(list[(at + by).rem_euclid(n) as usize])
    }

    fn copy(&self) -> Vec<Effect> {
        let Some(sid) = self.service else {
            return vec![Effect::Notice { text: "no service".into() }];
        };
        let text = self
            .labels
            .get(&sid)
            .map(|(l, tags)| song(tags).unwrap_or_else(|| l.clone()))
            .unwrap_or_default();
        if text.is_empty() {
            vec![Effect::Notice { text: "no label yet".into() }]
        } else {
            vec![Effect::Copy { text }]
        }
    }

    fn save(&self) -> Vec<Effect> {
        let Some(sid) = self.service else {
            return vec![Effect::Notice { text: "no service".into() }];
        };
        let Some(lines) = self.logs.get(&sid) else {
            return vec![Effect::Notice { text: "nothing to save yet".into() }];
        };
        let t = iso(self.now());
        let name: String = self
            .label_of(sid)
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' })
            .collect();
        let file = format!("{}_{}_{name}.md", &t[..10], t[11..19].replace(':', ""));
        for l in lines {
            if let Err(e) = self.host.append_line(&file, l) {
                return vec![Effect::Notice { text: e }];
            }
        }
        vec![Effect::Notice { text: format!("saved {file} in the DAB messages folder") }]
    }

    fn service_rows(&self, first: usize, count: usize) -> Rows {
        let list = self.ens.radio_services();
        let total = list.len();
        let items = list
            .iter()
            .skip(first)
            .take(count.max(1))
            .map(|s| {
                let mark = if Some(s.sid) == self.service { "▶" } else { "" };
                let (kbps, prot) = self
                    .ens
                    .audio_of(s.sid)
                    .map_or((String::new(), String::new()), |(sc, _)| (sc.kbps().to_string(), sc.protection.label()));
                let apps: BTreeSet<String> = s
                    .components
                    .iter()
                    .flat_map(|c| c.apps.iter().map(|&a| fig::app_name(a)))
                    .collect();
                let fm: Vec<String> = s.links.iter().filter(|l| l.what == 1).map(|l| format!("{:04X}", l.id)).collect();
                Row::new(
                    format!("{:04X}", s.sid),
                    vec![
                        mark.into(),
                        s.label.clone(),
                        format!("{:04X}", s.sid),
                        s.kind_label().into(),
                        kbps,
                        prot,
                        pty_name(s),
                        apps.into_iter().collect::<Vec<_>>().join(" "),
                        fm.join(" "),
                    ],
                )
            })
            .collect();
        Rows { total, first, items }
    }

    fn found_rows(&self, first: usize, count: usize) -> Rows {
        let items = self
            .found
            .iter()
            .skip(first)
            .take(count.max(1))
            .map(|f| {
                Row::new(
                    f.channel,
                    vec![
                        f.channel.into(),
                        format!("{:.3}", f.hz / 1e6),
                        f.label.clone(),
                        format!("{:04X}", f.eid),
                        f.services.to_string(),
                        format!("{:.0}", f.snr),
                        f.tii.clone(),
                    ],
                )
            })
            .collect();
        Rows { total: self.found.len(), first, items }
    }

    fn ensemble_lines(&self) -> Vec<String> {
        let e = &self.ens;
        let s = &self.signal;
        let mut v = Vec::new();
        if e.label.is_empty() {
            v.push(format!("{}: no ensemble yet", self.where_text()));
        } else {
            v.push(format!("Ensemble   {} ({})  EId {:04X}", e.label, e.short, e.eid.unwrap_or(0)));
        }
        v.push(format!("Channel    {}", self.where_text()));
        if let Some(t) = e.time_text() {
            let lto = e.lto.map_or(String::new(), |h| format!(", local time UTC{:+.1} h", f32::from(h) / 2.0));
            v.push(format!("Time       {t} UTC{lto}"));
        }
        if let Some(ecc) = e.ecc {
            let cc = e.eid.map_or(0, |x| x >> 12);
            v.push(format!("Country    ECC {ecc:02X}, country code {cc:X}"));
        }
        v.push(format!(
            "Signal     SNR {:.1} dB, frequency {:+.0} Hz, FIC {:.0}%{}",
            s.snr_db,
            s.freq_hz,
            100.0 * s.fic_ok,
            if s.synced { "" } else { ", no sync" }
        ));
        if !s.codec.is_empty() {
            v.push(format!("Audio      {}: {} frames good, {} bad", s.codec, s.audio_ok, s.audio_bad));
        }
        v.push(format!(
            "TII        {}",
            if self.tii.is_empty() { "no transmitter identified".into() } else { self.tii_text() }
        ));
        if e.alarm_flag {
            v.push("Alarm      the ensemble may switch to alarm announcements".into());
        }
        if let Some((a, _)) = self.announcing() {
            v.push(format!("Now        {a}"));
        }
        v.push(String::new());
        v.push("Sub-channels".into());
        let mut used = 0u32;
        for sc in e.subchannels.values() {
            used += u32::from(sc.size);
            let who: Vec<String> = e
                .services
                .values()
                .filter(|s| s.components.iter().any(|c| c.subch == Some(sc.id)))
                .map(|s| s.label.clone())
                .collect();
            v.push(format!(
                "  {:2}  CU {:3}..{:3}  {:8} {:4} kbit/s  {}",
                sc.id,
                sc.start,
                sc.start + sc.size - 1,
                sc.protection.label(),
                sc.kbps(),
                who.join(", ")
            ));
        }
        v.push(format!("  capacity used: {used} of 864 CU"));
        let data: Vec<&DabSvc> = e.services.values().filter(|s| s.primary_audio().is_none()).collect();
        if !data.is_empty() {
            v.push(String::new());
            v.push("Data services".into());
            for s in data {
                let apps: Vec<String> =
                    s.components.iter().flat_map(|c| c.apps.iter().map(|&a| fig::app_name(a))).collect();
                v.push(format!("  {:08X} {:16} {}", s.sid, s.label, apps.join(", ")));
            }
        }
        let ann: Vec<String> = e
            .services
            .values()
            .filter(|s| s.announcements != 0)
            .map(|s| format!("  {}: {}", s.label, fig::announcement_names(s.announcements).join(", ")))
            .collect();
        if !ann.is_empty() {
            v.push(String::new());
            v.push("Announcements taken".into());
            v.extend(ann);
        }
        if !e.other_freqs.is_empty() {
            v.push(String::new());
            v.push("Other frequencies".into());
            for f in &e.other_freqs {
                let k: Vec<String> = f
                    .khz
                    .iter()
                    .map(|k| if f.kind == "FM" || f.kind == "DAB" { format!("{:.3} MHz", k / 1000.0) } else { format!("{k:.0} kHz") })
                    .collect();
                v.push(format!("  {:04X} {}: {}", f.id, f.kind, k.join(", ")));
            }
        }
        if !e.other_services.is_empty() {
            v.push(String::new());
            v.push("Services also in other ensembles".into());
            for (sid, eids) in &e.other_services {
                let l: Vec<String> = eids.iter().map(|x| format!("{x:04X}")).collect();
                v.push(format!("  {} ({sid:04X}): {}", self.label_of(*sid), l.join(", ")));
            }
        }
        v
    }

    fn detail(&self) -> Option<Detail> {
        let sid = self.service?;
        let s = self.ens.services.get(&sid)?;
        let mut lines = vec![
            ("Service".to_string(), format!("{} ({})", s.label, s.short)),
            ("SId".into(), format!("{sid:04X}")),
            ("Type".into(), if self.signal.codec.is_empty() { s.kind_label().into() } else { self.signal.codec.clone() }),
        ];
        if s.pty.is_some() {
            let dynamic = if s.pty_dynamic { " (this programme)" } else { "" };
            lines.push(("Programme type".into(), format!("{}{dynamic}", pty_name(s))));
        }
        if let Some((sc, _)) = self.ens.audio_of(sid) {
            lines.push((
                "Sub-channel".into(),
                format!("{}: CU {}+{}, {}, {} kbit/s", sc.id, sc.start, sc.size, sc.protection.label(), sc.kbps()),
            ));
        }
        for l in &s.links {
            let what = match l.what {
                1 => "FM (RDS PI)",
                0 => "DAB",
                _ => "linked",
            };
            lines.push((what.into(), format!("{:04X}{}", l.id, if l.hard { "" } else { " (similar)" })));
        }
        let apps: BTreeSet<String> = s.components.iter().flat_map(|c| c.apps.iter().map(|&a| fig::app_name(a))).collect();
        if !apps.is_empty() {
            lines.push(("Applications".into(), apps.into_iter().collect::<Vec<_>>().join(", ")));
        }
        for c in s.components.iter().filter(|c| !c.primary || matches!(c.kind, Kind::Packet { .. })) {
            lines.push(("Also".into(), format!("{:?} {}", c.kind, c.label)));
        }
        if let Some((l, tags)) = self.labels.get(&sid) {
            lines.push(("Label".into(), l.clone()));
            for t in tags {
                lines.push((tag_name(t.content_type).to_string(), t.text.clone()));
            }
        }
        if s.announcements != 0 {
            lines.push(("Announcements".into(), fig::announcement_names(s.announcements).join(", ")));
        }
        if !self.slide_title.is_empty() {
            lines.push(("Last slide".into(), self.slide_title.clone()));
        }
        Some(Detail { title: format!("{} — {}", s.label, self.where_text()), lines })
    }

    fn status(&self) -> String {
        if let Some(sc) = &self.scan {
            let (name, _) = sc.channels[sc.at.min(sc.channels.len() - 1)];
            return format!(
                "Scanning {name} ({}/{}), {} ensembles found  [s stops]",
                sc.at + 1,
                sc.channels.len(),
                self.found.len()
            );
        }
        let s = &self.signal;
        if !s.synced {
            return format!("{}  searching for a DAB signal (SNR {:.0} dB)", self.where_text(), s.snr_db);
        }
        let svc = self.service.map(|sid| self.label_of(sid)).unwrap_or_default();
        format!(
            "{}  {}  ▶ {svc}  {}  SNR {:.0} dB  FIC {:.0}%",
            self.where_text(),
            self.ens.label,
            s.codec,
            s.snr_db,
            100.0 * s.fic_ok
        )
    }
}

impl Service for DabService {
    fn input(&mut self, vfo: &VfoInfo, frame: &Frame) {
        if (vfo.hz - self.vfo_hz).abs() > 1.0 {
            // another channel: what we knew was the old one's
            self.ens = Ensemble::default();
            self.tii.clear();
            self.signal = Signal::default();
        }
        self.vfo_hz = vfo.hz;
        self.vfo_name = vfo.name.clone();
        if let Some((sid, mime, name)) = parse_slide_id(&frame.id) {
            self.slide(sid, &mime, &name, &frame.data);
            return;
        }
        let Ok(m) = serde_json::from_slice::<Msg>(&frame.data) else { return };
        match m {
            Msg::Ensemble { ensemble, service } => {
                self.ens = *ensemble;
                self.service = service;
                self.record_heard();
                if self.ens.announcing.iter().any(|a| a.flags & 1 != 0) {
                    if !self.alarm_seen {
                        self.alarm_seen = true;
                        let text = self.announcing().map(|a| a.0).unwrap_or_default();
                        self.host.notify("DAB alarm announcement", &text, true);
                        self.host.bell();
                        self.host.report(LogLevel::Warning, &format!("alarm announcement: {text}"));
                    }
                } else {
                    self.alarm_seen = false;
                }
            }
            Msg::Signal { signal, service } => {
                self.signal = signal;
                self.signal_hz = vfo.hz;
                self.service = service.or(self.service);
            }
            Msg::Label { sid, text, tags } => self.label(sid, text, tags),
            Msg::Clear { sid } => {
                self.labels.remove(&sid);
            }
            Msg::Tii { tii } => self.tii = tii,
        }
    }

    fn tick(&mut self) {
        if self.scan.is_some() {
            let e = self.scan_step();
            if let Err(err) = self.host.post_effects(&e) {
                self.scan = None;
                self.host.log(LogLevel::Warning, &err);
            }
        }
    }

    fn view(&mut self, vp: &Viewport) -> View {
        let col = Column::new;
        let (sf, sc) = if vp.tab == "services" { (vp.first, vp.count) } else { (0, 40) };
        let (ff, fc) = if vp.tab == "scan" { (vp.first, vp.count) } else { (0, 40) };
        let now_lines = self.service.and_then(|s| self.logs.get(&s)).cloned().unwrap_or_default();
        let scanning = self.scan.is_some();
        let item = MenuItem::new;
        View {
            status: self.status(),
            banner: self.announcing().map(|(text, alarm)| Banner {
                text: format!("ANNOUNCEMENT  {text}"),
                level: if alarm { Level::Alert } else { Level::Info },
            }),
            tabs: vec![
                Tab {
                    id: "services".into(),
                    title: "Services".into(),
                    kind: TabKind::Table {
                        columns: vec![
                            col("on", "", 1),
                            col("label", "Service", 16),
                            col("sid", "SId", 8),
                            col("type", "Type", 5),
                            col("kbps", "kbit/s", 6).right(),
                            col("prot", "Prot.", 8),
                            col("pty", "Type of programme", 17),
                            col("apps", "Extras", 18),
                            col("fm", "FM PI", 6),
                        ],
                        rows: self.service_rows(sf, sc),
                    },
                },
                Tab { id: "now".into(), title: "Now".into(), kind: TabKind::Text { lines: now_lines } },
                Tab { id: "slide".into(), title: "Slide".into(), kind: TabKind::Picture { picture: "slide".into() } },
                Tab { id: "ensemble".into(), title: "Ensemble".into(), kind: TabKind::Text { lines: self.ensemble_lines() } },
                Tab {
                    id: "scan".into(),
                    title: "Scan".into(),
                    kind: TabKind::Table {
                        columns: vec![
                            col("ch", "Ch", 4),
                            col("mhz", "MHz", 8).right(),
                            col("label", "Ensemble", 16),
                            col("eid", "EId", 5),
                            col("n", "Services", 8).right(),
                            col("snr", "SNR", 4).right(),
                            col("tii", "TII", 20),
                        ],
                        rows: self.found_rows(ff, fc),
                    },
                },
                Tab::records("heard", "Heard"),
            ],
            tab: "services".into(),
            detail: self.detail(),
            fkeys: vec![
                (1, "Help".into(), "help".into()),
                (2, "Save".into(), "save".into()),
                (3, "View".into(), "next_tab".into()),
                (4, if scanning { "Stop" } else { "Scan" }.into(), "scan".into()),
                (5, "Tune".into(), "tune".into()),
                (6, "Copy".into(), "copy".into()),
                (7, "Prev".into(), "prev".into()),
                (8, "Next".into(), "next".into()),
            ],
            menus: vec![Menu {
                title: "DAB".into(),
                items: vec![
                    item(if scanning { "Stop the scan" } else { "Scan Band III" }, "s", "scan"),
                    item("Listen to the selected service", "Enter", "tune"),
                    item("Next service", "n", "next"),
                    item("Previous service", "p", "prev"),
                    item("Copy the song or label", "c", "copy"),
                    item("Save the log (Markdown)", "F2", "save"),
                ],
            }],
            letters: vec![
                ("s".into(), "scan".into()),
                ("t".into(), "next_tab".into()),
                ("c".into(), "copy".into()),
                ("n".into(), "next".into()),
                ("p".into(), "prev".into()),
            ],
            markers: BTreeMap::new(),
        }
    }

    fn command(&mut self, c: &Command) -> Vec<Effect> {
        let row_sid = || c.row.as_deref().and_then(|r| u32::from_str_radix(r, 16).ok());
        match c.cmd.as_str() {
            "scan" => self.scan_toggle(),
            "next" => self.step_service(1),
            "prev" => self.step_service(-1),
            "copy" => self.copy(),
            "save" => self.save(),
            "tune" | "enter" | "activate" if c.tab == "scan" => {
                match c.row.as_deref().and_then(|r| self.found.iter().find(|f| f.channel == r)) {
                    Some(f) => vec![Effect::Tune { hz: f.hz, settings: Some(json!({ SERVICE: "" })) }],
                    None => vec![Effect::Notice { text: "no ensemble selected".into() }],
                }
            }
            "tune" | "enter" | "activate" if c.tab == "services" || c.cmd == "tune" => match row_sid() {
                Some(sid) => self.listen(sid),
                None => vec![Effect::Notice { text: "no service selected".into() }],
            },
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_songs() {
        assert_eq!(iso(1_639_664_820.0), "2021-12-16T14:27:00Z");
        let tags = vec![
            Tag { content_type: 1, text: "Stupid Love".into() },
            Tag { content_type: 4, text: "Lady Gaga".into() },
        ];
        assert_eq!(song(&tags).as_deref(), Some("Lady Gaga — Stupid Love"));
        assert_eq!(song(&[]), None);
    }
}
