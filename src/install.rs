//! Puts the official Claude Code on this computer without a terminal window: asks Anthropic's
//! release server for the newest version, downloads that file, and checks it against the published
//! SHA-256. Claude Code's own `install` then sets up its folders and updates, out of sight.
use crate::tf;
use crate::i18n::tr;
use crate::engine;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The server the official install scripts use.
const RELEASES: &str = "https://downloads.claude.ai/claude-code-releases";
const TRIES: u32 = 4;

#[derive(Default, Clone)]
pub struct State {
    pub got: u64,
    /// 0 until the size is known.
    pub all: u64,
    pub done: Option<Result<(), String>>,
}

pub struct Install {
    pub state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}

impl Install {
    pub fn start(wake: impl Fn() + Send + 'static) -> Self {
        let i = Self { state: Default::default(), stop: Default::default() };
        let (state, stop) = (i.state.clone(), i.stop.clone());
        std::thread::spawn(move || {
            let r = fetch(&state, &stop);
            state.lock().unwrap().done = Some(r);
            wake();
        });
        i
    }

    #[cfg(test)]
    pub fn sample(got: u64, all: u64) -> Self {
        Self { state: Arc::new(Mutex::new(State { got, all, done: None })), stop: Default::default() }
    }

    pub fn now(&self) -> State {
        self.state.lock().unwrap().clone()
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The downloaded file, usable right away and until the installed copy is in place.
pub fn first_copy() -> Option<PathBuf> {
    Some(crate::store::claude_dir()?.join("downloads").join(if cfg!(windows) { "rusel-claude.exe" } else { "rusel-claude" }))
}

/// Lets Claude Code install itself from the first copy, then removes that copy. Does nothing when
/// there is none. If it cannot finish now, the first copy keeps working and the next start tries again.
pub fn settle() {
    std::thread::spawn(|| {
        let Some(first) = first_copy().filter(|p| p.is_file()) else { return };
        if engine::installed().is_none() {
            let _ = engine::quiet(Command::new(&first).arg("install")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
        if engine::installed().is_some() {
            let _ = std::fs::remove_file(&first); // Windows refuses while it runs; next start removes it
        }
    });
}

fn platform() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "aarch64") => "win32-arm64",
        ("windows", _) => "win32-x64",
        ("macos", "aarch64") => "darwin-arm64",
        ("macos", _) => "darwin-x64",
        (_, "aarch64") => "linux-arm64",
        _ => "linux-x64",
    }
}

fn fetch(state: &Mutex<State>, stop: &AtomicBool) -> Result<(), String> {
    // The checks point this at a local server.
    let base = std::env::var("RUSEL_RELEASES").unwrap_or_else(|_| RELEASES.into());
    let text = |url: String| -> Result<String, String> {
        let mut t = String::new();
        net::open(&url, 0)?.take(1 << 20).read_to_string(&mut t).map_err(|e| lost(&e))?;
        Ok(t)
    };
    let version = text(format!("{base}/latest"))?.trim().to_string();
    if version.is_empty() || version.len() > 40 || !version.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)) {
        return Err(tr("下载服务器没有给出版本号，可能被代理或防火墙拦截了。").into());
    }
    let list: Value = serde_json::from_str(&text(format!("{base}/{version}/manifest.json"))?).map_err(|_| tr("看不懂下载服务器给的文件清单。").to_string())?;
    let me = &list["platforms"][platform()];
    let (Some(name), Some(sum), Some(size)) = (me["binary"].as_str(), me["checksum"].as_str(), me["size"].as_u64()) else {
        return Err(tr("Claude Code 没有适合这台电脑的版本。").into());
    };
    if name.contains(['/', '\\']) {
        return Err(tr("看不懂下载服务器给的文件清单。").into());
    }
    state.lock().unwrap().all = size;
    let to = first_copy().ok_or(tr("找不到用户文件夹。"))?;
    std::fs::create_dir_all(to.parent().unwrap()).map_err(|e| tf!("建不了下载文件夹：{}", e))?;
    let part = to.with_extension("part");
    let r = download(&format!("{base}/{version}/{}/{name}", platform()), &part, size, sum, &|got| state.lock().unwrap().got = got, stop);
    if r.is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755));
        }
        std::fs::rename(&part, &to).map_err(|e| tf!("放不进下载文件夹：{}", e))?;
    } else {
        let _ = std::fs::remove_file(&part);
    }
    r
}

/// Continues where it stopped when the connection drops.
pub fn download(url: &str, to: &Path, size: u64, sum: &str, now: &dyn Fn(u64), stop: &AtomicBool) -> Result<(), String> {
    let mut file = std::fs::File::create(to).map_err(|e| tf!("写不了下载文件夹：{}", e))?;
    let mut hash = Sha256::new();
    let mut got = 0u64;
    let mut buf = vec![0u8; 1 << 16];
    let mut left = TRIES;
    while got < size {
        let mut again = |e: String| {
            left -= 1;
            if left == 0 { return Err(e) }
            std::thread::sleep(Duration::from_secs(2));
            Ok(())
        };
        let mut page = match net::open(url, got) {
            Ok(p) => p,
            Err(e) => { again(e)?; continue }
        };
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(String::new());
            }
            match page.read(&mut buf) {
                Ok(0) => {
                    if got < size { again(tr("下载中断了。请检查网络后重试。").into())? }
                    break;
                }
                Ok(n) => {
                    file.write_all(&buf[..n]).map_err(|e| tf!("写不进硬盘，请看看空间够不够：{}", e))?;
                    hash.update(&buf[..n]);
                    got += n as u64;
                    if got > size {
                        return Err(tr("下载的文件和官方清单对不上，没有安装。请重试。").into());
                    }
                    now(got);
                }
                Err(e) => {
                    again(lost(&e))?;
                    break;
                }
            }
        }
    }
    file.sync_all().map_err(|e| tf!("写不进硬盘：{}", e))?;
    let have: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if have.eq_ignore_ascii_case(sum) { Ok(()) } else { Err(tr("下载的文件和官方清单对不上，没有安装。请重试。").into()) }
}

