//! Controlled external process execution.
//!
//! * Executables are always absolute, trusted paths resolved by the engine manager
//!   (never a PATH lookup, never a shell, never `cmd /C`).
//! * Arguments are passed as separate `OsString`s.
//! * stdout/stderr are captured with a hard byte cap.
//! * Every child is placed into a Windows Job Object with KILL_ON_JOB_CLOSE so that
//!   cancellation and timeouts terminate the whole process tree (LibreOffice and Edge
//!   spawn helper processes).

use std::ffi::OsString;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::context::JobContext;
use crate::error::{EngineError, Result};

const OUTPUT_CAP: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ProcessOutput {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl ProcessOutput {
    pub fn stdout_str(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
    pub fn stderr_str(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

pub struct ProcessSpec<'a> {
    pub engine: &'a str,
    pub exe: &'a Path,
    pub args: Vec<OsString>,
    pub cwd: Option<&'a Path>,
    pub timeout: Duration,
    pub env: Vec<(OsString, OsString)>,
}

fn read_capped<R: Read + Send + 'static>(mut r: R) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out.len() < OUTPUT_CAP {
                        let take = n.min(OUTPUT_CAP - out.len());
                        out.extend_from_slice(&buf[..take]);
                    }
                }
            }
        }
        out
    })
}

pub fn run(spec: ProcessSpec<'_>, ctx: &JobContext) -> Result<ProcessOutput> {
    run_with_tick(spec, ctx, &mut || Ok(()))
}

/// Like [`run`], calling `tick` about every 25 ms while the process runs (used to report
/// download progress). An error from `tick` terminates the process tree and is returned.
pub fn run_with_tick(spec: ProcessSpec<'_>, ctx: &JobContext, tick: &mut dyn FnMut() -> Result<()>) -> Result<ProcessOutput> {
    if !spec.exe.is_absolute() {
        return Err(EngineError::Internal("engine executable path must be absolute".into()));
    }
    if !spec.exe.is_file() {
        return Err(EngineError::EngineMissing(spec.engine.to_string()));
    }
    ctx.check_cancelled()?;
    let mut cmd = Command::new(spec.exe);
    cmd.args(&spec.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(cwd) = spec.cwd {
        cmd.current_dir(cwd);
    }
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| EngineError::failed(spec.engine, e))?;
    let job = job::JobHandle::attach(&child);
    let out_h = read_capped(child.stdout.take().expect("piped"));
    let err_h = read_capped(child.stderr.take().expect("piped"));
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().map_err(|e| EngineError::failed(spec.engine, e))? {
            break st;
        }
        let ticked = tick();
        if ctx.is_cancelled() || start.elapsed() > spec.timeout || ticked.is_err() {
            let cancelled = ctx.is_cancelled();
            if let Some(j) = &job {
                j.terminate();
            }
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_h.join();
            let _ = err_h.join();
            return Err(match ticked {
                Err(e) => e,
                Ok(()) if cancelled => EngineError::Cancelled,
                Ok(()) => EngineError::EngineTimeout(spec.engine.to_string()),
            });
        }
        thread::sleep(Duration::from_millis(25));
    };
    // Ensure helper processes do not outlive the main process.
    drop(job);
    let stdout = out_h.join().unwrap_or_default();
    let stderr = err_h.join().unwrap_or_default();
    Ok(ProcessOutput { code: status.code(), stdout, stderr })
}

