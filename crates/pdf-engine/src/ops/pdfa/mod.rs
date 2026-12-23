//! PDF → PDF/A-2b without Ghostscript.
//!
//! 1. QPDF normalization (decrypt, legacy filters → Flate, version 1.7, header/ID).
//! 2. Structural fixes with lopdf: XMP metadata (pdfaid part 2 / B) consistent with the
//!    Info dictionary, sRGB output intent (profile generated in code), removal of
//!    JavaScript and forbidden actions, embedded files and forbidden annotation types,
//!    annotation flags and appearance dictionaries, transfer functions, image
//!    interpolation/alternates, optional-content configuration names, and embedding of
//!    non-embedded standard fonts from the Windows font folder (metric-compatible
//!    Arial/Times New Roman/Courier New for Helvetica/Times/Courier).
//! 3. A final QPDF rewrite.
//! 4. **Independent validation with veraPDF.** A file is only delivered as PDF/A when
//!    veraPDF reports it compliant; otherwise the job fails and lists the failed rules.
//!
//! Not fixed (reported through validation): DeviceCMYK colour without a CMYK output
//! intent, non-embedded CID fonts, fonts with custom encodings, glyph/width mismatches
//! inside already-embedded fonts, PostScript and reference XObjects.

pub mod icc;
pub mod verapdf;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use rustybuzz::ttf_parser;
use serde::Serialize;

use crate::engines::VeraPdf;
use crate::ops::info::decode_pdf_string;
use crate::ops::signature::{iso_date, parse_pdf_date, pdf_date};
use crate::ops::OpOutput;
use crate::qpdf::{Qpdf, Source};
use crate::{EngineError, JobContext, Result};

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfaReport {
    pub flavour: String,
    pub validator: String,
    pub compliant: bool,
    /// Fonts embedded from the system font folder (PDF name → font file).
    pub embedded_fonts: Vec<String>,
    /// Stable codes of the changes that were necessary (`pdfa.change.<code>`).
    pub changes: Vec<String>,
    pub failed_rules: Vec<verapdf::RuleFailure>,
}

#[derive(Default)]
struct Notes {
    changes: BTreeSet<&'static str>,
    warnings: Vec<String>,
    fonts: Vec<String>,
}

fn get<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(r) => doc.get_object(*r).unwrap_or(o),
        _ => o,
    }
}

fn name_of(o: &Object) -> Option<&[u8]> {
    o.as_name().ok()
}

const FORBIDDEN_ACTIONS: &[&[u8]] = &[
    b"Launch",
    b"Sound",
    b"Movie",
    b"ResetForm",
    b"ImportData",
    b"Hide",
    b"SetOCGState",
    b"Rendition",
    b"Trans",
    b"GoTo3DView",
    b"JavaScript",
];
const FORBIDDEN_ANNOTS: &[&[u8]] = &[b"Sound", b"Movie", b"Screen", b"3D", b"RichMedia", b"FileAttachment", b"TrapNet"];

fn action_forbidden(doc: &Document, a: &Object) -> bool {
    let Ok(d) = get(doc, a).as_dict() else { return false };
    let s = d.get(b"S").ok().and_then(name_of).unwrap_or(b"");
    if FORBIDDEN_ACTIONS.contains(&s) {
        return true;
    }
    if s == b"Named" {
        let n = d.get(b"N").ok().and_then(name_of).unwrap_or(b"");
        return !matches!(n, b"NextPage" | b"PrevPage" | b"FirstPage" | b"LastPage");
    }
    false
}

// ───────────── fonts

/// Windows-1252 (WinAnsiEncoding) code → Unicode.
pub(crate) fn winansi(code: u8) -> Option<char> {
    const HIGH: [u16; 32] = [
        0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019,
        0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
    ];
    match code {
        0x20..=0x7E | 0xA0..=0xFF => Some(code as char),
        0x80..=0x9F => match HIGH[(code - 0x80) as usize] {
            0 => None,
            u => char::from_u32(u as u32),
        },
        _ => None,
    }
}

pub(crate) fn fonts_dir() -> Option<PathBuf> {
    std::env::var_os("WINDIR").map(|w| PathBuf::from(w).join("Fonts")).filter(|p| p.is_dir())
}

