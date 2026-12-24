//! Arabic page recognition. One engine alone is not reliable on real scans: Tesseract
//! misreads Arabic-Indic digits and letters stretched with kashida, while the Windows
//! recognizer confuses similar letters. The page is cleaned (underlines, rules and pen
//! strokes), read by both, and merged word by word: the Windows result is the base, and
//! confident Tesseract words correct its letters. Numbers are never taken from Tesseract.

use image::{imageops, DynamicImage, GrayImage, Luma};

use crate::winocr::Word;

const DARK: u8 = 130;
/// Longest side of the image given to the recognizers.
const TARGET_SIDE: f32 = 3300.0;
/// Shown where something was written but could not be read.
pub const UNREADABLE: &str = "[?]";

/// A word proposed by one Tesseract pass.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub word: Word,
    pub conf: f32,
}

/// Words of one visual line, in reading order.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub words: Vec<Word>,
}

impl Line {
    fn y0(&self) -> f32 {
        self.words.iter().map(|w| w.y0).fold(f32::MAX, f32::min)
    }
    fn y1(&self) -> f32 {
        self.words.iter().map(|w| w.y1).fold(0.0, f32::max)
    }
    fn x0(&self) -> f32 {
        self.words.iter().map(|w| w.x0).fold(f32::MAX, f32::min)
    }
    fn x1(&self) -> f32 {
        self.words.iter().map(|w| w.x1).fold(0.0, f32::max)
    }
    fn mid(&self) -> f32 {
        (self.y0() + self.y1()) / 2.0
    }
    pub fn text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

// ───────────── image

/// Grayscale page at a size both recognizers handle well, with the applied scale.
pub fn normalize(img: &DynamicImage) -> (GrayImage, f32) {
    let g = img.to_luma8();
    let long = g.width().max(g.height()).max(1) as f32;
    let s = (TARGET_SIDE / long).min(2.0);
    if (s - 1.0).abs() < 0.05 {
        return (g, 1.0);
    }
    let (w, h) = ((g.width() as f32 * s).round().max(1.0), (g.height() as f32 * s).round().max(1.0));
    (imageops::resize(&g, w as u32, h as u32, imageops::FilterType::Lanczos3), s)
}

pub fn half(img: &GrayImage) -> GrayImage {
    imageops::resize(img, (img.width() / 2).max(1), (img.height() / 2).max(1), imageops::FilterType::Lanczos3)
}

/// Stretch contrast so that gray watermarks turn white and faint print turns black.
pub fn stretch(img: &GrayImage) -> GrayImage {
    let (lo, hi) = (45.0, 150.0);
    let mut out = img.clone();
    out.pixels_mut().for_each(|p| p.0[0] = ((f32::from(p.0[0]) - lo) / (hi - lo) * 255.0).clamp(0.0, 255.0) as u8);
    out
}

/// Remove underlines and long thin strokes (table rules, signatures) that cross text.
/// Kashida is also a long horizontal stroke, but has nothing written above it.
pub fn remove_strokes(img: &GrayImage) -> GrayImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let dark: Vec<bool> = img.as_raw().iter().map(|p| *p < DARK).collect();
    let total = dark.iter().filter(|d| **d).count();
    let mut out = img.clone();
    if total * 5 > w * h * 2 {
        return out; // dark background: strokes cannot be told apart
    }
    remove_underlines(&dark, w, h, &mut out);
    remove_vertical_strokes(&dark, w, h, &mut out);
    out
}

