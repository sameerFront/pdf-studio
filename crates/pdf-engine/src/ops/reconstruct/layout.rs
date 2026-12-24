//! Deterministic layout analysis: characters → words → lines → paragraphs, ruled and
//! aligned tables, columns (recursive XY-cut) and reading order. No AI, no network.
//!
//! Bidi: characters are ordered visually (by x); for right-to-left words the order of
//! glyph *clusters* is reversed (characters that share one glyph box keep PDFium's
//! logical order), and the words of a right-to-left line are reversed. This yields the
//! logical order for Arabic text with embedded numbers/Latin words.

use unicode_bidi::{bidi_class, BidiClass};

use super::extract::{PageData, RChar, Rect};

#[derive(Debug, Clone)]
pub struct Word {
    pub text: String,
    pub r: Rect,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub font: String,
    pub color: [u8; 3],
    pub rtl: bool,
}

/// A line fragment in logical word order.
#[derive(Debug, Clone)]
pub struct Line {
    pub words: Vec<Word>,
    pub r: Rect,
    pub size: f32,
    pub rtl: bool,
}

impl Line {
    pub fn text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }
    fn all_bold(&self) -> bool {
        self.words.iter().all(|w| w.bold)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Justify,
}

#[derive(Debug, Clone)]
pub struct Para {
    pub lines: Vec<Line>,
    pub r: Rect,
    pub align: Align,
    pub rtl: bool,
    pub size: f32,
    /// 0 = body text, 1/2 = heading level.
    pub heading: u8,
    /// Offset of the paragraph from its column's start edge (points).
    pub indent: f32,
    /// First-line indent relative to the other lines (points, may be negative).
    pub first_indent: f32,
    pub space_after: f32,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub r: Rect,
    /// Column widths (points) in visual left-to-right order.
    pub col_widths: Vec<f32>,
    /// `cells[row][col]` (visual column order), each cell a list of lines.
    pub cells: Vec<Vec<Vec<Line>>>,
    pub ruled: bool,
    pub rtl: bool,
    /// Merged cells (visual column order); their text is in the top-left cell.
    pub spans: Vec<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub row: usize,
    pub col: usize,
    pub rows: usize,
    pub cols: usize,
}

impl Table {
    /// Spans in logical column order (right-to-left tables start at the rightmost column).
    pub fn logical_spans(&self) -> Vec<Span> {
        let n = self.col_widths.len();
        self.spans.iter().map(|s| if self.rtl { Span { col: n - s.col - s.cols, ..*s } } else { *s }).collect()
    }
}

#[derive(Debug, Clone)]
pub enum Block {
    Para(Para),
    Table(Table),
    Image(usize),
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub blocks: Vec<Block>,
    pub body_size: f32,
    pub rtl: bool,
    /// Union of all content (for margins).
    pub content: Option<Rect>,
}