/// (regular, bold, italic, bold-italic) file stems for a PDF base font family.
pub(crate) fn family_files(family: &str) -> Option<[&'static str; 4]> {
    let f = family.to_ascii_lowercase().replace([' ', '-', '_'], "");
    let table: &[(&str, [&str; 4])] = &[
        ("helvetica", ["arial", "arialbd", "ariali", "arialbi"]),
        ("arial", ["arial", "arialbd", "ariali", "arialbi"]),
        ("timesnewroman", ["times", "timesbd", "timesi", "timesbi"]),
        ("times", ["times", "timesbd", "timesi", "timesbi"]),
        ("couriernew", ["cour", "courbd", "couri", "courbi"]),
        ("courier", ["cour", "courbd", "couri", "courbi"]),
        ("verdana", ["verdana", "verdanab", "verdanai", "verdanaz"]),
        ("georgia", ["georgia", "georgiab", "georgiai", "georgiaz"]),
        ("calibri", ["calibri", "calibrib", "calibrii", "calibriz"]),
        ("segoeui", ["segoeui", "segoeuib", "segoeuii", "segoeuiz"]),
        ("tahoma", ["tahoma", "tahomabd", "tahoma", "tahomabd"]),
        ("trebuchetms", ["trebuc", "trebucbd", "trebucit", "trebucbi"]),
        ("symbol", ["symbol", "symbol", "symbol", "symbol"]),
    ];
    table.iter().find(|(k, _)| f.starts_with(k)).map(|(_, v)| *v)
}

pub(crate) fn style_index(name: &str) -> usize {
    let n = name.to_ascii_lowercase();
    let bold = n.contains("bold") || n.contains("black") || n.contains("heavy");
    let italic = n.contains("italic") || n.contains("oblique");
    match (bold, italic) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    }
}

fn is_embedded(doc: &Document, font: &Dictionary) -> bool {
    let Some(fd) = font.get(b"FontDescriptor").ok().map(|d| get(doc, d)).and_then(|d| d.as_dict().ok()) else { return false };
    fd.has(b"FontFile") || fd.has(b"FontFile2") || fd.has(b"FontFile3")
}

