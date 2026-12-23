//! Programme Associated Data (EN 300 401 clause 7.4, ETSI TS 102 980, EN
//! 301 234): the Dynamic Label (DLS: the station's text, as RDS RadioText),
//! its DL Plus tags (artist, title, ...: as RDS RadioText Plus), and the MOT
//! slideshow (pictures) carried in X-PAD.

use std::collections::BTreeMap;

use crate::charset;
use crate::coding::crc16;

/// The X-PAD length index (table 26) in bytes.
const XPAD_LEN: [usize; 8] = [4, 6, 8, 12, 16, 24, 32, 48];

/// A DL Plus tag (TS 102 980 table 2, same numbers as RT+).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Tag {
    pub content_type: u8,
    pub text: String,
}

/// What a PAD gave.
#[derive(Debug, Clone, PartialEq)]
pub enum PadEvent {
    /// A complete Dynamic Label.
    Label { text: String, tags: Vec<Tag> },
    /// "Clear display".
    Clear,
    /// A slideshow picture (JPEG or PNG bytes).
    Slide { name: String, mime: &'static str, data: Vec<u8> },
}

/// Assembles DLS and MOT from successive PADs.
#[derive(Default)]
pub struct Pad {
    /// The current X-PAD application and subfield length (for continuations).
    last_app: u8,
    last_len: usize,
    /// DLS data group being received.
    dls: Vec<u8>,
    /// Segments of the label: (toggle, segment number) -> (last, charset, text bytes).
    label_segs: BTreeMap<u8, (bool, u8, Vec<u8>)>,
    label_toggle: Option<bool>,
    /// The label last given out (each label comes again and again).
    last_label: String,
    /// DL Plus tags waiting for their label (by its toggle).
    pending_tags: Vec<(u8, u8, u8)>,
    /// MOT data group being received and its announced length.
    mot: Vec<u8>,
    mot_len: Option<usize>,
    /// MOT objects: transport id -> header / body segments.
    objects: BTreeMap<u16, MotObject>,
    pub crc_errors: u64,
}

#[derive(Default)]
struct MotObject {
    header: Option<Vec<u8>>,
    body: BTreeMap<u16, Vec<u8>>,
    last_body: Option<u16>,
    done: bool,
}

impl Pad {
    /// One frame's PAD: X-PAD in sending order then the two F-PAD bytes.
    pub fn push(&mut self, pad: &[u8]) -> Vec<PadEvent> {
        let mut out = Vec::new();
        if pad.len() < 2 {
            return out;
        }
        let (f0, f1) = (pad[pad.len() - 2], pad[pad.len() - 1]);
        let xpad = &pad[..pad.len() - 2];
        if f0 >> 6 != 0 {
            return out; // another F-PAD type
        }
        let ind = (f0 >> 4) & 3;
        let ci_flag = f1 & 0x02 != 0;
        let subfields: Vec<(u8, usize)> = match (ind, ci_flag) {
            (0, _) => return out,
            (1, true) => {
                // short X-PAD: one CI byte, three data bytes
                let Some(&ci) = xpad.first() else { return out };
                let app = ci & 0x1F;
                self.last_app = app;
                self.last_len = 3;
                self.feed(app, xpad.get(1..4).unwrap_or(&[]), true, &mut out);
                return out;
            }
            (1, false) => {
                self.last_len = 4;
                let app = self.last_app;
                self.feed(cont(app), xpad.get(..4).unwrap_or(&[]), false, &mut out);
                return out;
            }
            (2, true) => {
                let mut v = Vec::new();
                for &ci in xpad.iter().take(4) {
                    let app = ci & 0x1F;
                    if app == 0 {
                        break;
                    }
                    v.push((app, XPAD_LEN[usize::from(ci >> 5)]));
                }
                v
            }
            (2, false) => vec![(cont(self.last_app), self.last_len)],
            _ => return out,
        };
        let mut at = if ci_flag {
            let n = subfields.len();
            n + usize::from(n < 4)
        } else {
            0
        };
        for (app, len) in subfields {
            let end = (at + len).min(xpad.len());
            let data = xpad.get(at..end).unwrap_or(&[]);
            self.feed(app, data, true, &mut out);
            self.last_app = app;
            self.last_len = len;
            at = end;
        }
        out
    }