fn remove_underlines(dark: &[bool], w: usize, h: usize, out: &mut GrayImage) {
    const THICK: usize = 9;
    let min_run = (w as f32 * 0.055) as usize;
    let at = |x: usize, y: usize| dark[y * w + x];
    for y in 0..h {
        let mut x = 0;
        while x < w {
            if !at(x, y) {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < w && at(x, y) {
                x += 1;
            }
            if x - x0 < min_run.max(40) {
                continue;
            }
            // (top, bottom, thin, text above) per column
            let cols: Vec<(usize, usize, bool)> = (x0..x)
                .map(|c| {
                    let mut t = y;
                    while t > 0 && y - t < THICK && at(c, t - 1) {
                        t -= 1;
                    }
                    let mut b = y;
                    while b + 1 < h && b - y < THICK && at(c, b + 1) {
                        b += 1;
                    }
                    let above = y - t < THICK && (t.saturating_sub(36)..t.saturating_sub(1)).any(|r| at(c, r));
                    (t, b, above)
                })
                .collect();
            if cols.iter().filter(|c| c.2).count() * 2 < cols.len() {
                continue;
            }
            for (i, (t, b, _)) in cols.iter().enumerate() {
                if b - t < THICK {
                    for r in t.saturating_sub(1)..=(b + 1).min(h - 1) {
                        out.put_pixel((x0 + i) as u32, r as u32, Luma([255]));
                    }
                }
            }
        }
    }
}

/// Follow thin, roughly vertical strokes much taller than any letter and erase them.
fn remove_vertical_strokes(dark: &[bool], w: usize, h: usize, out: &mut GrayImage) {
    const THICK: usize = 14;
    const GAP: usize = 14;
    struct Chain {
        x: f32,
        slope: f32,
        last: usize,
        runs: Vec<(usize, usize, usize)>,
    }
    let min_len = (h as f32 * 0.045).max(110.0) as usize;
    let mut open: Vec<Chain> = Vec::new();
    let mut done: Vec<Chain> = Vec::new();
    for y in 0..h {
        let row = &dark[y * w..(y + 1) * w];
        let mut x = 0;
        while x < w {
            if !row[x] {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < w && row[x] {
                x += 1;
            }
            if x - x0 > THICK {
                continue;
            }
            let c = (x0 + x) as f32 / 2.0;
            let near = open.iter_mut().filter(|k| k.last < y).find(|k| {
                let dy = (y - k.last) as f32;
                (k.x + k.slope * dy - c).abs() <= 2.5
            });
            match near {
                Some(k) => {
                    let dy = (y - k.last) as f32;
                    k.slope = k.slope * 0.92 + ((c - k.x) / dy).clamp(-1.0, 1.0) * 0.08;
                    k.x = c;
                    k.last = y;
                    k.runs.push((y, x0, x));
                }
                None => open.push(Chain { x: c, slope: 0.0, last: y, runs: vec![(y, x0, x)] }),
            }
        }
        let mut i = 0;
        while i < open.len() {
            if y - open[i].last > GAP {
                done.push(open.swap_remove(i));
            } else {
                i += 1;
            }
        }
    }
    done.extend(open);
    for c in done {
        let len = c.last - c.runs[0].0;
        if len < min_len || c.runs.len() * 10 < len * 7 {
            continue;
        }
        for (y, a, b) in c.runs {
            for x in a.saturating_sub(1)..(b + 1).min(w) {
                out.put_pixel(x as u32, y as u32, Luma([255]));
            }
        }
    }
}

// ───────────── text helpers

fn is_arabic(c: char) -> bool {
    matches!(c, '\u{0620}'..='\u{064A}' | '\u{0671}'..='\u{06D3}')
}
fn is_digit(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}')
}
fn has_digit(s: &str) -> bool {
    s.chars().any(is_digit)
}
/// Letters only, without tatweel, marks and bidi controls.
fn letters(s: &str) -> String {
    s.chars().filter(|c| c.is_alphabetic() && *c != '\u{0640}').collect()
}
/// Text without tatweel and invisible direction marks.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '\u{0640}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')).collect()
}

/// Mostly Arabic text?
pub fn mostly_arabic(words: &[Word]) -> bool {
    let (mut ar, mut other) = (0, 0);
    for c in words.iter().flat_map(|w| w.text.chars()) {
        if is_arabic(c) {
            ar += 1;
        } else if c.is_alphabetic() {
            other += 1;
        }
    }
    ar > other
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = prev + usize::from(ca != *cb);
            prev = row[j + 1];
            row[j + 1] = cost.min(row[j] + 1).min(prev + 1);
        }
    }
    row[b.len()]
}

/// Parse Tesseract's TSV output; boxes are multiplied by `scale`.
pub fn parse_tsv(tsv: &str, scale: f32) -> Vec<Candidate> {
    tsv.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() < 12 || f[0] != "5" {
                return None;
            }
            let n = |i: usize| f[i].parse::<f32>().ok();
            let (x, y, w, h, conf) = (n(6)?, n(7)?, n(8)?, n(9)?, n(10)?);
            let text = clean(f[11]).trim().to_string();
            (!text.is_empty())
                .then_some(Candidate { word: Word { text, x0: x * scale, y0: y * scale, x1: (x + w) * scale, y1: (y + h) * scale }, conf })
        })
        .collect()
}

