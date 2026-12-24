//! SpreadsheetML (XLSX) writer. Text is always written as inline strings and numbers
//! as plain values: no cell is ever a formula, whatever the PDF text says.

use std::path::Path;

use super::layout::Span;
use super::ooxml::{esc, write_package, XML_DECL};
use crate::Result;

pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub rtl: bool,
    /// Merged cells in logical column order.
    pub merges: Vec<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Number(f64),
    Percent(f64),
}

/// Recognise plain numbers ("1,234.56", "(12)", "-3", "12%", "$ 5", Arabic-Indic digits).
/// Anything ambiguous (leading zeros, >15 digits, dates, codes) stays text.
pub fn parse_number(s: &str) -> Option<Value> {
    let mapped: String = s
        .trim()
        .chars()
        .map(|c| match c {
            '\u{660}'..='\u{669}' => char::from(b'0' + (c as u32 - 0x660) as u8),
            '\u{6f0}'..='\u{6f9}' => char::from(b'0' + (c as u32 - 0x6f0) as u8),
            '\u{66b}' => '.',
            '\u{66c}' => ',',
            '\u{2212}' => '-',
            c => c,
        })
        .collect();
    let mut t = mapped.trim();
    let mut neg = false;
    if t.starts_with('(') && t.ends_with(')') {
        neg = true;
        t = &t[1..t.len() - 1];
    }
    t = t.trim_matches(|c: char| c == '$' || c == '€' || c == '£' || c.is_whitespace());
    if let Some(r) = t.strip_prefix('-') {
        neg = !neg;
        t = r.trim_start();
    } else if let Some(r) = t.strip_prefix('+') {
        t = r;
    }
    let pct = t.ends_with('%');
    if pct {
        t = t[..t.len() - 1].trim_end();
    }
    if t.is_empty() || !t.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    let (int, frac) = match t.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (t, None),
    };
    if let Some(f) = frac {
        if f.is_empty() || !f.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
    }
    let int_ok = if int.contains(',') {
        let groups: Vec<&str> = int.split(',').collect();
        (1..=3).contains(&groups[0].len())
            && groups[1..].iter().all(|g| g.len() == 3)
            && groups.iter().all(|g| g.chars().all(|c| c.is_ascii_digit()))
    } else {
        int.chars().all(|c| c.is_ascii_digit())
    };
    let digits = int.replace(',', "");
    if !int_ok || digits.len() > 15 || (digits.len() > 1 && digits.starts_with('0')) {
        return None;
    }
    let v: f64 = format!("{digits}.{}", frac.unwrap_or("0")).parse().ok()?;
    let v = if neg { -v } else { v };
    Some(if pct { Value::Percent(v / 100.0) } else { Value::Number(v) })
}

fn col_name(mut i: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (i % 26) as u8);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

fn safe_sheet_name(n: &str, used: &mut Vec<String>) -> String {
    let base: String = n.chars().filter(|c| !"[]:*?/\\".contains(*c)).take(28).collect();
    let base = base.trim_matches('\'').trim().to_string();
    let base = if base.is_empty() { "Sheet".to_string() } else { base };
    let mut name = base.clone();
    let mut k = 2;
    while used.iter().any(|u| u.eq_ignore_ascii_case(&name)) {
        name = format!("{base} {k}");
        k += 1;
    }
    used.push(name.clone());
    name
}

