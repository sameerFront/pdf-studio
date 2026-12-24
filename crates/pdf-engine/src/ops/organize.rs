//! Organize tools. Every operation is expressed as a page assembly plan executed by
//! QPDF (`--pages`), which copies page objects together with their resources,
//! annotations and form fields. Blank pages come from a generated blank source document.

use std::path::{Path, PathBuf};

use lopdf::{dictionary, Document, Object, Stream};
use serde::Deserialize;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::qpdf::{PageRef, Qpdf, Source};
use crate::range::{chunk_pages, parse_page_selection, parse_page_set};

use super::{outline, OpOutput};

#[derive(Debug, Clone)]
pub struct MergeInput {
    pub source: Source,
    /// Optional 1-based page selection ("" = all pages).
    pub pages: Option<String>,
}

pub fn merge(q: &Qpdf, inputs: &[MergeInput], out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    if inputs.len() < 2 {
        return Err(EngineError::InvalidInput("select at least two documents to merge".into()));
    }
    let sources: Vec<Source> = inputs.iter().map(|i| i.source.clone()).collect();
    let mut plan = Vec::new();
    for (idx, input) in inputs.iter().enumerate() {
        ctx.check_cancelled()?;
        let count = q.page_count(&input.source, ctx)?;
        let sel = parse_page_selection(input.pages.as_deref().unwrap_or(""), count)?;
        plan.extend(sel.into_iter().map(|page| PageRef { source: idx, page, rotate: 0 }));
        ctx.progress(idx as u64 + 1, inputs.len() as u64 + 1);
    }
    let mut warnings = q.assemble(&sources, &plan, None, out, ctx)?;
    match merge_outlines(inputs, &plan, out, ctx) {
        Ok(()) => {}
        Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
        // The merged pages are complete without bookmarks.
        Err(_) => warnings.push("the bookmarks of the documents could not be combined".into()),
    }
    Ok(OpOutput::single(out, warnings, plan.len() as u32))
}