/// Tesseract's lines (TSV block, paragraph and line numbers) with their words.
pub fn parse_tsv_lines(tsv: &str) -> Vec<Line> {
    let mut out: Vec<(Vec<&str>, Line)> = Vec::new();
    for row in tsv.lines() {
        let Some(c) = parse_tsv(row, 1.0).pop() else { continue };
        // Table rules read as characters.
        if c.word.text.chars().all(|c| "|_—–-[]{}".contains(c)) && c.word.text != "-" {
            continue;
        }
        let key: Vec<&str> = row.split('\t').skip(1).take(4).collect();
        match out.last_mut() {
            Some((k, l)) if *k == key => l.words.push(c.word),
            _ => out.push((key, Line { words: vec![c.word] })),
        }
    }
    out.into_iter().map(|(_, l)| l).collect()
}

/// Confidence given to words of the second Windows pass.
const SECOND_PASS: f32 = 80.0;

/// A leading dash or dot glued to letters is the rest of a badly read letter.
fn is_broken(text: &str) -> bool {
    text.starts_with(['-', '.', '_', ',']) && !letters(text).is_empty()
}

/// Words of a second Windows pass, with a confidence that lets them vote but not decide.
pub fn as_candidates(words: Vec<Word>, k: f32) -> Vec<Candidate> {
    let place = |w: Word| Word { text: clean(&w.text), x0: w.x0 * k, y0: w.y0 * k, x1: w.x1 * k, y1: w.y1 * k };
    words.into_iter().filter(|w| !is_broken(&w.text)).map(|w| Candidate { word: place(w), conf: SECOND_PASS }).collect()
}

// ───────────── merge

/// The recognizer can lose the last ٠ (a small dot) of a number. A second pass of the same
/// recognizer completes it, if it read the same digits and more, over a wider place.
pub fn complete_numbers(base: &mut [Word], second: &[Word], k: f32) {
    let number = |s: &str| has_digit(s) && s.chars().all(|c| is_digit(c) || "/.,-٫٬".contains(c));
    for i in 0..base.len() {
        let w = &base[i];
        let text = clean(&w.text);
        if !number(&text) {
            continue;
        }
        let digit = (w.x1 - w.x0) / text.chars().count() as f32;
        for s in second {
            let full = clean(&s.text);
            let place = Word { text: full.clone(), x0: s.x0 * k, y0: s.y0 * k, x1: s.x1 * k, y1: s.y1 * k };
            let extra = full.chars().count().saturating_sub(text.chars().count()) as f32;
            let wider = (place.x1 - place.x0) - (w.x1 - w.x0);
            if extra > 0.0
                && number(&full)
                && full.contains(text.as_str())
                && same_row(w, &place)
                && overlap(w.x0, w.x1, place.x0, place.x1) > 0.8 * (w.x1 - w.x0)
                && wider > 0.4 * digit * extra
                // The rest of a number read in pieces is not missing.
                && !base.iter().enumerate().any(|(j, o)| j != i && same_row(o, &place) && overlap(o.x0, o.x1, place.x0, place.x1) > 0.0)
            {
                base[i] = place;
                break;
            }
        }
    }
}

fn overlap(a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    (a1.min(b1) - a0.max(b0)).max(0.0)
}
fn same_row(a: &Word, b: &Word) -> bool {
    overlap(a.y0, a.y1, b.y0, b.y1) > 0.5 * (a.y1 - a.y0).min(b.y1 - b.y0)
}