fn sheet_xml(s: &Sheet) -> String {
    let ncols = s.rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut x = format!(
        r#"{XML_DECL}<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetViews><sheetView workbookViewId="0"{}/></sheetViews><sheetFormatPr defaultRowHeight="15"/>"#,
        if s.rtl { r#" rightToLeft="1""# } else { "" }
    );
    if ncols > 0 {
        x.push_str("<cols>");
        for c in 0..ncols {
            let longest =
                s.rows.iter().filter_map(|r| r.get(c)).map(|v| v.lines().map(|l| l.chars().count()).max().unwrap_or(0)).max().unwrap_or(0);
            let width = (longest as f32 * 1.1 + 2.0).clamp(8.0, 60.0);
            x.push_str(&format!(r#"<col min="{0}" max="{0}" width="{width:.1}" customWidth="1"/>"#, c + 1));
        }
        x.push_str("</cols>");
    }
    x.push_str("<sheetData>");
    for (ri, row) in s.rows.iter().enumerate() {
        if row.iter().all(|v| v.trim().is_empty()) {
            continue;
        }
        x.push_str(&format!(r#"<row r="{}">"#, ri + 1));
        for (ci, v) in row.iter().enumerate() {
            if v.trim().is_empty() {
                continue;
            }
            let r = format!("{}{}", col_name(ci), ri + 1);
            match parse_number(v) {
                Some(Value::Number(n)) => x.push_str(&format!(r#"<c r="{r}"><v>{n}</v></c>"#)),
                Some(Value::Percent(n)) => x.push_str(&format!(r#"<c r="{r}" s="2"><v>{n}</v></c>"#)),
                None => {
                    let text: String = v.chars().take(32_767).collect();
                    let style = if text.contains('\n') { r#" s="1""# } else { "" };
                    x.push_str(&format!(r#"<c r="{r}" t="inlineStr"{style}><is><t xml:space="preserve">{}</t></is></c>"#, esc(&text)));
                }
            }
        }
        x.push_str("</row>");
    }
    x.push_str("</sheetData>");
    if !s.merges.is_empty() {
        x.push_str(&format!(r#"<mergeCells count="{}">"#, s.merges.len()));
        for m in &s.merges {
            let end = format!("{}{}", col_name(m.col + m.cols - 1), m.row + m.rows);
            x.push_str(&format!(r#"<mergeCell ref="{}{}:{end}"/>"#, col_name(m.col), m.row + 1));
        }
        x.push_str("</mergeCells>");
    }
    x.push_str("</worksheet>");
    x
}

pub fn write(sheets: &[Sheet], out: &Path) -> Result<()> {
    let mut used = Vec::new();
    let names: Vec<String> = sheets.iter().map(|s| safe_sheet_name(&s.name, &mut used)).collect();
    let mut wb = format!(
        r#"{XML_DECL}<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>"#
    );
    let mut rels = format!(r#"{XML_DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#);
    let mut ct = format!(
        r#"{XML_DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#
    );
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    for (i, (s, name)) in sheets.iter().zip(&names).enumerate() {
        let n = i + 1;
        wb.push_str(&format!(r#"<sheet name="{}" sheetId="{n}" r:id="rId{n}"/>"#, esc(name)));
        rels.push_str(&format!(r#"<Relationship Id="rId{n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{n}.xml"/>"#));
        ct.push_str(&format!(r#"<Override PartName="/xl/worksheets/sheet{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#));
        parts.push((format!("xl/worksheets/sheet{n}.xml"), sheet_xml(s).into_bytes()));
    }
    wb.push_str("</sheets></workbook>");
    rels.push_str(r#"<Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#);
    ct.push_str("</Types>");
    let styles = format!(
        r#"{XML_DECL}<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Calibri"/><family val="2"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1"><alignment wrapText="1" vertical="top"/></xf><xf numFmtId="10" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#
    );
    let mut all: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        (
            "_rels/.rels".into(),
            format!(r#"{XML_DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#).into_bytes(),
        ),
        ("xl/workbook.xml".into(), wb.into_bytes()),
        ("xl/_rels/workbook.xml.rels".into(), rels.into_bytes()),
        ("xl/styles.xml".into(), styles.into_bytes()),
    ];
    all.extend(parts);
    write_package(out, &all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_conservative() {
        assert_eq!(parse_number("1,234.50"), Some(Value::Number(1234.5)));
        assert_eq!(parse_number("(12)"), Some(Value::Number(-12.0)));
        assert_eq!(parse_number("− 3"), Some(Value::Number(-3.0)));
        assert_eq!(parse_number("12.5%"), Some(Value::Percent(0.125)));
        assert_eq!(parse_number("$ 7"), Some(Value::Number(7.0)));
        assert_eq!(parse_number("١٢٣"), Some(Value::Number(123.0)));
        for text in ["007", "12,34", "2024-01-05", "1.2.3", "=SUM(A1)", "abc", "", "1234567890123456", "12a"] {
            assert_eq!(parse_number(text), None, "{text}");
        }
    }

    #[test]
    fn column_names_and_sheet_names() {
        assert_eq!(col_name(0), "A");
        assert_eq!(col_name(25), "Z");
        assert_eq!(col_name(26), "AA");
        assert_eq!(col_name(701), "ZZ");
        let mut used = Vec::new();
        assert_eq!(safe_sheet_name("Page 1", &mut used), "Page 1");
        assert_eq!(safe_sheet_name("page 1", &mut used), "page 1 2");
        assert_eq!(safe_sheet_name("a/b[c]", &mut used), "abc");
    }
}
