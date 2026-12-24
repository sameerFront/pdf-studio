//! Text shaping and PDF font embedding for generated text (text-to-PDF, watermarks,
//! page numbers, headers/footers, typed signatures, editor text).
//!
//! * Bidirectional reordering: `unicode-bidi` (UAX #9) per line.
//! * Shaping: `rustybuzz` (HarfBuzz port) — Arabic joining forms, ligatures and marks.
//! * Fonts: bundled Noto Sans (Latin/Greek/Cyrillic) and Noto Sans Arabic (SIL OFL 1.1),
//!   chosen per character; embedded as Type0/CIDFontType2 with Identity-H encoding and a
//!   ToUnicode CMap so that generated text remains searchable and extractable.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use lopdf::{dictionary, Document, Object, ObjectId, Stream};
use rustybuzz::{Direction, Face, UnicodeBuffer};
use unicode_bidi::BidiInfo;

use crate::error::{EngineError, Result};

static LATIN: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
static ARABIC: &[u8] = include_bytes!("../assets/fonts/NotoSansArabic-Regular.ttf");

pub const FONT_COUNT: usize = 2;
const FONT_NAMES: [&str; FONT_COUNT] = ["NotoSans-Regular", "NotoSansArabic-Regular"];

const SUBSET_TAGS: [&str; FONT_COUNT] = ["PDFSTL", "PDFSTA"];

fn faces() -> &'static [Face<'static>; FONT_COUNT] {
    static F: OnceLock<[Face<'static>; FONT_COUNT]> = OnceLock::new();
    F.get_or_init(|| [Face::from_slice(LATIN, 0).expect("bundled latin font"), Face::from_slice(ARABIC, 0).expect("bundled arabic font")])
}

fn font_data(i: usize) -> &'static [u8] {
    if i == 0 {
        LATIN
    } else {
        ARABIC
    }
}

pub fn is_arabic(c: char) -> bool {
    matches!(c as u32, 0x0600..=0x06FF | 0x0750..=0x077F | 0x0870..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
}

fn pick_font(c: char, prev: Option<usize>) -> usize {
    let f = faces();
    if is_arabic(c) {
        return 1;
    }
    // Neutral characters (spaces, punctuation) stay with the previous font when it has
    // a glyph, so shaping runs are not fragmented.
    if let Some(p) = prev {
        if !c.is_alphanumeric() && f[p].glyph_index(c).is_some() {
            return p;
        }
    }
    if f[0].glyph_index(c).is_some() {
        0
    } else if f[1].glyph_index(c).is_some() {
        1
    } else {
        0
    }
}

#[derive(Debug, Clone)]
pub struct Glyph {
    pub font: usize,
    pub gid: u16,
    /// Advance in em units (1.0 = font size).
    pub advance: f32,
    pub x_offset: f32,
    pub y_offset: f32,
    /// The font's own (hmtx) advance in em units: what a PDF reader advances by.
    pub font_advance: f32,
    /// Source text for the cluster this glyph starts (empty for continuation glyphs).
    pub text: String,
    /// Identifies the shaping cluster (glyphs of one cluster are contiguous).
    pub cluster: u64,
}

/// One shaped line in visual (left-to-right drawing) order.
#[derive(Debug, Clone, Default)]
pub struct ShapedLine {
    pub glyphs: Vec<Glyph>,
    /// Width in em units.
    pub width: f32,
    pub rtl: bool,
}

/// Paragraph direction from the first strong character (UAX #9 P2/P3).
pub fn is_rtl_text(text: &str) -> bool {
    let info = BidiInfo::new(text, None);
    info.paragraphs.first().map(|p| p.level.is_rtl()).unwrap_or(false)
}

fn shape_segment(text: &str, font: usize, rtl: bool, out: &mut Vec<Glyph>) {
    let face = &faces()[font];
    let upem = face.units_per_em() as f32;
    let mut buf = UnicodeBuffer::new();
    buf.push_str(text);
    buf.set_direction(if rtl { Direction::RightToLeft } else { Direction::LeftToRight });
    let gb = rustybuzz::shape(face, &[], buf);
    let infos = gb.glyph_infos();
    let pos = gb.glyph_positions();
    // Cluster boundaries -> text slices.
    let mut bounds: Vec<usize> = infos.iter().map(|i| i.cluster as usize).collect();
    bounds.sort_unstable();
    bounds.dedup();
    let mut seen = std::collections::HashSet::new();
    let base = (out.len() as u64) << 32;
    for (i, p) in infos.iter().zip(pos.iter()) {
        let start = i.cluster as usize;
        let text_part = if seen.insert(start) {
            let end = bounds.iter().find(|&&b| b > start).copied().unwrap_or(text.len());
            text.get(start..end).unwrap_or("").to_string()
        } else {
            String::new()
        };
        out.push(Glyph {
            font,
            gid: i.glyph_id as u16,
            advance: p.x_advance as f32 / upem,
            x_offset: p.x_offset as f32 / upem,
            y_offset: p.y_offset as f32 / upem,
            font_advance: face.glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(i.glyph_id as u16)).unwrap_or(0) as f32 / upem,
            text: text_part,
            cluster: base | start as u64,
        });
    }
}

