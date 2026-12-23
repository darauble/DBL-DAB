//! The Fast Information Groups (EN 300 401 clauses 5.2, 6 and 8, TS 101 756):
//! what the ensemble is, its services, their components and sub-channels,
//! labels, programme types, languages, the time, announcements, other
//! frequencies and the links to FM (RDS PI codes).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::charset;

/// How a sub-channel is protected (6.2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protection {
    /// Equal error protection, profile A (`b` false) or B, level 1..=4.
    Eep { level: u8, b: bool },
    /// Unequal error protection (the short form's table index).
    Uep { index: u8 },
}

impl Protection {
    pub fn label(&self) -> String {
        match self {
            Protection::Eep { level, b } => format!("EEP {level}-{}", if *b { 'B' } else { 'A' }),
            Protection::Uep { index } => {
                let (_, level, _) = UEP[usize::from(*index)];
                format!("UEP {level}")
            }
        }
    }
}

/// The UEP table (table 8): capacity units, protection level, bit rate.
pub const UEP: [(u16, u8, u16); 64] = [
    (16, 5, 32),
    (21, 4, 32),
    (24, 3, 32),
    (29, 2, 32),
    (35, 1, 32),
    (24, 5, 48),
    (29, 4, 48),
    (35, 3, 48),
    (42, 2, 48),
    (52, 1, 48),
    (29, 5, 56),
    (35, 4, 56),
    (42, 3, 56),
    (52, 2, 56),
    (32, 5, 64),
    (42, 4, 64),
    (48, 3, 64),
    (58, 2, 64),
    (70, 1, 64),
    (40, 5, 80),
    (52, 4, 80),
    (58, 3, 80),
    (70, 2, 80),
    (84, 1, 80),
    (48, 5, 96),
    (58, 4, 96),
    (70, 3, 96),
    (84, 2, 96),
    (104, 1, 96),
    (58, 5, 112),
    (70, 4, 112),
    (84, 3, 112),
    (104, 2, 112),
    (64, 5, 128),
    (84, 4, 128),
    (96, 3, 128),
    (116, 2, 128),
    (140, 1, 128),
    (80, 5, 160),
    (104, 4, 160),
    (116, 3, 160),
    (140, 2, 160),
    (168, 1, 160),
    (96, 5, 192),
    (116, 4, 192),
    (140, 3, 192),
    (168, 2, 192),
    (208, 1, 192),
    (116, 5, 224),
    (140, 4, 224),
    (168, 3, 224),
    (208, 2, 224),
    (232, 1, 224),
    (128, 5, 256),
    (168, 4, 256),
    (192, 3, 256),
    (232, 2, 256),
    (280, 1, 256),
    (160, 5, 320),
    (208, 4, 320),
    (280, 2, 320),
    (192, 5, 384),
    (280, 3, 384),
    (416, 1, 384),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubChannel {
    pub id: u8,
    /// First capacity unit (of 864 in a CIF).
    pub start: u16,
    /// Capacity units.
    pub size: u16,
    pub protection: Protection,
}

impl SubChannel {
    /// The bit rate, kbit/s.
    pub fn kbps(&self) -> u16 {
        match self.protection {
            Protection::Uep { index } => UEP[usize::from(index)].2,
            Protection::Eep { level, b: false } => {
                let per8 = [12, 8, 6, 4][usize::from(level - 1)];
                self.size / per8 * 8
            }
            Protection::Eep { level, b: true } => {
                let per32 = [27, 21, 18, 15][usize::from(level - 1)];
                self.size / per32 * 32
            }
        }
    }
}

/// What a component carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// Audio in a stream: ASCTy 0 (MPEG Layer II, DAB) or 63 (HE-AAC v2, DAB+).
    Audio { ascty: u8 },
    /// Data in a stream (DSCTy).
    Data { dscty: u8 },
    /// Packet mode data (service component id).
    Packet { scid: u16 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Component {
    pub kind: Kind,
    /// The sub-channel (None for packet mode until FIG 0/3 says).
    pub subch: Option<u8>,
    pub primary: bool,
    /// Its number within the service (FIG 0/8), when known.
    pub scids: Option<u8>,
    pub label: String,
    pub language: Option<u8>,
    /// User applications (FIG 0/13): their type numbers.
    pub apps: Vec<u16>,
    /// Packet mode: the DSCTy and packet address (FIG 0/3).
    pub packet: Option<(u8, u16)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Service {
    pub sid: u32,
    pub label: String,
    pub short: String,
    pub pty: Option<u8>,
    /// Dynamic PTY (S/D set: the programme's, not the station's).
    pub pty_dynamic: bool,
    pub components: Vec<Component>,
    /// Announcement types it takes part in (FIG 0/18, bit flags).
    pub announcements: u16,
    pub clusters: Vec<u8>,
    /// Links (FIG 0/6): RDS PI codes, other DAB services, DRM/AMSS ids.
    pub links: Vec<Link>,
}

impl Service {
    /// The audio component everyone listens to.
    pub fn primary_audio(&self) -> Option<&Component> {
        self.components
            .iter()
            .filter(|c| matches!(c.kind, Kind::Audio { .. }))
            .min_by_key(|c| !c.primary)
    }

    /// "DAB+", "DAB" or "data".
    pub fn kind_label(&self) -> &'static str {
        match self.primary_audio().map(|c| c.kind) {
            Some(Kind::Audio { ascty: 63 }) => "DAB+",
            Some(Kind::Audio { .. }) => "DAB",
            _ => "data",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// 0 DAB SId, 1 RDS PI, 3 DRM / AMSS.
    pub what: u8,
    pub id: u32,
    pub hard: bool,
}

/// Another frequency (FIG 0/21).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OtherFreq {
    /// The ensemble or service id it is for.
    pub id: u16,
    /// "DAB", "FM", "AM", "DRM", "AMSS".
    pub kind: String,
    pub khz: Vec<f64>,
}

/// An announcement on now (FIG 0/19).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Announcement {
    pub cluster: u8,
    pub flags: u16,
    pub subch: u8,
    pub new: bool,
}

/// The announcement types (8.1.6.1, table 14).
pub const ANNOUNCEMENTS: [&str; 11] = [
    "Alarm",
    "Road traffic",
    "Transport flash",
    "Warning",
    "News",
    "Weather",
    "Event",
    "Special event",
    "Programme info",
    "Sport",
    "Financial",
];

pub fn announcement_names(flags: u16) -> Vec<&'static str> {
    (0..11).filter(|b| flags & (1 << b) != 0).map(|b| ANNOUNCEMENTS[b]).collect()
}

/// The user application types (TS 101 756 table 16).
pub fn app_name(t: u16) -> String {
    match t {
        0x002 => "Slideshow".into(),
        0x003 => "Web site".into(),
        0x004 => "TPEG".into(),
        0x005 => "DGPS".into(),
        0x006 => "TMC".into(),
        0x007 => "SPI (EPG)".into(),
        0x008 => "DAB Java".into(),
        0x009 => "DMB".into(),
        0x00A => "IPDC".into(),
        0x00B => "Voice".into(),
        0x00C => "Middleware".into(),
        0x00D => "Filecasting".into(),
        0x44A => "Journaline".into(),
        t => format!("app {t:#x}"),
    }
}

/// The RDS / DAB programme types (Europe, TS 101 756 table 12).
pub const PTY: [&str; 32] = [
    "None",
    "News",
    "Current affairs",
    "Information",
    "Sport",
    "Education",
    "Drama",
    "Culture",
    "Science",
    "Varied",
    "Pop music",
    "Rock music",
    "Easy listening",
    "Light classical",
    "Serious classical",
    "Other music",
    "Weather",
    "Finance",
    "Children's",
    "Social affairs",
    "Religion",
    "Phone-in",
    "Travel",
    "Leisure",
    "Jazz",
    "Country",
    "National music",
    "Oldies",
    "Folk",
    "Documentary",
    "Alarm test",
    "Alarm",
];

/// Everything the FIC said so far.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ensemble {
    pub eid: Option<u16>,
    pub label: String,
    pub short: String,
    pub ecc: Option<u8>,
    /// Local time offset, half hours.
    pub lto: Option<i8>,
    pub services: BTreeMap<u32, Service>,
    pub subchannels: BTreeMap<u8, SubChannel>,
    /// UTC from FIG 0/10: (MJD, hours, minutes, seconds, ms).
    pub time: Option<(u32, u8, u8, u8, u16)>,
    pub announcing: Vec<Announcement>,
    pub other_freqs: Vec<OtherFreq>,
    /// Services of other ensembles (FIG 0/24): SId -> EIds.
    pub other_services: BTreeMap<u32, Vec<u16>>,
    /// The CIF counter (0..5000).
    pub cif: Option<u16>,
    /// Ensemble alarm flag (FIG 0/0): alarm announcements may be switched.
    pub alarm_flag: bool,
}

