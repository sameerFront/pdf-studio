//! Typed tool requests (IPC contract) and their execution. Every option is re-validated
//! here; the frontend's validation is only a convenience.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use pdf_engine::ops::{convert, optimize, organize, overlay, security, OpOutput};
use pdf_engine::qpdf::{Qpdf, Secret, Source};
use pdf_engine::JobContext;
use serde::Deserialize;

use crate::commit;
use crate::error::{AppError, AppResult};
use crate::grants::{display_name, GrantKind};
use crate::state::AppState;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputRef {
    pub file_id: String,
    #[serde(default)]
    pub password: Option<Secret>,
    #[serde(default)]
    pub pages: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ImageSrc {
    File {
        file_id: String,
    },
    /// Small PNG (drawn signature) as base64, at most 8 MiB decoded.
    Data {
        base64: String,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum InsertSpec {
    Blank { count: u32, width_pt: f32, height_pt: f32 },
    Document { input: InputRef },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "tool", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum JobRequest {
    MergePdf {
        inputs: Vec<InputRef>,
        output: String,
    },
    SplitPdf {
        input: InputRef,
        mode: organize::SplitMode,
        output: String,
    },
    OrganizePdf {
        inputs: Vec<InputRef>,
        pages: Vec<organize::OrganizedPage>,
        output: String,
    },
    RemovePages {
        input: InputRef,
        pages: String,
        output: String,
    },
    ExtractPages {
        input: InputRef,
        pages: String,
        separate: bool,
        output: String,
    },
    RotatePdf {
        input: InputRef,
        pages: String,
        degrees: u16,
        output: String,
    },
    DuplicatePages {
        input: InputRef,
        pages: String,
        copies: u32,
        position: organize::Position,
        output: String,
    },
    ReversePages {
        input: InputRef,
        pages: String,
        output: String,
    },
    InsertPages {
        input: InputRef,
        insert: InsertSpec,
        position: organize::Position,
        output: String,
    },
    ImagesToPdf {
        images: Vec<String>,
        options: convert::ImagesToPdfOptions,
        output: String,
    },
    TextToPdf {
        input: InputRef,
        options: convert::TextToPdfOptions,
        output: String,
    },
    PdfToImages {
        input: InputRef,
        options: convert::PdfToImagesOptions,
        output: String,
    },
    PdfToText {
        input: InputRef,
        options: convert::PdfToTextOptions,
        output: String,
    },
    ExtractImages {
        input: InputRef,
        pages: String,
        output: String,
    },
    CompressPdf {
        input: InputRef,
        level: optimize::CompressionLevel,
        output: String,
    },
    RepairPdf {
        input: InputRef,
        output: String,
    },
    FlattenPdf {
        input: InputRef,
        output: String,
    },
    ProtectPdf {
        input: InputRef,
        user_password: Secret,
        owner_password: Option<Secret>,
        allow: Vec<String>,
        output: String,
    },
    UnlockPdf {
        input: InputRef,
        output: String,
    },
    PdfPermissions {
        input: InputRef,
        owner_password: Secret,
        allow: Vec<String>,
        output: String,
    },
    EditMetadata {
        input: InputRef,
        metadata: security::MetadataEdit,
        output: String,
    },
    RemoveMetadata {
        input: InputRef,
        options: security::RemoveMetadataOptions,
        output: String,
    },
    WatermarkPdf {
        input: InputRef,
        options: overlay::WatermarkOptions,
        image: Option<ImageSrc>,
        output: String,
    },
    PageNumbers {
        input: InputRef,
        options: overlay::PageNumberOptions,
        output: String,
    },
    HeaderFooter {
        input: InputRef,
        options: overlay::HeaderFooterOptions,
        output: String,
    },
    CropPdf {
        input: InputRef,
        options: overlay::CropOptions,
        output: String,
    },
    SignPdf {
        input: InputRef,
        options: overlay::VisualSignatureOptions,
        image: Option<ImageSrc>,
        output: String,
    },
    EditPdf {
        input: InputRef,
        items: Vec<overlay::EditItem>,
        images: Vec<ImageSrc>,
        output: String,
    },
    FillPdfForm {
        input: InputRef,
        values: Vec<pdf_engine::ops::forms::FieldValue>,
        flatten: bool,
        output: String,
    },
    RedactPdf {
        input: InputRef,
        options: pdf_engine::ops::redact::RedactOptions,
        output: String,
    },
    OcrPdf {
        input: InputRef,
        options: pdf_engine::ops::ocr::OcrOptions,
        output: String,
    },
    ImageToText {
        images: Vec<String>,
        languages: String,
        #[serde(default)]
        format: pdf_engine::ops::image_text::TextFormat,
        output: String,
    },
    ScannedPdfToText {
        input: InputRef,
        options: pdf_engine::ops::ocr::OcrOptions,
        output: String,
    },
    OfficeToPdf {
        input: InputRef,
        output: String,
    },
    HtmlToPdf {
        input: Option<InputRef>,
        html: Option<String>,
        options: pdf_engine::ops::html::HtmlOptions,
        output: String,
    },
    PdfToWord {
        input: InputRef,
        options: pdf_engine::ops::reconstruct::WordOptions,
        output: String,
    },
    PdfToExcel {
        input: InputRef,
        options: pdf_engine::ops::reconstruct::ExcelOptions,
        output: String,
    },
    PdfToPowerpoint {
        input: InputRef,
        options: pdf_engine::ops::reconstruct::PptOptions,
        output: String,
    },
    EditOriginalText {
        input: InputRef,
        edits: Vec<pdf_engine::ops::textedit::TextEdit>,
        output: String,
    },
    PdfToPdfa {
        input: InputRef,
        output: String,
    },
    /// `certificate` is a read grant for a .pfx/.p12 file.
    DigitalSignature {
        input: InputRef,
        certificate: String,
        certificate_password: Secret,
        options: pdf_engine::ops::signature::SignOptions,
        output: String,
    },
}

impl JobRequest {
    pub fn tool_id(&self) -> &'static str {
        match self {
            JobRequest::MergePdf { .. } => "merge-pdf",
            JobRequest::SplitPdf { .. } => "split-pdf",
            JobRequest::OrganizePdf { .. } => "organize-pdf",
            JobRequest::RemovePages { .. } => "remove-pages",
            JobRequest::ExtractPages { .. } => "extract-pages",
            JobRequest::RotatePdf { .. } => "rotate-pdf",
            JobRequest::DuplicatePages { .. } => "duplicate-pages",
            JobRequest::ReversePages { .. } => "reverse-pages",
            JobRequest::InsertPages { .. } => "insert-pages",
            JobRequest::ImagesToPdf { .. } => "images-to-pdf",
            JobRequest::TextToPdf { .. } => "text-to-pdf",
            JobRequest::PdfToImages { .. } => "pdf-to-images",
            JobRequest::PdfToText { .. } => "pdf-to-text",
            JobRequest::ExtractImages { .. } => "extract-images",
            JobRequest::CompressPdf { .. } => "compress-pdf",
            JobRequest::RepairPdf { .. } => "repair-pdf",
            JobRequest::FlattenPdf { .. } => "flatten-pdf",
            JobRequest::ProtectPdf { .. } => "protect-pdf",
            JobRequest::UnlockPdf { .. } => "unlock-pdf",
            JobRequest::PdfPermissions { .. } => "pdf-permissions",
            JobRequest::EditMetadata { .. } => "edit-metadata",
            JobRequest::RemoveMetadata { .. } => "remove-metadata",
            JobRequest::WatermarkPdf { .. } => "watermark-pdf",
            JobRequest::PageNumbers { .. } => "page-numbers",
            JobRequest::HeaderFooter { .. } => "header-footer",
            JobRequest::CropPdf { .. } => "crop-pdf",
            JobRequest::SignPdf { .. } => "sign-pdf",
            JobRequest::EditPdf { .. } => "edit-pdf",
            JobRequest::FillPdfForm { .. } => "fill-pdf-form",
            JobRequest::RedactPdf { .. } => "redact-pdf",
            JobRequest::OcrPdf { .. } => "ocr-pdf",
            JobRequest::ImageToText { .. } => "image-to-text",
            JobRequest::ScannedPdfToText { .. } => "scanned-pdf-to-text",
            JobRequest::OfficeToPdf { .. } => "office-to-pdf",
            JobRequest::HtmlToPdf { .. } => "html-to-pdf",
            JobRequest::DigitalSignature { .. } => "digital-signature",
            JobRequest::PdfToWord { .. } => "pdf-to-word",
            JobRequest::PdfToPdfa { .. } => "pdf-to-pdfa",
            JobRequest::EditOriginalText { .. } => "edit-original-text",
            JobRequest::PdfToExcel { .. } => "pdf-to-excel",
            JobRequest::PdfToPowerpoint { .. } => "pdf-to-powerpoint",
        }
    }

    fn output_id(&self) -> &str {
        match self {
            JobRequest::MergePdf { output, .. }
            | JobRequest::SplitPdf { output, .. }
            | JobRequest::OrganizePdf { output, .. }
            | JobRequest::RemovePages { output, .. }
            | JobRequest::ExtractPages { output, .. }
            | JobRequest::RotatePdf { output, .. }
            | JobRequest::DuplicatePages { output, .. }
            | JobRequest::ReversePages { output, .. }
            | JobRequest::InsertPages { output, .. }
            | JobRequest::ImagesToPdf { output, .. }
            | JobRequest::TextToPdf { output, .. }
            | JobRequest::PdfToImages { output, .. }
            | JobRequest::PdfToText { output, .. }
            | JobRequest::ExtractImages { output, .. }
            | JobRequest::CompressPdf { output, .. }
            | JobRequest::RepairPdf { output, .. }
            | JobRequest::FlattenPdf { output, .. }
            | JobRequest::ProtectPdf { output, .. }
            | JobRequest::UnlockPdf { output, .. }
            | JobRequest::PdfPermissions { output, .. }
            | JobRequest::EditMetadata { output, .. }
            | JobRequest::RemoveMetadata { output, .. }
            | JobRequest::WatermarkPdf { output, .. }
            | JobRequest::PageNumbers { output, .. }
            | JobRequest::HeaderFooter { output, .. }
            | JobRequest::CropPdf { output, .. }
            | JobRequest::SignPdf { output, .. }
            | JobRequest::EditPdf { output, .. }
            | JobRequest::FillPdfForm { output, .. }
            | JobRequest::RedactPdf { output, .. }
            | JobRequest::OcrPdf { output, .. }
            | JobRequest::ImageToText { output, .. }
            | JobRequest::ScannedPdfToText { output, .. }
            | JobRequest::OfficeToPdf { output, .. }
            | JobRequest::HtmlToPdf { output, .. }
            | JobRequest::DigitalSignature { output, .. }
            | JobRequest::PdfToWord { output, .. }
            | JobRequest::PdfToPdfa { output, .. }
            | JobRequest::EditOriginalText { output, .. }
            | JobRequest::PdfToExcel { output, .. }
            | JobRequest::PdfToPowerpoint { output, .. } => output,
        }
    }

    /// Tools producing several files write into a folder grant.
    pub fn is_multi_output(&self) -> bool {
        match self {
            JobRequest::SplitPdf { .. } | JobRequest::PdfToImages { .. } | JobRequest::ExtractImages { .. } => true,
            JobRequest::ExtractPages { separate, .. } => *separate,
            _ => false,
        }
    }
}

/// Resolved target for outputs.
pub enum Target {
    File { path: PathBuf, overwrite: bool },
    Folder { dir: PathBuf },
}

/// Everything a tool run needs, resolved from grants before execution starts.
pub struct Prepared {
    pub request: JobRequest,
    pub target: Target,
    pub inputs: Vec<PathBuf>,
    pub collision_rename: bool,
}

/// Validation phase (fast, on the command thread): grants, kinds, aliasing.
pub fn prepare(state: &AppState, request: JobRequest) -> AppResult<Prepared> {
    let grants = state.grants.lock().unwrap_or_else(|e| e.into_inner());
    let out_id = request.output_id().to_string();
    let target = if request.is_multi_output() {
        let g = grants.get(&out_id, GrantKind::OutputFolder)?;
        Target::Folder { dir: g.path }
    } else {
        let g = grants.get(&out_id, GrantKind::OutputFile)?;
        Target::File { path: g.path, overwrite: g.overwrite_confirmed }
    };
    let mut ids: Vec<String> = Vec::new();
    collect_inputs(&request, &mut ids);
    let mut inputs = Vec::new();
    for id in &ids {
        inputs.push(grants.resolve_read(id)?);
    }
    if let Target::File { path, .. } = &target {
        if inputs.iter().any(|i| i == path) {
            return Err(AppError::new("INVALID_INPUT", "errors.outputIsInput"));
        }
        // The chosen type and the file name must agree, or the file would not open.
        if let JobRequest::ImageToText { format, .. } = &request {
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(format.extension())) {
                return Err(AppError::new("INVALID_INPUT", "errors.invalidInput"));
            }
        }
    }
    let collision_rename = state.settings().collision_policy != "ask";
    Ok(Prepared { request, target, inputs, collision_rename })
}

fn collect_inputs(r: &JobRequest, ids: &mut Vec<String>) {
    let mut push = |i: &InputRef| ids.push(i.file_id.clone());
    match r {
        JobRequest::MergePdf { inputs, .. } | JobRequest::OrganizePdf { inputs, .. } => inputs.iter().for_each(&mut push),
        JobRequest::ImagesToPdf { images, .. } | JobRequest::ImageToText { images, .. } => ids.extend(images.iter().cloned()),
        JobRequest::SplitPdf { input, .. }
        | JobRequest::RemovePages { input, .. }
        | JobRequest::ExtractPages { input, .. }
        | JobRequest::RotatePdf { input, .. }
        | JobRequest::DuplicatePages { input, .. }
        | JobRequest::ReversePages { input, .. }
        | JobRequest::TextToPdf { input, .. }
        | JobRequest::PdfToImages { input, .. }
        | JobRequest::PdfToText { input, .. }
        | JobRequest::ExtractImages { input, .. }
        | JobRequest::CompressPdf { input, .. }
        | JobRequest::RepairPdf { input, .. }
        | JobRequest::FlattenPdf { input, .. }
        | JobRequest::ProtectPdf { input, .. }
        | JobRequest::UnlockPdf { input, .. }
        | JobRequest::PdfPermissions { input, .. }
        | JobRequest::EditMetadata { input, .. }
        | JobRequest::RemoveMetadata { input, .. }
        | JobRequest::PageNumbers { input, .. }
        | JobRequest::HeaderFooter { input, .. }
        | JobRequest::CropPdf { input, .. }
        | JobRequest::FillPdfForm { input, .. }
        | JobRequest::RedactPdf { input, .. }
        | JobRequest::OcrPdf { input, .. }
        | JobRequest::ScannedPdfToText { input, .. }
        | JobRequest::OfficeToPdf { input, .. }
        | JobRequest::PdfToWord { input, .. }
        | JobRequest::PdfToPdfa { input, .. }
        | JobRequest::EditOriginalText { input, .. }
        | JobRequest::PdfToExcel { input, .. }
        | JobRequest::PdfToPowerpoint { input, .. } => push(input),
        JobRequest::InsertPages { input, insert, .. } => {
            push(input);
            if let InsertSpec::Document { input } = insert {
                push(input);
            }
        }
        JobRequest::WatermarkPdf { input, image, .. } | JobRequest::SignPdf { input, image, .. } => {
            push(input);
            if let Some(ImageSrc::File { file_id }) = image {
                ids.push(file_id.clone());
            }
        }
        JobRequest::EditPdf { input, images, .. } => {
            push(input);
            for i in images {
                if let ImageSrc::File { file_id } = i {
                    ids.push(file_id.clone());
                }
            }
        }
        JobRequest::HtmlToPdf { input, .. } => {
            if let Some(i) = input {
                push(i);
            }
        }
        JobRequest::DigitalSignature { input, certificate, .. } => {
            push(input);
            ids.push(certificate.clone());
        }
    }
}

/// What kind of verification the output needs.
#[derive(Clone, Copy)]
pub enum OutKind {
    Pdf,
    Image(image::ImageFormat),
    Text,
    Any,
}

pub struct RunResult {
    pub files: Vec<(PathBuf, OutKind, u32)>,
    pub warnings: Vec<String>,
    pub report: Option<serde_json::Value>,
    /// Password to verify an encrypted output with.
    pub verify_password: Option<Secret>,
    /// Desired final file names for folder outputs (same order as files).
    pub names: Vec<String>,
}

fn pdf_out(o: OpOutput) -> RunResult {
    let names = o.files.iter().map(|(p, _)| display_name(p)).collect();
    RunResult {
        files: o.files.into_iter().map(|(p, n)| (p, OutKind::Pdf, n)).collect(),
        warnings: o.warnings,
        report: None,
        verify_password: None,
        names,
    }
}

fn kind_for(p: &Path) -> OutKind {
    match p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("pdf") => OutKind::Pdf,
        Some("png") => OutKind::Image(image::ImageFormat::Png),
        Some("jpg") => OutKind::Image(image::ImageFormat::Jpeg),
        Some("webp") => OutKind::Image(image::ImageFormat::WebP),
        Some("tiff") => OutKind::Image(image::ImageFormat::Tiff),
        Some("txt") => OutKind::Text,
        _ => OutKind::Any,
    }
}

fn other_out(o: OpOutput) -> RunResult {
    let names = o.files.iter().map(|(p, _)| display_name(p)).collect();
    RunResult {
        files: o
            .files
            .into_iter()
            .map(|(p, n)| {
                let k = kind_for(&p);
                (p, k, n)
            })
            .collect(),
        warnings: o.warnings,
        report: None,
        verify_password: None,
        names,
    }
}

fn src(path: &Path, input: &InputRef) -> Source {
    Source::new(path).with_password(input.password.clone())
}

fn stem_of(p: &Path) -> String {
    commit::safe_file_name(&p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "document".into()))
}