    /// Data of application `app` (2/3 DLS, 12/13 MOT, 1 data group length).
    fn feed(&mut self, app: u8, data: &[u8], _start_ok: bool, out: &mut Vec<PadEvent>) {
        match app {
            1 => {
                // data group length indicator: 14 bits and a CRC
                if data.len() >= 4 && crc16(&data[..2]) == u16::from_be_bytes([data[2], data[3]]) {
                    self.mot_len = Some(usize::from(u16::from_be_bytes([data[0], data[1]]) & 0x3FFF));
                }
            }
            2 => {
                self.dls = data.to_vec();
                self.dls_check(out);
            }
            3 => {
                if !self.dls.is_empty() {
                    self.dls.extend_from_slice(data);
                    self.dls_check(out);
                }
            }
            12 => {
                self.mot = data.to_vec();
                self.mot_check(out);
            }
            13
                if !self.mot.is_empty() => {
                    self.mot.extend_from_slice(data);
                    self.mot_check(out);
                }
            _ => {}
        }
    }

    /// A DLS data group is complete when its length is in.
    fn dls_check(&mut self, out: &mut Vec<PadEvent>) {
        let g = &self.dls;
        if g.len() < 2 {
            return;
        }
        let command = g[0] & 0x10 != 0;
        let len = if command {
            match g[0] & 0x0F {
                1 => 0,
                2 => usize::from(g[1] & 0x0F) + 1,
                _ => 0,
            }
        } else {
            usize::from(g[0] & 0x0F) + 1
        };
        let total = 2 + len + 2;
        if g.len() < total {
            return;
        }
        let dg: Vec<u8> = g[..total].to_vec();
        self.dls.clear();
        if crc16(&dg[..total - 2]) != u16::from_be_bytes([dg[total - 2], dg[total - 1]]) {
            self.crc_errors += 1;
            return;
        }
        let toggle = dg[0] & 0x80 != 0;
        if command {
            match dg[0] & 0x0F {
                1 => out.push(PadEvent::Clear),
                2 => self.dl_plus(&dg[2..2 + len], out),
                _ => {}
            }
            return;
        }
        let first = dg[0] & 0x40 != 0;
        let last = dg[0] & 0x20 != 0;
        let (seg, cs) = if first { (0, dg[1] >> 4) } else { ((dg[1] >> 4) & 7, 0) };
        if self.label_toggle != Some(toggle) {
            self.label_segs.clear();
            self.label_toggle = Some(toggle);
        }
        self.label_segs.insert(seg, (last, cs, dg[2..2 + len].to_vec()));
        // complete: segments 0..=k present and k is last
        let mut bytes = Vec::new();
        let mut cs0 = 0;
        for i in 0..8u8 {
            let Some((last, cs, b)) = self.label_segs.get(&i) else { return };
            if i == 0 {
                cs0 = *cs;
            }
            bytes.extend_from_slice(b);
            if *last {
                let text = charset::decode(cs0, &bytes).trim().to_string();
                if text != self.last_label {
                    self.last_label = text.clone();
                    let tags = self.tags_for(&text);
                    out.push(PadEvent::Label { text, tags });
                }
                return;
            }
        }
    }

    /// A DL Plus command: the tags of the current label (TS 102 980 7.2).
    fn dl_plus(&mut self, cmd: &[u8], out: &mut Vec<PadEvent>) {
        let Some(&h) = cmd.first() else { return };
        if h >> 4 != 0 {
            return; // not a DL Plus tags command
        }
        let n = usize::from(h & 0x03) + 1;
        let mut tags = Vec::new();
        for i in 0..n {
            let Some(t) = cmd.get(1 + 3 * i..4 + 3 * i) else { break };
            tags.push((t[0] & 0x7F, t[1] & 0x7F, t[2] & 0x7F));
        }
        self.pending_tags = tags;
        if !self.last_label.is_empty() {
            let text = self.last_label.clone();
            let tags = self.tags_for(&text);
            if !tags.is_empty() {
                out.push(PadEvent::Label { text, tags });
            }
        }
    }

    fn tags_for(&self, text: &str) -> Vec<Tag> {
        let chars: Vec<char> = text.chars().collect();
        self.pending_tags
            .iter()
            .filter(|t| t.0 != 0)
            .filter_map(|&(ct, start, len)| {
                let (s, e) = (usize::from(start), usize::from(start) + usize::from(len) + 1);
                (e <= chars.len()).then(|| Tag {
                    content_type: ct,
                    text: chars[s..e].iter().collect::<String>().trim().to_string(),
                })
            })
            .collect()
    }