/// A bit reader over a FIG's data.
struct Bits<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    fn new(d: &'a [u8]) -> Self {
        Self { d, at: 0 }
    }
    fn left(&self) -> usize {
        (self.d.len() * 8).saturating_sub(self.at)
    }
    fn get(&mut self, n: usize) -> u32 {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = self.d.get(self.at / 8).copied().unwrap_or(0);
            v = (v << 1) | u32::from((byte >> (7 - self.at % 8)) & 1);
            self.at += 1;
        }
        v
    }
    fn skip(&mut self, n: usize) {
        self.at += n;
    }
}

impl Ensemble {
    /// Take one FIB's FIGs.
    pub fn fib(&mut self, fib: &[u8; 30]) {
        let mut i = 0;
        while i < 30 {
            let h = fib[i];
            if h == 0xFF {
                break;
            }
            let (ty, len) = (h >> 5, usize::from(h & 31));
            let end = (i + 1 + len).min(30);
            let body = &fib[i + 1..end];
            match ty {
                0 => self.fig0(body),
                1 => self.fig1(body),
                _ => {}
            }
            i = end;
        }
    }

    fn service_mut(&mut self, sid: u32) -> &mut Service {
        self.services.entry(sid).or_insert_with(|| Service {
            sid,
            ..Service::default()
        })
    }

