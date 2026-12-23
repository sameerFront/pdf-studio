//! Editing the original text of a PDF (P2).
//!
//! The page content stream is interpreted (graphics/text state, text matrices, font
//! widths) to find *text runs*: consecutive text-showing operators on one baseline in the
//! same font. An edit replaces the string operands of a run **in the content stream
//! itself** — the old text is gone, not hidden behind a cover.
//!
//! * Original font: used when every new character exists in that font. For embedded
//!   (usually subset) fonts only characters already used with that font in the document
//!   are accepted, because other glyphs may be missing from the subset.
//! * Replacement font: otherwise (or for Arabic and other complex scripts, which need
//!   shaping), the new text is shaped and drawn with PDF Studio's embedded Noto fonts at
//!   the same position and size; the result reports that the font changed.
//!
//! Not editable (reported per run): Type 3 fonts, CID fonts without Identity-H or without
//! a ToUnicode map, invisible (OCR) text, text inside form XObjects (not listed), and
//! pages whose content stream cannot be parsed losslessly.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};
use serde::{Deserialize, Serialize};

use crate::ops::overlay::{self, page_geom};
use crate::ops::pdfa::{family_files, fonts_dir, style_index, winansi};
use crate::ops::OpOutput;
use crate::qpdf::Secret;
use crate::text_layout::{self, fmt, FontEmbedder};
use crate::{EngineError, Result};

// ───────────── fonts

#[derive(Debug, Clone)]
enum FontKind {
    /// One byte per code.
    Simple,
    /// Two bytes per code (Identity-H).
    Cid,
}

#[derive(Debug, Clone)]
struct FontInfo {
    kind: FontKind,
    /// code → Unicode text.
    to_uni: HashMap<u16, String>,
    /// code → width in 1/1000 em.
    widths: HashMap<u16, f32>,
    default_width: f32,
    ascent: f32,
    descent: f32,
    embedded: bool,
    /// Why runs in this font cannot be edited in place (they may still use a replacement font).
    unsupported: Option<&'static str>,
}

impl FontInfo {
    fn width(&self, code: u16) -> f32 {
        self.widths.get(&code).copied().unwrap_or(self.default_width)
    }
    fn codes(&self, bytes: &[u8]) -> Vec<u16> {
        match self.kind {
            FontKind::Simple => bytes.iter().map(|&b| b as u16).collect(),
            FontKind::Cid => bytes.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect(),
        }
    }
    fn decode(&self, bytes: &[u8]) -> String {
        self.codes(bytes).iter().map(|c| self.to_uni.get(c).cloned().unwrap_or_else(|| "\u{fffd}".into())).collect()
    }
}

fn resolve<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(r) => doc.get_object(*r).unwrap_or(o),
        _ => o,
    }
}

fn num(o: &Object) -> Option<f32> {
    match o {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(r) => Some(*r),
        _ => None,
    }
}

fn hex_u16s(s: &str) -> Vec<u16> {
    let s: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    s.as_bytes().chunks(4).filter_map(|c| u16::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect()
}

fn hex_val(s: &str) -> Option<u32> {
    let s: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    u32::from_str_radix(&s, 16).ok()
}

/// Minimal ToUnicode CMap parser (bfchar and bfrange, including array form).
fn parse_tounicode(data: &[u8]) -> HashMap<u16, String> {
    let text = String::from_utf8_lossy(data);
    let mut out = HashMap::new();
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_hex = false;
    for c in text.chars() {
        match c {
            '<' => {
                in_hex = true;
                cur.clear();
            }
            '>' if in_hex => {
                in_hex = false;
                tokens.push(format!("<{cur}>"));
                cur.clear();
            }
            '[' | ']' if !in_hex => {
                if !cur.trim().is_empty() {
                    tokens.push(cur.trim().to_string());
                }
                cur.clear();
                tokens.push(c.to_string());
            }
            c if c.is_whitespace() && !in_hex => {
                if !cur.trim().is_empty() {
                    tokens.push(cur.trim().to_string());
                }
                cur.clear();
            }
            c => cur.push(c),
        }
    }
    let utf16 = |t: &str| String::from_utf16_lossy(&hex_u16s(t));
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i].as_str() {
            "beginbfchar" => {
                i += 1;
                while i + 1 < tokens.len() && tokens[i] != "endbfchar" {
                    if let Some(code) = hex_val(&tokens[i]) {
                        out.insert(code as u16, utf16(&tokens[i + 1]));
                    }
                    i += 2;
                }
            }
            "beginbfrange" => {
                i += 1;
                while i + 2 < tokens.len() && tokens[i] != "endbfrange" {
                    let (lo, hi) = (hex_val(&tokens[i]).unwrap_or(1), hex_val(&tokens[i + 1]).unwrap_or(0));
                    if tokens[i + 2] == "[" {
                        let mut j = i + 3;
                        let mut code = lo;
                        while j < tokens.len() && tokens[j] != "]" {
                            out.insert(code as u16, utf16(&tokens[j]));
                            code += 1;
                            j += 1;
                        }
                        i = j + 1;
                    } else {
                        let base = hex_u16s(&tokens[i + 2]);
                        if hi >= lo && hi - lo < 0x10000 {
                            for (k, code) in (lo..=hi).enumerate() {
                                let mut v = base.clone();
                                if let Some(last) = v.last_mut() {
                                    *last = last.wrapping_add(k as u16);
                                }
                                out.insert(code as u16, String::from_utf16_lossy(&v));
                            }
                        }
                        i += 3;
                    }
                }
            }
            _ => i += 1,
        }
    }
    out
}

