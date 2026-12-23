//! Minimal DER TLV walking. Used only to recover the *exact* bytes that were signed
//! (signed attributes, TBS certificate) instead of re-encoding parsed structures,
//! which would silently "fix" non-canonical encodings and change what is verified.

use crate::{EngineError, Result};

/// One TLV element: tag byte, the full encoding and the content bytes.
#[derive(Clone, Copy)]
pub struct Tlv<'a> {
    pub tag: u8,
    pub full: &'a [u8],
    pub content: &'a [u8],
}

fn bad() -> EngineError {
    EngineError::InvalidInput("malformed DER structure".into())
}

/// Parse one TLV at the start of `b` (definite lengths only, as DER requires).
pub fn tlv(b: &[u8]) -> Result<(Tlv<'_>, &[u8])> {
    if b.len() < 2 {
        return Err(bad());
    }
    let tag = b[0];
    if tag & 0x1f == 0x1f {
        return Err(bad()); // high tag numbers never appear in the structures we walk
    }
    let (len, hdr) = match b[1] {
        l if l < 0x80 => (l as usize, 2),
        0x80 => return Err(bad()), // indefinite length is BER, not DER
        l => {
            let n = (l & 0x7f) as usize;
            if n > 4 || b.len() < 2 + n {
                return Err(bad());
            }
            let mut v = 0usize;
            for &x in &b[2..2 + n] {
                v = (v << 8) | x as usize;
            }
            (v, 2 + n)
        }
    };
    let end = hdr.checked_add(len).ok_or_else(bad)?;
    if b.len() < end {
        return Err(bad());
    }
    Ok((Tlv { tag, full: &b[..end], content: &b[hdr..end] }, &b[end..]))
}

/// All TLV children of a constructed element's content.
pub fn children(mut b: &[u8]) -> Result<Vec<Tlv<'_>>> {
    let mut v = Vec::new();
    while !b.is_empty() {
        let (t, rest) = tlv(b)?;
        v.push(t);
        b = rest;
    }
    Ok(v)
}

/// Length of the first DER element in `b` (signature /Contents are zero-padded).
pub fn first_element_len(b: &[u8]) -> Result<usize> {
    Ok(tlv(b)?.0.full.len())
}

// ── encoding helpers (for the few hand-built attributes)

pub fn enc_len(n: usize, out: &mut Vec<u8>) {
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let bytes = (n as u64).to_be_bytes();
        let skip = bytes.iter().take_while(|&&b| b == 0).count();
        out.push(0x80 | (8 - skip) as u8);
        out.extend_from_slice(&bytes[skip..]);
    }
}

pub fn enc(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut v = vec![tag];
    enc_len(content.len(), &mut v);
    v.extend_from_slice(content);
    v
}

/// DER INTEGER from unsigned big-endian bytes.
pub fn enc_uint(be: &[u8]) -> Vec<u8> {
    let mut s = be;
    while s.len() > 1 && s[0] == 0 {
        s = &s[1..];
    }
    let mut c = Vec::with_capacity(s.len() + 1);
    if s.first().is_some_and(|b| b & 0x80 != 0) {
        c.push(0);
    }
    c.extend_from_slice(s);
    enc(0x02, &c)
}

/// IEEE P1363 `r || s` (what CNG returns for ECDSA) → DER `ECDSA-Sig-Value`.
pub fn ecdsa_p1363_to_der(sig: &[u8]) -> Result<Vec<u8>> {
    if sig.is_empty() || !sig.len().is_multiple_of(2) {
        return Err(EngineError::failed("cng", "unexpected ECDSA signature length"));
    }
    let (r, s) = sig.split_at(sig.len() / 2);
    let mut c = enc_uint(r);
    c.extend(enc_uint(s));
    Ok(enc(0x30, &c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tlv_roundtrip_and_rejects_ber() {
        let inner = enc(0x04, &[1, 2, 3]);
        let outer = enc(0x30, &inner);
        let (t, rest) = tlv(&outer).unwrap();
        assert!(rest.is_empty());
        assert_eq!(t.tag, 0x30);
        let kids = children(t.content).unwrap();
        assert_eq!(kids.len(), 1);
        assert_eq!(kids[0].content, &[1, 2, 3]);
        assert!(tlv(&[0x30, 0x80, 0, 0]).is_err(), "indefinite length rejected");
        assert!(tlv(&[0x30, 0x05, 1]).is_err(), "truncated rejected");
        let long = enc(0x04, &vec![7u8; 300]);
        assert_eq!(&long[..4], &[0x04, 0x82, 0x01, 0x2c]);
        assert_eq!(first_element_len(&[long.clone(), vec![0; 10]].concat()).unwrap(), long.len());
    }

    #[test]
    fn ecdsa_conversion_adds_sign_padding() {
        let der = ecdsa_p1363_to_der(&[0x80, 0x01, 0x00, 0x02]).unwrap();
        assert_eq!(der, vec![0x30, 0x08, 0x02, 0x03, 0x00, 0x80, 0x01, 0x02, 0x01, 0x02]);
    }
}
