//! PresentationML (PPTX) writer: one slide per page. In editable mode the slide shows the
//! page rendered *without its text* as a background picture and every text line as a
//! real, editable text box at its original position. Image-only mode is explicit.

use std::path::Path;

use super::extract::Rect;
use super::layout::{Align, Line};
use super::ooxml::{esc, family, hex, write_package, XML_DECL};
use crate::Result;

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

/// One text box: lines in logical order, box in page display space (points).
pub struct TextBox {
    pub r: Rect,
    pub lines: Vec<Line>,
    pub align: Align,
    pub rtl: bool,
}

pub struct Slide {
    pub page_w: f32,
    pub page_h: f32,
    /// JPEG or PNG background (full page), with `true` for JPEG.
    pub background: Option<(Vec<u8>, bool)>,
    pub boxes: Vec<TextBox>,
}

const EMU: f32 = 12700.0;

fn grp() -> &'static str {
    r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#
}

fn line_runs(l: &Line, scale: f32) -> String {
    let mut s = String::new();
    for (i, w) in l.words.iter().enumerate() {
        let sz = ((w.size * scale * 100.0).round() as i64).clamp(100, 400_000);
        let f = esc(&family(&w.font));
        let text = if i + 1 < l.words.len() { format!("{} ", w.text) } else { w.text.clone() };
        s.push_str(&format!(
            r#"<a:r><a:rPr lang="{}" sz="{sz}" b="{}" i="{}" dirty="0"><a:solidFill><a:srgbClr val="{}"/></a:solidFill><a:latin typeface="{f}"/><a:cs typeface="{f}"/></a:rPr><a:t>{}</a:t></a:r>"#,
            if w.rtl { "ar-SA" } else { "en-US" },
            u8::from(w.bold),
            u8::from(w.italic),
            hex(w.color),
            esc(&text)
        ));
    }
    s
}