/// Glyph names commonly used in /Differences arrays.
fn glyph_name(n: &str) -> Option<char> {
    if let Some(h) = n.strip_prefix("uni").filter(|h| h.len() == 4) {
        return u32::from_str_radix(h, 16).ok().and_then(char::from_u32);
    }
    if let Some(h) = n.strip_prefix('u').filter(|h| (4..=6).contains(&h.len()) && h.chars().all(|c| c.is_ascii_hexdigit())) {
        return u32::from_str_radix(h, 16).ok().and_then(char::from_u32);
    }
    if n.len() == 1 && n.chars().all(|c| c.is_ascii_alphabetic()) {
        return n.chars().next();
    }
    const DIGITS: [&str; 10] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
    if let Some(d) = DIGITS.iter().position(|d| *d == n) {
        return char::from_digit(d as u32, 10);
    }
    let t: &[(&str, char)] = &[
        ("space", ' '),
        ("exclam", '!'),
        ("quotedbl", '"'),
        ("numbersign", '#'),
        ("dollar", '$'),
        ("percent", '%'),
        ("ampersand", '&'),
        ("quotesingle", '\''),
        ("quoteright", '’'),
        ("quoteleft", '‘'),
        ("parenleft", '('),
        ("parenright", ')'),
        ("asterisk", '*'),
        ("plus", '+'),
        ("comma", ','),
        ("hyphen", '-'),
        ("period", '.'),
        ("slash", '/'),
        ("colon", ':'),
        ("semicolon", ';'),
        ("less", '<'),
        ("equal", '='),
        ("greater", '>'),
        ("question", '?'),
        ("at", '@'),
        ("bracketleft", '['),
        ("backslash", '\\'),
        ("bracketright", ']'),
        ("asciicircum", '^'),
        ("underscore", '_'),
        ("grave", '`'),
        ("braceleft", '{'),
        ("bar", '|'),
        ("braceright", '}'),
        ("asciitilde", '~'),
        ("bullet", '•'),
        ("endash", '–'),
        ("emdash", '—'),
        ("quotedblleft", '“'),
        ("quotedblright", '”'),
        ("ellipsis", '…'),
        ("Euro", '€'),
        ("copyright", '©'),
        ("registered", '®'),
        ("trademark", '™'),
        ("degree", '°'),
        ("section", '§'),
        ("paragraph", '¶'),
        ("germandbls", 'ß'),
        ("eacute", 'é'),
        ("egrave", 'è'),
        ("ecircumflex", 'ê'),
        ("edieresis", 'ë'),
        ("aacute", 'á'),
        ("agrave", 'à'),
        ("acircumflex", 'â'),
        ("adieresis", 'ä'),
        ("aring", 'å'),
        ("ccedilla", 'ç'),
        ("iacute", 'í'),
        ("icircumflex", 'î'),
        ("idieresis", 'ï'),
        ("ntilde", 'ñ'),
        ("oacute", 'ó'),
        ("ocircumflex", 'ô'),
        ("odieresis", 'ö'),
        ("oslash", 'ø'),
        ("uacute", 'ú'),
        ("ugrave", 'ù'),
        ("ucircumflex", 'û'),
        ("udieresis", 'ü'),
        ("Eacute", 'É'),
        ("Adieresis", 'Ä'),
        ("Odieresis", 'Ö'),
        ("Udieresis", 'Ü'),
        ("fi", 'ﬁ'),
        ("fl", 'ﬂ'),
    ];
    t.iter().find(|(k, _)| *k == n).map(|(_, c)| *c)
}

fn standard_char(code: u8) -> Option<char> {
    match code {
        0x27 => Some('’'),
        0x60 => Some('‘'),
        0x20..=0x7E => Some(code as char),
        _ => None,
    }
}