/// Group candidates of all passes that cover the same place and keep the most
/// representative spelling of each group (the smallest total distance to the others).
fn consensus(passes: &[Vec<Candidate>]) -> Vec<(Candidate, usize)> {
    let mut groups: Vec<Vec<&Candidate>> = Vec::new();
    for c in passes.iter().flatten() {
        let l = letters(&c.word.text);
        if c.conf < 78.0 || l.chars().count() < 2 || !l.chars().all(is_arabic) || has_digit(&c.word.text) {
            continue;
        }
        let w = &c.word;
        let same = |o: &&Candidate| {
            let o = &o.word;
            same_row(w, o) && overlap(w.x0, w.x1, o.x0, o.x1) > 0.75 * (w.x1 - w.x0).max(o.x1 - o.x0)
        };
        match groups.iter_mut().find(|g| same(&g[0])) {
            Some(g) => g.push(c),
            None => groups.push(vec![c]),
        }
    }
    groups
        .into_iter()
        .filter_map(|g| {
            let cost = |c: &Candidate| -> f32 {
                let l = letters(&c.word.text);
                g.iter().map(|o| distance(&l, &letters(&o.word.text)) as f32).sum::<f32>() - c.conf / 1000.0
            };
            let best = g.iter().min_by(|a, b| cost(a).total_cmp(&cost(b)))?;
            let l = letters(&best.word.text);
            let votes = g.iter().filter(|o| letters(&o.word.text) == l).count();
            let conf = g.iter().filter(|o| letters(&o.word.text) == l).map(|o| o.conf).fold(0.0, f32::max);
            Some((Candidate { word: best.word.clone(), conf }, votes))
        })
        .collect()
}