fn dir(c: char) -> Option<bool> {
    match bidi_class(c) {
        BidiClass::R | BidiClass::AL => Some(true),
        BidiClass::L => Some(false),
        _ => None,
    }
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

fn word_from(chars: &[&RChar]) -> Option<Word> {
    let glyphs: Vec<&RChar> = chars.iter().copied().filter(|c| !c.space).collect();
    if glyphs.is_empty() {
        return None;
    }
    // Clusters: characters sharing one glyph box (ligatures) keep content order.
    let mut clusters: Vec<Vec<&RChar>> = Vec::new();
    for c in &glyphs {
        match clusters.last_mut() {
            Some(cl) if (cl[0].r.x0 - c.r.x0).abs() < 0.05 && (cl[0].r.x1 - c.r.x1).abs() < 0.05 => cl.push(c),
            _ => clusters.push(vec![c]),
        }
    }
    for cl in clusters.iter_mut() {
        cl.sort_by_key(|c| c.idx);
    }
    let rtl_n = glyphs.iter().filter(|c| dir(c.ch) == Some(true)).count();
    let ltr_n = glyphs.iter().filter(|c| dir(c.ch) == Some(false)).count();
    let rtl = rtl_n > ltr_n;
    if rtl {
        clusters.reverse();
    }
    let text: String = clusters.iter().flatten().map(|c| c.ch).collect();
    let r = glyphs.iter().skip(1).fold(glyphs[0].r, |a, c| a.union(&c.r));
    let size = median(glyphs.iter().map(|c| c.size).collect());
    let bold = glyphs.iter().filter(|c| c.bold).count() * 2 > glyphs.len();
    let italic = glyphs.iter().filter(|c| c.italic).count() * 2 > glyphs.len();
    let f = glyphs[glyphs.len() / 2];
    Some(Word { text, r, size, bold, italic, font: f.font.clone(), color: f.color, rtl })
}

/// Build a logical-order line from words given in visual (x) order.
fn line_from(mut words: Vec<Word>) -> Option<Line> {
    if words.is_empty() {
        return None;
    }
    words.sort_by(|a, b| a.r.x0.total_cmp(&b.r.x0));
    let rtl_chars: usize = words.iter().filter(|w| w.rtl).map(|w| w.text.chars().count()).sum();
    let ltr_chars: usize =
        words.iter().filter(|w| !w.rtl && w.text.chars().any(|c| dir(c) == Some(false))).map(|w| w.text.chars().count()).sum();
    let rtl = rtl_chars > ltr_chars;
    if rtl {
        words.reverse();
    }
    let r = words.iter().skip(1).fold(words[0].r, |a, w| a.union(&w.r));
    let size = median(words.iter().map(|w| w.size).collect());
    Some(Line { words, r, size, rtl })
}

/// Rows of characters sharing a text line band, each split into line segments at
/// large gaps (columns / table cells).
/// All words of a page (for a text layer).
pub fn words_of(p: &PageData) -> Vec<Word> {
    rows_and_segments(&p.chars).into_iter().flatten().flat_map(|l| l.words).collect()
}

fn rows_and_segments(chars: &[RChar]) -> Vec<Vec<Line>> {
    let mut order: Vec<&RChar> = chars.iter().filter(|c| c.r.h() > 0.1 && !(c.space && c.r.w() <= 0.0)).collect();
    order.sort_by(|a, b| a.r.cy().total_cmp(&b.r.cy()));
    let mut rows: Vec<(f32, f32, Vec<&RChar>)> = Vec::new();
    for c in order {
        if let Some((y0, y1, v)) = rows.last_mut() {
            let overlap = c.r.y1.min(*y1) - c.r.y0.max(*y0);
            if overlap >= 0.5 * c.r.h().min(*y1 - *y0) {
                *y0 = y0.min(c.r.y0);
                *y1 = y1.max(c.r.y1);
                v.push(c);
                continue;
            }
        }
        rows.push((c.r.y0, c.r.y1, vec![c]));
    }
    let mut out = Vec::new();
    for (_, _, mut v) in rows {
        v.sort_by(|a, b| a.r.x0.total_cmp(&b.r.x0).then(a.idx.cmp(&b.idx)));
        let size = median(v.iter().filter(|c| !c.space).map(|c| c.size).collect()).max(1.0);
        let mut segs: Vec<Line> = Vec::new();
        let mut words: Vec<Word> = Vec::new();
        let mut cur: Vec<&RChar> = Vec::new();
        let mut last_x1: Option<f32> = None;
        for c in v {
            if c.space {
                if let Some(w) = word_from(&cur) {
                    words.push(w);
                }
                cur.clear();
                continue;
            }
            if let Some(x1) = last_x1 {
                let gap = c.r.x0 - x1;
                if gap > 1.5 * size {
                    if let Some(w) = word_from(&cur) {
                        words.push(w);
                    }
                    cur.clear();
                    if let Some(l) = line_from(std::mem::take(&mut words)) {
                        segs.push(l);
                    }
                } else if gap > 0.22 * size && !cur.is_empty() {
                    if let Some(w) = word_from(&cur) {
                        words.push(w);
                    }
                    cur.clear();
                }
            }
            last_x1 = Some(last_x1.map_or(c.r.x1, |x| x.max(c.r.x1)));
            cur.push(c);
        }
        if let Some(w) = word_from(&cur) {
            words.push(w);
        }
        if let Some(l) = line_from(words) {
            segs.push(l);
        }
        if !segs.is_empty() {
            out.push(segs);
        }
    }
    out
}

// ───────────── tables

fn dedup(mut v: Vec<f32>, tol: f32) -> Vec<f32> {
    v.sort_by(|a, b| a.total_cmp(b));
    let mut out: Vec<f32> = Vec::new();
    for x in v {
        match out.last() {
            Some(l) if (x - l).abs() <= tol => {}
            _ => out.push(x),
        }
    }
    out
}

/// Grids formed by intersecting horizontal and vertical rules: (xs, ys).
fn ruled_grids(p: &PageData) -> Vec<(Vec<f32>, Vec<f32>)> {
    let tol = 3.0;
    let h = &p.hrules;
    let v = &p.vrules;
    let n = h.len() + v.len();
    if h.len() < 2 || v.len() < 2 || n > 4000 {
        return vec![];
    }
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], i: usize) -> usize {
        let mut i = i;
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for (i, &(hy, hx0, hx1)) in h.iter().enumerate() {
        for (j, &(vx, vy0, vy1)) in v.iter().enumerate() {
            if vx >= hx0 - tol && vx <= hx1 + tol && hy >= vy0 - tol && hy <= vy1 + tol {
                let (a, b) = (find(&mut parent, i), find(&mut parent, h.len() + j));
                parent[a] = b;
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, (Vec<f32>, Vec<f32>)> = Default::default();
    for i in 0..n {
        let root = find(&mut parent, i);
        let e = groups.entry(root).or_default();
        if i < h.len() {
            e.1.push(h[i].0);
        } else {
            e.0.push(v[i - h.len()].0);
        }
    }
    groups
        .into_values()
        .map(|(xs, ys)| (dedup(xs, tol), dedup(ys, tol)))
        .filter(|(xs, ys)| xs.len() >= 2 && ys.len() >= 2 && (xs.len() - 1) * (ys.len() - 1) >= 2)
        .collect()
}

fn slot(bounds: &[f32], v: f32) -> Option<usize> {
    (0..bounds.len().saturating_sub(1)).find(|&i| v >= bounds[i] - 1.0 && v <= bounds[i + 1] + 1.0)
}

/// Group words into lines (by vertical position) in logical order.
fn lines_of(words: Vec<Word>) -> Vec<Line> {
    let mut words = words;
    words.sort_by(|a, b| a.r.cy().total_cmp(&b.r.cy()));
    let mut rows: Vec<Vec<Word>> = Vec::new();
    for w in words {
        match rows.last_mut() {
            Some(r) if (r[0].r.cy() - w.r.cy()).abs() < 0.5 * w.size.max(r[0].size) => r.push(w),
            _ => rows.push(vec![w]),
        }
    }
    rows.into_iter().filter_map(line_from).collect()
}

/// Is at least half of the segment a..b at position `at` drawn (possibly in pieces)?
fn drawn(rules: &[(f32, f32, f32)], at: f32, a: f32, b: f32) -> bool {
    let mut iv: Vec<(f32, f32)> =
        rules.iter().filter(|r| (r.0 - at).abs() <= 3.0).map(|r| (r.1.max(a), r.2.min(b))).filter(|i| i.1 > i.0).collect();
    iv.sort_by(|x, y| x.0.total_cmp(&y.0));
    let (mut covered, mut end) = (0.0, a);
    for (s, e) in iv {
        covered += (e - s.max(end)).max(0.0);
        end = end.max(e);
    }
    covered >= 0.5 * (b - a)
}

/// Cells that are not separated by a drawn line form one merged cell, if they fill a
/// rectangle.
fn merged_cells(xs: &[f32], ys: &[f32], p: &PageData) -> Vec<Span> {
    let (nr, nc) = (ys.len() - 1, xs.len() - 1);
    let mut seen = vec![vec![false; nc]; nr];
    let mut out = Vec::new();
    for r in 0..nr {
        for c in 0..nc {
            if seen[r][c] {
                continue;
            }
            seen[r][c] = true;
            let mut group = vec![(r, c)];
            let mut k = 0;
            while k < group.len() {
                let (gr, gc) = group[k];
                k += 1;
                let mut join = |nr: usize, nc: usize| {
                    if !seen[nr][nc] {
                        seen[nr][nc] = true;
                        group.push((nr, nc));
                    }
                };
                if gc + 1 < nc && !drawn(&p.vrules, xs[gc + 1], ys[gr], ys[gr + 1]) {
                    join(gr, gc + 1);
                }
                if gc > 0 && !drawn(&p.vrules, xs[gc], ys[gr], ys[gr + 1]) {
                    join(gr, gc - 1);
                }
                if gr + 1 < nr && !drawn(&p.hrules, ys[gr + 1], xs[gc], xs[gc + 1]) {
                    join(gr + 1, gc);
                }
                if gr > 0 && !drawn(&p.hrules, ys[gr], xs[gc], xs[gc + 1]) {
                    join(gr - 1, gc);
                }
            }
            let (r0, r1) = (group.iter().map(|g| g.0).min().unwrap_or(r), group.iter().map(|g| g.0).max().unwrap_or(r));
            let (c0, c1) = (group.iter().map(|g| g.1).min().unwrap_or(c), group.iter().map(|g| g.1).max().unwrap_or(c));
            let s = Span { row: r0, col: c0, rows: r1 - r0 + 1, cols: c1 - c0 + 1 };
            let whole_table = s.rows == nr && s.cols == nc;
            if group.len() > 1 && group.len() == s.rows * s.cols && !whole_table {
                out.push(s);
            }
        }
    }
    out
}

fn table_from_grid(xs: &[f32], ys: &[f32], spans: Vec<Span>, lines: &mut Vec<Line>) -> Table {
    let r = Rect::new(xs[0], ys[0], *xs.last().unwrap(), *ys.last().unwrap());
    let mut buckets: Vec<Vec<Vec<Word>>> = vec![vec![Vec::new(); xs.len() - 1]; ys.len() - 1];
    let mut keep = Vec::new();
    for l in lines.drain(..) {
        if !r.contains_point(l.r.cx(), l.r.cy(), 1.0) {
            keep.push(l);
            continue;
        }
        for w in l.words {
            if let (Some(ri), Some(ci)) = (slot(ys, w.r.cy()), slot(xs, w.r.cx())) {
                let inside = |s: &&Span| (s.row..s.row + s.rows).contains(&ri) && (s.col..s.col + s.cols).contains(&ci);
                let (ri, ci) = spans.iter().find(inside).map_or((ri, ci), |s| (s.row, s.col));
                buckets[ri][ci].push(w);
            }
        }
    }
    *lines = keep;
    let cells: Vec<Vec<Vec<Line>>> = buckets.into_iter().map(|row| row.into_iter().map(lines_of).collect()).collect();
    let rtl = table_rtl(&cells);
    Table { r, col_widths: xs.windows(2).map(|w| w[1] - w[0]).collect(), cells, ruled: true, rtl, spans }
}

fn table_rtl(cells: &[Vec<Vec<Line>>]) -> bool {
    let (mut r, mut l) = (0, 0);
    for line in cells.iter().flatten().flatten() {
        if line.rtl {
            r += 1
        } else {
            l += 1
        }
    }
    r > l
}

/// Aligned (unruled) tables: ≥3 consecutive rows with ≥2 short segments each, whose
/// segments fall into the same column intervals.
fn aligned_tables(rows: &mut Vec<Vec<Line>>, page_w: f32) -> Vec<Table> {
    let mut tables = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let mut j = i;
        while j < rows.len() && (rows[j].len() >= 2 || (j > i && is_continuation(&rows[j - 1], &rows[j]))) {
            if j > i {
                let gap = rows[j][0].r.y0 - rows[j - 1].iter().map(|l| l.r.y1).fold(f32::MIN, f32::max);
                if gap > 2.5 * rows[j][0].size {
                    break;
                }
            }
            j += 1;
        }
        if rows[i..j].iter().filter(|r| r.len() >= 2).count() >= 3 {
            if let Some(t) = try_table(&rows[i..j], page_w) {
                tables.push(t);
                rows.drain(i..j);
                continue;
            }
            // Without the single-cell rows, up to the first of them.
            j = (i..j).find(|&k| rows[k].len() < 2).unwrap_or(j);
            if j - i >= 3 {
                if let Some(t) = try_table(&rows[i..j], page_w) {
                    tables.push(t);
                    rows.drain(i..j);
                    continue;
                }
            }
        }
        i = j.max(i + 1);
    }
    tables
}

/// Second line of a wrapped cell: directly below the previous line, without row spacing.
fn is_continuation(prev: &[Line], row: &[Line]) -> bool {
    row_gap(prev, row) < 0.45 * row[0].size
}

fn row_gap(prev: &[Line], row: &[Line]) -> f32 {
    let top = row.iter().map(|l| l.r.cy()).fold(f32::MAX, f32::min);
    let above = prev.iter().map(|l| l.r.cy()).fold(f32::MIN, f32::max);
    top - above - row[0].size.max(prev[0].size)
}

/// Join wrapped lines to the row above: rows that are not full, start no new entry in the
/// first column and follow clearly closer than complete rows do.
fn join_wrapped(rows: &[Vec<Line>], mut cells: Vec<Vec<Vec<Line>>>) -> Vec<Vec<Vec<Line>>> {
    let rtl = table_rtl(&cells);
    let starts = |c: &[Vec<Line>]| !(if rtl { c.last() } else { c.first() }).is_none_or(Vec::is_empty);
    let full: Vec<f32> = (1..rows.len()).filter(|&k| starts(&cells[k])).map(|k| row_gap(&rows[k - 1], &rows[k])).collect();
    if full.is_empty() {
        return cells;
    }
    let normal = median(full);
    let mut out: Vec<Vec<Vec<Line>>> = Vec::new();
    for (k, row) in cells.drain(..).enumerate() {
        let wrapped = k > 0 && !starts(&row) && {
            let gap = row_gap(&rows[k - 1], &rows[k]);
            gap < 0.45 * rows[k][0].size && gap < normal - 0.25 * rows[k][0].size
        };
        match out.last_mut() {
            Some(prev) if wrapped => prev.iter_mut().zip(row).for_each(|(p, c)| p.extend(c)),
            _ => out.push(row),
        }
    }
    out
}

fn try_table(rows: &[Vec<Line>], page_w: f32) -> Option<Table> {
    let segs: Vec<&Line> = rows.iter().flatten().collect();
    let words_per_seg = segs.iter().map(|s| s.words.len()).sum::<usize>() as f32 / segs.len() as f32;
    let widths = median(segs.iter().map(|s| s.r.w()).collect());
    if words_per_seg > 6.0 || widths > 0.3 * page_w {
        return None; // looks like columns of prose, not a table
    }
    let mut iv: Vec<(f32, f32)> = segs.iter().map(|s| (s.r.x0, s.r.x1)).collect();
    iv.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cols: Vec<(f32, f32)> = Vec::new();
    for (a, b) in iv {
        match cols.last_mut() {
            Some(c) if a <= c.1 + 1.0 => c.1 = c.1.max(b),
            _ => cols.push((a, b)),
        }
    }
    if cols.len() < 2 {
        return None;
    }
    let mut cells: Vec<Vec<Vec<Line>>> = Vec::new();
    for row in rows {
        let mut out: Vec<Vec<Line>> = vec![Vec::new(); cols.len()];
        for s in row {
            let c = cols.iter().position(|c| s.r.cx() >= c.0 - 1.0 && s.r.cx() <= c.1 + 1.0)?;
            if !out[c].is_empty() {
                return None;
            }
            out[c].push(s.clone());
        }
        cells.push(out);
    }
    let cells = join_wrapped(rows, cells);
    // A row left with a single cell is a caption or a sentence, not part of a table.
    if cells.iter().any(|r| r.iter().filter(|c| !c.is_empty()).count() < 2) {
        return None;
    }
    let r = segs.iter().skip(1).fold(segs[0].r, |a, s| a.union(&s.r));
    let mut col_widths: Vec<f32> = Vec::new();
    for (k, c) in cols.iter().enumerate() {
        let end = cols.get(k + 1).map(|n| n.0).unwrap_or(c.1);
        let start = if k == 0 { c.0 } else { c.0.min(cols[k - 1].1) };
        col_widths.push((end - start).max(c.1 - c.0).max(12.0));
    }
    let rtl = table_rtl(&cells);
    Some(Table { r, col_widths, cells, ruled: false, rtl, spans: Vec::new() })
}

// ───────────── reading order (recursive XY-cut)

#[derive(Debug, Clone)]
enum Node {
    Line(Line),
    Table(Table),
    Image(usize, Rect),
}

impl Node {
    fn r(&self) -> Rect {
        match self {
            Node::Line(l) => l.r,
            Node::Table(t) => t.r,
            Node::Image(_, r) => *r,
        }
    }
}

fn gaps(mut iv: Vec<(f32, f32)>, min_gap: f32) -> Vec<f32> {
    iv.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cuts = Vec::new();
    let mut end = f32::MIN;
    for (a, b) in iv {
        if end > f32::MIN && a - end >= min_gap {
            cuts.push((a + end) / 2.0);
        }
        end = end.max(b);
    }
    cuts
}

fn split_by(nodes: Vec<Node>, cuts: &[f32], key: impl Fn(&Rect) -> f32) -> Vec<Vec<Node>> {
    let mut parts: Vec<Vec<Node>> = vec![Vec::new(); cuts.len() + 1];
    for n in nodes {
        let k = key(&n.r());
        let i = cuts.iter().filter(|&&c| k > c).count();
        parts[i].push(n);
    }
    parts.into_iter().filter(|p| !p.is_empty()).collect()
}

fn xy_cut(nodes: Vec<Node>, body: f32, rtl: bool, out: &mut Vec<Vec<Node>>, depth: u32) {
    if nodes.len() <= 1 || depth > 40 {
        out.push(nodes);
        return;
    }
    let vcuts = gaps(nodes.iter().map(|n| (n.r().x0, n.r().x1)).collect(), (0.9 * body).max(6.0));
    if !vcuts.is_empty() {
        let mut cols = split_by(nodes, &vcuts, |r| r.cx());
        if rtl {
            cols.reverse();
        }
        for c in cols {
            xy_cut(c, body, rtl, out, depth + 1);
        }
        return;
    }
    let hcuts = gaps(nodes.iter().map(|n| (n.r().y0, n.r().y1)).collect(), 0.5 * body);
    if hcuts.is_empty() {
        out.push(nodes);
        return;
    }
    // Keep consecutive bands without column structure together (paragraphs stay whole).
    let bands = split_by(nodes, &hcuts, |r| r.cy());
    let mut pending: Vec<Node> = Vec::new();
    for b in bands {
        let has_cols = b.len() > 1 && !gaps(b.iter().map(|n| (n.r().x0, n.r().x1)).collect(), (0.9 * body).max(6.0)).is_empty();
        if has_cols {
            if !pending.is_empty() {
                out.push(std::mem::take(&mut pending));
            }
            xy_cut(b, body, rtl, out, depth + 1);
        } else {
            pending.extend(b);
        }
    }
    if !pending.is_empty() {
        out.push(pending);
    }
}

fn is_list_start(t: &str) -> bool {
    let t = t.trim_start();
    if t.starts_with(['•', '◦', '▪', '‣', '–', '-', '*', '·']) {
        return true;
    }
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit() || c.is_alphabetic() && c.is_ascii_lowercase()).collect();
    !digits.is_empty() && digits.len() <= 3 && t[digits.len()..].starts_with(['.', ')'])
}

/// Merge fragments that share a row inside one column into a single line.
fn merge_row_fragments(mut lines: Vec<Line>) -> Vec<Line> {
    lines.sort_by(|a, b| a.r.y0.total_cmp(&b.r.y0));
    let mut out: Vec<Line> = Vec::new();
    for l in lines {
        if let Some(prev) = out.last_mut() {
            let overlap = l.r.y1.min(prev.r.y1) - l.r.y0.max(prev.r.y0);
            if overlap > 0.5 * l.r.h().min(prev.r.h()) {
                let mut words: Vec<Word> = std::mem::take(&mut prev.words);
                words.extend(l.words);
                if let Some(m) = line_from(words) {
                    *prev = m;
                }
                continue;
            }
        }
        out.push(l);
    }
    out
}

fn paragraphs(lines: Vec<Line>, body: f32) -> Vec<Para> {
    let lines = merge_row_fragments(lines);
    if lines.is_empty() {
        return vec![];
    }
    let lx0 = lines.iter().map(|l| l.r.x0).fold(f32::MAX, f32::min);
    let lx1 = lines.iter().map(|l| l.r.x1).fold(f32::MIN, f32::max);
    let mut groups: Vec<Vec<Line>> = Vec::new();
    for l in lines {
        let new = match groups.last().and_then(|g| g.last()) {
            None => true,
            Some(p) => {
                let s = p.size.max(l.size);
                let gap = l.r.y0 - p.r.y1;
                let size_change = (l.size / p.size - 1.0).abs() > 0.15;
                let ended_short = if p.rtl { p.r.x0 > lx0 + 3.0 * s } else { p.r.x1 < lx1 - 3.0 * s };
                let indented = if l.rtl { l.r.x1 < p.r.x1 - 1.5 * s } else { l.r.x0 > p.r.x0 + 1.5 * s };
                gap > 0.6 * s || size_change || p.all_bold() != l.all_bold() || is_list_start(&l.text()) || ended_short || indented
            }
        };
        if new {
            groups.push(vec![l]);
        } else {
            groups.last_mut().unwrap().push(l);
        }
    }
    let lcx = (lx0 + lx1) / 2.0;
    groups
        .into_iter()
        .map(|g| {
            let r = g.iter().skip(1).fold(g[0].r, |a, l| a.union(&l.r));
            let size = median(g.iter().map(|l| l.size).collect());
            let rtl = g.iter().filter(|l| l.rtl).count() * 2 > g.len();
            let t = 0.6 * size;
            let body_lines = if g.len() > 1 { &g[1..] } else { &g[..] };
            let min_x0 = body_lines.iter().map(|l| l.r.x0).fold(f32::MAX, f32::min);
            let max_x1 = body_lines.iter().map(|l| l.r.x1).fold(f32::MIN, f32::max);
            let left = body_lines.iter().all(|l| (l.r.x0 - min_x0).abs() <= t);
            let not_last = &g[..g.len() - 1];
            let right = !not_last.is_empty() && not_last.iter().all(|l| (l.r.x1 - max_x1.max(g[0].r.x1)).abs() <= t);
            let centered = g.iter().all(|l| (l.r.cx() - lcx).abs() <= 2.0 * size) && r.x0 > lx0 + 2.0 * size && r.x1 < lx1 - 2.0 * size;
            let align = if centered {
                Align::Center
            } else if g.len() >= 2 && left && right {
                Align::Justify
            } else if g.len() == 1 {
                let l = &g[0];
                if rtl {
                    if l.r.x1 < lx1 - 2.0 * size && l.r.x0 <= lx0 + t {
                        Align::End
                    } else {
                        Align::Start
                    }
                } else if l.r.x0 > lx0 + 2.0 * size && l.r.x1 >= lx1 - t {
                    Align::End
                } else {
                    Align::Start
                }
            } else if left {
                if rtl {
                    Align::End
                } else {
                    Align::Start
                }
            } else if right {
                if rtl {
                    Align::Start
                } else {
                    Align::End
                }
            } else {
                Align::Start
            };
            let heading = if g.len() <= 3 && size >= 1.6 * body {
                1
            } else if g.len() <= 3 && (size >= 1.25 * body || (g.iter().all(|l| l.all_bold()) && size >= 1.1 * body)) {
                2
            } else {
                0
            };
            let (indent, first_indent) = if rtl {
                let rest = if g.len() > 1 { g[1..].iter().map(|l| l.r.x1).fold(f32::MIN, f32::max) } else { g[0].r.x1 };
                (lx1 - rest, rest - g[0].r.x1)
            } else {
                let rest = if g.len() > 1 { g[1..].iter().map(|l| l.r.x0).fold(f32::MAX, f32::min) } else { g[0].r.x0 };
                (rest - lx0, g[0].r.x0 - rest)
            };
            let indent = if matches!(align, Align::Start | Align::Justify) { indent.max(0.0) } else { 0.0 };
            let first_indent = if matches!(align, Align::Start | Align::Justify) { first_indent } else { 0.0 };
            Para { lines: g, r, align, rtl, size, heading, indent, first_indent, space_after: 0.0 }
        })
        .collect()
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Detect tables from aligned text without ruling lines.
    pub aligned_tables: bool,
    /// Table areas with column boundaries set by the user: replaces every detection.
    pub manual: Option<Vec<ManualGrid>>,
}

#[derive(Debug, Clone)]
pub struct ManualGrid {
    pub r: Rect,
    /// Inner column boundaries (x, display points).
    pub columns: Vec<f32>,
}

/// Table from a user-defined area: rows follow the drawn lines when there are any,
/// otherwise every text line is a row.
fn manual_table(m: &ManualGrid, p: &PageData, lines: &mut Vec<Line>) -> Option<Table> {
    let mut xs: Vec<f32> = m.columns.iter().copied().filter(|x| *x > m.r.x0 + 1.0 && *x < m.r.x1 - 1.0).collect();
    xs.extend([m.r.x0, m.r.x1]);
    let xs = dedup(xs, 1.0);
    // The border of the table itself, a little inside a hand-drawn area, is not a row.
    let inside = |y: f32| y > m.r.y0 + 8.0 && y < m.r.y1 - 8.0;
    let mut ys: Vec<f32> = p.hrules.iter().map(|h| h.0).filter(|&y| inside(y) && drawn(&p.hrules, y, m.r.x0, m.r.x1)).collect();
    if ys.is_empty() {
        let words: Vec<Word> = lines.iter().flat_map(|l| l.words.clone()).filter(|w| m.r.contains_point(w.r.cx(), w.r.cy(), 0.0)).collect();
        let rows = lines_of(words);
        ys = rows.windows(2).map(|w| (w[0].r.cy() + w[1].r.cy()) / 2.0).collect();
    }
    ys.extend([m.r.y0, m.r.y1]);
    let ys = dedup(ys, 1.0);
    if xs.len() < 2 || ys.len() < 2 {
        return None;
    }
    // Lines that reach out of the area are split, so that the outside part is kept as text.
    let mut parts = Vec::new();
    for l in lines.drain(..) {
        let (a, b): (Vec<Word>, Vec<Word>) = l.words.into_iter().partition(|w| m.r.contains_point(w.r.cx(), w.r.cy(), 0.0));
        parts.extend([a, b].into_iter().filter_map(line_from));
    }
    *lines = parts;
    let t = table_from_grid(&xs, &ys, Vec::new(), lines);
    t.cells.iter().flatten().any(|c| !c.is_empty()).then_some(t)
}

/// Analyse one page.
pub fn analyze(p: &PageData, opts: &Options) -> Layout {
    let glyphs: Vec<f32> = p.chars.iter().filter(|c| !c.space).map(|c| c.size).collect();
    let body = median(glyphs).max(4.0);
    let rtl_n = p.chars.iter().filter(|c| dir(c.ch) == Some(true)).count();
    let ltr_n = p.chars.iter().filter(|c| dir(c.ch) == Some(false)).count();
    let page_rtl = rtl_n > ltr_n;

    let mut rows = rows_and_segments(&p.chars);
    let mut tables: Vec<Table> = Vec::new();
    // Ruled tables first (most reliable), then aligned ones from the remaining rows.
    let mut lines: Vec<Line> = rows.iter().flatten().cloned().collect();
    for m in opts.manual.iter().flatten() {
        tables.extend(manual_table(m, p, &mut lines));
    }
    let grids = if opts.manual.is_some() { Vec::new() } else { ruled_grids(p) };
    for (xs, ys) in grids {
        let t = table_from_grid(&xs, &ys, merged_cells(&xs, &ys, p), &mut lines);
        if t.cells.iter().flatten().any(|c| !c.is_empty()) {
            tables.push(t);
        }
    }
    if opts.aligned_tables && opts.manual.is_none() {
        // Rebuild rows from the lines not claimed by ruled tables.
        let mut remaining: Vec<Vec<Line>> = Vec::new();
        for row in rows.drain(..) {
            let kept: Vec<Line> = row.into_iter().filter(|l| lines.iter().any(|k| k.r == l.r)).collect();
            if !kept.is_empty() {
                remaining.push(kept);
            }
        }
        let found = aligned_tables(&mut remaining, p.w);
        if !found.is_empty() {
            lines = remaining.into_iter().flatten().collect();
            tables.extend(found);
        }
    }

    let mut nodes: Vec<Node> = lines.into_iter().map(Node::Line).collect();
    nodes.extend(tables.into_iter().map(Node::Table));
    // Full-page images under text are scans with an OCR layer: the text is used instead.
    let text_present = !p.chars.is_empty();
    for (i, img) in p.images.iter().enumerate() {
        let full_page = img.r.area() > 0.8 * p.w * p.h;
        if !(full_page && text_present) {
            nodes.push(Node::Image(i, img.r));
        }
    }
    let content = nodes.iter().map(|n| n.r()).reduce(|a, b| a.union(&b));
    let mut leaves = Vec::new();
    xy_cut(nodes, body, page_rtl, &mut leaves, 0);

    let mut blocks: Vec<(Block, Rect)> = Vec::new();
    for leaf in leaves {
        let mut leaf = leaf;
        leaf.sort_by(|a, b| a.r().y0.total_cmp(&b.r().y0));
        let mut pending: Vec<Line> = Vec::new();
        let flush = |pending: &mut Vec<Line>, blocks: &mut Vec<(Block, Rect)>| {
            for para in paragraphs(std::mem::take(pending), body) {
                let r = para.r;
                blocks.push((Block::Para(para), r));
            }
        };
        for n in leaf {
            match n {
                Node::Line(l) => pending.push(l),
                Node::Table(t) => {
                    flush(&mut pending, &mut blocks);
                    let r = t.r;
                    blocks.push((Block::Table(t), r));
                }
                Node::Image(i, r) => {
                    flush(&mut pending, &mut blocks);
                    blocks.push((Block::Image(i), r));
                }
            }
        }
        flush(&mut pending, &mut blocks);
    }
    // Space after each paragraph: distance to the next block below it.
    for k in 0..blocks.len() {
        let next_y0 = blocks.get(k + 1).map(|(_, r)| r.y0);
        let y1 = blocks[k].1.y1;
        if let (Block::Para(p), Some(ny)) = (&mut blocks[k].0, next_y0) {
            p.space_after = (ny - y1).clamp(0.0, 3.0 * body);
        }
    }
    Layout { blocks: blocks.into_iter().map(|(b, _)| b).collect(), body_size: body, rtl: page_rtl, content }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(c: char, x: f32, y: f32, idx: usize) -> RChar {
        RChar {
            ch: c,
            r: Rect::new(x, y, x + 6.0, y + 12.0),
            size: 10.0,
            bold: false,
            italic: false,
            font: "F".into(),
            color: [0; 3],
            idx,
            space: c == ' ',
        }
    }

    fn text_line(s: &str, x: f32, y: f32, start: usize) -> Vec<RChar> {
        s.chars().enumerate().map(|(i, c)| ch(c, x + i as f32 * 6.0, y, start + i)).collect()
    }

    #[test]
    fn two_columns_read_column_by_column() {
        let mut chars = Vec::new();
        for (i, y) in [100.0, 114.0, 128.0].iter().enumerate() {
            chars.extend(text_line(&format!("left line {i}"), 50.0, *y, i * 100));
            chars.extend(text_line(&format!("right line {i}"), 320.0, *y, i * 100 + 50));
        }
        let p = PageData { w: 600.0, h: 800.0, chars, ..Default::default() };
        let l = analyze(&p, &Options::default());
        let texts: Vec<String> = l
            .blocks
            .iter()
            .filter_map(
                |b| if let Block::Para(p) = b { Some(p.lines.iter().map(|l| l.text()).collect::<Vec<_>>().join("|")) } else { None },
            )
            .collect();
        assert_eq!(texts.join("|"), "left line 0|left line 1|left line 2|right line 0|right line 1|right line 2");
    }

    #[test]
    fn arabic_visual_order_becomes_logical() {
        // "سلام 12" drawn right-to-left: visually "12" is at the left, then the word.
        let word = "سلام";
        let mut chars = text_line("12", 100.0, 100.0, 10);
        // glyphs of the Arabic word laid out right-to-left: last letter leftmost
        for (k, c) in word.chars().rev().enumerate() {
            chars.push(ch(c, 118.0 + k as f32 * 6.0, 100.0, k));
        }
        let rows = rows_and_segments(&chars);
        assert_eq!(rows.len(), 1);
        assert!(rows[0][0].rtl);
        assert_eq!(rows[0][0].text(), "سلام 12");
    }

    #[test]
    fn aligned_table_detected_and_prose_columns_not() {
        let mut chars = Vec::new();
        for (r, y) in [100.0f32, 114.0, 128.0, 142.0].iter().enumerate() {
            chars.extend(text_line(&format!("Item{r}"), 50.0, *y, r * 100));
            chars.extend(text_line(&format!("{}", r * 10), 200.0, *y, r * 100 + 30));
            chars.extend(text_line("ok", 300.0, *y, r * 100 + 60));
        }
        let p = PageData { w: 600.0, h: 800.0, chars, ..Default::default() };
        let l = analyze(&p, &Options { aligned_tables: true, manual: None });
        let t = l.blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).expect("table");
        assert_eq!((t.cells.len(), t.cells[0].len()), (4, 3));
        assert_eq!(t.cells[2][1][0].text(), "20");
    }

    #[test]
    fn wrapped_cells_join_their_row_only_when_rows_are_spaced() {
        let build = |step: f32, wrap: f32| {
            let mut chars = Vec::new();
            for r in 0..4 {
                let y = 100.0 + r as f32 * step;
                chars.extend(text_line(&format!("Item{r}"), 50.0, y, r * 100));
                chars.extend(text_line("long text", 200.0, y, r * 100 + 30));
                chars.extend(text_line("7", 350.0, y, r * 100 + 60));
                if r == 1 {
                    chars.extend(text_line("goes on", 200.0, y + wrap, r * 100 + 40));
                }
            }
            let p = PageData { w: 600.0, h: 800.0, chars, ..Default::default() };
            let l = analyze(&p, &Options { aligned_tables: true, manual: None });
            l.blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t.clone()) } else { None })
        };
        let t = build(30.0, 12.0).expect("table");
        assert_eq!(t.cells.len(), 4);
        assert_eq!(t.cells[1][1].iter().map(|l| l.text()).collect::<Vec<_>>(), ["long text", "goes on"]);
        // Evenly spaced rows with an empty first cell stay separate rows.
        let mut chars = Vec::new();
        for (r, y) in [100.0f32, 114.0, 128.0, 142.0].iter().enumerate() {
            if r != 2 {
                chars.extend(text_line("Item", 50.0, *y, r * 100));
            }
            chars.extend(text_line("text", 200.0, *y, r * 100 + 30));
            chars.extend(text_line("7", 350.0, *y, r * 100 + 60));
        }
        let p = PageData { w: 600.0, h: 800.0, chars, ..Default::default() };
        let l = analyze(&p, &Options { aligned_tables: true, manual: None });
        let rows = l.blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t.cells.len()) } else { None });
        assert_eq!(rows, Some(4));
    }

    fn grid_page(skip_v: &[(usize, usize)], skip_h: &[(usize, usize)]) -> PageData {
        // 3 columns x 3 rows of 100 x 20 at (50, 100); skipped segments are not drawn.
        let mut p = PageData { w: 600.0, h: 800.0, ..Default::default() };
        for r in 0..3 {
            for c in 0..3 {
                let (x, y) = (50.0 + c as f32 * 100.0, 100.0 + r as f32 * 20.0);
                p.chars.extend(text_line(&format!("r{r}c{c}"), x + 10.0, y + 4.0, r * 300 + c * 100));
            }
        }
        for r in 0..=3 {
            for c in 0..3 {
                if !skip_h.contains(&(r, c)) {
                    p.hrules.push((100.0 + r as f32 * 20.0, 50.0 + c as f32 * 100.0, 150.0 + c as f32 * 100.0));
                }
            }
        }
        for c in 0..=3 {
            for r in 0..3 {
                if !skip_v.contains(&(r, c)) {
                    p.vrules.push((50.0 + c as f32 * 100.0, 100.0 + r as f32 * 20.0, 120.0 + r as f32 * 20.0));
                }
            }
        }
        p
    }

    #[test]
    fn missing_lines_make_merged_cells() {
        // Row 0: columns 0-1 merged; column 2: rows 1-2 merged.
        let l = analyze(&grid_page(&[(0, 1)], &[(2, 2)]), &Options::default());
        let t = l.blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).expect("table");
        assert_eq!(t.spans, vec![Span { row: 0, col: 0, rows: 1, cols: 2 }, Span { row: 1, col: 2, rows: 2, cols: 1 }]);
        assert_eq!(t.cells[0][0][0].text(), "r0c0 r0c1");
        assert!(t.cells[0][1].is_empty() && t.cells[2][2].is_empty());
        // An L-shaped group is not a cell: left as a normal grid.
        let l = analyze(&grid_page(&[(0, 1)], &[(1, 0)]), &Options::default());
        let t = l.blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).expect("table");
        assert!(t.spans.is_empty());
        assert_eq!(t.cells[1][0][0].text(), "r1c0");
    }

    #[test]
    fn manual_columns_replace_detection() {
        let mut p = grid_page(&[], &[]);
        p.chars.extend(text_line("Caption", 50.0, 60.0, 5000));
        let manual = ManualGrid { r: Rect::new(45.0, 95.0, 355.0, 165.0), columns: vec![250.0] };
        let l = analyze(&p, &Options { aligned_tables: true, manual: Some(vec![manual]) });
        let t = l.blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).expect("table");
        assert_eq!((t.cells.len(), t.cells[0].len()), (3, 2));
        assert_eq!(t.cells[2][0][0].text(), "r2c0 r2c1");
        assert!(l.blocks.iter().any(|b| matches!(b, Block::Para(p) if p.lines[0].text() == "Caption")));
        let none = analyze(&p, &Options { aligned_tables: true, manual: Some(vec![]) });
        assert!(!none.blocks.iter().any(|b| matches!(b, Block::Table(_))));
    }

    #[test]
    fn paragraphs_split_on_gap_and_headings_by_size() {
        let mut chars = Vec::new();
        let mut big: Vec<RChar> = text_line("Title", 50.0, 60.0, 0);
        for c in big.iter_mut() {
            c.size = 20.0;
            c.r.y1 = c.r.y0 + 24.0;
        }
        chars.extend(big);
        chars.extend(text_line("first paragraph line one is long enough here", 50.0, 100.0, 100));
        chars.extend(text_line("and continues", 50.0, 113.0, 200));
        chars.extend(text_line("second paragraph", 50.0, 150.0, 300));
        let p = PageData { w: 600.0, h: 800.0, chars, ..Default::default() };
        let l = analyze(&p, &Options::default());
        let paras: Vec<&Para> = l.blocks.iter().filter_map(|b| if let Block::Para(p) = b { Some(p) } else { None }).collect();
        assert_eq!(paras.len(), 3);
        assert_eq!(paras[0].heading, 1);
        assert_eq!(paras[1].lines.len(), 2);
    }
}