    fn fig0(&mut self, d: &[u8]) {
        let Some(&h) = d.first() else { return };
        let (oe, pd, ext) = (h & 0x40 != 0, h & 0x20 != 0, h & 0x1F);
        let body = &d[1..];
        let mut b = Bits::new(body);
        if oe && !matches!(ext, 21 | 24 | 6 | 17) {
            return;
        }
        match ext {
            0 if body.len() >= 4 => {
                let eid = b.get(16) as u16;
                b.skip(2);
                self.alarm_flag = b.get(1) == 1;
                let hi = b.get(5) as u16;
                let lo = b.get(8) as u16;
                self.eid = Some(eid);
                self.cif = Some(hi * 250 + lo);
            }
            1 => {
                while b.left() >= 24 {
                    let id = b.get(6) as u8;
                    let start = b.get(10) as u16;
                    let long = b.get(1) == 1;
                    let (size, protection) = if long {
                        if b.left() < 15 {
                            break;
                        }
                        let option = b.get(3);
                        let level = b.get(2) as u8 + 1;
                        let size = b.get(10) as u16;
                        (size, Protection::Eep { level, b: option == 1 })
                    } else {
                        b.skip(1);
                        let index = b.get(6) as u8;
                        (UEP[usize::from(index)].0, Protection::Uep { index })
                    };
                    self.subchannels.insert(id, SubChannel { id, start, size, protection });
                }
            }
            2 => {
                let sid_bits = if pd { 32 } else { 16 };
                while b.left() >= sid_bits + 8 {
                    let sid = b.get(sid_bits);
                    b.skip(4);
                    let n = b.get(4) as usize;
                    let mut comps = Vec::new();
                    for _ in 0..n {
                        if b.left() < 16 {
                            break;
                        }
                        let tmid = b.get(2);
                        let (kind, subch) = match tmid {
                            0 => {
                                let t = b.get(6) as u8;
                                (Kind::Audio { ascty: t }, Some(b.get(6) as u8))
                            }
                            1 => {
                                let t = b.get(6) as u8;
                                (Kind::Data { dscty: t }, Some(b.get(6) as u8))
                            }
                            _ => (Kind::Packet { scid: b.get(12) as u16 }, None),
                        };
                        let primary = b.get(1) == 1;
                        b.skip(1);
                        comps.push((kind, subch, primary));
                    }
                    let s = self.service_mut(sid);
                    for (kind, subch, primary) in comps {
                        // a component is its sub-channel (stream) or its
                        // SCId (packet): a service may carry two audio
                        // components (BBC 5 Live and 5 Live Sports Extra's)
                        let same = |c: &Component| match kind {
                            Kind::Packet { .. } => c.kind == kind,
                            _ => c.subch == subch && !matches!(c.kind, Kind::Packet { .. }),
                        };
                        if let Some(c) = s.components.iter_mut().find(|c| same(c)) {
                            c.kind = kind;
                            c.subch = subch.or(c.subch);
                            c.primary = primary;
                        } else {
                            s.components.push(Component {
                                kind,
                                subch,
                                primary,
                                scids: None,
                                label: String::new(),
                                language: None,
                                apps: Vec::new(),
                                packet: None,
                            });
                        }
                    }
                }
            }
            3 => {
                while b.left() >= 40 {
                    let scid = b.get(12) as u16;
                    b.skip(3);
                    let scca = b.get(1) == 1;
                    b.skip(2);
                    let dscty = b.get(6) as u8;
                    let subch = b.get(6) as u8;
                    let addr = b.get(10) as u16;
                    if scca {
                        b.skip(16);
                    }
                    for s in self.services.values_mut() {
                        for c in &mut s.components {
                            if c.kind == (Kind::Packet { scid }) {
                                c.subch = Some(subch);
                                c.packet = Some((dscty, addr));
                            }
                        }
                    }
                }
            }
            5 => {
                while b.left() >= 16 {
                    let long = b.get(1) == 1;
                    if long {
                        b.skip(3);
                        let scid = b.get(12) as u16;
                        let lang = b.get(8) as u8;
                        for s in self.services.values_mut() {
                            for c in &mut s.components {
                                if c.kind == (Kind::Packet { scid }) {
                                    c.language = Some(lang);
                                }
                            }
                        }
                    } else {
                        b.skip(1);
                        let subch = b.get(6) as u8;
                        let lang = b.get(8) as u8;
                        for s in self.services.values_mut() {
                            for c in &mut s.components {
                                if c.subch == Some(subch) {
                                    c.language = Some(lang);
                                }
                            }
                        }
                    }
                }
            }
            6 => self.fig0_6(&mut b, pd),
            8 => {
                let sid_bits = if pd { 32 } else { 16 };
                while b.left() >= sid_bits + 16 {
                    let sid = b.get(sid_bits);
                    let ext = b.get(1) == 1;
                    b.skip(3);
                    let scids = b.get(4) as u8;
                    let long = b.get(1) == 1;
                    let key = if long {
                        b.skip(3);
                        Err(b.get(12) as u16)
                    } else {
                        b.skip(1);
                        Ok(b.get(6) as u8)
                    };
                    if ext {
                        b.skip(8);
                    }
                    let s = self.service_mut(sid);
                    for c in &mut s.components {
                        let m = match key {
                            Ok(sc) => c.subch == Some(sc) && !matches!(c.kind, Kind::Packet { .. }),
                            Err(scid) => c.kind == (Kind::Packet { scid }),
                        };
                        if m {
                            c.scids = Some(scids);
                        }
                    }
                }
            }
            9 if body.len() >= 3 => {
                b.skip(2);
                let sign = b.get(1);
                let half = b.get(5) as i8;
                self.lto = Some(if sign == 1 { -half } else { half });
                self.ecc = Some(b.get(8) as u8);
            }
            10 if body.len() >= 4 => {
                b.skip(1);
                let mjd = b.get(17);
                b.skip(2);
                let long = b.get(1) == 1;
                let hh = b.get(5) as u8;
                let mm = b.get(6) as u8;
                let (ss, ms) = if long && body.len() >= 6 {
                    (b.get(6) as u8, b.get(10) as u16)
                } else {
                    (0, 0)
                };
                self.time = Some((mjd, hh, mm, ss, ms));
            }
            13 => {
                let sid_bits = if pd { 32 } else { 16 };
                while b.left() >= sid_bits + 8 {
                    let sid = b.get(sid_bits);
                    let scids = b.get(4) as u8;
                    let n = b.get(4) as usize;
                    let mut apps = Vec::new();
                    for _ in 0..n {
                        if b.left() < 16 {
                            break;
                        }
                        let t = b.get(11) as u16;
                        let len = b.get(5) as usize;
                        b.skip(8 * len);
                        apps.push(t);
                    }
                    let s = self.service_mut(sid);
                    if let Some(c) = s
                        .components
                        .iter_mut()
                        .find(|c| c.scids == Some(scids) || (scids == 0 && c.primary))
                    {
                        c.apps = apps;
                    }
                }
            }
            17 => {
                while b.left() >= 32 {
                    let sid = b.get(16);
                    let dynamic = b.get(1) == 1;
                    b.skip(1);
                    let l = b.get(1) == 1;
                    let cc = b.get(1) == 1;
                    b.skip(4);
                    if l {
                        b.skip(8);
                    }
                    b.skip(3);
                    let pty = b.get(5) as u8;
                    if cc {
                        b.skip(8);
                    }
                    if !oe {
                        let s = self.service_mut(sid);
                        s.pty = Some(pty);
                        s.pty_dynamic = dynamic;
                    }
                }
            }
            18 => {
                while b.left() >= 40 {
                    let sid = b.get(16);
                    let flags = b.get(16) as u16;
                    b.skip(5);
                    let n = b.get(3) as usize;
                    let clusters: Vec<u8> = (0..n).map(|_| b.get(8) as u8).collect();
                    let s = self.service_mut(sid);
                    s.announcements = flags;
                    s.clusters = clusters;
                }
            }
            19 => {
                let mut now = Vec::new();
                while b.left() >= 32 {
                    let cluster = b.get(8) as u8;
                    let flags = b.get(16) as u16;
                    let new = b.get(1) == 1;
                    let region = b.get(1) == 1;
                    let subch = b.get(6) as u8;
                    if region {
                        b.skip(8);
                    }
                    if flags != 0 {
                        now.push(Announcement { cluster, flags, subch, new });
                    }
                }
                self.announcing = now;
            }
            21 => self.fig0_21(&mut b),
            24 => {
                let sid_bits = if pd { 32 } else { 16 };
                while b.left() >= sid_bits + 8 {
                    let sid = b.get(sid_bits);
                    b.skip(4);
                    let n = b.get(4) as usize;
                    let eids: Vec<u16> = (0..n).map(|_| b.get(16) as u16).collect();
                    if !eids.is_empty() {
                        self.other_services.insert(sid, eids);
                    }
                }
            }
            _ => {}
        }
    }