/// Embed a system TrueType font for a non-embedded simple font. Returns the file used.
fn embed_system_font(doc: &mut Document, id: ObjectId, notes: &mut Notes) -> Result<Option<String>> {
    let font = doc.get_dictionary(id)?.clone();
    let subtype = font.get(b"Subtype").ok().and_then(name_of).unwrap_or(b"").to_vec();
    if !matches!(subtype.as_slice(), b"Type1" | b"TrueType" | b"MMType1") || is_embedded(doc, &font) {
        return Ok(None);
    }
    let base = font.get(b"BaseFont").ok().and_then(name_of).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
    let base_clean = base.split_once('+').map(|(_, b)| b.to_string()).unwrap_or(base.clone());
    let family = base_clean.split([',', '-']).next().unwrap_or("").to_string();
    let Some(files) = family_files(&family) else { return Ok(None) };
    let symbolic = files[0] == "symbol";
    // Only standard encodings can be mapped to the system font's Unicode cmap.
    let enc = font.get(b"Encoding").ok().map(|e| get(doc, e).clone());
    let enc_ok = match &enc {
        None => true,
        Some(Object::Name(n)) => n == b"WinAnsiEncoding" || n == b"StandardEncoding",
        _ => false,
    };
    if !symbolic && !enc_ok {
        return Ok(None);
    }
    let Some(dir) = fonts_dir() else { return Ok(None) };
    let stem = files[style_index(&base_clean)];
    let path = dir.join(format!("{stem}.ttf"));
    let Ok(data) = std::fs::read(&path) else { return Ok(None) };
    let Ok(face) = ttf_parser::Face::parse(&data, 0) else { return Ok(None) };
    if matches!(face.permissions(), Some(ttf_parser::Permissions::Restricted)) {
        notes.warnings.push(format!("the font {base_clean} could not be embedded (licence restricts embedding)"));
        return Ok(None);
    }
    let upem = face.units_per_em() as f32;
    let k = 1000.0 / upem;
    let width_of = |code: u8| -> i64 {
        let gid = if symbolic {
            face.glyph_index(char::from_u32(0xF000 + code as u32).unwrap_or('\0')).or_else(|| face.glyph_index(code as char))
        } else {
            winansi(code).and_then(|c| face.glyph_index(c))
        }
        .unwrap_or(ttf_parser::GlyphId(0));
        (face.glyph_hor_advance(gid).unwrap_or(0) as f32 * k).round() as i64
    };
    let first = font.get(b"FirstChar").ok().and_then(|o| o.as_i64().ok()).unwrap_or(32).clamp(0, 255) as u8;
    let last = font.get(b"LastChar").ok().and_then(|o| o.as_i64().ok()).unwrap_or(255).clamp(first as i64, 255) as u8;
    let widths: Vec<Object> = (first..=last).map(|c| Object::Integer(width_of(c))).collect();

    let bbox = face.global_bounding_box();
    let italic_angle = face.italic_angle();
    let mut flags: i64 = if symbolic { 4 } else { 32 };
    if style_index(&base_clean) >= 2 {
        flags |= 64;
    }
    let mut ff = Stream::new(dictionary! { "Length1" => data.len() as i64 }, data.clone());
    ff.compress().map_err(|e| EngineError::Internal(format!("font compression: {e}")))?;
    let ff_id = doc.add_object(ff);
    let fd = dictionary! {
        "Type" => "FontDescriptor",
        "FontName" => Object::Name(base_clean.as_bytes().to_vec()),
        "Flags" => flags,
        "FontBBox" => vec![
            Object::Integer((bbox.x_min as f32 * k).round() as i64),
            Object::Integer((bbox.y_min as f32 * k).round() as i64),
            Object::Integer((bbox.x_max as f32 * k).round() as i64),
            Object::Integer((bbox.y_max as f32 * k).round() as i64),
        ],
        "ItalicAngle" => Object::Real(italic_angle),
        "Ascent" => Object::Integer((face.ascender() as f32 * k).round() as i64),
        "Descent" => Object::Integer((face.descender() as f32 * k).round() as i64),
        "CapHeight" => Object::Integer((face.capital_height().unwrap_or(face.ascender()) as f32 * k).round() as i64),
        "StemV" => 80,
        "FontFile2" => ff_id,
    };
    let fd_id = doc.add_object(fd);
    let f = doc.get_dictionary_mut(id)?;
    f.set("Subtype", Object::Name(b"TrueType".to_vec()));
    f.set("BaseFont", Object::Name(base_clean.as_bytes().to_vec()));
    f.set("FirstChar", first as i64);
    f.set("LastChar", last as i64);
    f.set("Widths", Object::Array(widths));
    f.set("FontDescriptor", fd_id);
    if symbolic {
        f.remove(b"Encoding");
    } else {
        f.set("Encoding", Object::Name(b"WinAnsiEncoding".to_vec()));
    }
    Ok(Some(format!("{base_clean} → {stem}.ttf")))
}

// ───────────── metadata

fn xml(s: &str) -> String {
    super::reconstruct::ooxml::esc(s)
}