/// Combine the bookmarks of all inputs, grouped by file. Nothing is changed when no input
/// has bookmarks.
fn merge_outlines(inputs: &[MergeInput], plan: &[PageRef], out: &Path, ctx: &JobContext) -> Result<()> {
    let mut top = Vec::new();
    let mut found = false;
    for (idx, input) in inputs.iter().enumerate() {
        ctx.check_cancelled()?;
        let doc = crate::ops::info::load_lopdf(&input.source.path, input.source.password.as_ref())?;
        let new_page = |old: u32| plan.iter().position(|p| p.source == idx && p.page == old).map(|i| i as u32 + 1);
        let children = outline::remap(outline::read(&doc), &new_page);
        found |= !children.is_empty();
        let title = input.source.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let page = plan.iter().position(|p| p.source == idx).map(|i| i as u32 + 1);
        top.push(outline::Bookmark { title, page, children });
    }
    if !found {
        return Ok(());
    }
    let tmp = ctx.temp_path("outlined", "pdf");
    outline::write(out, &tmp, &top)?;
    std::fs::copy(&tmp, out)?;
    let _ = std::fs::remove_file(&tmp);
    Ok(())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SplitMode {
    EveryPage,
    Interval { size: u32 },
    Ranges { ranges: Vec<String> },
}

/// Split into several files inside `out_dir`, named `<base>-<n>.pdf`.
pub fn split(q: &Qpdf, src: &Source, mode: &SplitMode, out_dir: &Path, base: &str, ctx: &JobContext) -> Result<OpOutput> {
    let count = q.page_count(src, ctx)?;
    let groups: Vec<Vec<u32>> = match mode {
        SplitMode::EveryPage => chunk_pages(count, 1)?,
        SplitMode::Interval { size } => chunk_pages(count, *size)?,
        SplitMode::Ranges { ranges } => {
            if ranges.is_empty() {
                return Err(EngineError::InvalidPageRange("add at least one range".into()));
            }
            ranges.iter().map(|r| parse_page_selection(r, count)).collect::<Result<_>>()?
        }
    };
    let sources = vec![src.clone()];
    let mut files = Vec::new();
    let mut warnings = Vec::new();
    let width = groups.len().to_string().len();
    for (i, g) in groups.iter().enumerate() {
        ctx.check_cancelled()?;
        let out = out_dir.join(format!("{base}-{:0width$}.pdf", i + 1, width = width));
        let plan: Vec<PageRef> = g.iter().map(|&page| PageRef { source: 0, page, rotate: 0 }).collect();
        warnings.extend(q.assemble(&sources, &plan, Some(0), &out, ctx)?);
        files.push((out, g.len() as u32));
        ctx.progress(i as u64 + 1, groups.len() as u64);
    }
    Ok(OpOutput { files, warnings })
}

pub fn remove_pages(q: &Qpdf, src: &Source, pages: &str, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    let count = q.page_count(src, ctx)?;
    let remove = parse_page_set(pages, count)?;
    let keep: Vec<u32> = (1..=count).filter(|p| !remove.contains(p)).collect();
    if keep.is_empty() {
        return Err(EngineError::InvalidInput("removing these pages would leave an empty document".into()));
    }
    let plan: Vec<PageRef> = keep.iter().map(|&page| PageRef { source: 0, page, rotate: 0 }).collect();
    let w = q.assemble(std::slice::from_ref(src), &plan, Some(0), out, ctx)?;
    Ok(OpOutput::single(out, w, plan.len() as u32))
}

/// Extract pages into one document (`separate == false`) or one file per page.
#[allow(clippy::too_many_arguments)]
pub fn extract_pages(
    q: &Qpdf,
    src: &Source,
    pages: &str,
    separate: bool,
    out: &Path,
    out_dir: &Path,
    base: &str,
    ctx: &JobContext,
) -> Result<OpOutput> {
    let count = q.page_count(src, ctx)?;
    let sel = parse_page_selection(pages, count)?;
    if separate {
        let mut files = Vec::new();
        let mut warnings = Vec::new();
        for (i, &p) in sel.iter().enumerate() {
            ctx.check_cancelled()?;
            let o = out_dir.join(format!("{base}-page-{p}.pdf"));
            if files.iter().any(|(f, _): &(PathBuf, u32)| f == &o) {
                continue;
            }
            warnings.extend(q.assemble(std::slice::from_ref(src), &[PageRef { source: 0, page: p, rotate: 0 }], Some(0), &o, ctx)?);
            files.push((o, 1));
            ctx.progress(i as u64 + 1, sel.len() as u64);
        }
        Ok(OpOutput { files, warnings })
    } else {
        let plan: Vec<PageRef> = sel.iter().map(|&page| PageRef { source: 0, page, rotate: 0 }).collect();
        let w = q.assemble(std::slice::from_ref(src), &plan, Some(0), out, ctx)?;
        Ok(OpOutput::single(out, w, plan.len() as u32))
    }
}

pub fn rotate(q: &Qpdf, src: &Source, pages: &str, degrees: u16, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    let count = q.page_count(src, ctx)?;
    let sel = parse_page_set(pages, count)?;
    let w = q.rotate(src, &sel, degrees, out, ctx)?;
    Ok(OpOutput::single(out, w, count))
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Position {
    /// Insert before page 1.
    Start,
    /// Insert after the last page.
    End,
    /// Insert after 1-based page N.
    After { page: u32 },
    /// For duplicates only: each copy directly after its original.
    AfterEach,
}

pub fn duplicate(q: &Qpdf, src: &Source, pages: &str, copies: u32, position: Position, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    if copies == 0 || copies > 100 {
        return Err(EngineError::InvalidInput("copies must be between 1 and 100".into()));
    }
    let count = q.page_count(src, ctx)?;
    let sel = parse_page_selection(pages, count)?;
    let original: Vec<u32> = (1..=count).collect();
    let order: Vec<u32> = match position {
        Position::AfterEach => {
            let mut v = Vec::new();
            for p in original {
                v.push(p);
                if sel.contains(&p) {
                    v.extend(std::iter::repeat_n(p, copies as usize));
                }
            }
            v
        }
        other => {
            let block: Vec<u32> = (0..copies).flat_map(|_| sel.iter().copied()).collect();
            insert_block(&original, &block, other, count)?
        }
    };
    let plan: Vec<PageRef> = order.iter().map(|&page| PageRef { source: 0, page, rotate: 0 }).collect();
    let w = q.assemble(std::slice::from_ref(src), &plan, Some(0), out, ctx)?;
    Ok(OpOutput::single(out, w, plan.len() as u32))
}

fn insert_block<T: Copy>(original: &[T], block: &[T], pos: Position, count: u32) -> Result<Vec<T>> {
    let at = match pos {
        Position::Start => 0,
        Position::End => original.len(),
        Position::After { page } => {
            if page == 0 || page > count {
                return Err(EngineError::InvalidPageRange(format!("page {page} is outside 1-{count}")));
            }
            page as usize
        }
        Position::AfterEach => return Err(EngineError::InvalidInput("position not supported here".into())),
    };
    let mut v = original[..at].to_vec();
    v.extend_from_slice(block);
    v.extend_from_slice(&original[at..]);
    Ok(v)
}

/// Reverse all pages, or a contiguous range ("3-7").
pub fn reverse(q: &Qpdf, src: &Source, pages: &str, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    let count = q.page_count(src, ctx)?;
    let sel = parse_page_set(pages, count)?;
    let (lo, hi) = (sel[0], *sel.last().unwrap());
    if (hi - lo + 1) as usize != sel.len() {
        return Err(EngineError::InvalidPageRange("reverse needs one contiguous range, e.g. 3-7".into()));
    }
    let order: Vec<u32> = (1..lo).chain((lo..=hi).rev()).chain(hi + 1..=count).collect();
    let plan: Vec<PageRef> = order.iter().map(|&page| PageRef { source: 0, page, rotate: 0 }).collect();
    let w = q.assemble(std::slice::from_ref(src), &plan, Some(0), out, ctx)?;
    Ok(OpOutput::single(out, w, count))
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageSize {
    pub width_pt: f32,
    pub height_pt: f32,
}

impl PageSize {
    pub const A4: PageSize = PageSize { width_pt: 595.28, height_pt: 841.89 };
    pub const LETTER: PageSize = PageSize { width_pt: 612.0, height_pt: 792.0 };
    pub fn validate(&self) -> Result<()> {
        let ok = |v: f32| (36.0..=14400.0).contains(&v);
        if ok(self.width_pt) && ok(self.height_pt) {
            Ok(())
        } else {
            Err(EngineError::InvalidInput("page size must be between 0.5 and 200 inches".into()))
        }
    }
}

/// Generate a PDF with blank pages of the given sizes.
pub fn write_blank_pdf(sizes: &[PageSize], out: &Path) -> Result<()> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let mut kids = Vec::new();
    for s in sizes {
        s.validate()?;
        let content = doc.add_object(Stream::new(dictionary! {}, Vec::new()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), s.width_pt.into(), s.height_pt.into()],
            "Resources" => dictionary! {},
            "Contents" => content,
        });
        kids.push(Object::Reference(page));
    }
    let n = kids.len() as i64;
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => n }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    doc.save(out)?;
    Ok(())
}

