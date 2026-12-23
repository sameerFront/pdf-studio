//! Public page selections are 1-based and inclusive. They are converted to engine
//! indices exactly once, at the engine boundary.
//!
//! Grammar (whitespace ignored, case-insensitive):
//! `all` | `odd` | `even` | token (`,` token)*
//! token := N | N-M | N- | -M | `last` | N-`last`
//! Descending ranges (`5-1`) produce descending order.

use crate::error::{EngineError, Result};

fn parse_num(tok: &str, count: u32) -> Result<u32> {
    let t = tok.trim();
    let n = if t.eq_ignore_ascii_case("last") || t.eq_ignore_ascii_case("z") {
        count
    } else {
        t.parse::<u32>().map_err(|_| EngineError::InvalidPageRange(format!("'{t}' is not a page number")))?
    };
    if n == 0 || n > count {
        return Err(EngineError::InvalidPageRange(format!("page {n} is outside 1-{count}")));
    }
    Ok(n)
}

/// Parse a selection into an ordered list of 1-based page numbers. Duplicates are kept
/// in the order given (callers that need a set use [`parse_page_set`]).
pub fn parse_page_selection(input: &str, count: u32) -> Result<Vec<u32>> {
    if count == 0 {
        return Err(EngineError::InvalidInput("document has no pages".into()));
    }
    let s = input.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("all") {
        return Ok((1..=count).collect());
    }
    if s.eq_ignore_ascii_case("odd") {
        return Ok((1..=count).step_by(2).collect());
    }
    if s.eq_ignore_ascii_case("even") {
        let v: Vec<u32> = (2..=count).step_by(2).collect();
        if v.is_empty() {
            return Err(EngineError::InvalidPageRange("document has no even pages".into()));
        }
        return Ok(v);
    }
    let mut out = Vec::new();
    for raw in s.split(',') {
        let tok = raw.trim();
        if tok.is_empty() {
            return Err(EngineError::InvalidPageRange("empty item in page list".into()));
        }
        if let Some((a, b)) = tok.split_once('-') {
            let start = if a.trim().is_empty() { 1 } else { parse_num(a, count)? };
            let end = if b.trim().is_empty() { count } else { parse_num(b, count)? };
            if start <= end {
                out.extend(start..=end);
            } else {
                out.extend((end..=start).rev());
            }
        } else {
            out.push(parse_num(tok, count)?);
        }
    }
    Ok(out)
}

/// Parse a selection as a sorted, de-duplicated set.
pub fn parse_page_set(input: &str, count: u32) -> Result<Vec<u32>> {
    let mut v = parse_page_selection(input, count)?;
    v.sort_unstable();
    v.dedup();
    Ok(v)
}

/// Split pages 1..=count into consecutive chunks of `size` pages.
pub fn chunk_pages(count: u32, size: u32) -> Result<Vec<Vec<u32>>> {
    if size == 0 {
        return Err(EngineError::InvalidInput("interval must be at least 1".into()));
    }
    if count == 0 {
        return Err(EngineError::InvalidInput("document has no pages".into()));
    }
    Ok((1..=count).collect::<Vec<_>>().chunks(size as usize).map(|c| c.to_vec()).collect())
}

/// Format page numbers into a compact QPDF page-range string ("1-3,5").
/// Only ascending runs are collapsed; order is preserved exactly.
pub fn to_qpdf_ranges(pages: &[u32]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < pages.len() {
        let start = pages[i];
        let mut j = i;
        while j + 1 < pages.len() && pages[j + 1] == pages[j] + 1 {
            j += 1;
        }
        if j > i {
            parts.push(format!("{}-{}", start, pages[j]));
        } else {
            parts.push(start.to_string());
        }
        i = j + 1;
    }
    parts.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_forms() {
        assert_eq!(parse_page_selection("", 3).unwrap(), vec![1, 2, 3]);
        assert_eq!(parse_page_selection("all", 3).unwrap(), vec![1, 2, 3]);
        assert_eq!(parse_page_selection("1-3,5", 5).unwrap(), vec![1, 2, 3, 5]);
        assert_eq!(parse_page_selection(" 2 - ", 4).unwrap(), vec![2, 3, 4]);
        assert_eq!(parse_page_selection("-2", 4).unwrap(), vec![1, 2]);
        assert_eq!(parse_page_selection("last", 4).unwrap(), vec![4]);
        assert_eq!(parse_page_selection("2-last", 4).unwrap(), vec![2, 3, 4]);
        assert_eq!(parse_page_selection("3-1", 4).unwrap(), vec![3, 2, 1]);
        assert_eq!(parse_page_selection("odd", 5).unwrap(), vec![1, 3, 5]);
        assert_eq!(parse_page_selection("even", 5).unwrap(), vec![2, 4]);
        assert_eq!(parse_page_selection("2,2", 5).unwrap(), vec![2, 2]);
        assert_eq!(parse_page_set("3,1,3", 5).unwrap(), vec![1, 3]);
    }

    #[test]
    fn rejects_invalid() {
        assert!(parse_page_selection("0", 3).is_err());
        assert!(parse_page_selection("4", 3).is_err());
        assert!(parse_page_selection("1,,2", 3).is_err());
        assert!(parse_page_selection("a-b", 3).is_err());
        assert!(parse_page_selection("1-9", 3).is_err());
        assert!(parse_page_selection("1", 0).is_err());
        assert!(parse_page_selection("even", 1).is_err());
        let e = parse_page_selection("7", 5).unwrap_err();
        assert_eq!(e.code(), "INVALID_PAGE_RANGE");
    }

    #[test]
    fn chunks_and_formats() {
        let c = chunk_pages(5, 2).unwrap();
        assert_eq!(c, vec![vec![1, 2], vec![3, 4], vec![5]]);
        assert!(chunk_pages(5, 0).is_err());
        assert_eq!(to_qpdf_ranges(&[1, 2, 3, 5, 7, 8]), "1-3,5,7-8");
        assert_eq!(to_qpdf_ranges(&[3, 2, 1]), "3,2,1");
    }
}