/// Shape one line of text (no line breaks) into visual order.
pub fn shape_line(text: &str) -> ShapedLine {
    let text = text.replace(['\t'], "    ");
    let info = BidiInfo::new(&text, None);
    let Some(para) = info.paragraphs.first() else {
        return ShapedLine::default();
    };
    let rtl = para.level.is_rtl();
    let (levels, runs) = info.visual_runs(para, para.range.clone());
    let mut glyphs = Vec::new();
    for run in runs {
        let run_rtl = levels[run.start].is_rtl();
        let s = &text[run.clone()];
        // Split the run into font segments (logical order).
        let mut segs: Vec<(usize, String)> = Vec::new();
        let mut prev = None;
        for c in s.chars() {
            if c == '\n' || c == '\r' {
                continue;
            }
            let f = pick_font(c, prev);
            match segs.last_mut() {
                Some((lf, st)) if *lf == f => st.push(c),
                _ => segs.push((f, c.to_string())),
            }
            prev = Some(f);
        }
        if run_rtl {
            segs.reverse();
        }
        for (f, st) in segs {
            shape_segment(&st, f, run_rtl, &mut glyphs);
        }
    }
    let width = glyphs.iter().map(|g| g.advance).sum();
    ShapedLine { glyphs, width, rtl }
}

/// Measure a single line in points at `size`.
pub fn measure(text: &str, size: f32) -> f32 {
    shape_line(text).width * size
}

/// Greedy word wrap in logical order; each resulting line is shaped separately.
pub fn wrap(text: &str, size: f32, max_width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let para = para.trim_end_matches('\r');
        if para.trim().is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        for word in para.split(' ') {
            let candidate = if current.is_empty() { word.to_string() } else { format!("{current} {word}") };
            if measure(&candidate, size) <= max_width || current.is_empty() {
                if current.is_empty() && measure(word, size) > max_width {
                    // Hard-break an over-long word by characters.
                    let mut chunk = String::new();
                    for c in word.chars() {
                        let t = format!("{chunk}{c}");
                        if measure(&t, size) > max_width && !chunk.is_empty() {
                            lines.push(std::mem::take(&mut chunk));
                        }
                        chunk.push(c);
                    }
                    current = chunk;
                } else {
                    current = candidate;
                }
            } else {
                lines.push(std::mem::replace(&mut current, word.to_string()));
            }
        }
        lines.push(current);
    }
    lines
}

/// Font ascent/descent in em units (for layout).
pub fn line_metrics() -> (f32, f32) {
    let f = &faces()[0];
    let upem = f.units_per_em() as f32;
    (f.ascender() as f32 / upem, f.descender() as f32 / upem)
}

/// Collects used glyphs and writes embedded fonts into a document.
#[derive(Debug, Default, Clone)]
pub struct FontEmbedder {
    used: [BTreeMap<u16, String>; FONT_COUNT],
    ids: [Option<ObjectId>; FONT_COUNT],
}