/// Merge the Windows words with the Tesseract passes into lines in reading order.
/// `damaged` tells whether a stroke was erased inside a word's box.
pub fn merge(base: Vec<Word>, passes: &[Vec<Candidate>], damaged: impl Fn(&Word) -> bool) -> Vec<Line> {
    let mut words: Vec<Word> =
        base.into_iter().map(|w| Word { text: clean(&w.text).trim().to_string(), ..w }).filter(|w| !w.text.is_empty()).collect();
    let mut agreed = consensus(passes);
    agreed.sort_by(|a, b| (b.1, b.0.conf).partial_cmp(&(a.1, a.0.conf)).unwrap_or(std::cmp::Ordering::Equal));
    // A tall box around normal words is a stamp or drawing misread as one word.
    words.retain(|w| {
        let l = letters(&w.text);
        let known = agreed.iter().any(|(c, _)| letters(&c.word.text) == l && overlap(w.x0, w.x1, c.word.x0, c.word.x1) > 0.0);
        known
            || !agreed.iter().any(|(c, votes)| {
                let (c, mid) = (&c.word, (c.word.y0 + c.word.y1) / 2.0);
                *votes >= 2
                    && c.y1 - c.y0 < 0.6 * (w.y1 - w.y0)
                    && w.y0 < mid
                    && mid < w.y1
                    && overlap(w.x0, w.x1, c.x0, c.x1) > 0.7 * (c.x1 - c.x0)
            })
    });
    for (c, votes) in &agreed {
        let (c, conf) = (&c.word, c.conf);
        let hit: Vec<usize> = (0..words.len())
            .filter(|i| {
                let w = &words[*i];
                same_row(w, c) && overlap(w.x0, w.x1, c.x0, c.x1) > 0.6 * (w.x1 - w.x0)
            })
            .collect();
        if hit.is_empty() {
            let free = !words.iter().any(|w| same_row(w, c) && overlap(w.x0, w.x1, c.x0, c.x1) > 0.2 * (c.x1 - c.x0));
            let n = letters(&c.text).chars().count();
            let sure = *votes >= 2 && conf >= 82.0 || conf >= 85.0;
            if free && (n >= 3 && sure || n == 2 && *votes >= 3 && conf >= 88.0) {
                words.push(c.clone());
            }
            continue;
        }
        let mut old: Vec<&Word> = hit.iter().map(|i| &words[*i]).collect();
        if old.iter().any(|w| has_digit(&w.text)) {
            continue;
        }
        old.sort_by(|a, b| b.x0.total_cmp(&a.x0));
        let joined: String = old.iter().map(|w| w.text.as_str()).collect();
        let (from, to) = (letters(&joined), letters(&c.text));
        let (x0, x1) = (old.iter().map(|w| w.x0).fold(f32::MAX, f32::min), old.iter().map(|w| w.x1).fold(0.0, f32::max));
        let covers = overlap(x0, x1, c.x0, c.x1) > 0.8 * (x1 - x0);
        if !covers || (from == to && hit.len() == 1) {
            continue;
        }
        let far = distance(&from, &to);
        let long = from.chars().count().max(to.chars().count());
        // Joining is for split words, not for a candidate that lost the spaces of a phrase.
        if old.iter().filter(|w| letters(&w.text).chars().count() >= 5).count() >= 2 {
            continue;
        }
        let broken = is_broken(&joined);
        let weak = broken || old.iter().any(|w| damaged(w));
        let trusted = *votes >= 2 || conf >= 88.0 || (conf >= 78.0 && (weak || hit.len() > 1));
        // A very different reading needs agreement between passes.
        if !trusted || (far * 2 > long && *votes < 2 && !broken) {
            continue;
        }
        // Tesseract sometimes gives one word the box of a whole phrase.
        let slack = if hit.len() > 1 { 0 } else { 2 };
        if to.chars().count() + slack < from.chars().count() {
            continue;
        }
        let edge = |c: &char| !c.is_alphabetic();
        let lead: String = joined.chars().take_while(edge).collect();
        let tail: Vec<char> = joined.chars().rev().take_while(edge).collect();
        let tail: String = if from.is_empty() { String::new() } else { tail.into_iter().rev().collect() };
        let lead = if broken { String::new() } else { lead };
        let tail = if weak { c.text.chars().skip_while(|c| !c.is_alphabetic()).skip_while(|c| c.is_alphabetic()).collect() } else { tail };
        let merged = Word { text: format!("{lead}{to}{tail}"), x0, y0: c.y0, x1, y1: c.y1 };
        for i in hit.iter().rev() {
            words.remove(*i);
        }
        words.push(merged);
    }
    for w in words.iter_mut().filter(|w| !w.text.chars().any(char::is_alphanumeric)) {
        let best = passes
            .iter()
            .flatten()
            .filter(|c| c.conf >= 75.0 && !c.word.text.chars().any(char::is_alphanumeric) && same_row(&c.word, w))
            .filter(|c| overlap(w.x0, w.x1, c.word.x0, c.word.x1) > 0.7 * (w.x1 - w.x0).max(c.word.x1 - c.word.x0))
            .max_by(|a, b| a.conf.total_cmp(&b.conf));
        if let Some(c) = best {
            w.text = c.word.text.clone();
        }
    }
    // The second Windows pass shares the mistakes of the first: only Tesseract confirms.
    let confirmed =
        |w: &Word| agreed.iter().any(|(c, _)| c.conf > SECOND_PASS && same_row(&c.word, w) && letters(&c.word.text) == letters(&w.text));
    repair_damaged(&mut words, |w| damaged(w) && !confirmed(w));
    let mut lines = to_lines(words);
    for l in &mut lines {
        finish_line(l);
    }
    lines.retain(|l| {
        // Emblems and stamps produce stray short tokens: keep lines with evidence of text.
        let digits = |w: &Word| w.text.chars().filter(|c| is_digit(*c)).count();
        let real = |w: &&Word| letters(&w.text).chars().count() >= 3;
        l.words.iter().any(|w| w.text == UNREADABLE || digits(w) >= 2 || (real(&w) && confirmed(w)))
            || l.words.iter().filter(real).count() >= 2
    });
    lines
}

/// A pen stroke through a word can hide one letter. When the same document contains the
/// complete word at least twice, use it; undamaged words are never changed.
fn repair_damaged(words: &mut [Word], broken: impl Fn(&Word) -> bool) {
    let all: Vec<String> = words.iter().map(|w| letters(&w.text)).collect();
    for i in 0..words.len() {
        let l = &all[i];
        if l.chars().count() < 4 || has_digit(&words[i].text) || all.iter().filter(|o| *o == l).count() > 1 || !broken(&words[i]) {
            continue;
        }
        let known = all.iter().find(|o| distance(o, l) == 1 && all.iter().filter(|p| p == o).count() >= 2);
        if let Some(k) = known {
            words[i].text = words[i].text.replace(l.as_str(), k);
        }
    }
}

