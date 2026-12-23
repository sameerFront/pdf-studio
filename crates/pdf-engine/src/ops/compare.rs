//! Page-level comparison: text similarity alignment plus a coarse visual difference.
//! Limitations (shown in the UI): text order follows PDFium extraction; visual difference
//! is measured at low resolution; moved content within a page is reported as "changed".

use std::collections::HashSet;
use std::path::Path;

use serde::Serialize;

use crate::context::JobContext;
use crate::error::Result;
use crate::qpdf::Secret;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PageChange {
    Same,
    Changed,
    Inserted,
    Deleted,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PagePair {
    pub a_page: Option<u32>,
    pub b_page: Option<u32>,
    pub status: PageChange,
    pub text_similarity: f32,
    pub visual_difference: Option<f32>,
    pub added_words: Vec<String>,
    pub removed_words: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareReport {
    pub a_pages: u32,
    pub b_pages: u32,
    pub pairs: Vec<PagePair>,
    pub changed: u32,
    pub inserted: u32,
    pub deleted: u32,
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| c.is_whitespace()).filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect()
}

pub fn similarity(a: &str, b: &str) -> f32 {
    let wa: HashSet<String> = words(a).into_iter().collect();
    let wb: HashSet<String> = words(b).into_iter().collect();
    if wa.is_empty() && wb.is_empty() {
        return 1.0;
    }
    let inter = wa.intersection(&wb).count() as f32;
    let uni = wa.union(&wb).count() as f32;
    inter / uni
}

/// Align two page sequences (LCS on "similar enough" pages).
pub fn align(a: &[String], b: &[String]) -> Vec<(Option<usize>, Option<usize>)> {
    let (n, m) = (a.len(), b.len());
    let sim: Vec<Vec<f32>> = (0..n).map(|i| (0..m).map(|j| similarity(&a[i], &b[j])).collect()).collect();
    let mut dp = vec![vec![0.0f32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let matchv = if sim[i][j] >= 0.5 { 1.0 + sim[i][j] + dp[i + 1][j + 1] } else { f32::MIN };
            dp[i][j] = matchv.max(dp[i + 1][j]).max(dp[i][j + 1]);
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n && j < m {
        if sim[i][j] >= 0.5 && (dp[i][j] - (1.0 + sim[i][j] + dp[i + 1][j + 1])).abs() < 1e-4 {
            out.push((Some(i), Some(j)));
            i += 1;
            j += 1;
        } else if (dp[i][j] - dp[i + 1][j]).abs() < 1e-4 {
            out.push((Some(i), None));
            i += 1;
        } else {
            out.push((None, Some(j)));
            j += 1;
        }
    }
    out.extend((i..n).map(|x| (Some(x), None)));
    out.extend((j..m).map(|y| (None, Some(y))));
    out
}

fn visual_diff(a: &image::RgbImage, b: &image::RgbImage) -> f32 {
    let (w, h) = (a.width().min(b.width()), a.height().min(b.height()));
    if w == 0 || h == 0 {
        return 1.0;
    }
    let mut diff = 0u64;
    for y in 0..h {
        for x in 0..w {
            let pa = a.get_pixel(x, y).0;
            let pb = b.get_pixel(x, y).0;
            let d = pa.iter().zip(pb.iter()).map(|(p, q)| (*p as i32 - *q as i32).unsigned_abs()).max().unwrap_or(0);
            if d > 48 {
                diff += 1;
            }
        }
    }
    let size_penalty = if a.dimensions() != b.dimensions() { 0.05 } else { 0.0 };
    (diff as f32 / (w as f32 * h as f32) + size_penalty).min(1.0)
}

pub fn compare(a: &Path, pa: Option<&Secret>, b: &Path, pb: Option<&Secret>, ctx: &JobContext) -> Result<CompareReport> {
    crate::pdfium::with(|p| {
        let da = crate::pdfium::open(p, a, pa)?;
        let db = crate::pdfium::open(p, b, pb)?;
        let ta = crate::pdfium::page_texts(&da)?;
        let tb = crate::pdfium::page_texts(&db)?;
        let pairs = align(&ta, &tb);
        let mut out = Vec::new();
        let total = pairs.len() as u64;
        for (k, (i, j)) in pairs.iter().enumerate() {
            ctx.check_cancelled()?;
            let pair = match (i, j) {
                (Some(i), Some(j)) => {
                    let s = similarity(&ta[*i], &tb[*j]);
                    let ia = crate::pdfium::render_page(&da, *i as i32, crate::pdfium::RenderOptions { dpi: 36.0, ..Default::default() })?
                        .to_rgb8();
                    let ib = crate::pdfium::render_page(&db, *j as i32, crate::pdfium::RenderOptions { dpi: 36.0, ..Default::default() })?
                        .to_rgb8();
                    let v = visual_diff(&ia, &ib);
                    let wa: HashSet<String> = words(&ta[*i]).into_iter().collect();
                    let wb: HashSet<String> = words(&tb[*j]).into_iter().collect();
                    let mut added: Vec<String> = wb.difference(&wa).cloned().collect();
                    let mut removed: Vec<String> = wa.difference(&wb).cloned().collect();
                    added.sort();
                    removed.sort();
                    added.truncate(50);
                    removed.truncate(50);
                    let changed = s < 0.999 || v > 0.002;
                    PagePair {
                        a_page: Some(*i as u32 + 1),
                        b_page: Some(*j as u32 + 1),
                        status: if changed { PageChange::Changed } else { PageChange::Same },
                        text_similarity: s,
                        visual_difference: Some(v),
                        added_words: added,
                        removed_words: removed,
                    }
                }
                (Some(i), None) => PagePair {
                    a_page: Some(*i as u32 + 1),
                    b_page: None,
                    status: PageChange::Deleted,
                    text_similarity: 0.0,
                    visual_difference: None,
                    added_words: vec![],
                    removed_words: vec![],
                },
                (None, Some(j)) => PagePair {
                    a_page: None,
                    b_page: Some(*j as u32 + 1),
                    status: PageChange::Inserted,
                    text_similarity: 0.0,
                    visual_difference: None,
                    added_words: vec![],
                    removed_words: vec![],
                },
                (None, None) => continue,
            };
            out.push(pair);
            ctx.progress(k as u64 + 1, total);
        }
        let count = |s: PageChange| out.iter().filter(|p| p.status == s).count() as u32;
        Ok(CompareReport {
            a_pages: ta.len() as u32,
            b_pages: tb.len() as u32,
            changed: count(PageChange::Changed),
            inserted: count(PageChange::Inserted),
            deleted: count(PageChange::Deleted),
            pairs: out,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aligns_inserted_and_deleted_pages() {
        let a: Vec<String> = ["alpha one", "beta two", "gamma three"].iter().map(|s| s.to_string()).collect();
        let b: Vec<String> = ["alpha one", "new page here", "gamma three"].iter().map(|s| s.to_string()).collect();
        let r = align(&a, &b);
        assert_eq!(r, vec![(Some(0), Some(0)), (Some(1), None), (None, Some(1)), (Some(2), Some(2))]);
    }
}