impl FontEmbedder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, line: &ShapedLine) {
        for g in &line.glyphs {
            let e = self.used[g.font].entry(g.gid).or_default();
            if e.is_empty() && !g.text.is_empty() {
                *e = g.text.clone();
            }
        }
    }

    /// Resource name used for font `i` in content streams.
    pub fn resource_name(i: usize) -> String {
        format!("PSF{i}")
    }

    pub fn used_fonts(&self) -> Vec<usize> {
        (0..FONT_COUNT).filter(|&i| !self.used[i].is_empty()).collect()
    }

    /// Embed used fonts (once per document). Returns (resource name, font object) pairs.
    pub fn embed(&mut self, doc: &mut Document) -> Result<Vec<(String, ObjectId)>> {
        let mut out = Vec::new();
        for i in self.used_fonts() {
            let id = match self.ids[i] {
                Some(id) => {
                    // Fonts were embedded before; refresh ToUnicode/W with new glyphs.
                    self.update_font(doc, i, id)?;
                    id
                }
                None => {
                    let id = self.write_font(doc, i)?;
                    self.ids[i] = Some(id);
                    id
                }
            };
            out.push((Self::resource_name(i), id));
        }
        Ok(out)
    }

    fn widths(&self, i: usize) -> Vec<Object> {
        let face = &faces()[i];
        let upem = face.units_per_em() as f32;
        let mut w = Vec::new();
        for &gid in self.used[i].keys() {
            let adv = face.glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(gid)).unwrap_or(0) as f32;
            w.push(Object::Integer(gid as i64));
            w.push(Object::Array(vec![Object::Real((adv * 1000.0 / upem).round())]));
        }
        w
    }

    fn to_unicode(&self, i: usize) -> Vec<u8> {
        let mut s = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let entries: Vec<(&u16, &String)> = self.used[i].iter().filter(|(_, t)| !t.is_empty()).collect();
        for chunk in entries.chunks(100) {
            s.push_str(&format!("{} beginbfchar\n", chunk.len()));
            for (gid, text) in chunk {
                let hex: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
                s.push_str(&format!("<{:04X}> <{}>\n", gid, hex));
            }
            s.push_str("endbfchar\n");
        }
        s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        s.into_bytes()
    }

    fn font_file(&self, i: usize) -> Result<Stream> {
        let data = subset_ttf(font_data(i), self.used[i].keys().copied()).unwrap_or_else(|| font_data(i).to_vec());
        let mut ff = Stream::new(dictionary! { "Length1" => data.len() as i64 }, data);
        ff.compress().map_err(|e| EngineError::Internal(format!("font compression: {e}")))?;
        Ok(ff)
    }

    fn write_font(&self, doc: &mut Document, i: usize) -> Result<ObjectId> {
        let face = &faces()[i];
        let upem = face.units_per_em() as f32;
        let scale = |v: i16| Object::Real((v as f32 * 1000.0 / upem).round());
        let bb = face.global_bounding_box();
        let ff = self.font_file(i)?;
        let ff_id = doc.add_object(ff);
        let name = format!("{}+{}", SUBSET_TAGS[i], FONT_NAMES[i]);
        let desc_id = doc.add_object(dictionary! {
            "Type" => "FontDescriptor",
            "FontName" => Object::Name(name.as_bytes().to_vec()),
            "Flags" => 32,
            "FontBBox" => vec![scale(bb.x_min), scale(bb.y_min), scale(bb.x_max), scale(bb.y_max)],
            "ItalicAngle" => 0,
            "Ascent" => scale(face.ascender()),
            "Descent" => scale(face.descender()),
            "CapHeight" => scale(face.capital_height().unwrap_or(face.ascender())),
            "StemV" => 80,
            "FontFile2" => ff_id,
        });
        let cid_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "CIDFontType2",
            "BaseFont" => Object::Name(name.as_bytes().to_vec()),
            "CIDSystemInfo" => dictionary! {
                "Registry" => Object::string_literal("Adobe"),
                "Ordering" => Object::string_literal("Identity"),
                "Supplement" => 0,
            },
            "FontDescriptor" => desc_id,
            "DW" => 0,
            "W" => self.widths(i),
            "CIDToGIDMap" => "Identity",
        });
        let tu = doc.add_object(Stream::new(dictionary! {}, self.to_unicode(i)));
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type0",
            "BaseFont" => Object::Name(name.as_bytes().to_vec()),
            "Encoding" => "Identity-H",
            "DescendantFonts" => vec![Object::Reference(cid_id)],
            "ToUnicode" => tu,
        });
        Ok(font_id)
    }

    fn update_font(&self, doc: &mut Document, i: usize, font_id: ObjectId) -> Result<()> {
        let tu = doc.add_object(Stream::new(dictionary! {}, self.to_unicode(i)));
        let cid_ref = {
            let f = doc.get_dictionary_mut(font_id)?;
            f.set("ToUnicode", tu);
            f.get(b"DescendantFonts")?.as_array()?.first().and_then(|o| o.as_reference().ok())
        };
        if let Some(cid) = cid_ref {
            let w = self.widths(i);
            let file = self.font_file(i)?;
            let cid = doc.get_dictionary_mut(cid)?;
            cid.set("W", w);
            let desc = cid.get(b"FontDescriptor")?.as_reference()?;
            let file_id = doc.get_dictionary(desc)?.get(b"FontFile2")?.as_reference()?;
            doc.objects.insert(file_id, Object::Stream(file));
        }
        Ok(())
    }
}