fn to_lines(mut words: Vec<Word>) -> Vec<Line> {
    words.sort_by(|a, b| b.x1.total_cmp(&a.x1)); // right to left
    let mut lines: Vec<Line> = Vec::new();
    for w in words {
        let h = w.y1 - w.y0;
        let place = lines.iter_mut().find(|l| {
            let last = &l.words[l.words.len() - 1];
            let lh = (last.y1 - last.y0).max(h);
            let mid = (w.y0 + w.y1) / 2.0;
            let lmid = (last.y0 + last.y1) / 2.0;
            (mid - lmid).abs() < 0.45 * lh && last.x0 - w.x1 < 1.8 * lh
        });
        match place {
            Some(l) => l.words.push(w),
            None => lines.push(Line { words: vec![w] }),
        }
    }
    lines.sort_by(|a, b| a.mid().total_cmp(&b.mid()));
    lines
}

/// Restore left-to-right runs, rejoin split numbers and mark unreadable tokens.
fn finish_line(l: &mut Line) {
    let latin = |w: &Word| w.text.chars().any(|c| c.is_ascii_alphabetic()) && !w.text.chars().any(is_arabic);
    let numeric = |w: &Word| has_digit(&w.text) && w.text.chars().all(|c| is_digit(c) || "/.,:-".contains(c));
    let mut out: Vec<Word> = Vec::new();
    let mut i = 0;
    while i < l.words.len() {
        let mut j = i;
        while j < l.words.len() && latin(&l.words[j]) {
            j += 1;
        }
        if j > i {
            out.extend(l.words[i..j].iter().rev().cloned());
            i = j;
            continue;
        }
        let w = l.words[i].clone();
        if let Some(p) = out.last_mut() {
            // `w` lies left of `p`: a number split by a narrow gap reads left to right.
            if numeric(p) && numeric(&w) && p.x0 - w.x1 < 0.45 * (p.y1 - p.y0).max(w.y1 - w.y0) {
                *p = Word { text: format!("{}{}", w.text, p.text), x0: w.x0, y0: p.y0.min(w.y0), x1: p.x1, y1: p.y1.max(w.y1) };
                i += 1;
                continue;
            }
        }
        out.push(w);
        i += 1;
    }
    for w in &mut out {
        let lat = w.text.chars().any(|c| c.is_ascii_alphabetic());
        let ara = w.text.chars().any(|c| is_arabic(c) || (is_digit(c) && !c.is_ascii()));
        if lat && ara {
            w.text = UNREADABLE.into();
        }
    }
    l.words = out;
}

/// Plain text: lines that share a row are written right to left on one text line.
pub fn to_text(lines: &[Line]) -> String {
    let mut rows: Vec<Vec<&Line>> = Vec::new();
    for l in lines {
        let row = rows.iter_mut().find(|r| {
            r.iter().all(|o| {
                (o.mid() - l.mid()).abs() < 0.4 * (o.y1() - o.y0()).min(l.y1() - l.y0()) && overlap(o.x0(), o.x1(), l.x0(), l.x1()) <= 0.0
            })
        });
        match row {
            Some(r) => r.push(l),
            None => rows.push(vec![l]),
        }
    }
    let mut out = String::new();
    for r in &mut rows {
        r.sort_by(|a, b| b.x1().total_cmp(&a.x1()));
        out.push_str(&r.iter().map(|l| l.text()).collect::<Vec<_>>().join("    "));
        out.push('\n');
    }
    out
}

// ───────────── invisible text layer