fn lost(e: &std::io::Error) -> String {
    tf!("下载中断了。请检查网络后重试（{}）。", e)
}

fn refused(status: u32) -> String {
    match status {
        403 => tr("下载服务器拒绝了请求（403）。可能是代理拦截，或者所在地区不支持 Claude Code。").into(),
        n => tf!("下载服务器出错了（{}）。请稍后重试。", n),
    }
}

/// Windows' own web client, because it follows the system's proxy settings.
#[cfg(windows)]
mod net {
    use crate::i18n::tr;
    use crate::tf;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Networking::WinInet::*;

    pub struct Page {
        web: *mut core::ffi::c_void,
        file: *mut core::ffi::c_void,
    }

    pub fn open(url: &str, from: u64) -> Result<Page, String> {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let mut flags = INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_UI | INTERNET_FLAG_NO_COOKIES;
        if url.starts_with("https:") {
            flags |= INTERNET_FLAG_SECURE;
        }
        let head = wide(&if from > 0 { format!("Range: bytes={from}-\r\n") } else { String::new() });
        // SAFETY: every string is zero-terminated and outlives the call; the handles are closed by Drop.
        unsafe {
            let web = InternetOpenW(wide("Rusel").as_ptr(), INTERNET_OPEN_TYPE_PRECONFIG, std::ptr::null(), std::ptr::null(), 0);
            if web.is_null() {
                return Err(failed());
            }
            let mut p = Page { web, file: std::ptr::null_mut() };
            p.file = InternetOpenUrlW(web, wide(url).as_ptr(), head.as_ptr(), head.len() as u32 - 1, flags, 0);
            if p.file.is_null() {
                return Err(failed());
            }
            let (mut status, mut len) = (0u32, 4u32);
            HttpQueryInfoW(p.file, HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER, &mut status as *mut u32 as _, &mut len, std::ptr::null_mut());
            // Without 206 the server would start over, and the file would hold the beginning twice.
            if status != if from > 0 { 206 } else { 200 } {
                return Err(super::refused(status));
            }
            Ok(p)
        }
    }

    fn failed() -> String {
        // SAFETY: only reads this thread's last error number.
        match unsafe { GetLastError() } {
            ERROR_INTERNET_NAME_NOT_RESOLVED | ERROR_INTERNET_CANNOT_CONNECT => tr("连不上下载服务器。请检查网络或代理后重试。").into(),
            ERROR_INTERNET_TIMEOUT => tr("下载服务器一直没有回应。请检查网络或代理后重试。").into(),
            n => tf!("连不上下载服务器（错误 {}）。请检查网络或代理后重试。", n),
        }
    }

    impl std::io::Read for Page {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let mut n = 0;
            // SAFETY: the buffer is ours and its length is passed along.
            match unsafe { InternetReadFile(self.file, b.as_mut_ptr() as _, b.len() as u32, &mut n) } {
                0 => Err(std::io::Error::last_os_error()),
                _ => Ok(n as usize),
            }
        }
    }

    impl Drop for Page {
        fn drop(&mut self) {
            // SAFETY: both came from WinINet and are closed once.
            unsafe {
                if !self.file.is_null() {
                    InternetCloseHandle(self.file);
                }
                InternetCloseHandle(self.web);
            }
        }
    }
}

/// curl comes with macOS and most Linux systems, and the official install script needs it too.
#[cfg(not(windows))]
mod net {
    use crate::i18n::tr;
    use std::io::{Error, Read};
    use std::process::{Child, Command, Stdio};

    pub struct Page(Child);

    pub fn open(url: &str, from: u64) -> Result<Page, String> {
        let mut c = Command::new("curl");
        c.args(["-fsSL", "--connect-timeout", "20", "--speed-limit", "1", "--speed-time", "60"]);
        if from > 0 {
            c.args(["-r", &format!("{from}-")]);
        }
        c.arg(url).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map(Page).map_err(|_| tr("没有找到 curl，下载不了。").into())
    }

    impl Read for Page {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.stdout.as_mut().unwrap().read(b)?;
            if n == 0 && !self.0.wait()?.success() {
                let mut t = String::new();
                let _ = self.0.stderr.as_mut().unwrap().read_to_string(&mut t);
                let status = t.rsplit("error: ").next().and_then(|t| t.trim().parse().ok());
                return Err(Error::other(status.map_or_else(|| t.trim().to_string(), super::refused)));
            }
            Ok(n)
        }
    }

    impl Drop for Page {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