const MAX_INLINE_IMAGE: usize = 8 * 1024 * 1024;

fn load_image(src: &ImageSrc, inputs: &mut std::slice::Iter<'_, PathBuf>) -> AppResult<Vec<u8>> {
    match src {
        ImageSrc::File { .. } => {
            let p = inputs.next().ok_or_else(|| AppError::internal("image input missing"))?;
            let len = std::fs::metadata(p)?.len();
            if len > 64 * 1024 * 1024 {
                return Err(AppError::new("RESOURCE_LIMIT", "errors.resourceLimit"));
            }
            Ok(std::fs::read(p)?)
        }
        ImageSrc::Data { base64 } => {
            if base64.len() > MAX_INLINE_IMAGE * 4 / 3 + 16 {
                return Err(AppError::new("RESOURCE_LIMIT", "errors.resourceLimit"));
            }
            let raw = base64.split_once(',').map(|(_, b)| b).unwrap_or(base64);
            base64::engine::general_purpose::STANDARD.decode(raw).map_err(|_| AppError::new("INVALID_INPUT", "errors.invalidImage"))
        }
    }
}

/// Execute the tool (blocking thread). `stage` is the job's staging directory.
pub fn run(p: &Prepared, q: &Qpdf, ctx: &JobContext, stage: &Path, state: &Arc<AppState>) -> AppResult<RunResult> {
    let out = stage.join("out");
    std::fs::create_dir_all(&out)?;
    let single = |ext: &str| out.join(format!("result.{ext}"));
    let mut it = p.inputs.iter();
    let first = p.inputs.first().cloned().unwrap_or_default();
    let base = stem_of(&first);
    let today = state.today();
    Ok(match &p.request {
        JobRequest::MergePdf { inputs, .. } => {
            let ins: Vec<organize::MergeInput> = inputs
                .iter()
                .zip(p.inputs.iter())
                .map(|(i, path)| organize::MergeInput { source: src(path, i), pages: i.pages.clone() })
                .collect();
            pdf_out(organize::merge(q, &ins, &single("pdf"), ctx)?)
        }
        JobRequest::SplitPdf { input, mode, .. } => pdf_out(organize::split(q, &src(&first, input), mode, &out, &base, ctx)?),
        JobRequest::OrganizePdf { inputs, pages, .. } => {
            let sources: Vec<Source> = inputs.iter().zip(p.inputs.iter()).map(|(i, path)| src(path, i)).collect();
            pdf_out(organize::organize(q, &sources, pages, &single("pdf"), ctx)?)
        }
        JobRequest::RemovePages { input, pages, .. } => {
            pdf_out(organize::remove_pages(q, &src(&first, input), pages, &single("pdf"), ctx)?)
        }
        JobRequest::ExtractPages { input, pages, separate, .. } => {
            pdf_out(organize::extract_pages(q, &src(&first, input), pages, *separate, &single("pdf"), &out, &base, ctx)?)
        }
        JobRequest::RotatePdf { input, pages, degrees, .. } => {
            pdf_out(organize::rotate(q, &src(&first, input), pages, *degrees, &single("pdf"), ctx)?)
        }
        JobRequest::DuplicatePages { input, pages, copies, position, .. } => {
            pdf_out(organize::duplicate(q, &src(&first, input), pages, *copies, *position, &single("pdf"), ctx)?)
        }
        JobRequest::ReversePages { input, pages, .. } => pdf_out(organize::reverse(q, &src(&first, input), pages, &single("pdf"), ctx)?),
        JobRequest::InsertPages { input, insert, position, .. } => {
            let what = match insert {
                InsertSpec::Blank { count, width_pt, height_pt } => {
                    organize::InsertSource::Blank { count: *count, size: organize::PageSize { width_pt: *width_pt, height_pt: *height_pt } }
                }
                InsertSpec::Document { input: other } => {
                    organize::InsertSource::Document { source: src(&p.inputs[1], other), pages: other.pages.clone() }
                }
            };
            pdf_out(organize::insert_pages(q, &src(&first, input), what, *position, &single("pdf"), ctx)?)
        }
        JobRequest::ImagesToPdf { options, .. } => pdf_out(convert::images_to_pdf(&p.inputs, options, &single("pdf"), ctx)?),
        JobRequest::TextToPdf { options, .. } => pdf_out(convert::text_to_pdf(&first, options, &single("pdf"), ctx)?),
        JobRequest::PdfToImages { input, options, .. } => {
            other_out(convert::pdf_to_images(&first, input.password.as_ref(), options, &out, &base, ctx)?)
        }
        JobRequest::PdfToText { input, options, .. } => {
            other_out(convert::pdf_to_text(&first, input.password.as_ref(), options, &single("txt"), ctx)?)
        }
        JobRequest::ExtractImages { input, pages, .. } => {
            other_out(convert::extract_images(&first, input.password.as_ref(), pages, &out, &base, ctx)?)
        }
        JobRequest::CompressPdf { input, level, .. } => {
            let (o, rep) = optimize::compress(q, &src(&first, input), *level, &single("pdf"), ctx)?;
            let mut r = pdf_out(o);
            r.report = serde_json::to_value(rep).ok();
            r
        }
        JobRequest::RepairPdf { input, .. } => pdf_out(optimize::repair(q, &src(&first, input), &single("pdf"), ctx)?),
        JobRequest::FlattenPdf { input, .. } => pdf_out(optimize::flatten(&first, input.password.as_ref(), &single("pdf"), ctx)?),
        JobRequest::ProtectPdf { input, user_password, owner_password, allow, .. } => {
            let perms = security::parse_permissions(allow)?;
            let mut r = pdf_out(security::protect(
                q,
                &src(&first, input),
                user_password.clone(),
                owner_password.clone(),
                perms,
                &single("pdf"),
                ctx,
            )?);
            r.verify_password = Some(user_password.clone());
            r
        }
        JobRequest::UnlockPdf { input, .. } => pdf_out(security::unlock(q, &src(&first, input), &single("pdf"), ctx)?),
        JobRequest::PdfPermissions { input, owner_password, allow, .. } => {
            let perms = security::parse_permissions(allow)?;
            pdf_out(security::set_permissions(q, &src(&first, input), owner_password.clone(), perms, &single("pdf"), ctx)?)
        }
        JobRequest::EditMetadata { input, metadata, .. } => {
            pdf_out(security::edit_metadata(&first, input.password.as_ref(), metadata, &single("pdf"))?)
        }
        JobRequest::RemoveMetadata { input, options, .. } => {
            pdf_out(security::remove_metadata(q, &first, input.password.as_ref(), options, &single("pdf"), ctx)?)
        }
        JobRequest::WatermarkPdf { input, options, image, .. } => {
            it.next();
            let img = image.as_ref().map(|i| load_image(i, &mut it)).transpose()?;
            edit_doc(&first, input, &single("pdf"), |doc| overlay::watermark(doc, options, img.as_deref()))?
        }
        JobRequest::PageNumbers { input, options, .. } => {
            edit_doc(&first, input, &single("pdf"), |doc| overlay::page_numbers(doc, options))?
        }
        JobRequest::HeaderFooter { input, options, .. } => {
            let mut o = options.clone();
            o.date = today;
            o.file_name = display_name(&first);
            edit_doc(&first, input, &single("pdf"), |doc| overlay::header_footer(doc, &o))?
        }
        JobRequest::CropPdf { input, options, .. } => {
            let mut r = edit_doc(&first, input, &single("pdf"), |doc| overlay::crop(doc, options))?;
            r.warnings.push("cropping hides content outside the crop area; it does not remove it".into());
            r
        }
        JobRequest::SignPdf { input, options, image, .. } => {
            it.next();
            let img = image.as_ref().map(|i| load_image(i, &mut it)).transpose()?;
            let mut r = edit_doc(&first, input, &single("pdf"), |doc| overlay::visual_signature(doc, options, img.as_deref()))?;
            r.warnings.push("this is a visual signature, not a certificate-based digital signature".into());
            r
        }
        JobRequest::EditPdf { input, items, images, .. } => {
            if items.is_empty() {
                return Err(AppError::new("INVALID_INPUT", "errors.nothingToSave"));
            }
            it.next();
            let mut bytes = Vec::new();
            for i in images {
                bytes.push(load_image(i, &mut it)?);
            }
            edit_doc(&first, input, &single("pdf"), |doc| overlay::apply_edit_items(doc, items, &bytes))?
        }
        JobRequest::FillPdfForm { input, values, flatten, .. } => {
            pdf_out(pdf_engine::ops::forms::fill(&first, input.password.as_ref(), values, *flatten, &single("pdf"), ctx)?)
        }
        JobRequest::RedactPdf { input, options, .. } => {
            pdf_out(pdf_engine::ops::redact::redact(&first, input.password.as_ref(), options, &single("pdf"), ctx)?)
        }
        JobRequest::OcrPdf { input, options, .. } => {
            let eng = state.engines();
            let tess = eng.tesseract.clone().ok_or_else(|| AppError::new("ENGINE_MISSING", "errors.engineMissing"))?;
            pdf_out(pdf_engine::ops::ocr::ocr_pdf(q, &tess, eng.tessdata.as_deref(), &src(&first, input), options, &single("pdf"), ctx)?)
        }
        JobRequest::ScannedPdfToText { input, options, .. } => {
            let eng = state.engines();
            let tess = eng.tesseract.clone().ok_or_else(|| AppError::new("ENGINE_MISSING", "errors.engineMissing"))?;
            other_out(pdf_engine::ops::ocr::scanned_pdf_to_text(
                &tess,
                eng.tessdata.as_deref(),
                &first,
                input.password.as_ref(),
                options,
                &single("txt"),
                ctx,
            )?)
        }
        JobRequest::ImageToText { languages, format, .. } => {
            let eng = state.engines();
            let tess = eng.tesseract.clone().ok_or_else(|| AppError::new("ENGINE_MISSING", "errors.engineMissing"))?;
            let out = single(format.extension());
            let done =
                pdf_engine::ops::image_text::images_to_text(q, &tess, eng.tessdata.as_deref(), &p.inputs, languages, *format, &out, ctx)?;
            if *format == pdf_engine::ops::image_text::TextFormat::Pdf {
                pdf_out(done)
            } else {
                other_out(done)
            }
        }
        JobRequest::OfficeToPdf { .. } => {
            let eng = state.engines();
            let so = eng.soffice.clone().ok_or_else(|| AppError::new("ENGINE_MISSING", "errors.engineMissing"))?;
            pdf_out(pdf_engine::ops::office::office_to_pdf(&so, &first, &single("pdf"), ctx)?)
        }
        JobRequest::HtmlToPdf { html, options, .. } => {
            let eng = state.engines();
            let edge = eng.edge.clone().ok_or_else(|| AppError::new("ENGINE_MISSING", "errors.engineMissing"))?;
            let content = match (html, p.inputs.first()) {
                (Some(h), _) => h.clone(),
                (None, Some(path)) => {
                    if std::fs::metadata(path)?.len() > 20 * 1024 * 1024 {
                        return Err(AppError::new("RESOURCE_LIMIT", "errors.resourceLimit"));
                    }
                    String::from_utf8(std::fs::read(path)?).map_err(|_| AppError::new("UNSUPPORTED_FORMAT", "errors.unsupportedFormat"))?
                }
                (None, None) => return Err(AppError::new("INVALID_INPUT", "errors.invalidInput")),
            };
            pdf_out(pdf_engine::ops::html::html_to_pdf(&edge, &content, options, &single("pdf"), ctx)?)
        }
        JobRequest::EditOriginalText { input, edits, .. } => {
            if edits.len() > 5000 {
                return Err(AppError::new("RESOURCE_LIMIT", "errors.resourceLimit"));
            }
            let (o, rep) = pdf_engine::ops::textedit::apply_edits(&first, input.password.as_ref(), edits, &single("pdf"))?;
            let mut r = pdf_out(o);
            r.report = serde_json::to_value(rep).ok();
            r
        }
        JobRequest::PdfToPdfa { input, .. } => {
            let vp = state.engines().verapdf.clone().ok_or_else(|| AppError::new("ENGINE_MISSING", "errors.engineMissing"))?;
            let (o, rep) = pdf_engine::ops::pdfa::convert(q, &vp, &src(&first, input), &single("pdf"), unix_now(), ctx)?;
            let mut r = pdf_out(o);
            r.report = serde_json::to_value(rep).ok();
            r
        }
        JobRequest::PdfToWord { input, options, .. } => {
            let (o, rep) = pdf_engine::ops::reconstruct::pdf_to_word(&first, input.password.as_ref(), options, &single("docx"), ctx)?;
            let mut r = other_out(o);
            r.report = serde_json::to_value(rep).ok();
            r
        }
        JobRequest::PdfToExcel { input, options, .. } => {
            let (o, rep) = pdf_engine::ops::reconstruct::pdf_to_excel(&first, input.password.as_ref(), options, &single("xlsx"), ctx)?;
            let mut r = other_out(o);
            r.report = serde_json::to_value(rep).ok();
            r
        }
        JobRequest::PdfToPowerpoint { input, options, .. } => {
            let (o, rep) = pdf_engine::ops::reconstruct::pdf_to_powerpoint(&first, input.password.as_ref(), options, &single("pptx"), ctx)?;
            let mut r = other_out(o);
            r.report = serde_json::to_value(rep).ok();
            r
        }
        JobRequest::DigitalSignature { input, certificate_password, options, .. } => {
            if input.password.is_some() {
                return Err(AppError::new("INVALID_INPUT", "errors.signEncrypted"));
            }
            let cert = p.inputs.get(1).ok_or_else(|| AppError::internal("certificate input missing"))?;
            if std::fs::metadata(cert)?.len() > 1024 * 1024 {
                return Err(AppError::new("RESOURCE_LIMIT", "errors.resourceLimit"));
            }
            let pfx = std::fs::read(cert)?;
            ctx.check_cancelled()?;
            pdf_out(pdf_engine::ops::signature::sign_pdf(&first, &pfx, certificate_password, options, &single("pdf"), unix_now())?)
        }
    })
}