    fn fig0_6(&mut self, b: &mut Bits, pd: bool) {
        while b.left() >= 16 {
            let list = b.get(1) == 1;
            b.skip(1);
            let hard = b.get(1) == 1;
            let ils = b.get(1) == 1;
            let _lsn = b.get(12);
            if !list {
                continue;
            }
            if b.left() < 8 {
                break;
            }
            b.skip(1);
            let idlq = b.get(2) as u8;
            b.skip(1);
            let n = b.get(4) as usize;
            let mut ids = Vec::new();
            for _ in 0..n {
                let id = if pd {
                    b.get(32)
                } else if ils {
                    b.skip(8);
                    b.get(16)
                } else {
                    b.get(16)
                };
                ids.push(id);
            }
            // the first id is the service itself (a DAB SId)
            let Some((&me, others)) = ids.split_first() else { continue };
            if let Some(s) = self.services.get_mut(&me) {
                for &id in others {
                    let l = Link { what: idlq, id, hard };
                    if !s.links.contains(&l) {
                        s.links.push(l);
                    }
                }
            }
        }
    }

    fn fig0_21(&mut self, b: &mut Bits) {
        while b.left() >= 16 {
            b.skip(11);
            let len = b.get(5) as usize;
            let end = b.at + 8 * len;
            while b.at + 24 <= end {
                let id = b.get(16) as u16;
                let rm = b.get(4);
                b.skip(1);
                let n = b.get(3) as usize;
                let stop = b.at + 8 * n;
                let mut khz = Vec::new();
                // a list whose length does not fit its kind's entries is
                // left out (BBC's sends AM with 3 bytes)
                let entry = match rm {
                    0 | 6 | 14 => 3,
                    10 | 11 => 2,
                    _ => 1,
                };
                if !n.is_multiple_of(entry) {
                    b.at = stop;
                    continue;
                }
                let kind = match rm {
                    0 => {
                        while b.at + 24 <= stop {
                            b.skip(5);
                            khz.push(f64::from(b.get(19)) * 16.0);
                        }
                        "DAB"
                    }
                    // FM with RDS (8) and without (9)
                    8 | 9 => {
                        while b.at + 8 <= stop {
                            khz.push(87_500.0 + f64::from(b.get(8)) * 100.0);
                        }
                        "FM"
                    }
                    // AM: MW in 9 kHz steps and LW (10), MW in 5 kHz and SW (11)
                    10 | 11 => {
                        while b.at + 16 <= stop {
                            khz.push(f64::from(b.get(16)));
                        }
                        "AM"
                    }
                    6 => {
                        while b.at + 24 <= stop {
                            b.skip(8);
                            khz.push(f64::from(b.get(16)));
                        }
                        "DRM"
                    }
                    14 => {
                        while b.at + 24 <= stop {
                            b.skip(8);
                            khz.push(f64::from(b.get(16)));
                        }
                        "AMSS"
                    }
                    _ => "other",
                };
                b.at = stop;
                if khz.is_empty() {
                    continue;
                }
                let kind = kind.to_string();
                if let Some(o) = self.other_freqs.iter_mut().find(|o| o.id == id && o.kind == kind) {
                    for f in khz {
                        if !o.khz.contains(&f) {
                            o.khz.push(f);
                        }
                    }
                } else {
                    self.other_freqs.push(OtherFreq { id, kind, khz });
                }
            }
            b.at = end;
        }
    }