/// Write a one-page PDF holding only invisible text at the recognized positions.
/// Character codes are UTF-16 units and `ToUnicode` maps them to themselves; the font is
/// never drawn. `dpi` converts image pixels to points.
pub fn write_text_layer(lines: &[Line], size: (u32, u32), dpi: f32, out: &std::path::Path) -> crate::error::Result<()> {
    use lopdf::{dictionary, Document, Object, Stream};
    let k = 72.0 / dpi;
    let (pw, ph) = (size.0 as f32 * k, size.1 as f32 * k);
    let mut ops = String::from("BT\n3 Tr\n");
    for l in lines {
        let mut words: Vec<&Word> = l.words.iter().filter(|w| w.text != UNREADABLE).collect();
        words.sort_by(|a, b| a.x0.total_cmp(&b.x0)); // visual order, as PDF producers write it
        for (i, w) in words.iter().enumerate() {
            let visual = visual_order(&w.text);
            let units: Vec<u16> = visual.encode_utf16().collect();
            let width = (w.x1 - w.x0).max(1.0) * k;
            let fs = ((w.y1 - w.y0) * k).max(1.0);
            // Every glyph is half an em wide; Tz stretches the word to its box.
            let tz = width / (units.len().max(1) as f32 * 0.5 * fs) * 100.0;
            let hex: String = units.iter().map(|u| format!("{u:04X}")).collect();
            let space = if i + 1 < words.len() { "0020" } else { "" };
            ops.push_str(&format!(
                "/F1 {fs:.2} Tf {tz:.2} Tz 1 0 0 1 {:.2} {:.2} Tm <{hex}{space}> Tj\n",
                w.x0 * k,
                ph - w.y1 * k + 0.2 * fs
            ));
        }
    }
    ops.push_str("ET\n");
    let cmap = "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n1 beginbfrange\n<0000> <FFFF> <0000>\nendbfrange\nendcmap\nend\nend\n";
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let uni = doc.add_object(Stream::new(dictionary! {}, cmap.as_bytes().to_vec()));
    let desc = doc.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => "InvisibleText", "Flags" => 4,
        "FontBBox" => vec![0.into(), (-200).into(), 500.into(), 800.into()],
        "ItalicAngle" => 0, "Ascent" => 800, "Descent" => -200, "CapHeight" => 800, "StemV" => 80,
    });
    let cid = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "InvisibleText", "DW" => 500,
        "CIDToGIDMap" => "Identity", "FontDescriptor" => desc,
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0,
        },
    });
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "InvisibleText", "Encoding" => "Identity-H",
        "DescendantFonts" => vec![cid.into()], "ToUnicode" => uni,
    });
    let content = doc.add_object(Stream::new(dictionary! {}, ops.into_bytes()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => content,
        "MediaBox" => vec![0.into(), 0.into(), Object::Real(pw), Object::Real(ph)],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    });
    doc.objects.insert(pages, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }));
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", root);
    doc.compress();
    doc.save(out)?;
    Ok(())
}

