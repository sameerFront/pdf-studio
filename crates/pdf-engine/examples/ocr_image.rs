//! Recognize one image from the command line: `cargo run --example ocr_image -- in.jpg out.txt [langs]`
use pdf_engine::{context::JobContext, engines::EngineSet, ops::ocr};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, ..] = a.as_slice() else { return Err("usage: ocr_image <image> <output.txt> [languages]".into()) };
    let set = EngineSet::discover(&PathBuf::from("src-tauri/resources"), None, None);
    let tess = set.tesseract.clone().ok_or("Tesseract is not installed")?;
    let work = tempfile::tempdir()?;
    let langs = a.get(2).map(String::as_str).unwrap_or("eng+ara");
    let r = ocr::images_to_text(
        &tess,
        set.tessdata.as_deref(),
        &[PathBuf::from(input)],
        langs,
        &PathBuf::from(output),
        &JobContext::new(work.path()),
    )?;
    r.warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    Ok(())
}