fn edit_doc(
    input: &Path,
    i: &InputRef,
    out: &Path,
    f: impl FnOnce(&mut lopdf::Document) -> pdf_engine::Result<()>,
) -> AppResult<RunResult> {
    let mut doc = overlay::load_for_edit(input, i.password.as_ref())?;
    let pages = doc.get_pages().len() as u32;
    f(&mut doc)?;
    overlay::save(&mut doc, out)?;
    let mut warnings = Vec::new();
    if i.password.is_some() {
        warnings.push("the result is not password protected; use Protect PDF to encrypt it again".into());
    }
    Ok(RunResult { files: vec![(out.to_path_buf(), OutKind::Pdf, pages)], warnings, report: None, verify_password: None, names: vec![] })
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Desired final names for each produced file.
pub fn final_names(p: &Prepared, r: &RunResult) -> Vec<String> {
    match &p.target {
        Target::File { path, .. } => vec![display_name(path)],
        Target::Folder { .. } => r.names.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tagged_requests() {
        let r: JobRequest = serde_json::from_value(serde_json::json!({
            "tool": "merge-pdf",
            "inputs": [{"fileId": "a"}, {"fileId": "b", "pages": "1-2", "password": "pw"}],
            "output": "o"
        }))
        .unwrap();
        assert_eq!(r.tool_id(), "merge-pdf");
        assert!(format!("{r:?}").contains("<redacted>"), "passwords never printed");
        let r: JobRequest = serde_json::from_value(serde_json::json!({
            "tool": "split-pdf", "input": {"fileId": "a"}, "mode": {"mode": "interval", "size": 2}, "output": "d"
        }))
        .unwrap();
        assert!(r.is_multi_output());
        // unknown tool rejected
        assert!(serde_json::from_value::<JobRequest>(serde_json::json!({"tool": "exec", "cmd": "calc"})).is_err());
        // unknown field in an input rejected
        assert!(serde_json::from_value::<JobRequest>(
            serde_json::json!({"tool": "rotate-pdf", "input": {"fileId": "a", "path": "C:/x"}, "pages": "1", "degrees": 90, "output": "o"})
        )
        .is_err());
    }
}