fn visual_order(text: &str) -> String {
    // Latin words keep their order; without this, "due," would become ",due".
    if text.chars().any(|c| c.is_alphabetic()) && !text.chars().any(is_arabic) {
        return text.to_string();
    }
    let info = unicode_bidi::BidiInfo::new(text, Some(unicode_bidi::Level::rtl()));
    info.paragraphs.first().map(|p| info.reorder_line(p, p.range.clone()).into_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, x0: f32, x1: f32) -> Word {
        Word { text: text.into(), x0, y0: 100.0, x1, y1: 140.0 }
    }
    fn c(text: &str, x0: f32, x1: f32, conf: f32) -> Candidate {
        Candidate { word: w(text, x0, x1), conf }
    }
    fn text(l: &[Line]) -> String {
        to_text(l).trim_end().to_string()
    }

    #[test]
    fn confident_tesseract_fixes_letters_but_never_numbers() {
        let base = vec![w("المدبنة", 300.0, 400.0), w("٢٠٢٤/٠٥/١٧", 100.0, 280.0)];
        let t = vec![c("المدينة", 300.0, 400.0, 92.0), c("7075/07/11", 100.0, 280.0, 95.0)];
        assert_eq!(text(&merge(base, &[t], |_| false)), "المدينة ٢٠٢٤/٠٥/١٧");
    }

    #[test]
    fn lost_zero_is_completed_only_where_there_is_more_ink() {
        let half = |text: &str, x0: f32, x1: f32| Word { text: text.into(), x0: x0 / 2.0, y0: 50.0, x1: x1 / 2.0, y1: 70.0 };
        let run = |second: Word| {
            let mut base = vec![w("٣٢", 100.0, 150.0)];
            complete_numbers(&mut base, &[second], 2.0);
            base[0].text.clone()
        };
        assert_eq!(run(half("٣٢٠", 100.0, 175.0)), "٣٢٠");
        assert_eq!(run(half("٣٢٠", 100.0, 151.0)), "٣٢", "no room for another digit");
        assert_eq!(run(half("٣٧٠", 100.0, 175.0)), "٣٢", "other digits are not taken over");
        assert_eq!(run(half("٣٢٠", 300.0, 375.0)), "٣٢", "another place");
        let mut date = vec![w("٢٠٢٤/", 100.0, 200.0), w("٠٥", 205.0, 250.0)];
        complete_numbers(&mut date, &[half("٢٠٢٤/٠٥", 100.0, 250.0)], 2.0);
        assert_eq!((date[0].text.as_str(), date[1].text.as_str()), ("٢٠٢٤/", "٠٥"), "pieces of one number");
    }

    #[test]
    fn split_word_is_joined_and_phrase_box_is_rejected() {
        let base = vec![w("المر", 360.0, 400.0), w("فقات", 300.0, 355.0)];
        assert_eq!(text(&merge(base, &[vec![c("المرفقات", 300.0, 400.0, 90.0)]], |_| false)), "المرفقات");
        // A short neighbour must not be swallowed either.
        let base = vec![w("نص", 300.0, 360.0), w("عربي", 180.0, 290.0)];
        let wide = vec![c("عربي", 180.0, 360.0, 95.0)];
        assert_eq!(text(&merge(base, &[wide.clone(), wide], |_| false)), "نص عربي");
        let base = vec![w("مكتبة", 300.0, 400.0), w("الجامعة", 180.0, 290.0)];
        let wrong = vec![c("الجامعة", 180.0, 400.0, 95.0)];
        assert_eq!(text(&merge(base, &[wrong.clone(), wrong], |_| false)), "مكتبة الجامعة");
    }

    #[test]
    fn only_damaged_words_are_repaired_from_the_document() {
        let row = |t: &str, y: f32| Word { text: t.into(), x0: 100.0, y0: y, x1: 200.0, y1: y + 40.0 };
        let base = || vec![row("مدرسة", 0.0), row("مدرسة", 100.0), row("درسة", 200.0), row("كتاب", 200.0 + 100.0)];
        let ok = |t: &str, y: f32| Candidate { word: row(t, y), conf: 90.0 };
        let conf = vec![ok("مدرسة", 0.0), ok("مدرسة", 100.0), ok("كتاب", 300.0)];
        let fixed = merge(base(), std::slice::from_ref(&conf), |w| w.y0 == 200.0);
        assert!(!text(&fixed).contains("\nدرسة"), "{}", text(&fixed));
        let mut kept = base();
        kept.push(Word { text: "جديدة".into(), x0: 0.0, y0: 200.0, x1: 90.0, y1: 240.0 });
        assert!(text(&merge(kept, &[conf], |_| false)).contains("درسة جديدة"));
    }

    #[test]
    fn mixed_scripts_are_marked_unreadable_and_split_numbers_rejoined() {
        assert_eq!(text(&merge(vec![w("A٥٢ل", 100.0, 200.0)], &[], |_| false)), UNREADABLE);
        let l = merge(vec![w("٠٢٤/٠٥", 120.0, 220.0), w("٢", 105.0, 118.0)], &[], |_| false);
        assert_eq!(text(&l), "٢٠٢٤/٠٥");
    }

    #[test]
    fn underline_is_removed_and_kashida_is_kept() {
        let mut img = GrayImage::from_pixel(1000, 200, Luma([255]));
        let mut bar = |x0: u32, x1: u32, y0: u32, y1: u32| {
            for (x, y) in (x0..x1).flat_map(|x| (y0..y1).map(move |y| (x, y))) {
                img.put_pixel(x, y, Luma([0]));
            }
        };
        bar(100, 300, 60, 64); // underline …
        (0..9).for_each(|i| bar(102 + i * 22, 118 + i * 22, 30, 52)); // … below letters
        bar(600, 700, 150, 156); // kashida: nothing above
        let out = remove_strokes(&img);
        assert_eq!(out.get_pixel(200, 62).0[0], 255);
        assert_eq!(out.get_pixel(110, 40).0[0], 0, "letters stay");
        assert_eq!(out.get_pixel(650, 152).0[0], 0, "kashida stays");
    }

    #[test]
    fn tsv_words_are_scaled() {
        let t = "level\tpage_num\n5\t1\t1\t1\t1\t1\t10\t20\t30\t8\t91.5\tنص\n4\t1\t1\t1\t1\t0\t0\t0\t9\t9\t-1\t\n";
        let v = parse_tsv(t, 2.0);
        assert_eq!((v.len(), v[0].word.x0, v[0].word.x1, v[0].word.y1), (1, 20.0, 80.0, 56.0));
    }
}
