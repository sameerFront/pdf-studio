//! Bookmarks (document outlines) of merged documents. QPDF copies pages but not the
//! outlines of the inputs, so they are read from every input, mapped to the merged pages
//! and written as one tree with a top-level entry per file.

use std::collections::HashSet;
use std::path::Path;

use lopdf::{dictionary, Dictionary, Document, Object, ObjectId};

use crate::ops::info::{decode_pdf_string, encode_pdf_string};
use crate::{EngineError, Result};

const MAX_ITEMS: usize = 20_000;
const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub title: String,
    /// 1-based page, when the target is a page of the same document.
    pub page: Option<u32>,
    pub children: Vec<Bookmark>,
}

fn resolve<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    doc.dereference(o).map(|(_, o)| o).unwrap_or(o)
}

/// Look a named destination up in a name tree.
fn in_name_tree<'a>(doc: &'a Document, node: &'a Dictionary, name: &[u8], depth: usize) -> Option<&'a Object> {
    if depth > MAX_DEPTH {
        return None;
    }
    if let Some(names) = node.get(b"Names").ok().and_then(|n| resolve(doc, n).as_array().ok()) {
        for pair in names.chunks(2) {
            if let [k, v] = pair {
                if resolve(doc, k).as_str().ok() == Some(name) {
                    return Some(resolve(doc, v));
                }
            }
        }
    }
    let kids = node.get(b"Kids").ok().and_then(|k| resolve(doc, k).as_array().ok())?;
    kids.iter().filter_map(|k| resolve(doc, k).as_dict().ok()).find_map(|k| in_name_tree(doc, k, name, depth + 1))
}

struct Reader<'a> {
    doc: &'a Document,
    pages: std::collections::HashMap<ObjectId, u32>,
    seen: HashSet<ObjectId>,
}

impl Reader<'_> {
    fn dest_page(&self, dest: &Object, depth: usize) -> Option<u32> {
        if depth > 4 {
            return None;
        }
        match resolve(self.doc, dest) {
            Object::Array(a) => match a.first()? {
                Object::Reference(r) => self.pages.get(r).copied(),
                Object::Integer(i) => u32::try_from(*i).ok()?.checked_add(1).filter(|p| *p as usize <= self.pages.len()),
                _ => None,
            },
            Object::Dictionary(d) => self.dest_page(d.get(b"D").ok()?, depth + 1),
            Object::Name(n) | Object::String(n, _) => {
                let cat = self.doc.catalog().ok()?;
                let old = cat.get(b"Dests").ok().and_then(|d| resolve(self.doc, d).as_dict().ok()).and_then(|d| d.get(n).ok());
                let found = old.or_else(|| {
                    let names = resolve(self.doc, cat.get(b"Names").ok()?).as_dict().ok()?;
                    in_name_tree(self.doc, resolve(self.doc, names.get(b"Dests").ok()?).as_dict().ok()?, n, 0)
                })?;
                self.dest_page(found, depth + 1)
            }
            _ => None,
        }
    }

    fn siblings(&mut self, first: Option<ObjectId>, depth: usize) -> Vec<Bookmark> {
        let mut out = Vec::new();
        let mut cur = first;
        while let Some(id) = cur {
            if depth > MAX_DEPTH || self.seen.len() >= MAX_ITEMS || !self.seen.insert(id) {
                break; // cyclic or absurd outline
            }
            let Ok(d) = self.doc.get_dictionary(id) else { break };
            let title = d.get(b"Title").ok().and_then(|t| resolve(self.doc, t).as_str().ok()).map(decode_pdf_string).unwrap_or_default();
            let page = match d.get(b"Dest") {
                Ok(dest) => self.dest_page(dest, 0),
                Err(_) => d
                    .get(b"A")
                    .ok()
                    .and_then(|a| resolve(self.doc, a).as_dict().ok())
                    .filter(|a| a.get(b"S").ok().and_then(|s| s.as_name().ok()) == Some(b"GoTo".as_slice()))
                    .and_then(|a| self.dest_page(a.get(b"D").ok()?, 0)),
            };
            let next = d.get(b"Next").ok().and_then(|n| n.as_reference().ok());
            let child = d.get(b"First").ok().and_then(|n| n.as_reference().ok());
            let children = self.siblings(child, depth + 1);
            out.push(Bookmark { title, page, children });
            cur = next;
        }
        out
    }
}

/// Bookmarks of a loaded document (empty when it has none).
pub fn read(doc: &Document) -> Vec<Bookmark> {
    let first = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Outlines").ok())
        .and_then(|o| resolve(doc, o).as_dict().ok())
        .and_then(|o| o.get(b"First").ok())
        .and_then(|f| f.as_reference().ok());
    let pages = doc.get_pages().into_iter().map(|(n, id)| (id, n)).collect();
    Reader { doc, pages, seen: HashSet::new() }.siblings(first, 0)
}

/// Re-target bookmarks with `map` (old page → new page); entries whose page was left out
/// disappear unless they still have children.
pub fn remap(items: Vec<Bookmark>, map: &dyn Fn(u32) -> Option<u32>) -> Vec<Bookmark> {
    items
        .into_iter()
        .filter_map(|b| {
            let children = remap(b.children, map);
            let page = b.page.and_then(map).or_else(|| children.iter().find_map(|c| c.page));
            page.map(|p| Bookmark { title: b.title, page: Some(p), children })
        })
        .collect()
}

fn write_level(
    doc: &mut Document,
    items: &[Bookmark],
    parent: ObjectId,
    pages: &std::collections::BTreeMap<u32, ObjectId>,
) -> Option<(ObjectId, ObjectId)> {
    let ids: Vec<ObjectId> = items.iter().map(|_| doc.new_object_id()).collect();
    for (i, b) in items.iter().enumerate() {
        let mut d = dictionary! { "Title" => encode_pdf_string(&b.title), "Parent" => parent };
        if let Some(pid) = b.page.and_then(|p| pages.get(&p)) {
            d.set("Dest", vec![Object::Reference(*pid), Object::Name(b"Fit".to_vec())]);
        }
        if i > 0 {
            d.set("Prev", ids[i - 1]);
        }
        if let Some(n) = ids.get(i + 1) {
            d.set("Next", *n);
        }
        if let Some((f, l)) = write_level(doc, &b.children, ids[i], pages) {
            d.set("First", f);
            d.set("Last", l);
            d.set("Count", -(b.children.len() as i64)); // collapsed
        }
        doc.objects.insert(ids[i], Object::Dictionary(d));
    }
    Some((*ids.first()?, *ids.last()?))
}

/// Replace the outline of the PDF at `input` and save it to `out`.
pub fn write(input: &Path, out: &Path, items: &[Bookmark]) -> Result<()> {
    let mut doc = crate::ops::info::load_lopdf(input, None)?;
    let pages = doc.get_pages();
    let root = doc.new_object_id();
    if let Some((f, l)) = write_level(&mut doc, items, root, &pages) {
        doc.objects.insert(
            root,
            Object::Dictionary(dictionary! { "Type" => "Outlines", "First" => f, "Last" => l, "Count" => items.len() as i64 }),
        );
        doc.catalog_mut()?.set("Outlines", root);
    }
    doc.save(out).map_err(|e| EngineError::failed("lopdf", e))?;
    Ok(())
}
