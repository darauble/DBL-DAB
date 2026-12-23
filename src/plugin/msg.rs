//! What the DSP half tells the service half (the frames' JSON).

use serde::{Deserialize, Serialize};

use crate::fig::Ensemble;
use crate::pad::Tag;
use crate::receiver::Signal;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Msg {
    /// The ensemble as the FIC tells it, and the service listened to.
    Ensemble { ensemble: Box<Ensemble>, service: Option<u32> },
    /// The signal, about twice a second.
    Signal { signal: Signal, service: Option<u32> },
    Label { sid: u32, text: String, tags: Vec<Tag> },
    Clear { sid: u32 },
    /// Transmitters: (main id, sub id, dB).
    Tii { tii: Vec<(u8, u8, f32)> },
}

/// A slide travels as a frame of its own: the id says `slide <sid hex>
/// <mime> <name>`, the bytes are the picture file.
pub fn slide_id(sid: u32, mime: &str, name: &str) -> String {
    format!("slide {sid:X} {mime} {name}")
}

/// (sid, mime, name) of a slide frame's id.
pub fn parse_slide_id(id: &str) -> Option<(u32, String, String)> {
    let mut it = id.splitn(4, ' ');
    if it.next()? != "slide" {
        return None;
    }
    let sid = u32::from_str_radix(it.next()?, 16).ok()?;
    let mime = it.next()?.to_string();
    let name = it.next().unwrap_or("").to_string();
    Some((sid, mime, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ensemble of the BBC recording in tmp/dabplus/ (when there) goes through JSON
    /// and back unchanged.
    #[test]
    fn the_ensemble_goes_through_json() {
        let Some(path) = std::fs::read_dir("tmp/dabplus")
            .ok()
            .and_then(|d| d.flatten().map(|e| e.path()).find(|p| p.to_string_lossy().contains("dab_BBC")))
        else {
            eprintln!("SKIPPED: no recording in tmp/");
            return;
        };
        let w = crate::wav::IqWav::open(path.to_str().unwrap()).unwrap();
        let x = w.samples();
        let mut r = crate::receiver::Receiver::new(None);
        for c in x[..2_048_000 * 4].chunks(65_536) {
            r.push(c);
        }
        assert!(!r.ensemble.services.is_empty());
        let m = Msg::Ensemble { ensemble: Box::new(r.ensemble.clone()), service: r.service() };
        let j = serde_json::to_string(&m).unwrap();
        let back: Msg = serde_json::from_str(&j).unwrap_or_else(|e| panic!("{e}: {}", &j[..j.len().min(3000)]));
        assert_eq!(back, m);
    }
}