    fn fig1(&mut self, d: &[u8]) {
        let Some(&h) = d.first() else { return };
        let (charset, oe, ext) = (h >> 4, h & 0x08 != 0, h & 7);
        if oe {
            return;
        }
        let body = &d[1..];
        let (id_len, label_at) = match ext {
            0 | 1 => (2, 2),
            4 => {
                let pd = body.first().is_some_and(|b| b & 0x80 != 0);
                (if pd { 5 } else { 3 }, if pd { 5 } else { 3 })
            }
            5 => (4, 4),
            _ => return,
        };
        if body.len() < label_at + 18 {
            return;
        }
        let raw = &body[label_at..label_at + 16];
        let flags = u16::from_be_bytes([body[label_at + 16], body[label_at + 17]]);
        let label = charset::decode(charset, raw).trim_end().to_string();
        let short = short_label(charset, raw, flags);
        match ext {
            0 => {
                self.eid = Some(u16::from_be_bytes([body[0], body[1]]));
                self.label = label;
                self.short = short;
            }
            1 => {
                let sid = u32::from(u16::from_be_bytes([body[0], body[1]]));
                let s = self.service_mut(sid);
                s.label = label;
                s.short = short;
            }
            4 => {
                let pd = body[0] & 0x80 != 0;
                let scids = body[0] & 0x0F;
                let sid = if pd {
                    u32::from_be_bytes([body[1], body[2], body[3], body[4]])
                } else {
                    u32::from(u16::from_be_bytes([body[1], body[2]]))
                };
                let s = self.service_mut(sid);
                if let Some(c) = s.components.iter_mut().find(|c| c.scids == Some(scids)) {
                    c.label = label;
                }
            }
            5 => {
                let sid = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                let s = self.service_mut(sid);
                s.label = label;
                s.short = short;
            }
            _ => {}
        }
        let _ = id_len;
    }

