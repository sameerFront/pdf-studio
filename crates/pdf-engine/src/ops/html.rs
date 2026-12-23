//! HTML -> PDF using the system Microsoft Edge (Chromium) in headless print mode.
//!
//! Isolation (verified by a local-listener test):
//! * a Content-Security-Policy meta tag is injected before any document content:
//!   `default-src 'none'` with only inline styles and data: images/fonts allowed, so no
//!   http(s) or file:// sub-resource can load and no script can run;
//! * scripts are blocked by that CSP (`script-src 'none'`); Blink scripting itself must stay
//!   enabled because headless printing depends on it;
//! * all networking is routed to a dead proxy (`--proxy-server=127.0.0.1:9`,
//!   `--proxy-bypass-list=<-loopback>`) and DNS is disabled (`--host-resolver-rules`);
//! * a throw-away browser profile per job; the process tree runs in a Job Object.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::ops::OpOutput;
use crate::process::{self, ProcessSpec};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HtmlOptions {
    pub page_width_mm: f32,
    pub page_height_mm: f32,
    pub margin_mm: f32,
    #[serde(default)]
    pub landscape: bool,
}

const CSP: &str = "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline' data:; img-src data:; font-src data:; script-src 'none'; object-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none'\">";

pub fn sandboxed_html(html: &str, o: &HtmlOptions) -> String {
    let (w, h) = if o.landscape { (o.page_height_mm, o.page_width_mm) } else { (o.page_width_mm, o.page_height_mm) };
    let page_css = format!("<style>@page {{ size: {w}mm {h}mm; margin: {m}mm; }}</style>", m = o.margin_mm);
    // The CSP must precede everything; a meta tag before <html> is hoisted into <head>.
    format!("<!DOCTYPE html>{CSP}<meta charset=\"utf-8\">{page_css}\n{}", html.trim_start_matches('\u{feff}'))
}

pub fn html_to_pdf(edge: &Path, html: &str, o: &HtmlOptions, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    if !(50.0..=1000.0).contains(&o.page_width_mm) || !(50.0..=1000.0).contains(&o.page_height_mm) || !(0.0..=50.0).contains(&o.margin_mm) {
        return Err(EngineError::InvalidInput("invalid page size or margin".into()));
    }
    if html.trim().is_empty() {
        return Err(EngineError::InvalidInput("the HTML is empty".into()));
    }
    let work = ctx.work_dir();
    let page = work.join("page.html");
    std::fs::write(&page, sandboxed_html(html, o))?;
    let profile = work.join("edge-profile");
    std::fs::create_dir_all(&profile)?;
    let pdf = work.join("html.pdf");
    let mut print_arg = OsString::from("--print-to-pdf=");
    print_arg.push(pdf.as_os_str());
    let mut profile_arg = OsString::from("--user-data-dir=");
    profile_arg.push(profile.as_os_str());
    let args: Vec<OsString> = vec![
        "--headless=new".into(),
        "--disable-gpu".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-extensions".into(),
        "--disable-sync".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--disable-domain-reliability".into(),
        "--disable-features=Translate,OptimizationHints,MediaRouter,AutofillServerCommunication".into(),
        "--no-pings".into(),
        "--proxy-server=127.0.0.1:9".into(),
        "--proxy-bypass-list=<-loopback>".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND".into(),
        "--no-pdf-header-footer".into(),
        profile_arg,
        print_arg,
        page.as_os_str().to_owned(),
    ];
    let res = process::run(
        ProcessSpec { engine: "html-renderer", exe: edge, args, cwd: Some(work), timeout: Duration::from_secs(120), env: vec![] },
        ctx,
    )?;
    if !pdf.is_file() || std::fs::metadata(&pdf)?.len() == 0 {
        return Err(EngineError::failed("html-renderer", format!("no PDF was produced ({})", process::redact(&res.stderr_str()))));
    }
    std::fs::rename(&pdf, out).or_else(|_| std::fs::copy(&pdf, out).map(|_| ()))?;
    Ok(OpOutput::single(
        out,
        vec!["Scripts, external images, fonts and stylesheets were blocked; only inline content was rendered".into()],
        0,
    ))
}
