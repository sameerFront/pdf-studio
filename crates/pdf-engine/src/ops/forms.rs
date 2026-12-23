//! AcroForm filling. Fields are enumerated and filled with lopdf; appearance streams for
//! text and choice fields are generated with the bundled shaping engine (so Arabic values
//! render correctly), check boxes / radio buttons switch their existing appearance states.
//! XFA forms are not supported (reported); optional flattening uses PDFium.

use std::path::Path;

use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use serde::{Deserialize, Serialize};

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::ops::info::{decode_pdf_string, encode_pdf_string};
use crate::ops::OpOutput;
use crate::qpdf::Secret;
use crate::text_layout::{self, Align, FontEmbedder};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldKind {
    Text,
    Checkbox,
    Radio,
    Choice,
    Signature,
    Button,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldInfo {
    pub name: String,
    pub kind: FieldKind,
    pub value: Option<String>,
    pub options: Vec<String>,
    pub read_only: bool,
    pub multiline: bool,
    pub page: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormInfo {
    pub fields: Vec<FieldInfo>,
    pub has_xfa: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldValue {
    pub name: String,
    /// Text / choice value, or the export state for radio groups.
    #[serde(default)]
    pub text: Option<String>,
    /// For check boxes.
    #[serde(default)]
    pub checked: Option<bool>,
}

struct FieldNode {
    id: ObjectId,
    name: String,
    ft: Option<Vec<u8>>,
    ff: i64,
    widgets: Vec<ObjectId>,
}

fn acroform(doc: &Document) -> Option<Dictionary> {
    let c = doc.catalog().ok()?;
    let o = c.get(b"AcroForm").ok()?;
    doc.dereference(o).ok()?.1.as_dict().ok().cloned()
}

fn walk(doc: &Document, id: ObjectId, parent_name: &str, ft: Option<Vec<u8>>, ff: i64, out: &mut Vec<FieldNode>, depth: u32) {
    if depth > 32 {
        return;
    }
    let Ok(d) = doc.get_dictionary(id) else { return };
    let partial = d.get(b"T").ok().and_then(|o| o.as_str().ok()).map(decode_pdf_string);
    let name = match (&partial, parent_name.is_empty()) {
        (Some(p), true) => p.clone(),
        (Some(p), false) => format!("{parent_name}.{p}"),
        (None, _) => parent_name.to_string(),
    };
    let ft = d.get(b"FT").ok().and_then(|o| o.as_name().ok()).map(|n| n.to_vec()).or(ft);
    let ff = d.get(b"Ff").ok().and_then(|o| o.as_i64().ok()).unwrap_or(ff);
    let kids: Vec<ObjectId> = d
        .get(b"Kids")
        .ok()
        .and_then(|o| o.as_array().ok())
        .map(|a| a.iter().filter_map(|k| k.as_reference().ok()).collect())
        .unwrap_or_default();
    // Kids that have /T are child fields; kids without /T are widgets of this field.
    let (field_kids, widget_kids): (Vec<ObjectId>, Vec<ObjectId>) =
        kids.into_iter().partition(|k| doc.get_dictionary(*k).map(|kd| kd.has(b"T")).unwrap_or(false));
    if partial.is_some() || !widget_kids.is_empty() {
        let mut widgets = widget_kids;
        if d.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) == Some(b"Widget".as_slice()) {
            widgets.push(id);
        }
        if !widgets.is_empty() || field_kids.is_empty() {
            out.push(FieldNode { id, name: name.clone(), ft: ft.clone(), ff, widgets });
        }
    }
    for k in field_kids {
        walk(doc, k, &name, ft.clone(), ff, out, depth + 1);
    }
}

fn fields(doc: &Document) -> Vec<FieldNode> {
    let mut out = Vec::new();
    if let Some(af) = acroform(doc) {
        if let Ok(arr) = af.get(b"Fields").and_then(|o| doc.dereference(o).map(|(_, o)| o.clone())).and_then(|o| o.as_array().cloned()) {
            for f in arr {
                if let Ok(id) = f.as_reference() {
                    walk(doc, id, "", None, 0, &mut out, 0);
                }
            }
        }
    }
    out
}

fn kind_of(ft: Option<&[u8]>, ff: i64) -> FieldKind {
    match ft {
        Some(b"Tx") => FieldKind::Text,
        Some(b"Ch") => FieldKind::Choice,
        Some(b"Sig") => FieldKind::Signature,
        Some(b"Btn") if ff & (1 << 16) != 0 => FieldKind::Button,
        Some(b"Btn") if ff & (1 << 15) != 0 => FieldKind::Radio,
        Some(b"Btn") => FieldKind::Checkbox,
        _ => FieldKind::Unknown,
    }
}

fn on_state(doc: &Document, widget: ObjectId) -> Option<Vec<u8>> {
    let w = doc.get_dictionary(widget).ok()?;
    let ap = doc.dereference(w.get(b"AP").ok()?).ok()?.1.as_dict().ok()?;
    let n = doc.dereference(ap.get(b"N").ok()?).ok()?.1.as_dict().ok()?;
    n.iter().map(|(k, _)| k.clone()).find(|k| k.as_slice() != b"Off")
}

fn page_of_widget(doc: &Document, widget: ObjectId) -> Option<u32> {
    let pages = doc.get_pages();
    if let Some(p) = doc.get_dictionary(widget).ok().and_then(|w| w.get(b"P").ok()).and_then(|o| o.as_reference().ok()) {
        if let Some((n, _)) = pages.iter().find(|(_, id)| **id == p) {
            return Some(*n);
        }
    }
    for (n, pid) in &pages {
        if let Ok(Object::Array(a)) =
            doc.get_dictionary(*pid).and_then(|d| d.get(b"Annots")).and_then(|o| doc.dereference(o).map(|(_, o)| o.clone()))
        {
            if a.iter().any(|o| o.as_reference().ok() == Some(widget)) {
                return Some(*n);
            }
        }
    }
    None
}

pub fn list(input: &Path, password: Option<&Secret>) -> Result<FormInfo> {
    let doc = crate::ops::info::load_lopdf(input, password)?;
    let has_xfa = acroform(&doc).map(|a| a.has(b"XFA")).unwrap_or(false);
    let mut out = Vec::new();
    for f in fields(&doc) {
        let d = doc.get_dictionary(f.id).ok();
        let kind = kind_of(f.ft.as_deref(), f.ff);
        let value = d.and_then(|d| d.get(b"V").ok()).and_then(|o| match doc.dereference(o).ok()?.1 {
            Object::String(s, _) => Some(decode_pdf_string(s)),
            Object::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
            _ => None,
        });
        let mut options: Vec<String> = d
            .and_then(|d| d.get(b"Opt").ok())
            .and_then(|o| doc.dereference(o).ok().map(|(_, o)| o.clone()))
            .and_then(|o| o.as_array().ok().cloned())
            .map(|a| {
                a.iter()
                    .filter_map(|e| match e {
                        Object::String(s, _) => Some(decode_pdf_string(s)),
                        Object::Array(pair) => pair.get(1).and_then(|o| o.as_str().ok()).map(decode_pdf_string),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        if kind == FieldKind::Radio || kind == FieldKind::Checkbox {
            for w in &f.widgets {
                if let Some(s) = on_state(&doc, *w) {
                    let s = String::from_utf8_lossy(&s).into_owned();
                    if !options.contains(&s) {
                        options.push(s);
                    }
                }
            }
        }
        out.push(FieldInfo {
            name: f.name.clone(),
            kind,
            value,
            options,
            read_only: f.ff & 1 != 0,
            multiline: kind == FieldKind::Text && f.ff & (1 << 12) != 0,
            page: f.widgets.first().and_then(|w| page_of_widget(&doc, *w)),
        });
    }
    Ok(FormInfo { fields: out, has_xfa })
}

fn rect(doc: &Document, widget: ObjectId) -> Option<[f32; 4]> {
    let w = doc.get_dictionary(widget).ok()?;
    let a = w.get(b"Rect").ok()?.as_array().ok()?;
    let v: Vec<f32> = a.iter().filter_map(|o| o.as_float().ok()).collect();
    (v.len() == 4).then(|| [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

fn da_size(doc: &Document, field: ObjectId, af: &Dictionary) -> f32 {
    let da = doc
        .get_dictionary(field)
        .ok()
        .and_then(|d| d.get(b"DA").ok())
        .or_else(|| af.get(b"DA").ok())
        .and_then(|o| o.as_str().ok())
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default();
    let toks: Vec<&str> = da.split_whitespace().collect();
    toks.iter().position(|t| *t == "Tf").and_then(|i| i.checked_sub(1)).and_then(|i| toks[i].parse::<f32>().ok()).unwrap_or(0.0)
}

pub fn fill(
    input: &Path,
    password: Option<&Secret>,
    values: &[FieldValue],
    flatten: bool,
    out: &Path,
    ctx: &JobContext,
) -> Result<OpOutput> {
    let mut doc = crate::ops::overlay::load_for_edit(input, password)?;
    let af = acroform(&doc).ok_or_else(|| EngineError::InvalidInput("this PDF has no fillable form fields".into()))?;
    let mut warnings = Vec::new();
    if af.has(b"XFA") {
        warnings.push("XFA form data is not supported and was removed; the AcroForm fields were filled".into());
    }
    let all = fields(&doc);
    let mut fonts = FontEmbedder::new();
    let mut pending: Vec<(ObjectId, String)> = Vec::new(); // (widget, appearance content)
    for v in values {
        let f = all.iter().find(|f| f.name == v.name).ok_or_else(|| EngineError::InvalidInput(format!("unknown field '{}'", v.name)))?;
        if f.ff & 1 != 0 {
            return Err(EngineError::InvalidInput(format!("field '{}' is read-only", v.name)));
        }
        match kind_of(f.ft.as_deref(), f.ff) {
            FieldKind::Text | FieldKind::Choice => {
                let text = v.text.clone().unwrap_or_default();
                if text.chars().count() > 10_000 {
                    return Err(EngineError::InvalidInput("value is too long".into()));
                }
                if let Some(max) = doc.get_dictionary(f.id).ok().and_then(|d| d.get(b"MaxLen").ok()).and_then(|o| o.as_i64().ok()) {
                    if text.chars().count() as i64 > max {
                        return Err(EngineError::InvalidInput(format!("'{}' allows at most {max} characters", v.name)));
                    }
                }
                doc.get_dictionary_mut(f.id)?.set("V", encode_pdf_string(&text));
                let size0 = da_size(&doc, f.id, &af);
                let multiline = f.ff & (1 << 12) != 0;
                for w in &f.widgets {
                    let Some(r) = rect(&doc, *w) else { continue };
                    let (bw, bh) = (r[2] - r[0], r[3] - r[1]);
                    let size = if size0 > 0.0 { size0 } else { (bh * 0.65).clamp(4.0, 12.0) };
                    let rtl = text_layout::is_rtl_text(&text);
                    let mut s = String::from("/Tx BMC\nq 1 1 ");
                    s.push_str(&format!("{} {} re W n\n0 0 0 rg\n", text_layout::fmt(bw - 2.0), text_layout::fmt(bh - 2.0)));
                    let lines: Vec<String> =
                        if multiline { text_layout::wrap(&text, size, bw - 4.0) } else { vec![text.replace(['\n', '\r'], " ")] };
                    let (asc, desc) = text_layout::line_metrics();
                    for (i, line) in lines.iter().enumerate() {
                        let shaped = text_layout::shape_line(line);
                        fonts.record(&shaped);
                        let y = if multiline {
                            bh - 2.0 - asc * size - i as f32 * size * 1.15
                        } else {
                            (bh - (asc - desc) * size) / 2.0 - desc * size
                        };
                        let (x, al) = if rtl { (bw - 2.0, Align::Right) } else { (2.0, Align::Left) };
                        s.push_str(&text_layout::draw_line_ops(&shaped, x, y, size, al));
                    }
                    s.push_str("Q\nEMC\n");
                    pending.push((*w, s));
                }
            }
            FieldKind::Checkbox => {
                let on = v.checked.unwrap_or(false);
                for w in &f.widgets {
                    let state = if on { on_state(&doc, *w).unwrap_or_else(|| b"Yes".to_vec()) } else { b"Off".to_vec() };
                    doc.get_dictionary_mut(*w)?.set("AS", Object::Name(state.clone()));
                    doc.get_dictionary_mut(f.id)?.set("V", Object::Name(state));
                }
            }
            FieldKind::Radio => {
                let want = v.text.clone().unwrap_or_default();
                let mut matched = false;
                for w in &f.widgets {
                    let st = on_state(&doc, *w);
                    let is = st.as_deref() == Some(want.as_bytes());
                    matched |= is;
                    doc.get_dictionary_mut(*w)?.set("AS", Object::Name(if is { want.as_bytes().to_vec() } else { b"Off".to_vec() }));
                }
                if !matched {
                    return Err(EngineError::InvalidInput(format!("'{want}' is not an option of '{}'", v.name)));
                }
                doc.get_dictionary_mut(f.id)?.set("V", Object::Name(want.into_bytes()));
            }
            other => {
                return Err(EngineError::InvalidInput(format!("field '{}' ({other:?}) cannot be filled", v.name)));
            }
        }
        ctx.check_cancelled()?;
    }
    // Fonts + appearance streams
    let font_refs = fonts.embed(&mut doc)?;
    let mut fdict = Dictionary::new();
    for (n, id) in &font_refs {
        fdict.set(n.as_bytes().to_vec(), Object::Reference(*id));
    }
    for (w, content) in pending {
        let r = rect(&doc, w).unwrap_or([0.0, 0.0, 100.0, 20.0]);
        let ap = doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "BBox" => vec![0.into(), 0.into(), (r[2] - r[0]).into(), (r[3] - r[1]).into()],
                "Resources" => dictionary! { "Font" => fdict.clone() },
            },
            content.into_bytes(),
        ));
        doc.get_dictionary_mut(w)?.set("AP", dictionary! { "N" => ap });
    }
    // Our appearances are authoritative; drop XFA so readers use the AcroForm.
    let af_ref = doc.catalog()?.get(b"AcroForm").ok().and_then(|o| o.as_reference().ok());
    let afd = match af_ref {
        Some(id) => doc.get_dictionary_mut(id)?,
        None => doc.catalog_mut()?.get_mut(b"AcroForm")?.as_dict_mut()?,
    };
    afd.remove(b"XFA");
    afd.set("NeedAppearances", false);
    let pages = doc.get_pages().len() as u32;
    if flatten {
        let tmp = ctx.temp_path("filled", "pdf");
        doc.save(&tmp).map_err(|e| EngineError::failed("lopdf", e))?;
        let mut r = crate::ops::optimize::flatten(&tmp, None, out, ctx)?;
        r.warnings.extend(warnings);
        return Ok(r);
    }
    doc.save(out).map_err(|e| EngineError::failed("lopdf", e))?;
    if password.is_some() {
        warnings.push("the filled copy is not password protected".into());
    }
    Ok(OpOutput::single(out, warnings, pages))
}

/// Build a small AcroForm fixture: a text field, a check box and a 2-option radio group.
pub fn fixture_form() -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let page_id = doc.new_object_id();
    let helv = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
    let mk_state = |doc: &mut Document, on: bool| {
        let content = if on { b"0 0 0 rg 2 2 12 12 re f".to_vec() } else { b"0 0 0 RG 1 1 14 14 re S".to_vec() };
        doc.add_object(Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 16.into(), 16.into()] },
            content,
        ))
    };
    let name = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "T" => Object::string_literal("name"),
        "Rect" => vec![100.into(), 700.into(), 400.into(), 724.into()], "P" => page_id, "F" => 4,
        "DA" => Object::string_literal("/Helv 12 Tf 0 g"),
    });
    let on1 = mk_state(&mut doc, true);
    let off1 = mk_state(&mut doc, false);
    let agree = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Btn", "T" => Object::string_literal("agree"),
        "Rect" => vec![100.into(), 650.into(), 116.into(), 666.into()], "P" => page_id, "F" => 4,
        "V" => "Off", "AS" => "Off",
        "AP" => dictionary! { "N" => dictionary! { "Yes" => on1, "Off" => off1 } },
    });
    let radio = doc.new_object_id();
    let mut radio_kids = Vec::new();
    for (i, opt) in ["small", "large"].iter().enumerate() {
        let on = mk_state(&mut doc, true);
        let off = mk_state(&mut doc, false);
        let y = 600 - i as i64 * 30;
        let w = doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "Parent" => radio,
            "Rect" => vec![100.into(), y.into(), 116.into(), (y + 16).into()], "P" => page_id, "F" => 4, "AS" => "Off",
            "AP" => dictionary! { "N" => dictionary! { opt.to_string() => on, "Off" => off } },
        });
        radio_kids.push(Object::Reference(w));
    }
    doc.objects.insert(radio, Object::Dictionary(dictionary! { "FT" => "Btn", "Ff" => (1i64 << 15) | (1 << 14), "T" => Object::string_literal("size"), "V" => "Off", "Kids" => radio_kids.clone() }));
    let mut annots = vec![Object::Reference(name), Object::Reference(agree)];
    annots.extend(radio_kids);
    let content = doc.add_object(Stream::new(dictionary! {}, b"BT /F1 14 Tf 72 760 Td (Form fixture) Tj ET".to_vec()));
    doc.objects.insert(
        page_id,
        Object::Dictionary(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => helv } }, "Contents" => content, "Annots" => annots,
        }),
    );
    doc.objects
        .insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page_id)], "Count" => 1 }));
    let af = doc.add_object(dictionary! {
        "Fields" => vec![Object::Reference(name), Object::Reference(agree), Object::Reference(radio)],
        "DA" => Object::string_literal("/Helv 0 Tf 0 g"),
        "DR" => dictionary! { "Font" => dictionary! { "Helv" => helv } },
    });
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id, "AcroForm" => af });
    doc.trailer.set("Root", cat);
    let mut out = Vec::new();
    doc.save_to(&mut out).expect("form fixture");
    out
}
