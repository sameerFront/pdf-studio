//! A small sRGB ICC v2 display profile built from the published sRGB parameters
//! (IEC 61966-2-1 primaries/white point adapted to D50 with Bradford, 1024-entry tone
//! curve). Generated in code so no third-party profile file has to be redistributed.

fn s15f16(v: f64) -> [u8; 4] {
    ((v * 65536.0).round() as i32).to_be_bytes()
}

fn xyz_tag(x: f64, y: f64, z: f64) -> Vec<u8> {
    let mut t = b"XYZ \0\0\0\0".to_vec();
    t.extend(s15f16(x));
    t.extend(s15f16(y));
    t.extend(s15f16(z));
    t
}

fn curve_tag() -> Vec<u8> {
    const N: usize = 1024;
    let mut t = b"curv\0\0\0\0".to_vec();
    t.extend((N as u32).to_be_bytes());
    for i in 0..N {
        let v = i as f64 / (N - 1) as f64;
        let lin = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        t.extend(((lin * 65535.0).round() as u16).to_be_bytes());
    }
    t
}

fn desc_tag(s: &str) -> Vec<u8> {
    // textDescriptionType: ASCII part + empty Unicode and ScriptCode parts.
    let mut t = b"desc\0\0\0\0".to_vec();
    t.extend(((s.len() + 1) as u32).to_be_bytes());
    t.extend(s.as_bytes());
    t.push(0);
    t.extend([0u8; 4]); // Unicode language code
    t.extend([0u8; 4]); // Unicode count
    t.extend([0u8; 2]); // ScriptCode code
    t.push(0); // ScriptCode count
    t.extend([0u8; 67]);
    t
}

fn text_tag(s: &str) -> Vec<u8> {
    let mut t = b"text\0\0\0\0".to_vec();
    t.extend(s.as_bytes());
    t.push(0);
    t
}

/// The profile bytes.
pub fn srgb_profile() -> Vec<u8> {
    let curve = curve_tag();
    let tags: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"desc", desc_tag("sRGB IEC61966-2.1 (PDF Studio)")),
        (b"cprt", text_tag("No copyright, use freely")),
        (b"wtpt", xyz_tag(0.9642, 1.0, 0.8249)),
        (b"rXYZ", xyz_tag(0.4361, 0.2225, 0.0139)),
        (b"gXYZ", xyz_tag(0.3851, 0.7169, 0.0971)),
        (b"bXYZ", xyz_tag(0.1431, 0.0606, 0.7141)),
        (b"rTRC", curve.clone()),
        (b"gTRC", curve.clone()),
        (b"bTRC", curve),
    ];
    let header_len = 128;
    let table_len = 4 + 12 * tags.len();
    let mut data = Vec::new();
    let mut table = Vec::new();
    table.extend((tags.len() as u32).to_be_bytes());
    let mut offset = header_len + table_len;
    // The three TRC tags share one curve: write it once (allowed by ICC.1).
    let mut curve_offset: Option<(usize, usize)> = None;
    for (sig, body) in &tags {
        let is_curve = sig.ends_with(b"TRC");
        let (off, len) = match (is_curve, curve_offset) {
            (true, Some(c)) => c,
            _ => {
                let off = offset;
                data.extend(body);
                while !data.len().is_multiple_of(4) {
                    data.push(0);
                }
                offset = header_len + table_len + data.len();
                if is_curve {
                    curve_offset = Some((off, body.len()));
                }
                (off, body.len())
            }
        };
        table.extend(*sig);
        table.extend((off as u32).to_be_bytes());
        table.extend((len as u32).to_be_bytes());
    }
    let size = header_len + table_len + data.len();
    let mut h = Vec::with_capacity(header_len);
    h.extend((size as u32).to_be_bytes());
    h.extend(b"none"); // preferred CMM
    h.extend([0x02, 0x10, 0x00, 0x00]); // version 2.1
    h.extend(b"mntr");
    h.extend(b"RGB ");
    h.extend(b"XYZ ");
    h.extend([0x07, 0xE6, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]); // 2022-01-01 00:00:00
    h.extend(b"acsp");
    h.extend(b"MSFT");
    h.extend([0u8; 4]); // flags
    h.extend([0u8; 4]); // manufacturer
    h.extend([0u8; 4]); // model
    h.extend([0u8; 8]); // attributes
    h.extend([0, 0, 0, 0]); // rendering intent: perceptual
    h.extend(s15f16(0.9642));
    h.extend(s15f16(1.0));
    h.extend(s15f16(0.8249));
    h.extend([0u8; 4]); // creator
    h.resize(header_len, 0);
    let mut out = h;
    out.extend(table);
    out.extend(data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn header_and_tag_table_are_consistent() {
        let p = srgb_profile();
        assert_eq!(u32::from_be_bytes(p[0..4].try_into().unwrap()) as usize, p.len());
        assert_eq!(&p[12..16], b"mntr");
        assert_eq!(&p[16..20], b"RGB ");
        assert_eq!(&p[36..40], b"acsp");
        let n = u32::from_be_bytes(p[128..132].try_into().unwrap()) as usize;
        assert_eq!(n, 9);
        for i in 0..n {
            let e = &p[132 + i * 12..144 + i * 12];
            let off = u32::from_be_bytes(e[4..8].try_into().unwrap()) as usize;
            let len = u32::from_be_bytes(e[8..12].try_into().unwrap()) as usize;
            assert!(off.is_multiple_of(4) && off + len <= p.len());
            assert_eq!(
                &p[off..off + 4],
                if &e[0..4] == b"desc" {
                    b"desc"
                } else if e[0..4].ends_with(b"TRC") {
                    b"curv"
                } else if &e[0..4] == b"cprt" {
                    b"text"
                } else {
                    b"XYZ "
                }
            );
        }
    }
}