    /// A MOT data group is complete when its announced length is in.
    fn mot_check(&mut self, out: &mut Vec<PadEvent>) {
        let Some(len) = self.mot_len else { return };
        if self.mot.len() < len {
            return;
        }
        let dg: Vec<u8> = self.mot[..len].to_vec();
        self.mot.clear();
        self.mot_len = None;
        self.data_group(&dg, out);
    }

    /// An MSC data group (EN 300 401 5.3.3) carrying MOT (EN 301 234).
    fn data_group(&mut self, dg: &[u8], out: &mut Vec<PadEvent>) {
        if dg.len() < 4 {
            return;
        }
        let ext = dg[0] & 0x80 != 0;
        let crc = dg[0] & 0x40 != 0;
        let seg = dg[0] & 0x20 != 0;
        let ua = dg[0] & 0x10 != 0;
        let ty = dg[0] & 0x0F;
        if crc {
            let n = dg.len();
            if crc16(&dg[..n - 2]) != u16::from_be_bytes([dg[n - 2], dg[n - 1]]) {
                self.crc_errors += 1;
                return;
            }
        }
        let mut i = 2 + if ext { 2 } else { 0 };
        let (mut last, mut segno) = (false, 0u16);
        if seg {
            let Some(b) = dg.get(i..i + 2) else { return };
            last = b[0] & 0x80 != 0;
            segno = u16::from_be_bytes([b[0] & 0x7F, b[1]]);
            i += 2;
        }
        let mut tid = None;
        if ua {
            let Some(&b) = dg.get(i) else { return };
            let has_tid = b & 0x10 != 0;
            let l = usize::from(b & 0x0F);
            if has_tid && l >= 2 {
                tid = dg.get(i + 1..i + 3).map(|t| u16::from_be_bytes([t[0], t[1]]));
            }
            i += 1 + l;
        }
        let Some(tid) = tid else { return };
        let end = dg.len() - if crc { 2 } else { 0 };
        // segmentation header: repetition (3), size (13)
        let Some(sh) = dg.get(i..i + 2) else { return };
        let size = usize::from(u16::from_be_bytes([sh[0] & 0x1F, sh[1]]));
        let body = dg.get(i + 2..(i + 2 + size).min(end)).unwrap_or(&[]).to_vec();
        let o = self.objects.entry(tid).or_default();
        if o.done {
            return;
        }
        match ty {
            3 => {
                if segno == 0 {
                    o.header = Some(body);
                }
            }
            4 => {
                o.body.insert(segno, body);
                if last {
                    o.last_body = Some(segno);
                }
            }
            _ => return,
        }
        // complete?
        let (Some(h), Some(lb)) = (&o.header, o.last_body) else { return };
        if (0..=lb).any(|s| !o.body.contains_key(&s)) {
            return;
        }
        let data: Vec<u8> = (0..=lb).flat_map(|s| o.body[&s].clone()).collect();
        let (name, ctype, sub) = mot_header(h);
        o.done = true;
        if self.objects.len() > 20 {
            let k = *self.objects.keys().next().expect("non-empty");
            self.objects.remove(&k);
        }
        if ctype == 2 {
            let mime = match sub {
                1 => "image/jpeg",
                3 => "image/png",
                _ => return,
            };
            out.push(PadEvent::Slide { name, mime, data });
        }
    }
}

/// The application type continuing `app` (DLS 2 -> 3, MOT 12 -> 13).
fn cont(app: u8) -> u8 {
    match app {
        2 => 3,
        12 => 13,
        a => a,
    }
}

/// A MOT header: the ContentName, content type and subtype.
fn mot_header(h: &[u8]) -> (String, u8, u16) {
    if h.len() < 7 {
        return (String::new(), 0, 0);
    }
    let ctype = (h[5] >> 1) & 0x3F;
    let sub = (u16::from(h[5] & 1) << 8) | u16::from(h[6]);
    let mut name = String::new();
    let mut i = 7;
    while i < h.len() {
        let pli = h[i] >> 6;
        let id = h[i] & 0x3F;
        i += 1;
        let len = match pli {
            0 => 0,
            1 => 1,
            2 => 4,
            _ => {
                let Some(&b) = h.get(i) else { break };
                if b & 0x80 != 0 {
                    let Some(&b2) = h.get(i + 1) else { break };
                    i += 2;
                    usize::from(u16::from_be_bytes([b & 0x7F, b2]))
                } else {
                    i += 1;
                    usize::from(b)
                }
            }
        };
        let Some(v) = h.get(i..i + len) else { break };
        if id == 0x0C && !v.is_empty() {
            name = charset::decode(v[0] >> 4, &v[1..]);
        }
        i += len;
    }
    (name, ctype, sub)
}

/// The DL Plus content types (TS 102 980 table 2) worth showing.
pub fn tag_name(ct: u8) -> &'static str {
    match ct {
        1 => "Title",
        2 => "Album",
        3 => "Track",
        4 => "Artist",
        5 => "Composition",
        6 => "Movement",
        7 => "Conductor",
        8 => "Composer",
        9 => "Band",
        10 => "Comment",
        11 => "Genre",
        12 => "News",
        13 => "Local news",
        14 => "Stock market",
        15 => "Sport",
        16 => "Lottery",
        17 => "Horoscope",
        18 => "Daily diversion",
        19 => "Health",
        20 => "Event",
        21 => "Scene",
        22 => "Cinema",
        23 => "TV",
        24 => "Date/time",
        25 => "Weather",
        26 => "Traffic",
        27 => "Alarm",
        28 => "Advertisement",
        29 => "URL",
        30 => "Other",
        31 => "Station (short)",
        32 => "Station",
        33 => "Programme now",
        34 => "Programme (part)",
        35 => "Host",
        36 => "Editorial staff",
        37 => "Frequency",
        38 => "Homepage",
        39 => "Subchannel",
        40 => "Phone: hotline",
        41 => "Phone: studio",
        42 => "Phone: other",
        43 => "SMS: studio",
        44 => "SMS: other",
        45 => "Email: hotline",
        46 => "Email: studio",
        47 => "Email: other",
        48 => "MMS: other",
        49 => "Chat",
        50 => "Chat centre",
        51 => "Vote question",
        52 => "Vote centre",
        59 => "Place",
        60 => "Appointment",
        61 => "Identifier",
        62 => "Purchase",
        63 => "Get data",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DLS data group for `text` (one segment).
    fn dls_group(text: &str, toggle: bool) -> Vec<u8> {
        let b = text.as_bytes();
        let mut g = vec![(u8::from(toggle) << 7) | 0x60 | (b.len() as u8 - 1), 0xF0];
        g.extend_from_slice(b);
        let c = crc16(&g);
        g.extend(c.to_be_bytes());
        g
    }

    /// The PADs that carry `group` as DLS in variable X-PAD of 8 bytes.
    fn pads(group: &[u8]) -> Vec<Vec<u8>> {
        let mut v = Vec::new();
        for (i, chunk) in group.chunks(8).enumerate() {
            let mut x = Vec::new();
            if i == 0 {
                x.push((2 << 5) | 2); // 8 bytes, DLS start
                x.push(0); // end of the CI list
            }
            let mut c = chunk.to_vec();
            c.resize(8, 0);
            x.extend(c);
            let ci = i == 0;
            x.push(0x20);
            x.push(if ci { 0x02 } else { 0x00 });
            v.push(x);
        }
        v
    }

    #[test]
    fn a_dynamic_label_comes_whole_and_once() {
        let mut p = Pad::default();
        let mut got = Vec::new();
        for _ in 0..2 {
            for x in pads(&dls_group("The Band - Song", false)) {
                got.extend(p.push(&x));
            }
        }
        assert_eq!(
            got,
            vec![PadEvent::Label {
                text: "The Band - Song".into(),
                tags: vec![]
            }]
        );
    }

    #[test]
    fn a_mot_header_names_its_picture() {
        // body 1000 bytes, header 7 + params, type 2 subtype 1 (JPEG), ContentName
        let mut h = vec![0, 0, 0x3E, 0x80, 0, 0, 0];
        h[5] = 2 << 1;
        h[6] = 1;
        h.push((3 << 6) | 0x0C);
        let name = b"slide.jpg";
        h.push(name.len() as u8 + 1);
        h.push(0x00);
        h.extend_from_slice(name);
        assert_eq!(mot_header(&h), ("slide.jpg".into(), 2, 1));
    }
}