fn box_xml(b: &TextBox, id: usize, scale: f32, off: (f32, f32)) -> String {
    let pad = 0.06 * b.r.w() + 4.0;
    let x = ((b.r.x0 - if b.rtl { pad } else { 0.0 }) * scale + off.0).max(0.0);
    let (y, w, h) = (b.r.y0 * scale + off.1, (b.r.w() + pad) * scale, b.r.h() * scale);
    let algn = match (b.align, b.rtl) {
        (Align::Center, _) => "ctr",
        (Align::End, false) | (Align::Start, true) | (Align::Justify, true) => "r",
        _ => "l",
    };
    let pitch = if b.lines.len() > 1 { (b.lines.last().unwrap().r.y0 - b.lines[0].r.y0) / (b.lines.len() - 1) as f32 } else { 0.0 };
    let mut paras = String::new();
    for l in &b.lines {
        let ln = if pitch > 0.0 {
            format!(r#"<a:lnSpc><a:spcPts val="{}"/></a:lnSpc>"#, ((pitch * scale * 100.0).round() as i64).clamp(100, 158_400))
        } else {
            String::new()
        };
        paras.push_str(&format!(
            r#"<a:p><a:pPr algn="{algn}"{}>{ln}</a:pPr>{}</a:p>"#,
            if b.rtl { r#" rtl="1""# } else { "" },
            line_runs(l, scale)
        ));
    }
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Text {id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap="none" lIns="0" tIns="0" rIns="0" bIns="0" anchor="t"><a:noAutofit/></a:bodyPr><a:lstStyle/>{paras}</p:txBody></p:sp>"#,
        (x * EMU) as i64,
        (y * EMU) as i64,
        ((w * EMU) as i64).max(12700),
        ((h * EMU) as i64).max(12700)
    )
}

const THEME: &str = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="PDF Studio"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Office"><a:majorFont><a:latin typeface="Calibri Light"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme><a:fmtScheme name="Office"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#;

/// Slide size (EMU) from the first page, kept inside PowerPoint's 1–56 inch limits.
fn slide_size(first: (f32, f32)) -> (i64, i64) {
    let (w, h) = (first.0 * EMU, first.1 * EMU);
    let (min, max) = (914_400.0f32, 51_206_400.0f32);
    let s = (max / w.max(h)).min(1.0).max(min / w.min(h));
    ((w * s) as i64, (h * s) as i64)
}

pub fn write(slides: &[Slide], out: &Path) -> Result<()> {
    let (cx, cy) = slide_size(slides.first().map(|s| (s.page_w, s.page_h)).unwrap_or((960.0, 540.0)));
    let rel_ns = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut ct = format!(
        r#"{XML_DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="jpeg" ContentType="image/jpeg"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/><Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>"#
    );
    let mut pres_rels = format!(
        r#"{XML_DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdM" Type="{rel_ns}/slideMaster" Target="slideMasters/slideMaster1.xml"/><Relationship Id="rIdT" Type="{rel_ns}/theme" Target="theme/theme1.xml"/>"#
    );
    let mut sld_ids = String::new();
    for (i, s) in slides.iter().enumerate() {
        let n = i + 1;
        // Fit the page into the slide (pages of other sizes are letterboxed).
        let scale = (cx as f32 / (s.page_w * EMU)).min(cy as f32 / (s.page_h * EMU));
        let off = ((cx as f32 / EMU - s.page_w * scale) / 2.0, (cy as f32 / EMU - s.page_h * scale) / 2.0);
        let mut tree = String::from(grp());
        let mut srels = format!(
            r#"{XML_DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel_ns}/slideLayout" Target="../slideLayouts/slideLayout1.xml"/>"#
        );
        let mut id = 2;
        if let Some((bytes, jpeg)) = &s.background {
            let ext = if *jpeg { "jpeg" } else { "png" };
            let media = format!("ppt/media/page{n}.{ext}");
            parts.push((media, bytes.clone()));
            srels.push_str(&format!(r#"<Relationship Id="rId2" Type="{rel_ns}/image" Target="../media/page{n}.{ext}"/>"#));
            tree.push_str(&format!(
                r#"<p:pic><p:nvPicPr><p:cNvPr id="{id}" name="Page {n}" descr="Page {n} without text"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId2"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>"#,
                (off.0 * EMU) as i64,
                (off.1 * EMU) as i64,
                (s.page_w * scale * EMU) as i64,
                (s.page_h * scale * EMU) as i64
            ));
            id += 1;
        }
        for b in &s.boxes {
            tree.push_str(&box_xml(b, id, scale, off));
            id += 1;
        }
        srels.push_str("</Relationships>");
        let slide = format!(
            r#"{XML_DECL}<p:sld {NS}><p:cSld><p:spTree>{tree}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#
        );
        parts.push((format!("ppt/slides/slide{n}.xml"), slide.into_bytes()));
        parts.push((format!("ppt/slides/_rels/slide{n}.xml.rels"), srels.into_bytes()));
        ct.push_str(&format!(r#"<Override PartName="/ppt/slides/slide{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#));
        pres_rels.push_str(&format!(r#"<Relationship Id="rIdS{n}" Type="{rel_ns}/slide" Target="slides/slide{n}.xml"/>"#));
        sld_ids.push_str(&format!(r#"<p:sldId id="{}" r:id="rIdS{n}"/>"#, 255 + n));
    }
    ct.push_str("</Types>");
    pres_rels.push_str("</Relationships>");
    let presentation = format!(
        r#"{XML_DECL}<p:presentation {NS} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rIdM"/></p:sldMasterIdLst><p:sldIdLst>{sld_ids}</p:sldIdLst><p:sldSz cx="{cx}" cy="{cy}"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#
    );
    let master = format!(
        r#"{XML_DECL}<p:sldMaster {NS}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree>{}</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles></p:sldMaster>"#,
        grp()
    );
    let layout = format!(
        r#"{XML_DECL}<p:sldLayout {NS} type="blank" preserve="1"><p:cSld name="Blank"><p:spTree>{}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#,
        grp()
    );
    let mut all: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        (
            "_rels/.rels".into(),
            format!(r#"{XML_DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel_ns}/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#).into_bytes(),
        ),
        ("ppt/presentation.xml".into(), presentation.into_bytes()),
        ("ppt/_rels/presentation.xml.rels".into(), pres_rels.into_bytes()),
        ("ppt/slideMasters/slideMaster1.xml".into(), master.into_bytes()),
        (
            "ppt/slideMasters/_rels/slideMaster1.xml.rels".into(),
            format!(r#"{XML_DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel_ns}/slideLayout" Target="../slideLayouts/slideLayout1.xml"/><Relationship Id="rId2" Type="{rel_ns}/theme" Target="../theme/theme1.xml"/></Relationships>"#).into_bytes(),
        ),
        ("ppt/slideLayouts/slideLayout1.xml".into(), layout.into_bytes()),
        (
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(),
            format!(r#"{XML_DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel_ns}/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>"#).into_bytes(),
        ),
        ("ppt/theme/theme1.xml".into(), format!("{XML_DECL}{THEME}").into_bytes()),
    ];
    all.extend(parts);
    write_package(out, &all)
}
