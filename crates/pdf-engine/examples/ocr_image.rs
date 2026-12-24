//! Recognize one image from the command line: `cargo run --example ocr_image -- in.jpg out.docx [langs]`
//! The file type follows the output name: txt, docx, pdf, xlsx or html.
use pdf_engine::{
    context::JobContext,
    engines::EngineSet,
    ops::image_text::{self, TextFormat},
    qpdf::Qpdf,
};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, ..] = a.as_slice() else { return Err("usage: ocr_image <image> <output> [languages]".into()) };
    let set = EngineSet::discover(&PathBuf::from("src-tauri/resources"), None, None);
    let tess = set.tesseract.clone().ok_or("Tesseract is not installed")?;
    let work = tempfile::tempdir()?;
    let langs = a.get(2).map(String::as_str).unwrap_or("eng+ara");
    let format = [TextFormat::Docx, TextFormat::Pdf, TextFormat::Xlsx, TextFormat::Html]
        .into_iter()
        .find(|f| output.to_lowercase().ends_with(&format!(".{}", f.extension())))
        .unwrap_or_default();
    let qpdf = Qpdf::new(&std::path::absolute("src-tauri/resources/engines/qpdf/qpdf.exe")?);
    let r = image_text::images_to_text(
        &qpdf,
        &tess,
        set.tessdata.as_deref(),
        &[PathBuf::from(input)],
        langs,
        format,
        &PathBuf::from(output),
        &JobContext::new(work.path()),
    )?;
    r.warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    Ok(())
}
