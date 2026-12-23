//! The character sets of labels and texts (TS 101 756 clause 5): the EBU
//! Latin set (as RDS's, IEC 62106 Annex E), UCS-2 and UTF-8.

const HIGH: [&str; 8] = [
    "áàéèíìóòúùÑÇŞß¡Ĳ",
    "âäêëîïôöûüñçşğıĳ",
    "ªα©‰Ğěňőπ€£$←↑→↓",
    "º¹²³±İńűµ¿÷°¼½¾§",
    "ÁÀÉÈÍÌÓÒÚÙŘČŠŽÐĿ",
    "ÂÄÊËÎÏÔÖÛÜřčšžđŀ",
    "ÃÅÆŒŷÝÕØÞŊŔĆŚŹŦð",
    "ãåæœŵýõøþŋŕćśźŧ ",
];

/// One EBU Latin character.
pub fn ebu(b: u8) -> char {
    match b {
        0x20..=0x7D => b as char,
        0x80..=0xFF => HIGH[usize::from((b - 0x80) >> 4)]
            .chars()
            .nth(usize::from(b & 0x0F))
            .unwrap_or(' '),
        _ => ' ',
    }
}

/// Bytes in character set `cs` (0 EBU Latin, 4 ISO 8859-1, 6 UCS-2, 15
/// UTF-8) as text; NUL ends it.
pub fn decode(cs: u8, raw: &[u8]) -> String {
    let raw = match raw.iter().position(|&b| b == 0) {
        Some(n) if cs != 6 => &raw[..n],
        _ => raw,
    };
    match cs {
        15 => String::from_utf8_lossy(raw).into_owned(),
        6 => {
            let u: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
            String::from_utf16_lossy(&u)
        }
        4 => raw.iter().map(|&b| char::from(b)).collect(),
        _ => raw.iter().map(|&b| ebu(b)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sets() {
        assert_eq!(decode(0, b"LRT \xccIAU"), "LRT ŠIAU");
        assert_eq!(decode(15, "Žinių radijas".as_bytes()), "Žinių radijas");
        assert_eq!(decode(6, &[0, 0x41, 0x01, 0x60, 0, 0]), "AŠ");
        assert_eq!(decode(0, b"AB\0CD"), "AB");
    }
}