fn info_text(doc: &Document, info: &Dictionary, key: &[u8]) -> Option<String> {
    let o = get(doc, info.get(key).ok()?);
    let s = decode_pdf_string(o.as_str().ok()?);
    let s = s.trim_matches('\0').trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn write_metadata(doc: &mut Document, root: ObjectId, now: i64) -> Result<()> {
    let info_id = doc.trailer.get(b"Info").ok().and_then(|o| o.as_reference().ok());
    let mut info = match info_id {
        Some(id) => doc.get_dictionary(id).cloned().unwrap_or_default(),
        None => Dictionary::new(),
    };
    let created = info_text(doc, &info, b"CreationDate").and_then(|d| parse_pdf_date(&d));
    let title = info_text(doc, &info, b"Title");
    let author = info_text(doc, &info, b"Author");
    let subject = info_text(doc, &info, b"Subject");
    let keywords = info_text(doc, &info, b"Keywords");
    let creator = info_text(doc, &info, b"Creator");
    let producer = info_text(doc, &info, b"Producer");
    // Dates are rewritten in one canonical (UTC) form so Info and XMP agree exactly.
    match created {
        Some(t) => info.set("CreationDate", Object::string_literal(pdf_date(t))),
        None => {
            info.remove(b"CreationDate");
        }
    }
    info.set("ModDate", Object::string_literal(pdf_date(now)));
    info.remove(b"Trapped");
    let mut x = String::from(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n<rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\">\n<pdfaid:part>2</pdfaid:part>\n<pdfaid:conformance>B</pdfaid:conformance>\n<dc:format>application/pdf</dc:format>\n",
    );
    if let Some(t) = &title {
        x.push_str(&format!("<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:title>\n", xml(t)));
    }
    if let Some(a) = &author {
        x.push_str(&format!("<dc:creator><rdf:Seq><rdf:li>{}</rdf:li></rdf:Seq></dc:creator>\n", xml(a)));
    }
    if let Some(s) = &subject {
        x.push_str(&format!("<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:description>\n", xml(s)));
    }
    if let Some(k) = &keywords {
        x.push_str(&format!("<pdf:Keywords>{}</pdf:Keywords>\n", xml(k)));
    }
    if let Some(p) = &producer {
        x.push_str(&format!("<pdf:Producer>{}</pdf:Producer>\n", xml(p)));
    }
    if let Some(c) = &creator {
        x.push_str(&format!("<xmp:CreatorTool>{}</xmp:CreatorTool>\n", xml(c)));
    }
    if let Some(t) = created {
        x.push_str(&format!("<xmp:CreateDate>{}</xmp:CreateDate>\n", iso_date(t)));
    }
    x.push_str(&format!("<xmp:ModifyDate>{0}</xmp:ModifyDate>\n<xmp:MetadataDate>{0}</xmp:MetadataDate>\n", iso_date(now)));
    x.push_str("</rdf:Description>\n</rdf:RDF>\n</x:xmpmeta>\n");
    // Padding allows in-place edits by other tools (recommended by the XMP spec).
    for _ in 0..20 {
        x.push_str(&" ".repeat(99));
        x.push('\n');
    }
    x.push_str("<?xpacket end=\"w\"?>");
    let meta = doc.add_object(Stream::new(dictionary! { "Type" => "Metadata", "Subtype" => "XML" }, x.into_bytes()));
    match info_id {
        Some(id) => {
            doc.objects.insert(id, Object::Dictionary(info));
        }
        None => {
            let id = doc.add_object(Object::Dictionary(info));
            doc.trailer.set("Info", id);
        }
    }
    doc.get_dictionary_mut(root)?.set("Metadata", meta);
    Ok(())
}

// ───────────── fixes

fn fix(doc: &mut Document, notes: &mut Notes, now: i64) -> Result<()> {
    let root = doc.trailer.get(b"Root")?.as_reference()?;

    // Catalog-level cleanup.
    {
        let cat = doc.get_dictionary(root)?.clone();
        let mut cat = cat;
        if cat.remove(b"AA").is_some() {
            notes.changes.insert("actions");
        }
        if let Ok(oa) = cat.get(b"OpenAction") {
            if action_forbidden(doc, oa) {
                cat.remove(b"OpenAction");
                notes.changes.insert("actions");
            }
        }
        cat.remove(b"Version");
        cat.remove(b"NeedsRendering");
        if let Ok(names) = cat.get(b"Names").cloned() {
            let (nid, mut nd) = match names {
                Object::Reference(r) => (Some(r), doc.get_dictionary(r).cloned().unwrap_or_default()),
                Object::Dictionary(d) => (None, d),
                _ => (None, Dictionary::new()),
            };
            if nd.remove(b"JavaScript").is_some() {
                notes.changes.insert("javascript");
            }
            if nd.remove(b"EmbeddedFiles").is_some() {
                notes.changes.insert("attachments");
            }
            nd.remove(b"AlternatePresentations");
            match nid {
                Some(r) => {
                    doc.objects.insert(r, Object::Dictionary(nd));
                }
                None => cat.set("Names", Object::Dictionary(nd)),
            }
        }
        if let Ok(af) = cat.get(b"AcroForm").cloned() {
            let (aid, mut ad) = match af {
                Object::Reference(r) => (Some(r), doc.get_dictionary(r).cloned().unwrap_or_default()),
                Object::Dictionary(d) => (None, d),
                _ => (None, Dictionary::new()),
            };
            if ad.remove(b"XFA").is_some() {
                notes.changes.insert("xfa");
            }
            ad.remove(b"NeedAppearances");
            match aid {
                Some(r) => {
                    doc.objects.insert(r, Object::Dictionary(ad));
                }
                None => cat.set("AcroForm", Object::Dictionary(ad)),
            }
        }
        // Optional content configurations need a Name and must not use AS.
        if let Ok(ocp) = cat.get(b"OCProperties").cloned() {
            let fix_cfg = |d: &mut Dictionary, n: &str| {
                if !d.has(b"Name") {
                    d.set("Name", Object::string_literal(n));
                }
                d.remove(b"AS");
            };
            let mut ocp_d = get(doc, &ocp).as_dict().cloned().unwrap_or_default();
            if let Ok(dd) = ocp_d.get_mut(b"D") {
                if let Object::Dictionary(d) = dd {
                    fix_cfg(d, "Default");
                } else if let Object::Reference(r) = dd.clone() {
                    if let Ok(d) = doc.get_dictionary_mut(r) {
                        fix_cfg(d, "Default");
                    }
                }
            }
            if let Ok(Object::Array(cfgs)) = ocp_d.get_mut(b"Configs") {
                for (i, c) in cfgs.iter_mut().enumerate() {
                    if let Object::Dictionary(d) = c {
                        fix_cfg(d, &format!("Configuration {}", i + 1));
                    }
                }
            }
            match ocp {
                Object::Reference(r) => {
                    doc.objects.insert(r, Object::Dictionary(ocp_d));
                }
                _ => cat.set("OCProperties", Object::Dictionary(ocp_d)),
            }
        }
        // sRGB output intent unless a PDF/A output intent already exists.
        let has_intent = cat
            .get(b"OutputIntents")
            .ok()
            .and_then(|o| get(doc, o).as_array().ok())
            .map(|a| a.iter().any(|i| get(doc, i).as_dict().ok().and_then(|d| d.get(b"S").ok()).and_then(name_of) == Some(b"GTS_PDFA1")))
            .unwrap_or(false);
        if !has_intent {
            let mut icc = Stream::new(dictionary! { "N" => 3 }, icc::srgb_profile());
            let _ = icc.compress();
            let icc_id = doc.add_object(icc);
            let oi = dictionary! {
                "Type" => "OutputIntent",
                "S" => "GTS_PDFA1",
                "OutputConditionIdentifier" => Object::string_literal("sRGB IEC61966-2.1"),
                "Info" => Object::string_literal("sRGB IEC61966-2.1"),
                "RegistryName" => Object::string_literal("http://www.color.org"),
                "DestOutputProfile" => icc_id,
            };
            cat.set("OutputIntents", Object::Array(vec![Object::Dictionary(oi)]));
            notes.changes.insert("outputIntent");
        }
        doc.objects.insert(root, Object::Dictionary(cat));
    }

    // Annotations on every page.
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    let mut removed_annots = 0usize;
    let mut blank_appearances = 0usize;
    for pid in pages {
        let page = doc.get_dictionary(pid)?.clone();
        let Ok(annots) = page.get(b"Annots") else { continue };
        let (arr_id, arr) = match annots {
            Object::Reference(r) => (Some(*r), doc.get_object(*r).ok().and_then(|o| o.as_array().ok()).cloned().unwrap_or_default()),
            Object::Array(a) => (None, a.clone()),
            _ => (None, vec![]),
        };
        let mut keep = Vec::new();
        for a in arr {
            let Object::Reference(aid) = a else {
                keep.push(a);
                continue;
            };
            let Ok(mut d) = doc.get_dictionary(aid).cloned() else { continue };
            let sub = d.get(b"Subtype").ok().and_then(name_of).unwrap_or(b"").to_vec();
            if FORBIDDEN_ANNOTS.contains(&sub.as_slice()) {
                removed_annots += 1;
                continue;
            }
            if sub != b"Popup" {
                let f = d.get(b"F").ok().and_then(|f| f.as_i64().ok()).unwrap_or(0);
                d.set("F", (f | 4) & !(1 | 2 | 32 | 256));
            }
            if d.remove(b"AA").is_some() {
                notes.changes.insert("actions");
            }
            if let Ok(act) = d.get(b"A") {
                if action_forbidden(doc, act) {
                    d.remove(b"A");
                    notes.changes.insert("actions");
                }
            }
            let rect: Vec<f32> = d
                .get(b"Rect")
                .ok()
                .and_then(|r| get(doc, r).as_array().ok())
                .map(|a| a.iter().filter_map(|v| v.as_float().ok()).collect())
                .unwrap_or_default();
            let zero = rect.len() == 4 && ((rect[2] - rect[0]).abs() < 0.01 || (rect[3] - rect[1]).abs() < 0.01);
            if !matches!(sub.as_slice(), b"Popup" | b"Link") && !zero {
                match d.get(b"AP").ok().map(|ap| get(doc, ap).clone()) {
                    Some(Object::Dictionary(mut ap)) if ap.has(b"N") => {
                        if ap.remove(b"D").is_some() | ap.remove(b"R").is_some() {
                            d.set("AP", Object::Dictionary(ap));
                        }
                    }
                    _ if sub == b"Widget" => {
                        // Form field without an appearance: give it an empty one.
                        let (w, h) = if rect.len() == 4 { ((rect[2] - rect[0]).abs(), (rect[3] - rect[1]).abs()) } else { (1.0, 1.0) };
                        let n = doc.add_object(Stream::new(
                            dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), Object::Real(w), Object::Real(h)] },
                            Vec::new(),
                        ));
                        d.set("AP", dictionary! { "N" => n });
                        blank_appearances += 1;
                    }
                    _ => {
                        removed_annots += 1;
                        continue;
                    }
                }
            }
            doc.objects.insert(aid, Object::Dictionary(d));
            keep.push(Object::Reference(aid));
        }
        match arr_id {
            Some(r) => {
                doc.objects.insert(r, Object::Array(keep));
            }
            None => {
                doc.get_dictionary_mut(pid)?.set("Annots", Object::Array(keep));
            }
        }
        if doc.get_dictionary_mut(pid)?.remove(b"AA").is_some() {
            notes.changes.insert("actions");
        }
    }
    if removed_annots > 0 {
        notes.changes.insert("annotations");
        notes.warnings.push(format!(
            "{removed_annots} annotation(s) that PDF/A does not allow (multimedia, attachments, or without appearance) were removed"
        ));
    }
    if blank_appearances > 0 {
        notes.warnings.push(format!("{blank_appearances} form field(s) without an appearance were given an empty one"));
    }

    // Object-level fixes.
    let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
    let mut fonts = Vec::new();
    for id in ids {
        let Some(obj) = doc.objects.get_mut(&id) else { continue };
        let dict = match obj {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => continue,
        };
        if dict.remove(b"TR").is_some() {
            notes.changes.insert("transfer");
        }
        if dict.get(b"TR2").ok().and_then(name_of) != Some(b"Default") && dict.has(b"TR2") {
            dict.set("TR2", Object::Name(b"Default".to_vec()));
            notes.changes.insert("transfer");
        }
        let sub = dict.get(b"Subtype").ok().and_then(name_of).map(|s| s.to_vec());
        if sub.as_deref() == Some(b"Image") {
            if dict.get(b"Interpolate").ok().and_then(|i| i.as_bool().ok()) == Some(true) {
                dict.set("Interpolate", false);
                notes.changes.insert("images");
            }
            if dict.remove(b"Alternates").is_some() | dict.remove(b"OPI").is_some() {
                notes.changes.insert("images");
            }
        }
        if sub.as_deref() == Some(b"Form") {
            dict.remove(b"OPI");
        }
        if dict.get(b"S").ok().and_then(name_of) == Some(b"JavaScript") && dict.has(b"JS") {
            dict.set("S", Object::Name(b"GoTo".to_vec()));
            dict.remove(b"JS");
            dict.set("D", Object::Array(vec![]));
            notes.changes.insert("javascript");
        }
        if dict.get(b"Type").ok().and_then(name_of) == Some(b"Font") {
            fonts.push(id);
        }
    }
    // Outline items: forbidden actions are dropped.
    let outline_ids: Vec<ObjectId> = doc
        .objects
        .iter()
        .filter_map(|(id, o)| o.as_dict().ok().filter(|d| d.has(b"Title") && d.has(b"Parent") && d.has(b"A")).map(|_| *id))
        .collect();
    for id in outline_ids {
        let a = doc.get_dictionary(id)?.get(b"A")?.clone();
        if action_forbidden(doc, &a) {
            doc.get_dictionary_mut(id)?.remove(b"A");
            notes.changes.insert("actions");
        }
    }
    for id in fonts {
        if let Some(used) = embed_system_font(doc, id, notes)? {
            notes.fonts.push(used);
            notes.changes.insert("fonts");
        }
    }

    write_metadata(doc, root, now)?;
    notes.changes.insert("metadata");
    Ok(())
}