    /// The sub-channel of a service's primary audio.
    pub fn audio_of(&self, sid: u32) -> Option<(SubChannel, u8)> {
        let s = self.services.get(&sid)?;
        let c = s.primary_audio()?;
        let Kind::Audio { ascty } = c.kind else { return None };
        Some((*self.subchannels.get(&c.subch?)?, ascty))
    }

    /// The services with audio, by label.
    pub fn radio_services(&self) -> Vec<&Service> {
        let mut v: Vec<&Service> = self
            .services
            .values()
            .filter(|s| s.primary_audio().is_some() && !s.label.is_empty())
            .collect();
        v.sort_by_key(|a| a.label.to_lowercase());
        v
    }

    /// The UTC time as "YYYY-MM-DD HH:MM:SS".
    pub fn time_text(&self) -> Option<String> {
        let (mjd, h, m, s, _) = self.time?;
        let (y, mo, d) = mjd_to_date(mjd);
        Some(format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02}"))
    }
}

/// The short label: the characters whose flag bit is set (the first char's
/// flag is bit 15).
fn short_label(charset: u8, raw: &[u8], flags: u16) -> String {
    let picked: Vec<u8> = raw
        .iter()
        .enumerate()
        .filter(|(i, _)| *i < 16 && flags & (0x8000 >> i) != 0)
        .map(|(_, &b)| b)
        .collect();
    charset::decode(charset, &picked).trim().to_string()
}