fn font_info(doc: &Document, font: &Dictionary) -> FontInfo {
    let subtype = font.get(b"Subtype").ok().and_then(|s| s.as_name().ok()).unwrap_or(b"").to_vec();
    let to_unicode = font
        .get(b"ToUnicode")
        .ok()
        .and_then(|t| resolve(doc, t).as_stream().ok())
        .map(|s| parse_tounicode(&s.decompressed_content().unwrap_or_else(|_| s.content.clone())));
    let mut info = FontInfo {
        kind: FontKind::Simple,
        to_uni: HashMap::new(),
        widths: HashMap::new(),
        default_width: 500.0,
        ascent: 0.8,
        descent: -0.2,
        embedded: false,
        unsupported: None,
    };
    let descriptor = |f: &Dictionary| f.get(b"FontDescriptor").ok().and_then(|d| resolve(doc, d).as_dict().ok()).cloned();
    let apply_descriptor = |fd: Option<Dictionary>, info: &mut FontInfo| {
        if let Some(fd) = fd {
            info.embedded = fd.has(b"FontFile") || fd.has(b"FontFile2") || fd.has(b"FontFile3");
            if let Some(a) = fd.get(b"Ascent").ok().and_then(num).filter(|a| *a > 0.0) {
                info.ascent = a / 1000.0;
            }
            if let Some(d) = fd.get(b"Descent").ok().and_then(num).filter(|d| *d < 0.0) {
                info.descent = d / 1000.0;
            }
        }
    };
    if subtype == b"Type3" {
        info.unsupported = Some("type3Font");
        return info;
    }
    if subtype == b"Type0" {
        info.kind = FontKind::Cid;
        let enc = font.get(b"Encoding").ok().and_then(|e| resolve(doc, e).as_name().ok()).unwrap_or(b"");
        if enc != b"Identity-H" {
            info.unsupported = Some("unsupportedEncoding");
        }
        let desc = font
            .get(b"DescendantFonts")
            .ok()
            .and_then(|d| resolve(doc, d).as_array().ok())
            .and_then(|a| a.first())
            .and_then(|d| resolve(doc, d).as_dict().ok())
            .cloned()
            .unwrap_or_default();
        apply_descriptor(descriptor(&desc), &mut info);
        info.default_width = desc.get(b"DW").ok().and_then(num).unwrap_or(1000.0);
        if let Some(w) = desc.get(b"W").ok().and_then(|w| resolve(doc, w).as_array().ok()) {
            let mut i = 0;
            while i < w.len() {
                let Some(c1) = num(resolve(doc, &w[i])) else { break };
                match w.get(i + 1).map(|o| resolve(doc, o)) {
                    Some(Object::Array(ws)) => {
                        for (k, v) in ws.iter().enumerate() {
                            if let Some(v) = num(resolve(doc, v)) {
                                info.widths.insert(c1 as u16 + k as u16, v);
                            }
                        }
                        i += 2;
                    }
                    Some(o) => {
                        let c2 = num(o).unwrap_or(c1);
                        let v = w.get(i + 2).and_then(|v| num(resolve(doc, v))).unwrap_or(info.default_width);
                        for c in c1 as u32..=(c2 as u32).min(c1 as u32 + 65535) {
                            info.widths.insert(c as u16, v);
                        }
                        i += 3;
                    }
                    None => break,
                }
            }
        }
        match to_unicode {
            Some(m) if !m.is_empty() => info.to_uni = m,
            _ => info.unsupported = info.unsupported.or(Some("noUnicodeMap")),
        }
        return info;
    }
    // Simple fonts.
    apply_descriptor(descriptor(font), &mut info);
    let enc = font.get(b"Encoding").ok().map(|e| resolve(doc, e).clone());
    let (base, differences) = match &enc {
        Some(Object::Name(n)) => (n.clone(), None),
        Some(Object::Dictionary(d)) => (
            d.get(b"BaseEncoding").ok().and_then(|b| b.as_name().ok()).map(|b| b.to_vec()).unwrap_or_else(|| b"StandardEncoding".to_vec()),
            d.get(b"Differences").ok().and_then(|x| resolve(doc, x).as_array().ok()).cloned(),
        ),
        _ => (b"StandardEncoding".to_vec(), None),
    };
    for code in 0u16..=255 {
        let c = match base.as_slice() {
            b"WinAnsiEncoding" => winansi(code as u8),
            b"MacRomanEncoding" => (code < 0x80).then(|| standard_char(code as u8)).flatten().map(|c| {
                if code == 0x27 {
                    '\''
                } else if code == 0x60 {
                    '`'
                } else {
                    c
                }
            }),
            _ => standard_char(code as u8),
        };
        if let Some(c) = c {
            info.to_uni.insert(code, c.to_string());
        }
    }
    if let Some(diff) = differences {
        let mut code = 0u16;
        for d in diff {
            match d {
                Object::Integer(i) => code = i as u16,
                Object::Name(n) => {
                    match glyph_name(&String::from_utf8_lossy(&n)) {
                        Some(c) => {
                            info.to_uni.insert(code, c.to_string());
                        }
                        None => {
                            info.to_uni.remove(&code);
                        }
                    }
                    code = code.wrapping_add(1);
                }
                _ => {}
            }
        }
    }
    if let Some(m) = to_unicode {
        for (k, v) in m {
            info.to_uni.insert(k, v);
        }
    }
    let first = font.get(b"FirstChar").ok().and_then(num).unwrap_or(0.0) as u16;
    match font.get(b"Widths").ok().and_then(|w| resolve(doc, w).as_array().ok()) {
        Some(ws) => {
            for (k, w) in ws.iter().enumerate() {
                if let Some(v) = num(resolve(doc, w)) {
                    info.widths.insert(first + k as u16, v);
                }
            }
        }
        None => {
            // Standard 14 font without /Widths: metrics from the metric-compatible
            // Windows font (Arial = Helvetica, Times New Roman = Times, Courier New = Courier).
            let base_font = font
                .get(b"BaseFont")
                .ok()
                .and_then(|b| b.as_name().ok())
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default();
            let family = base_font.split([',', '-']).next().unwrap_or("").to_string();
            if let (Some(files), Some(dir)) = (family_files(&family), fonts_dir()) {
                if let Ok(data) = std::fs::read(dir.join(format!("{}.ttf", files[style_index(&base_font)]))) {
                    if let Ok(face) = rustybuzz::ttf_parser::Face::parse(&data, 0) {
                        let k = 1000.0 / face.units_per_em() as f32;
                        for (code, s) in &info.to_uni {
                            if let Some(g) = s.chars().next().and_then(|c| face.glyph_index(c)) {
                                info.widths.insert(*code, face.glyph_hor_advance(g).unwrap_or(0) as f32 * k);
                            }
                        }
                    }
                }
            }
        }
    }
    info
}

// ───────────── interpretation

#[derive(Debug, Clone, Copy)]
struct M([f32; 6]);