/// Run an installer through the Windows shell so that Windows can show its permission
/// (UAC) prompt when the installer's manifest asks for it. Used only for verified engine
/// installers at absolute paths; `params` is passed as the installer's command line.
/// Returns the exit code. A declined prompt is reported as an `EngineFailed` error.
#[cfg(windows)]
pub fn run_elevatable(engine: &str, exe: &Path, params: &str, ctx: &JobContext, timeout: Duration) -> Result<u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, TerminateProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    if !exe.is_absolute() {
        return Err(EngineError::Internal("engine executable path must be absolute".into()));
    }
    if !exe.is_file() {
        return Err(EngineError::EngineMissing(engine.to_string()));
    }
    ctx.check_cancelled()?;
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let file = wide(exe.as_os_str());
    let par = wide(std::ffi::OsStr::new(params));
    let dir = wide(exe.parent().unwrap_or(exe).as_os_str());
    // SAFETY: the struct is plain data, zero is a valid initial state, and every pointer
    // stored in it points into a buffer that outlives the call.
    let process = unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpFile = file.as_ptr();
        info.lpParameters = par.as_ptr();
        info.lpDirectory = dir.as_ptr();
        info.nShow = SW_HIDE;
        if ShellExecuteExW(&mut info) == 0 {
            let err = GetLastError();
            return Err(if err == ERROR_CANCELLED {
                EngineError::failed(engine, "the Windows permission prompt was declined")
            } else {
                EngineError::failed(engine, format!("could not start the installer (Windows error {err})"))
            });
        }
        info.hProcess
    };
    if process.is_null() {
        return Err(EngineError::failed(engine, "the installer did not start"));
    }
    let start = Instant::now();
    // SAFETY: `process` is a valid handle owned by this function and closed exactly once.
    unsafe {
        loop {
            if WaitForSingleObject(process, 100) == WAIT_OBJECT_0 {
                let mut code = 0u32;
                let ok = GetExitCodeProcess(process, &mut code);
                CloseHandle(process);
                return if ok == 0 { Err(EngineError::failed(engine, "unknown installer exit code")) } else { Ok(code) };
            }
            if ctx.is_cancelled() || start.elapsed() > timeout {
                TerminateProcess(process, 1);
                CloseHandle(process);
                return Err(if ctx.is_cancelled() { EngineError::Cancelled } else { EngineError::EngineTimeout(engine.to_string()) });
            }
        }
    }
}

#[cfg(not(windows))]
pub fn run_elevatable(engine: &str, _exe: &Path, _params: &str, _ctx: &JobContext, _timeout: Duration) -> Result<u32> {
    Err(EngineError::EngineMissing(engine.to_string()))
}

/// Redact absolute paths from engine diagnostics before they reach the UI or logs.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines().take(20) {
        let mut l = line.to_string();
        // crude but effective: drop anything that looks like a drive path
        while let Some(pos) = find_drive_path(&l) {
            let rest = &l[pos + 3..];
            let end = [rest.find(": "), rest.find('"'), rest.find('\''), rest.find(" (")]
                .into_iter()
                .flatten()
                .min()
                .map(|e| pos + 3 + e)
                .unwrap_or(l.len());
            l.replace_range(pos..end, "<path>");
        }
        out.push_str(&l);
        out.push('\n');
    }
    out.trim_end().to_string()
}

fn find_drive_path(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    (0..b.len().saturating_sub(2)).find(|&i| b[i].is_ascii_alphabetic() && b[i + 1] == b':' && (b[i + 2] == b'\\' || b[i + 2] == b'/'))
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    pub struct JobHandle(HANDLE);
    // SAFETY: a job object handle may be used from any thread.
    unsafe impl Send for JobHandle {}
    unsafe impl Sync for JobHandle {}

    impl JobHandle {
        pub fn attach(child: &std::process::Child) -> Option<Self> {
            // SAFETY: plain Win32 calls with valid arguments; every failure path closes
            // the handle it created.
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(h);
                    return None;
                }
                if AssignProcessToJobObject(h, child.as_raw_handle() as HANDLE) == 0 {
                    CloseHandle(h);
                    return None;
                }
                Some(JobHandle(h))
            }
        }

        pub fn terminate(&self) {
            // SAFETY: handle is valid for the lifetime of self.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }

    impl Drop for JobHandle {
        fn drop(&mut self) {
            // SAFETY: closing our own handle; KILL_ON_JOB_CLOSE ends leftover helpers.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(not(windows))]
mod job {
    pub struct JobHandle;
    impl JobHandle {
        pub fn attach(_c: &std::process::Child) -> Option<Self> {
            None
        }
        pub fn terminate(&self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redacts_paths() {
        let r = redact("open C:\\Users\\me\\secret.pdf: not a PDF");
        assert!(!r.contains("Users"), "{r}");
        assert!(r.contains("not a PDF"));
    }
}