/// Modified Julian Date to (year, month, day).
pub fn mjd_to_date(mjd: u32) -> (i32, u32, u32) {
    // days from 1970-01-01 (MJD 40587), then the civil calendar
    let z = i64::from(mjd) - 40_587 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((y + i64::from(m <= 2)) as i32, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_date_of_an_mjd() {
        assert_eq!(mjd_to_date(59_564), (2021, 12, 16));
        assert_eq!(mjd_to_date(40_587), (1970, 1, 1));
    }

    #[test]
    fn eep_bit_rates() {
        let s = |size, level, b| SubChannel { id: 0, start: 0, size, protection: Protection::Eep { level, b } };
        assert_eq!(s(72, 3, false).kbps(), 96);
        assert_eq!(s(84, 1, true).kbps(), 96);
        assert_eq!(UEP.len(), 64);
    }

    #[test]
    fn a_service_with_two_audio_components_keeps_both() {
        let mut e = Ensemble::default();
        // FIG 0/2: SId C225, 2 components: audio sub-channel 5 primary,
        // audio sub-channel 8 secondary
        let body = [0x02, 0xC2, 0x25, 0x02, 0x00, 0x16, 0x00, 0x20];
        e.fig0(&body);
        let s = &e.services[&0xC225];
        assert_eq!(s.components.len(), 2);
        assert_eq!(s.primary_audio().unwrap().subch, Some(5));
        // sent again, nothing changes
        e.fig0(&body);
        assert_eq!(e.services[&0xC225].components.len(), 2);
    }

    #[test]
    fn labels_and_short_labels() {
        let mut e = Ensemble::default();
        let mut fib = [0xFFu8; 30];
        // FIG 1/0: charset 0, EId 0x4FFF, "LRT DAB" padded, short "LRT"
        let mut f = vec![(1 << 5) | 21, 0x00, 0x4F, 0xFF];
        f.extend(b"LRT DAB         ");
        f.extend(0xE000u16.to_be_bytes());
        fib[..f.len()].copy_from_slice(&f);
        e.fib(&fib);
        assert_eq!(e.eid, Some(0x4FFF));
        assert_eq!(e.label, "LRT DAB");
        assert_eq!(e.short, "LRT");
    }
}