impl M {
    const I: M = M([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    fn mul(&self, o: &M) -> M {
        let (a, b) = (self.0, o.0);
        M([
            a[0] * b[0] + a[1] * b[2],
            a[0] * b[1] + a[1] * b[3],
            a[2] * b[0] + a[3] * b[2],
            a[2] * b[1] + a[3] * b[3],
            a[4] * b[0] + a[5] * b[2] + b[4],
            a[4] * b[1] + a[5] * b[3] + b[5],
        ])
    }
    fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        let m = self.0;
        (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
    }
    fn translate(tx: f32, ty: f32) -> M {
        M([1.0, 0.0, 0.0, 1.0, tx, ty])
    }
}

#[derive(Debug, Clone)]
struct GState {
    ctm: M,
    font: Option<Vec<u8>>,
    size: f32,
    tc: f32,
    tw: f32,
    th: f32,
    tl: f32,
    ts: f32,
    tr: i64,
}

/// One text-showing operator.
#[derive(Debug, Clone)]
struct Show {
    op: usize,
    font: Vec<u8>,
    size: f32,
    text: String,
    codes: Vec<u16>,
    /// Baseline start and end in user space, and the text-space→user transform.
    start: (f32, f32),
    end: (f32, f32),
    width: f32,
    trm: M,
    bt: usize,
    invisible: bool,
    tc: f32,
    tw: f32,
    th: f32,
    ts: f32,
    /// Open marked-content sequences (start op indices), innermost last.
    mc: Vec<usize>,
    /// Inside a /ReversedChars sequence: content order is the reverse of reading order.
    reversed: bool,
}

/// A marked-content sequence relevant to text: /ActualText spans and /ReversedChars.
#[derive(Debug, Clone)]
struct McSpan {
    end: usize,
    actual: Option<String>,
    reversed: bool,
}

fn show_bytes(op: &Operation) -> Vec<(Vec<u8>, Option<f32>)> {
    // (string bytes, preceding TJ adjustment)
    match op.operator.as_str() {
        "Tj" | "'" => op.operands.last().and_then(|o| o.as_str().ok()).map(|s| vec![(s.to_vec(), None)]).unwrap_or_default(),
        "\"" => op.operands.get(2).and_then(|o| o.as_str().ok()).map(|s| vec![(s.to_vec(), None)]).unwrap_or_default(),
        "TJ" => {
            let mut v = Vec::new();
            let mut adj = None;
            if let Some(Ok(arr)) = op.operands.first().map(|a| a.as_array()) {
                for e in arr {
                    match e {
                        Object::String(s, _) => {
                            v.push((s.clone(), adj.take()));
                        }
                        o => adj = Some(adj.unwrap_or(0.0) + num(o).unwrap_or(0.0)),
                    }
                }
                if let Some(a) = adj {
                    v.push((Vec::new(), Some(a)));
                }
            }
            v
        }
        _ => vec![],
    }
}

struct PageScan {
    ops: Vec<Operation>,
    shows: Vec<Show>,
    /// Marked-content start op index → span.
    spans: HashMap<usize, McSpan>,
    fonts: BTreeMap<Vec<u8>, (Option<ObjectId>, FontInfo)>,
    parse_ok: bool,
}

fn page_fonts(doc: &Document, page_id: ObjectId) -> BTreeMap<Vec<u8>, (Option<ObjectId>, FontInfo)> {
    let mut out = BTreeMap::new();
    let mut node = Some(page_id);
    let mut depth = 0;
    while let Some(id) = node {
        let Ok(d) = doc.get_dictionary(id) else { break };
        if let Ok(res) = d.get(b"Resources") {
            if let Some(fonts) =
                resolve(doc, res).as_dict().ok().and_then(|r| r.get(b"Font").ok()).and_then(|f| resolve(doc, f).as_dict().ok())
            {
                for (name, f) in fonts.iter() {
                    let fid = match f {
                        Object::Reference(r) => Some(*r),
                        _ => None,
                    };
                    if let Ok(fd) = resolve(doc, f).as_dict() {
                        out.entry(name.clone()).or_insert_with(|| (fid, font_info(doc, fd)));
                    }
                }
                break;
            }
        }
        node = d.get(b"Parent").ok().and_then(|p| p.as_reference().ok());
        depth += 1;
        if depth > 32 {
            break;
        }
    }
    out
}

fn scan_page(doc: &Document, page_id: ObjectId) -> PageScan {
    let fonts = page_fonts(doc, page_id);
    let data = doc.get_page_content_with_limit(page_id, 64 * 1024 * 1024).unwrap_or_default();
    let ops = match Content::decode_strict(&data) {
        Ok(c) => c.operations,
        Err(_) => return PageScan { ops: vec![], shows: vec![], spans: HashMap::new(), fonts, parse_ok: false },
    };
    // Lossless round trip is required before anything may be rewritten.
    let parse_ok = Content { operations: ops.clone() }
        .encode()
        .ok()
        .and_then(|b| Content::decode_strict(&b).ok())
        .map(|c| c.operations.len() == ops.len())
        .unwrap_or(false);
    let mut stack: Vec<GState> = Vec::new();
    let mut g = GState { ctm: M::I, font: None, size: 0.0, tc: 0.0, tw: 0.0, th: 1.0, tl: 0.0, ts: 0.0, tr: 0 };
    let (mut tm, mut tlm) = (M::I, M::I);
    let mut bt = 0usize;
    let mut shows = Vec::new();
    let mut spans: HashMap<usize, McSpan> = HashMap::new();
    let mut mc_stack: Vec<usize> = Vec::new();
    let f = |ops: &[Object], i: usize| ops.get(i).and_then(num).unwrap_or(0.0);
    for (k, op) in ops.iter().enumerate() {
        let o = &op.operands;
        match op.operator.as_str() {
            "BMC" | "BDC" => {
                let tag = o.first().and_then(|t| t.as_name().ok()).unwrap_or(b"");
                let actual = o
                    .get(1)
                    .and_then(|p| p.as_dict().ok())
                    .and_then(|d| d.get(b"ActualText").ok())
                    .and_then(|a| a.as_str().ok())
                    .map(crate::ops::info::decode_pdf_string);
                spans.insert(k, McSpan { end: usize::MAX, actual, reversed: tag == b"ReversedChars" });
                mc_stack.push(k);
            }
            "EMC" => {
                if let Some(start) = mc_stack.pop() {
                    if let Some(sp) = spans.get_mut(&start) {
                        sp.end = k;
                    }
                }
            }
            "q" => stack.push(g.clone()),
            "Q" => {
                if let Some(s) = stack.pop() {
                    g = s;
                }
            }
            "cm" => g.ctm = M([f(o, 0), f(o, 1), f(o, 2), f(o, 3), f(o, 4), f(o, 5)]).mul(&g.ctm),
            "BT" => {
                tm = M::I;
                tlm = M::I;
                bt += 1;
            }
            "Tf" => {
                g.font = o.first().and_then(|n| n.as_name().ok()).map(|n| n.to_vec());
                g.size = f(o, 1);
            }
            "Tc" => g.tc = f(o, 0),
            "Tw" => g.tw = f(o, 0),
            "Tz" => g.th = f(o, 0) / 100.0,
            "TL" => g.tl = f(o, 0),
            "Ts" => g.ts = f(o, 0),
            "Tr" => g.tr = o.first().and_then(|v| v.as_i64().ok()).unwrap_or(0),
            "Td" => {
                tlm = M::translate(f(o, 0), f(o, 1)).mul(&tlm);
                tm = tlm;
            }
            "TD" => {
                g.tl = -f(o, 1);
                tlm = M::translate(f(o, 0), f(o, 1)).mul(&tlm);
                tm = tlm;
            }
            "Tm" => {
                tlm = M([f(o, 0), f(o, 1), f(o, 2), f(o, 3), f(o, 4), f(o, 5)]);
                tm = tlm;
            }
            "T*" => {
                tlm = M::translate(0.0, -g.tl).mul(&tlm);
                tm = tlm;
            }
            "Tj" | "TJ" | "'" | "\"" => {
                if op.operator == "'" || op.operator == "\"" {
                    if op.operator == "\"" {
                        g.tw = f(o, 0);
                        g.tc = f(o, 1);
                    }
                    tlm = M::translate(0.0, -g.tl).mul(&tlm);
                    tm = tlm;
                }
                let Some(fname) = g.font.clone() else { continue };
                let Some((_, info)) = fonts.get(&fname) else { continue };
                let trm = M([g.size * g.th, 0.0, 0.0, g.size, 0.0, g.ts]).mul(&tm).mul(&g.ctm);
                let start = trm.apply(0.0, 0.0);
                let mut adv = 0.0f32; // text space units
                let mut text = String::new();
                let mut codes = Vec::new();
                for (bytes, adj) in show_bytes(op) {
                    if let Some(a) = adj {
                        let dx = -a / 1000.0 * g.size * g.th;
                        // A large negative adjustment acts as a word space in many producers.
                        if a < -200.0 && !text.ends_with(' ') && !text.is_empty() {
                            text.push(' ');
                        }
                        adv += dx;
                    }
                    for c in info.codes(&bytes) {
                        let w = info.width(c) / 1000.0;
                        let word = matches!(info.kind, FontKind::Simple) && c == 32;
                        adv += (w * g.size + g.tc + if word { g.tw } else { 0.0 }) * g.th;
                        codes.push(c);
                    }
                    text.push_str(&info.decode(&bytes));
                }
                tm = M::translate(adv, 0.0).mul(&tm);
                let end_trm = M([g.size * g.th, 0.0, 0.0, g.size, 0.0, g.ts]).mul(&tm).mul(&g.ctm);
                shows.push(Show {
                    op: k,
                    font: fname,
                    size: g.size,
                    text,
                    codes,
                    start,
                    end: end_trm.apply(0.0, 0.0),
                    width: adv,
                    trm,
                    bt,
                    invisible: g.tr == 3 || g.tr == 7,
                    tc: g.tc,
                    tw: g.tw,
                    th: g.th,
                    ts: g.ts,
                    reversed: mc_stack.iter().any(|m| spans.get(m).is_some_and(|s| s.reversed)),
                    mc: mc_stack.clone(),
                });
            }
            _ => {}
        }
    }
    // ActualText replaces the text of the glyphs it spans (first show op gets the text).
    let mut seen: HashSet<usize> = HashSet::new();
    for sh in shows.iter_mut() {
        if let Some(start) = sh.mc.iter().rev().copied().find(|m| spans.get(m).is_some_and(|s| s.actual.is_some())) {
            if seen.insert(start) {
                sh.text = spans[&start].actual.clone().unwrap_or_default();
            } else {
                sh.text.clear();
            }
        }
    }
    PageScan { ops, shows, spans, fonts, parse_ok }
}

// ───────────── runs

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextRun {
    pub id: String,
    pub text: String,
    /// Display-space box (points, top-left origin).
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub font: String,
    pub size: f32,
    pub editable: bool,
    /// Why the run cannot be edited (`textEdit.reason.<code>`).
    pub reason: Option<String>,
    /// Characters that can be typed while keeping the original font.
    pub original_font_chars: String,
    pub rtl: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRuns {
    pub page: u32,
    pub page_count: u32,
    pub width: f32,
    pub height: f32,
    pub runs: Vec<TextRun>,
}

struct Group {
    shows: Vec<usize>,
}

fn group_shows(shows: &[Show]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (i, s) in shows.iter().enumerate() {
        if let Some(g) = groups.last_mut() {
            let p = &shows[*g.shows.last().unwrap()];
            let same = p.bt == s.bt && p.font == s.font && (p.size - s.size).abs() < 0.01 && p.invisible == s.invisible;
            // Same baseline: compare in the run's own text space direction.
            let dir = (p.trm.0[0], p.trm.0[1]);
            let len = (dir.0 * dir.0 + dir.1 * dir.1).sqrt().max(1e-6);
            let (ux, uy) = (dir.0 / len, dir.1 / len);
            let dx = s.start.0 - p.end.0;
            let dy = s.start.1 - p.end.1;
            let along = dx * ux + dy * uy;
            let across = -dx * uy + dy * ux;
            let em = s.size.abs().max(1.0) * (s.trm.0[3].abs().max(s.trm.0[2].abs()) / s.size.abs().max(1e-6)).max(0.01);
            if same && across.abs() < 0.3 * em && along > -0.5 * em && along < 3.0 * em {
                g.shows.push(i);
                continue;
            }
        }
        groups.push(Group { shows: vec![i] });
    }
    groups
}

fn is_complex(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(unicode_bidi::bidi_class(c), unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL)
            || ('\u{0300}'..='\u{036f}').contains(&c)
            || ('\u{0900}'..='\u{0DFF}').contains(&c)
    })
}

struct Analysed {
    scan: PageScan,
    groups: Vec<Group>,
    runs: Vec<TextRun>,
}

/// Characters that may be typed per font (resource name) on this page, keeping the font.
fn usable_chars(info: &FontInfo, used: &HashSet<u16>) -> HashMap<char, u16> {
    let mut m = HashMap::new();
    for (code, s) in &info.to_uni {
        let mut it = s.chars();
        let (Some(c), None) = (it.next(), it.next()) else { continue };
        if info.embedded && !used.contains(code) {
            continue;
        }
        // Prefer the code actually used in the document.
        if !m.contains_key(&c) || used.contains(code) {
            m.insert(c, *code);
        }
    }
    m
}

fn doc_used_codes(doc: &Document) -> HashMap<ObjectId, HashSet<u16>> {
    let mut used: HashMap<ObjectId, HashSet<u16>> = HashMap::new();
    for (_, pid) in doc.get_pages() {
        let scan = scan_page(doc, pid);
        for s in &scan.shows {
            if let Some((Some(fid), _)) = scan.fonts.get(&s.font) {
                used.entry(*fid).or_default().extend(s.codes.iter().copied());
            }
        }
    }
    used
}

fn analyse_page(doc: &Document, page_id: ObjectId, used: &HashMap<ObjectId, HashSet<u16>>) -> Result<Analysed> {
    let scan = scan_page(doc, page_id);
    let geom = page_geom(doc, page_id)?;
    let groups = group_shows(&scan.shows);
    let mut runs = Vec::new();
    for (gi, g) in groups.iter().enumerate() {
        let first = &scan.shows[g.shows[0]];
        let text = {
            let mut units: Vec<String> = Vec::new();
            for (k, &si) in g.shows.iter().enumerate() {
                let s = &scan.shows[si];
                if k > 0 {
                    let p = &scan.shows[g.shows[k - 1]];
                    let gap = ((s.start.0 - p.end.0).powi(2) + (s.start.1 - p.end.1).powi(2)).sqrt();
                    let last_space = units.last().is_some_and(|u| u.ends_with(' '));
                    if gap > 0.2 * s.size.abs() && !last_space && !s.text.starts_with(' ') && !s.text.is_empty() {
                        units.push(" ".into());
                    }
                }
                if !s.text.is_empty() {
                    units.push(s.text.clone());
                }
            }
            if g.shows.iter().all(|&i| scan.shows[i].reversed) {
                units.reverse();
            }
            units.concat()
        };
        if text.trim().is_empty() {
            continue;
        }
        let (fid, info) = scan.fonts.get(&first.font).cloned().unwrap_or((None, font_info(doc, &Dictionary::new())));
        // Box: union of each show's ascent/descent quad, mapped to display space.
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for &si in &g.shows {
            let s = &scan.shows[si];
            let w = s.width / (s.size * s.th).abs().max(1e-6);
            for (tx, ty) in [(0.0, info.descent), (w, info.descent), (0.0, info.ascent), (w, info.ascent)] {
                let (ux, uy) = s.trm.apply(tx, ty);
                let (dx, dy) = geom.user_to_display(ux, uy);
                xs.push(dx);
                ys.push(dy);
            }
        }
        let x0 = xs.iter().copied().fold(f32::MAX, f32::min);
        let x1 = xs.iter().copied().fold(f32::MIN, f32::max);
        let y0 = ys.iter().copied().fold(f32::MAX, f32::min);
        let y1 = ys.iter().copied().fold(f32::MIN, f32::max);
        let reason = if !scan.parse_ok {
            Some("contentParse")
        } else if first.invisible {
            Some("invisibleText")
        } else if text.contains('\u{fffd}') {
            Some(info.unsupported.unwrap_or("noUnicodeMap"))
        } else {
            None
        };
        let empty = HashSet::new();
        let usable =
            if info.unsupported.is_none() { usable_chars(&info, fid.and_then(|f| used.get(&f)).unwrap_or(&empty)) } else { HashMap::new() };
        let mut chars: Vec<char> = usable.keys().copied().collect();
        chars.sort_unstable();
        let font_name = fid
            .and_then(|f| doc.get_dictionary(f).ok())
            .and_then(|d| d.get(b"BaseFont").ok())
            .and_then(|b| b.as_name().ok())
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_else(|| String::from_utf8_lossy(&first.font).into_owned());
        let size_user = {
            let (ax, ay) = first.trm.apply(0.0, 0.0);
            let (bx, by) = first.trm.apply(0.0, 1.0);
            ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt()
        };
        runs.push(TextRun {
            id: format!("r{gi}"),
            rtl: is_complex(&text)
                && text.chars().any(|c| matches!(unicode_bidi::bidi_class(c), unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL)),
            text,
            x: x0,
            y: y0,
            width: (x1 - x0).max(1.0),
            height: (y1 - y0).max(1.0),
            font: font_name.split_once('+').map(|(_, b)| b.to_string()).unwrap_or(font_name),
            size: (size_user * 10.0).round() / 10.0,
            editable: reason.is_none(),
            reason: reason.map(String::from),
            original_font_chars: chars.into_iter().collect(),
        });
    }
    Ok(Analysed { scan, groups, runs })
}

/// List the text runs of one page (1-based).
pub fn list_runs(path: &Path, password: Option<&Secret>, page: u32) -> Result<PageRuns> {
    let doc = overlay::load_for_edit(path, password)?;
    let pages = doc.get_pages();
    let pid = *pages.get(&page).ok_or_else(|| EngineError::InvalidPageRange(format!("page {page} does not exist")))?;
    let used = doc_used_codes(&doc);
    let a = analyse_page(&doc, pid, &used)?;
    let (w, h) = page_geom(&doc, pid)?.display_size();
    Ok(PageRuns { page, page_count: pages.len() as u32, width: w, height: h, runs: a.runs })
}

// ───────────── editing

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextEdit {
    pub page: u32,
    pub run: String,
    /// The original text as shown to the user (detects stale edits).
    pub original: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditReport {
    pub edited: usize,
    /// Run ids (page:id) drawn with a replacement font.
    pub replacement_font: Vec<String>,
}

fn pdf_string(bytes: Vec<u8>) -> Object {
    Object::String(bytes, StringFormat::Hexadecimal)
}

fn unused_resource_name(doc: &Document, page_id: ObjectId, base: &str) -> String {
    let existing: HashSet<Vec<u8>> = page_fonts(doc, page_id).keys().cloned().collect();
    (0..).map(|i| format!("{base}{i}")).find(|n| !existing.contains(n.as_bytes())).unwrap_or_default()
}

pub fn apply_edits(input: &Path, password: Option<&Secret>, edits: &[TextEdit], out: &Path) -> Result<(OpOutput, EditReport)> {
    if edits.is_empty() {
        return Err(EngineError::InvalidInput("no text was changed".into()));
    }
    for e in edits {
        if e.text.chars().count() > 2000 || e.text.contains(['\n', '\r']) {
            return Err(EngineError::InvalidInput("replacement text must be a single line of at most 2000 characters".into()));
        }
    }
    let mut doc = overlay::load_for_edit(input, password)?;
    let pages = doc.get_pages();
    let used = doc_used_codes(&doc);
    let before_text = crate::pdfium::extract_texts(input, password).unwrap_or_default();
    let mut by_page: BTreeMap<u32, Vec<&TextEdit>> = BTreeMap::new();
    for e in edits {
        by_page.entry(e.page).or_default().push(e);
    }
    let mut report = EditReport::default();
    let mut warnings = Vec::new();
    let mut embedder = FontEmbedder::new();
    let mut font_pages: Vec<(ObjectId, String)> = Vec::new();
    let mut rewritten: Vec<(ObjectId, Vec<Operation>)> = Vec::new();
    let mut checks: Vec<(u32, String, String)> = Vec::new();
    for (pno, list) in &by_page {
        let pid = *pages.get(pno).ok_or_else(|| EngineError::InvalidPageRange(format!("page {pno} does not exist")))?;
        let a = analyse_page(&doc, pid, &used)?;
        let mut ops = a.scan.ops.clone();
        // Replacement-font resource name for this page (unique against existing fonts).
        let repl_prefix = unused_resource_name(&doc, pid, "PSE");
        let mut page_uses_repl = false;
        // (op index → replacement operations), applied back to front afterwards.
        let mut replace: BTreeMap<usize, Vec<Operation>> = BTreeMap::new();
        for e in list {
            let gi: usize =
                e.run.strip_prefix('r').and_then(|n| n.parse().ok()).ok_or_else(|| EngineError::InvalidInput("unknown text run".into()))?;
            let run = a.runs.iter().find(|r| r.id == e.run).ok_or_else(|| EngineError::InvalidInput("unknown text run".into()))?;
            if run.text != e.original {
                return Err(EngineError::InvalidInput("the document changed since the text was read; reload it".into()));
            }
            if !run.editable {
                return Err(EngineError::InvalidInput(format!("the text \"{}\" on page {pno} cannot be edited", run.text)));
            }
            let g = &a.groups[gi];
            let first = &a.scan.shows[g.shows[0]];
            let (_, info) = a.scan.fonts.get(&first.font).cloned().ok_or_else(|| EngineError::Internal("font missing".into()))?;
            let fid = a.scan.fonts.get(&first.font).and_then(|f| f.0);
            let empty = HashSet::new();
            let usable = if info.unsupported.is_none() {
                usable_chars(&info, fid.and_then(|f| used.get(&f)).unwrap_or(&empty))
            } else {
                HashMap::new()
            };
            let keep_font = !is_complex(&e.text) && !is_complex(&run.text) && e.text.chars().all(|c| usable.contains_key(&c));
            let first_op = &ops[first.op];
            let mut new_ops: Vec<Operation> = Vec::new();
            // Preserve the line-advance semantics of ' and " before drawing.
            match first_op.operator.as_str() {
                "'" => new_ops.push(Operation::new("T*", vec![])),
                "\"" => {
                    new_ops.push(Operation::new("Tw", vec![first_op.operands[0].clone()]));
                    new_ops.push(Operation::new("Tc", vec![first_op.operands[1].clone()]));
                    new_ops.push(Operation::new("T*", vec![]));
                }
                _ => {}
            }
            let new_width: f32;
            if keep_font {
                let mut bytes = Vec::new();
                let mut w = 0.0;
                for c in e.text.chars() {
                    let code = usable[&c];
                    match info.kind {
                        FontKind::Simple => bytes.push(code as u8),
                        FontKind::Cid => bytes.extend(code.to_be_bytes()),
                    }
                    w += info.width(code) / 1000.0 * first.size + first.tc;
                }
                new_width = w * first.th;
                new_ops.push(Operation::new("Tj", vec![pdf_string(bytes)]));
            } else {
                let shaped = text_layout::shape_line(&e.text);
                embedder.record(&shaped);
                page_uses_repl = true;
                let body = text_layout::glyph_show_ops(&shaped, first.size).replace("/PSF", &format!("/{repl_prefix}F"));
                // Right-to-left text keeps its end (right) edge: move the pen first.
                let old_w: f32 = g.shows.iter().map(|&i| a.scan.shows[i].width).sum();
                let shift = old_w - shaped.width * first.size;
                let pre = if run.rtl && shift.abs() > 0.01 && first.size.abs() > 0.0 {
                    format!("[{}] TJ\n", fmt(-shift * 1000.0 / first.size))
                } else {
                    String::new()
                };
                let wrapped = format!(
                    "0 Tc 0 Tw 100 Tz\n{pre}{body}/{} {} Tf {} Tc {} Tw {} Tz {} Ts\n",
                    String::from_utf8_lossy(&first.font),
                    fmt(first.size),
                    fmt(first.tc),
                    fmt(first.tw),
                    fmt(first.th * 100.0),
                    fmt(first.ts)
                );
                let parsed =
                    Content::decode_strict(wrapped.as_bytes()).map_err(|e| EngineError::Internal(format!("replacement text: {e}")))?;
                new_ops.extend(parsed.operations);
                new_width = shaped.width * first.size;
                report.replacement_font.push(format!("{pno}:{}", e.run));
            }
            let old_width: f32 = g.shows.iter().map(|&i| a.scan.shows[i].width).sum();
            if new_width > old_width * 1.25 + first.size {
                warnings.push(format!("the new text on page {pno} is longer than the original and may overlap nearby content"));
            }
            replace.insert(first.op, new_ops);
            // Remaining operators of the run draw nothing (their positioning is kept).
            for &si in &g.shows[1..] {
                let s = &a.scan.shows[si];
                let o = &ops[s.op];
                let mut rep = Vec::new();
                match o.operator.as_str() {
                    "'" => rep.push(Operation::new("T*", vec![])),
                    "\"" => {
                        rep.push(Operation::new("Tw", vec![o.operands[0].clone()]));
                        rep.push(Operation::new("Tc", vec![o.operands[1].clone()]));
                        rep.push(Operation::new("T*", vec![]));
                    }
                    _ => {}
                }
                replace.insert(s.op, rep);
            }
            // Marked content describing the old glyphs (/ActualText, /ReversedChars) would
            // be applied to the new text by readers: remove wrappers that only cover this run.
            let run_ops: HashSet<usize> = g.shows.iter().map(|&i| a.scan.shows[i].op).collect();
            let all_show_ops: Vec<usize> = a.scan.shows.iter().map(|s| s.op).collect();
            let candidates: HashSet<usize> = g.shows.iter().flat_map(|&i| a.scan.shows[i].mc.clone()).collect();
            for start in candidates {
                let Some(sp) = a.scan.spans.get(&start) else { continue };
                if sp.end == usize::MAX || !(sp.actual.is_some() || sp.reversed) {
                    continue;
                }
                let inside_only_run = all_show_ops.iter().filter(|&&o| o > start && o < sp.end).all(|o| run_ops.contains(o));
                if inside_only_run {
                    replace.entry(start).or_default();
                    replace.entry(sp.end).or_default();
                }
            }
            checks.push((*pno, run.text.clone(), e.text.clone()));
            report.edited += 1;
        }
        for (idx, rep) in replace.into_iter().rev() {
            ops.splice(idx..=idx, rep);
        }
        rewritten.push((pid, ops));
        if page_uses_repl {
            font_pages.push((pid, format!("{repl_prefix}F")));
        }
    }
    // Embed replacement fonts once and register them on the pages that use them.
    let embedded = embedder.embed(&mut doc)?;
    for (pid, prefix) in &font_pages {
        overlay::own_resources(&mut doc, *pid)?;
        for (name, id) in &embedded {
            let suffix = name.trim_start_matches("PSF");
            overlay::add_resource(&mut doc, *pid, b"Font", &format!("{prefix}{suffix}"), *id)?;
        }
    }
    for (pid, ops) in rewritten {
        let bytes = Content { operations: ops }.encode().map_err(|e| EngineError::failed("lopdf", e))?;
        let mut stream = lopdf::Stream::new(lopdf::dictionary! {}, bytes);
        let _ = stream.compress();
        let sid = doc.add_object(stream);
        doc.get_dictionary_mut(pid)?.set("Contents", sid);
    }
    let pages_n = doc.get_pages().len() as u32;
    // Drop the replaced content streams (and anything else unreferenced) so the old
    // text does not survive as an orphaned object in the file.
    doc.prune_objects();
    overlay::save(&mut doc, out)?;

    // Independent check with PDFium: the new text is extracted and the old text is gone.
    let after = crate::pdfium::extract_texts(out, None)?;
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    for (pno, old, new) in &checks {
        let idx = (*pno - 1) as usize;
        let page_after = norm(after.get(idx).map(String::as_str).unwrap_or(""));
        let page_before = norm(before_text.get(idx).map(String::as_str).unwrap_or(""));
        let new_n = norm(new);
        let reversed: String = new_n.chars().rev().collect();
        let compact = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        // Complex scripts: readers order marks/clusters differently, so require every new
        // character to be extracted (multiset), not one exact order.
        let chars_present = || {
            let mut pool: Vec<char> = page_after.chars().filter(|c| !c.is_whitespace()).collect();
            new_n.chars().filter(|c| !c.is_whitespace()).all(|c| pool.iter().position(|p| *p == c).map(|i| pool.swap_remove(i)).is_some())
        };
        let found = new_n.is_empty()
            || page_after.contains(&new_n)
            || page_after.contains(&reversed)
            || compact(&page_after).contains(&compact(&new_n))
            || (is_complex(&new_n) && chars_present());
        if !found {
            return Err(EngineError::OutputInvalid(format!("the new text could not be read back from page {pno}")));
        }
        let old_n = norm(old);
        let before_n = page_before.matches(&old_n).count();
        if old_n.chars().count() >= 3 && !new_n.contains(&old_n) && before_n > 0 && page_after.matches(&old_n).count() >= before_n {
            return Err(EngineError::OutputInvalid(format!("the old text is still present on page {pno}")));
        }
    }
    if !report.replacement_font.is_empty() {
        warnings.push("some text uses PDF Studio's Noto font because the original font does not contain the new characters".into());
    }
    if password.is_some() {
        warnings.push("the result is not password protected; use Protect PDF to encrypt it again".into());
    }
    Ok((OpOutput::single(out, warnings, pages_n), report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tounicode_ranges_and_chars() {
        let cmap = b"2 beginbfchar\n<0003> <0020>\n<0011> <0041>\nendbfchar\n1 beginbfrange\n<0020> <0022> <0061>\nendbfrange\n1 beginbfrange\n<0030> <0031> [<0645> <FB01>]\nendbfrange";
        let m = parse_tounicode(cmap);
        assert_eq!(m[&3], " ");
        assert_eq!(m[&0x11], "A");
        assert_eq!(m[&0x22], "c");
        assert_eq!(m[&0x30], "م");
        assert_eq!(m[&0x31], "ﬁ");
    }

    #[test]
    fn glyph_names() {
        assert_eq!(glyph_name("uni0645"), Some('م'));
        assert_eq!(glyph_name("eacute"), Some('é'));
        assert_eq!(glyph_name("seven"), Some('7'));
        assert_eq!(glyph_name("Q"), Some('Q'));
        assert_eq!(glyph_name("nonsense"), None);
    }
}