/// TrueType subset that keeps glyph ids: outlines of unused glyphs are dropped, as are the
/// tables a PDF viewer does not need. `None` when the font has an unexpected structure.
fn subset_ttf(data: &[u8], used: impl Iterator<Item = u16>) -> Option<Vec<u8>> {
    let u16_at = |b: &[u8], o: usize| Some(u16::from_be_bytes(b.get(o..o + 2)?.try_into().ok()?));
    let u32_at = |b: &[u8], o: usize| Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?));
    let mut tables: BTreeMap<[u8; 4], &[u8]> = BTreeMap::new();
    for i in 0..u16_at(data, 4)? as usize {
        let r = 12 + i * 16;
        let (off, len) = (u32_at(data, r + 8)? as usize, u32_at(data, r + 12)? as usize);
        tables.insert(data.get(r..r + 4)?.try_into().ok()?, data.get(off..off.checked_add(len)?)?);
    }
    let (head, loca, glyf) = (*tables.get(b"head")?, *tables.get(b"loca")?, *tables.get(b"glyf")?);
    let n = u16_at(tables.get(b"maxp")?, 4)? as usize;
    let long = u16_at(head, 50)? == 1;
    let offset = |g: usize| if long { u32_at(loca, g * 4).map(|v| v as usize) } else { u16_at(loca, g * 2).map(|v| v as usize * 2) };
    // Glyph 0 (.notdef), the used glyphs and the components they are built from.
    let mut keep = std::collections::BTreeSet::from([0u16]);
    let mut todo: Vec<u16> = used.collect();
    while let Some(g) = todo.pop() {
        if g as usize >= n || !keep.insert(g) {
            continue;
        }
        let glyph = glyf.get(offset(g as usize)?..offset(g as usize + 1)?)?;
        if glyph.len() < 10 || (u16_at(glyph, 0)? as i16) >= 0 {
            continue;
        }
        let mut p = 10;
        loop {
            let flags = u16_at(glyph, p)?;
            todo.push(u16_at(glyph, p + 2)?);
            p += 4 + if flags & 1 != 0 { 4 } else { 2 };
            p += match flags {
                f if f & 0x08 != 0 => 2,
                f if f & 0x40 != 0 => 4,
                f if f & 0x80 != 0 => 8,
                _ => 0,
            };
            if flags & 0x20 == 0 {
                break;
            }
        }
    }
    let mut new_glyf: Vec<u8> = Vec::new();
    let mut new_loca: Vec<u8> = Vec::with_capacity(n * 4 + 4);
    for g in 0..n {
        new_loca.extend_from_slice(&(new_glyf.len() as u32).to_be_bytes());
        if keep.contains(&(g as u16)) {
            new_glyf.extend_from_slice(glyf.get(offset(g)?..offset(g + 1)?)?);
            new_glyf.resize(new_glyf.len().next_multiple_of(4), 0);
        }
    }
    new_loca.extend_from_slice(&(new_glyf.len() as u32).to_be_bytes());
    let mut new_head = head.to_vec();
    new_head.get_mut(8..12)?.fill(0); // checkSumAdjustment, set below
    new_head[51] = 1; // long loca

    let checksum = |b: &[u8]| {
        b.chunks(4).fold(0u32, |s, c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            s.wrapping_add(u32::from_be_bytes(w))
        })
    };
    let mut parts: Vec<([u8; 4], &[u8])> = Vec::new();
    for tag in [b"cvt ", b"fpgm", b"glyf", b"head", b"hhea", b"hmtx", b"loca", b"maxp", b"prep"] {
        match tag {
            b"glyf" => parts.push((*tag, &new_glyf)),
            b"loca" => parts.push((*tag, &new_loca)),
            b"head" => parts.push((*tag, &new_head)),
            _ => parts.extend(tables.get(tag).map(|t| (*tag, *t))),
        }
    }
    let count = parts.len() as u16;
    let log = count.ilog2() as u16;
    let mut out = vec![0, 1, 0, 0];
    for v in [count, 16 << log, log, count * 16 - (16 << log)] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    let mut at = 12 + parts.len() * 16;
    for (tag, body) in &parts {
        out.extend_from_slice(tag);
        for v in [checksum(body), at as u32, body.len() as u32] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        at += body.len().next_multiple_of(4);
    }
    let mut head_at = 0;
    for (tag, body) in &parts {
        if tag == b"head" {
            head_at = out.len();
        }
        out.extend_from_slice(body);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let adjust = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
    out[head_at + 8..head_at + 12].copy_from_slice(&adjust.to_be_bytes());
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// Emit content-stream operators drawing `line` with its baseline starting at (x, y)
/// in the current coordinate system. `align` positions the line relative to x.
/// One text matrix per line and TJ arrays whose numeric adjustments reconcile the font's
/// own advances with the shaped advances; mark offsets use x adjustments and text rise.
/// This keeps reader text extraction in natural order (also on rotated pages).
pub fn draw_line_ops(line: &ShapedLine, x: f32, y: f32, size: f32, align: Align) -> String {
    let start = match align {
        Align::Left => x,
        Align::Center => x - line.width * size / 2.0,
        Align::Right => x - line.width * size,
    };
    let mut s = format!("BT\n1 0 0 1 {} {} Tm\n", fmt(start), fmt(y));
    s.push_str(&glyph_show_ops(line, size));
    s.push_str("ET\n");
    s
}

/// The text-showing part of [`draw_line_ops`] (font selection, TJ arrays, /ActualText
/// spans) for use inside an existing text object at the current text position.
/// Resets the text rise afterwards.
pub fn glyph_show_ops(line: &ShapedLine, size: f32) -> String {
    let mut s = String::new();
    let mut cur_font: Option<usize> = None;
    let mut rise = 0.0f32;
    let mut tj = String::new();
    fn flush(s: &mut String, tj: &mut String) {
        if !tj.is_empty() {
            s.push('[');
            s.push_str(tj);
            s.push_str("] TJ\n");
            tj.clear();
        }
    }
    // Clusters drawn with several glyphs (e.g. Arabic letters built from a base glyph plus
    // dot glyphs, ligatures, marks) carry their exact text as /ActualText, because a
    // per-glyph ToUnicode map cannot describe them and readers would invent characters.
    let mut k = 0;
    while k < line.glyphs.len() {
        let mut end = k + 1;
        while end < line.glyphs.len() && line.glyphs[end].cluster == line.glyphs[k].cluster {
            end += 1;
        }
        let cluster = &line.glyphs[k..end];
        let span = cluster.len() > 1;
        if span {
            flush(&mut s, &mut tj);
            let text: String = cluster.iter().map(|g| g.text.as_str()).collect();
            let hex: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
            s.push_str(&format!("/Span <</ActualText <FEFF{hex}>>> BDC\n"));
        }
        for g in cluster {
            if cur_font != Some(g.font) {
                flush(&mut s, &mut tj);
                s.push_str(&format!("/{} {} Tf\n", FontEmbedder::resource_name(g.font), fmt(size)));
                cur_font = Some(g.font);
            }
            let want_rise = g.y_offset * size;
            if (want_rise - rise).abs() > 0.001 {
                flush(&mut s, &mut tj);
                s.push_str(&format!("{} Ts\n", fmt(want_rise)));
                rise = want_rise;
            }
            // TJ numbers are thousandths of text space and move the pen to the left.
            let pre = -g.x_offset * 1000.0;
            if pre.abs() > 0.01 {
                tj.push_str(&format!("{} ", fmt(pre)));
            }
            tj.push_str(&format!("<{:04X}>", g.gid));
            let post = (g.font_advance - g.advance + g.x_offset) * 1000.0;
            if post.abs() > 0.01 {
                tj.push_str(&format!(" {} ", fmt(post)));
            }
        }
        if span {
            flush(&mut s, &mut tj);
            s.push_str("EMC\n");
        }
        k = end;
    }
    flush(&mut s, &mut tj);
    if rise != 0.0 {
        s.push_str("0 Ts\n");
    }
    s
}

pub fn fmt(v: f32) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subset_keeps_used_outlines_and_is_much_smaller() {
        for (i, text) in [(0, "Aé fi"), (1, "سلام")] {
            let line = shape_line(text);
            let gids: Vec<u16> = line.glyphs.iter().filter(|g| g.font == i).map(|g| g.gid).collect();
            let sub = subset_ttf(font_data(i), gids.iter().copied()).expect("subset");
            assert!(sub.len() * 3 < font_data(i).len(), "{} of {}", sub.len(), font_data(i).len());
            let (a, b) = (rustybuzz::ttf_parser::Face::parse(&sub, 0).unwrap(), &faces()[i]);
            for g in gids {
                let g = rustybuzz::ttf_parser::GlyphId(g);
                assert_eq!(a.glyph_bounding_box(g), b.glyph_bounding_box(g));
                assert_eq!(a.glyph_hor_advance(g), b.glyph_hor_advance(g));
            }
        }
        assert!(subset_ttf(b"not a font", [1u16].into_iter()).is_none());
    }

    #[test]
    fn shapes_latin() {
        let l = shape_line("Hello");
        assert_eq!(l.glyphs.len(), 5);
        assert!(!l.rtl);
        assert!(l.width > 1.0);
        assert_eq!(l.glyphs[0].text, "H");
    }

    #[test]
    fn shapes_arabic_rtl_with_joining() {
        // "سلام" — joined forms differ from isolated forms.
        let l = shape_line("سلام");
        assert!(l.rtl);
        assert!(l.glyphs.iter().all(|g| g.font == 1));
        let iso = shape_line("س");
        let joined_first = l.glyphs.last().unwrap(); // visual order: first letter is rightmost
        assert_ne!(joined_first.gid, iso.glyphs[0].gid, "initial form must differ from isolated");
        let all: String = l.glyphs.iter().rev().map(|g| g.text.as_str()).collect();
        assert_eq!(all, "سلام");
    }

    #[test]
    fn mixed_direction_line() {
        let l = shape_line("Total: 25 درهم");
        assert!(!l.rtl);
        assert!(l.glyphs.iter().any(|g| g.font == 1));
        assert!(l.glyphs.iter().any(|g| g.font == 0));
    }

    #[test]
    fn wraps_text() {
        let lines = wrap("one two three four five six seven", 12.0, 60.0);
        assert!(lines.len() > 1);
        for l in &lines {
            assert!(measure(l, 12.0) <= 60.0 || !l.contains(' '));
        }
    }
}