#[derive(Debug, Clone)]
pub enum InsertSource {
    Blank { count: u32, size: PageSize },
    Document { source: Source, pages: Option<String> },
}

pub fn insert_pages(q: &Qpdf, src: &Source, what: InsertSource, position: Position, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    let count = q.page_count(src, ctx)?;
    let (second, block): (Source, Vec<u32>) = match what {
        InsertSource::Blank { count: n, size } => {
            if n == 0 || n > 1000 {
                return Err(EngineError::InvalidInput("blank page count must be between 1 and 1000".into()));
            }
            let blank = ctx.temp_path("blank", "pdf");
            write_blank_pdf(&vec![size; n as usize], &blank)?;
            (Source::new(blank), (1..=n).collect())
        }
        InsertSource::Document { source, pages } => {
            let c = q.page_count(&source, ctx)?;
            let sel = parse_page_selection(pages.as_deref().unwrap_or(""), c)?;
            (source, sel)
        }
    };
    let original: Vec<(usize, u32)> = (1..=count).map(|p| (0usize, p)).collect();
    let block: Vec<(usize, u32)> = block.into_iter().map(|p| (1usize, p)).collect();
    let order = insert_block(&original, &block, position, count)?;
    let plan: Vec<PageRef> = order.iter().map(|&(source, page)| PageRef { source, page, rotate: 0 }).collect();
    let w = q.assemble(&[src.clone(), second], &plan, Some(0), out, ctx)?;
    Ok(OpOutput::single(out, w, plan.len() as u32))
}

