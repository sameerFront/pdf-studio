//! WordprocessingML (DOCX) writer: flowing, editable paragraphs, headings, tables and
//! inline pictures, one PDF page per Word page (page or section breaks).

use std::path::Path;

use super::extract::{PageData, RImage};
use super::layout::{Align, Block, Layout, Line, Para, Table, Word};
use super::ooxml::{esc, family, hex, write_package, XML_DECL};
use crate::Result;

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#;

fn tw(pt: f32) -> i64 {
    (pt * 20.0).round() as i64
}
fn emu(pt: f32) -> i64 {
    (pt * 12700.0).round() as i64
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DocxStats {
    pub paragraphs: usize,
    pub headings: usize,
    pub tables: usize,
    pub images: usize,
}

struct Ctx {
    media: Vec<(String, Vec<u8>)>,
    stats: DocxStats,
    text_width: f32,
}

fn run_props(w: &Word, rtl_para: bool) -> String {
    let f = esc(&family(&w.font));
    let mut s = format!(r#"<w:rPr><w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:cs="{f}"/>"#);
    if w.bold {
        s.push_str("<w:b/><w:bCs/>");
    }
    if w.italic {
        s.push_str("<w:i/><w:iCs/>");
    }
    if w.color != [0, 0, 0] {
        s.push_str(&format!(r#"<w:color w:val="{}"/>"#, hex(w.color)));
    }
    let hp = (w.size * 2.0).round().clamp(2.0, 3276.0) as i64;
    s.push_str(&format!(r#"<w:sz w:val="{hp}"/><w:szCs w:val="{hp}"/>"#));
    if w.rtl || rtl_para {
        s.push_str("<w:rtl/>");
    }
    s.push_str("</w:rPr>");
    s
}

fn same_style(a: &Word, b: &Word) -> bool {
    a.bold == b.bold
        && a.italic == b.italic
        && a.color == b.color
        && (a.size - b.size).abs() < 0.6
        && family(&a.font) == family(&b.font)
        && a.rtl == b.rtl
}

/// Runs for a sequence of lines joined into one flowing paragraph.
fn runs(lines: &[Line], rtl_para: bool) -> String {
    let mut words: Vec<(&Word, bool)> = Vec::new(); // (word, glue-without-space)
    for (li, l) in lines.iter().enumerate() {
        for (wi, w) in l.words.iter().enumerate() {
            let hyphen_join = wi == 0 && li > 0 && lines[li - 1].words.last().is_some_and(|p| p.text.ends_with('\u{ad}'));
            words.push((w, hyphen_join));
        }
    }
    let mut out = String::new();
    let mut i = 0;
    while i < words.len() {
        let first = words[i].0;
        let mut text = String::new();
        let mut j = i;
        while j < words.len() && same_style(first, words[j].0) {
            if j > i && !words[j].1 {
                text.push(' ');
            }
            text.push_str(words[j].0.text.trim_end_matches('\u{ad}'));
            j += 1;
        }
        if j < words.len() && !words[j].1 {
            text.push(' ');
        }
        out.push_str(&format!(r#"<w:r>{}<w:t xml:space="preserve">{}</w:t></w:r>"#, run_props(first, rtl_para), esc(&text)));
        i = j;
    }
    out
}

fn para_xml(p: &Para, prefix_run: &str, c: &mut Ctx) -> String {
    c.stats.paragraphs += 1;
    let mut ppr = String::new();
    if p.heading > 0 {
        c.stats.headings += 1;
        ppr.push_str(&format!(r#"<w:pStyle w:val="Heading{}"/>"#, p.heading));
    }
    if p.rtl {
        ppr.push_str("<w:bidi/>");
    }
    let line = if p.lines.len() > 1 {
        let pitch = (p.lines.last().unwrap().r.y0 - p.lines[0].r.y0) / (p.lines.len() - 1) as f32;
        let m = (pitch / (1.15 * p.size)).clamp(1.0, 2.5);
        (240.0 * m).round() as i64
    } else {
        240
    };
    ppr.push_str(&format!(r#"<w:spacing w:before="0" w:after="{}" w:line="{line}" w:lineRule="auto"/>"#, tw(p.space_after.min(36.0))));
    if p.indent > 1.0 || p.first_indent.abs() > 1.0 {
        // In OOXML (transitional) "left" is the leading edge for right-to-left paragraphs.
        let start = tw(p.indent.min(c.text_width * 0.6));
        let first = if p.first_indent >= 0.0 {
            format!(r#" w:firstLine="{}""#, tw(p.first_indent.min(c.text_width * 0.5)))
        } else {
            format!(r#" w:hanging="{}""#, tw((-p.first_indent).min(c.text_width * 0.5)))
        };
        ppr.push_str(&format!(r#"<w:ind w:left="{start}"{first}/>"#));
    }
    match p.align {
        Align::Center => ppr.push_str(r#"<w:jc w:val="center"/>"#),
        Align::End => ppr.push_str(r#"<w:jc w:val="right"/>"#),
        Align::Justify => ppr.push_str(r#"<w:jc w:val="both"/>"#),
        Align::Start => {}
    }
    format!("<w:p><w:pPr>{ppr}</w:pPr>{prefix_run}{}</w:p>", runs(&p.lines, p.rtl))
}

fn numeric(s: &str) -> bool {
    let t = s.trim().trim_matches(|c: char| "$€£%()+-−".contains(c));
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '.' || c == ' ') && t.chars().any(|c| c.is_ascii_digit())
}

fn table_xml(t: &Table, c: &mut Ctx) -> String {
    c.stats.tables += 1;
    let total: f32 = t.col_widths.iter().sum();
    let scale = if total > c.text_width { c.text_width / total } else { 1.0 };
    let mut widths: Vec<i64> = t.col_widths.iter().map(|w| tw(w * scale).max(200)).collect();
    let mut rows: Vec<Vec<Vec<Line>>> = t.cells.clone();
    if t.rtl {
        // bidiVisual shows the first column at the right: give it the rightmost cells.
        widths.reverse();
        rows.iter_mut().for_each(|r| r.reverse());
    }
    let mut s = String::from("<w:tbl><w:tblPr>");
    s.push_str(&format!(r#"<w:tblW w:w="{}" w:type="dxa"/>"#, widths.iter().sum::<i64>()));
    if t.rtl {
        s.push_str("<w:bidiVisual/>");
    }
    s.push_str(r#"<w:tblLayout w:type="fixed"/>"#);
    if t.ruled {
        s.push_str(r#"<w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="000000"/><w:left w:val="single" w:sz="4" w:space="0" w:color="000000"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="000000"/><w:right w:val="single" w:sz="4" w:space="0" w:color="000000"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="000000"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="000000"/></w:tblBorders>"#);
    }
    s.push_str(r#"<w:tblCellMar><w:left w:w="72" w:type="dxa"/><w:right w:w="72" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>"#);
    for w in &widths {
        s.push_str(&format!(r#"<w:gridCol w:w="{w}"/>"#));
    }
    s.push_str("</w:tblGrid>");
    let spans = t.logical_spans();
    for (ri, row) in rows.iter().enumerate() {
        s.push_str("<w:tr>");
        for (ci, cell) in row.iter().enumerate() {
            let span = spans.iter().find(|p| (p.row..p.row + p.rows).contains(&ri) && (p.col..p.col + p.cols).contains(&ci));
            if span.is_some_and(|p| ci > p.col) {
                continue; // covered by gridSpan
            }
            let cols = span.map_or(1, |p| p.cols);
            let mut pr = format!(r#"<w:tcW w:w="{}" w:type="dxa"/>"#, widths[ci..ci + cols].iter().sum::<i64>());
            if cols > 1 {
                pr.push_str(&format!(r#"<w:gridSpan w:val="{cols}"/>"#));
            }
            if let Some(p) = span.filter(|p| p.rows > 1) {
                pr.push_str(if ri == p.row { r#"<w:vMerge w:val="restart"/>"# } else { "<w:vMerge/>" });
            }
            s.push_str(&format!("<w:tc><w:tcPr>{pr}</w:tcPr>"));
            if cell.is_empty() {
                s.push_str("<w:p/>");
            } else {
                let rtl = cell.iter().filter(|l| l.rtl).count() * 2 > cell.len();
                let text: String = cell.iter().map(|l| l.text()).collect::<Vec<_>>().join(" ");
                let mut ppr = String::new();
                if rtl {
                    ppr.push_str("<w:bidi/>");
                }
                ppr.push_str(r#"<w:spacing w:before="0" w:after="0"/>"#);
                if numeric(&text) {
                    ppr.push_str(r#"<w:jc w:val="right"/>"#);
                }
                s.push_str(&format!("<w:p><w:pPr>{ppr}</w:pPr>{}</w:p>", runs(cell, rtl)));
            }
            s.push_str("</w:tc>");
        }
        s.push_str("</w:tr>");
    }
    s.push_str("</w:tbl>");
    // A paragraph after every table: Word requires one before a section end and it
    // keeps consecutive tables separate.
    s.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0"/></w:pPr></w:p>"#);
    s
}

fn image_xml(img: &RImage, prefix_run: &str, c: &mut Ctx) -> String {
    c.stats.images += 1;
    let n = c.media.len() + 1;
    let ext = if img.jpeg { "jpeg" } else { "png" };
    let name = format!("image{n}.{ext}");
    c.media.push((name.clone(), img.bytes.clone()));
    let rid = format!("rIdImg{n}");
    let scale = if img.r.w() > c.text_width { c.text_width / img.r.w() } else { 1.0 };
    let (cx, cy) = (emu(img.r.w() * scale).max(1), emu(img.r.h() * scale).max(1));
    format!(
        r#"<w:p><w:pPr><w:spacing w:before="0" w:after="120"/></w:pPr>{prefix_run}<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{n}" name="Picture {n}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name="{name}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
    )
}

fn sect_xml(w: f32, h: f32, m: [f32; 4]) -> String {
    let orient = if w > h { r#" w:orient="landscape""# } else { "" };
    format!(
        r#"<w:sectPr><w:pgSz w:w="{}" w:h="{}"{orient}/><w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="0" w:footer="0" w:gutter="0"/></w:sectPr>"#,
        tw(w),
        tw(h),
        tw(m[0]),
        tw(m[1]),
        tw(m[2]),
        tw(m[3])
    )
}

fn margins(pages: &[(PageData, Layout)]) -> [f32; 4] {
    let (mut t, mut r, mut b, mut l) = (f32::MAX, f32::MAX, f32::MAX, f32::MAX);
    for (p, lay) in pages {
        if let Some(c) = lay.content {
            t = t.min(c.y0);
            l = l.min(c.x0);
            r = r.min(p.w - c.x1);
            b = b.min(p.h - c.y1);
        }
    }
    let f = |v: f32| if v == f32::MAX { 72.0 } else { v.clamp(18.0, 90.0) };
    [f(t), f(r), f(b), f(l)]
}

const PAGE_BREAK: &str = r#"<w:r><w:br w:type="page"/></w:r>"#;

/// Write a DOCX for the analysed pages.
pub fn write(pages: &[(PageData, Layout)], out: &Path) -> Result<DocxStats> {
    let m = margins(pages);
    let first_w = pages.first().map(|p| p.0.w).unwrap_or(595.0);
    let mut c = Ctx { media: Vec::new(), stats: DocxStats::default(), text_width: (first_w - m[1] - m[3]).max(72.0) };
    let mut body = String::new();
    for (k, (p, lay)) in pages.iter().enumerate() {
        c.text_width = (p.w - m[1] - m[3]).max(72.0);
        let new_section = k > 0 && ((pages[k - 1].0.w - p.w).abs() > 1.0 || (pages[k - 1].0.h - p.h).abs() > 1.0);
        let mut prefix = if k > 0 && !new_section { PAGE_BREAK } else { "" };
        if lay.blocks.is_empty() {
            body.push_str(&format!("<w:p>{prefix}</w:p>"));
        }
        for b in &lay.blocks {
            match b {
                Block::Para(para) => body.push_str(&para_xml(para, prefix, &mut c)),
                Block::Image(i) => body.push_str(&image_xml(&p.images[*i], prefix, &mut c)),
                Block::Table(t) => {
                    if !prefix.is_empty() {
                        body.push_str(&format!("<w:p>{prefix}</w:p>"));
                    }
                    body.push_str(&table_xml(t, &mut c));
                }
            }
            prefix = "";
        }
        let next_differs = pages.get(k + 1).is_some_and(|n| (n.0.w - p.w).abs() > 1.0 || (n.0.h - p.h).abs() > 1.0);
        if next_differs {
            body.push_str(&format!("<w:p><w:pPr>{}</w:pPr></w:p>", sect_xml(p.w, p.h, m)));
        }
    }
    let (lw, lh) = pages.last().map(|p| (p.0.w, p.0.h)).unwrap_or((595.0, 842.0));
    let document = format!("{XML_DECL}<w:document {NS}><w:body>{body}{}</w:body></w:document>", sect_xml(lw, lh, m));

    let mut rels = String::from(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
    );
    for (i, (name, _)) in c.media.iter().enumerate() {
        rels.push_str(&format!(r#"<Relationship Id="rIdImg{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/{name}"/>"#, i + 1));
    }
    rels.push_str("</Relationships>");

    let body_size = pages.iter().map(|p| p.1.body_size).find(|s| *s > 0.0).unwrap_or(11.0);
    let hp = (body_size * 2.0).round() as i64;
    let styles = format!(
        r#"{XML_DECL}<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Calibri" w:cs="Arial"/><w:sz w:val="{hp}"/><w:szCs w:val="{hp}"/><w:lang w:val="en-US" w:eastAsia="en-US" w:bidi="ar-SA"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val="0"/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val="1"/></w:pPr></w:style><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style></w:styles>"#
    );
    let content_types = format!(
        r#"{XML_DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="jpeg" ContentType="image/jpeg"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#
    );
    let root_rels = format!(
        r#"{XML_DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#
    );
    let mut parts: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), content_types.into_bytes()),
        ("_rels/.rels".into(), root_rels.into_bytes()),
        ("word/document.xml".into(), document.into_bytes()),
        ("word/styles.xml".into(), styles.into_bytes()),
        ("word/_rels/document.xml.rels".into(), format!("{XML_DECL}{rels}").into_bytes()),
    ];
    for (name, data) in c.media {
        parts.push((format!("word/media/{name}"), data));
    }
    write_package(out, &parts)?;
    Ok(c.stats)
}