/// Convert to PDF/A-2b and validate with veraPDF. On validation failure no file is
/// produced and the error lists the failed rules.
pub fn convert(q: &Qpdf, vp: &VeraPdf, src: &Source, out: &Path, now: i64, ctx: &JobContext) -> Result<(OpOutput, PdfaReport)> {
    let norm = ctx.temp_path("pdfa-normalized", "pdf");
    q.normalize_for_pdfa(src, &norm, ctx)?;
    ctx.check_cancelled()?;
    let mut doc = Document::load(&norm)?;
    let pages = doc.get_pages().len() as u32;
    let mut notes = Notes::default();
    fix(&mut doc, &mut notes, now)?;
    let fixed = ctx.temp_path("pdfa-fixed", "pdf");
    doc.save(&fixed).map_err(|e| EngineError::failed("lopdf", e))?;
    drop(doc);
    let candidate = ctx.temp_path("pdfa-candidate", "pdf");
    q.rewrite(&fixed, &candidate, ctx)?;
    ctx.check_cancelled()?;
    let v = verapdf::validate(vp, &candidate, "2b", ctx)?;
    let report = PdfaReport {
        flavour: "PDF/A-2b".into(),
        validator: v.validator.clone(),
        compliant: v.compliant,
        embedded_fonts: notes.fonts.clone(),
        changes: notes.changes.iter().map(|s| s.to_string()).collect(),
        failed_rules: v.failed_rules.clone(),
    };
    if !v.compliant {
        let rules: Vec<String> = v
            .failed_rules
            .iter()
            .take(6)
            .map(|r| format!("{}-{} {}", r.clause, r.test_number, r.example.as_deref().unwrap_or(&r.description)))
            .collect();
        return Err(EngineError::OutputInvalid(format!(
            "the converted file is not PDF/A-2b compliant according to {}; nothing was saved. Failed rules: {}",
            v.validator,
            rules.join(" | ")
        )));
    }
    std::fs::rename(&candidate, out).or_else(|_| std::fs::copy(&candidate, out).map(|_| ()))?;
    let mut warnings = notes.warnings;
    warnings
        .push(format!("validated as PDF/A-2b by {} (level B: visual appearance; text extraction is not part of this level)", v.validator));
    if !notes.fonts.is_empty() {
        warnings.push(format!("fonts were embedded from this computer's font folder: {}", notes.fonts.join(", ")));
    }
    Ok((OpOutput::single(out, warnings, pages), report))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn winansi_and_font_mapping() {
        assert_eq!(winansi(b'A'), Some('A'));
        assert_eq!(winansi(0x80), Some('€'));
        assert_eq!(winansi(0x81), None);
        assert_eq!(winansi(0xE9), Some('é'));
        assert_eq!(family_files("Helvetica").unwrap()[0], "arial");
        assert_eq!(family_files("TimesNewRomanPS").unwrap()[1], "timesbd");
        assert_eq!(style_index("Helvetica-BoldOblique"), 3);
        assert_eq!(style_index("Times-Italic"), 2);
        assert!(family_files("ZapfDingbats").is_none());
    }
}