/// One page of the organizer result.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum OrganizedPage {
    /// Page `page` (1-based) of input `input`, with extra clockwise rotation.
    Source {
        input: usize,
        page: u32,
        rotate: u16,
    },
    Blank {
        width_pt: f32,
        height_pt: f32,
    },
}

/// Organizer: arbitrary sequence (reorder, delete, duplicate, rotate, blank inserts)
/// across one or more inputs. The first input is the primary document.
pub fn organize(q: &Qpdf, inputs: &[Source], pages: &[OrganizedPage], out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    if inputs.is_empty() {
        return Err(EngineError::InvalidInput("no input document".into()));
    }
    if pages.is_empty() {
        return Err(EngineError::InvalidInput("the result would contain no pages".into()));
    }
    let counts: Vec<u32> = inputs.iter().map(|s| q.page_count(s, ctx)).collect::<Result<_>>()?;
    let blanks: Vec<PageSize> = pages
        .iter()
        .filter_map(|p| match p {
            OrganizedPage::Blank { width_pt, height_pt } => Some(PageSize { width_pt: *width_pt, height_pt: *height_pt }),
            _ => None,
        })
        .collect();
    let mut sources = inputs.to_vec();
    let blank_idx = if blanks.is_empty() {
        None
    } else {
        let blank = ctx.temp_path("blank", "pdf");
        write_blank_pdf(&blanks, &blank)?;
        sources.push(Source::new(blank));
        Some(sources.len() - 1)
    };
    let mut next_blank = 0u32;
    let mut plan = Vec::with_capacity(pages.len());
    for p in pages {
        match *p {
            OrganizedPage::Source { input, page, rotate } => {
                let c = *counts.get(input).ok_or_else(|| EngineError::InvalidInput("unknown input".into()))?;
                if page == 0 || page > c {
                    return Err(EngineError::InvalidPageRange(format!("page {page} is outside 1-{c}")));
                }
                plan.push(PageRef { source: input, page, rotate: rotate % 360 });
            }
            OrganizedPage::Blank { .. } => {
                next_blank += 1;
                plan.push(PageRef { source: blank_idx.expect("blank source"), page: next_blank, rotate: 0 });
            }
        }
    }
    let w = q.assemble(&sources, &plan, Some(0), out, ctx)?;
    Ok(OpOutput::single(out, w, plan.len() as u32))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn insert_block_positions() {
        let o = [1, 2, 3];
        assert_eq!(insert_block(&o, &[9], Position::Start, 3).unwrap(), vec![9, 1, 2, 3]);
        assert_eq!(insert_block(&o, &[9], Position::End, 3).unwrap(), vec![1, 2, 3, 9]);
        assert_eq!(insert_block(&o, &[9], Position::After { page: 2 }, 3).unwrap(), vec![1, 2, 9, 3]);
        assert!(insert_block(&o, &[9], Position::After { page: 4 }, 3).is_err());
    }
}
