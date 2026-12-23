//! Web requests: one short question to a line about itself, or a long answer read as it arrives.
//! Redirects are not followed, so the key never goes to an address the user did not enter.
use crate::i18n::tr;
use crate::tf;

pub struct Answer {
    pub status: u32,
    pub body: Vec<u8>,
}

/// Longest answer read at once; a list of models is far shorter.
const MOST: usize = 4 << 20;
/// Seconds without an answer before giving up.
const WAIT: u32 = 30;

/// A piece of an answer: the status first, then its bytes as they come.
pub enum Part<'a> {
    Status(u32),
    Bytes(&'a [u8]),
}

pub fn ask(url: &str, head: &[(&str, &str)], body: Option<&str>) -> Result<Answer, String> {
    let mut a = Answer { status: 0, body: vec![] };
    stream(url, head, body, WAIT, &mut |p| {
        match p {
            Part::Status(s) => a.status = s,
            Part::Bytes(b) => a.body.extend_from_slice(b),
        }
        a.body.len() <= MOST
    })?;
    Ok(a)
}

/// Windows' own web client, because it follows the system's proxy settings. `wait` is how many
/// seconds may pass without a sign of life. `got` returns false to stop.
#[cfg(windows)]
pub fn stream(url: &str, head: &[(&str, &str)], body: Option<&str>, wait: u32, got: &mut dyn FnMut(Part) -> bool) -> Result<(), String> {
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Networking::WinInet::*;
    struct Handle(*mut core::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: came from WinINet and is closed once.
            unsafe { InternetCloseHandle(self.0) };
        }
    }
    let failed = || {
        // SAFETY: only reads this thread's last error number.
        match unsafe { GetLastError() } {
            ERROR_INTERNET_NAME_NOT_RESOLVED => tr("找不到这个网址").to_string(),
            ERROR_INTERNET_CANNOT_CONNECT => tr("连不上").into(),
            ERROR_INTERNET_TIMEOUT => tr("一直没有回应").into(),
            ERROR_INTERNET_INVALID_CA | ERROR_INTERNET_SEC_CERT_CN_INVALID | ERROR_INTERNET_SEC_CERT_DATE_INVALID | ERROR_INTERNET_SEC_INVALID_CERT | ERROR_INTERNET_SEC_CERT_REVOKED => tr("网站的安全证书有问题").into(),
            n => tf!("连不上（错误 {}）", n),
        }
    };
    let get = |h: *mut core::ffi::c_void| if h.is_null() { Err(failed()) } else { Ok(Handle(h)) };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (secure, rest) = url.strip_prefix("https://").map(|r| (true, r)).or_else(|| url.strip_prefix("http://").map(|r| (false, r))).ok_or(tr("网址不对"))?;
    let (place, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match place.rsplit_once(':').filter(|p| !p.1.contains(']')) {
        Some((h, p)) => (h, p.parse().map_err(|_| tr("网址不对"))?),
        None => (place, if secure { 443 } else { 80 }),
    };
    let mut flags = INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_UI | INTERNET_FLAG_NO_COOKIES | INTERNET_FLAG_NO_AUTO_REDIRECT | INTERNET_FLAG_NO_AUTH;
    if secure {
        flags |= INTERNET_FLAG_SECURE;
    }
    let head = wide(&head.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect::<String>());
    let body = body.unwrap_or("");
    // SAFETY: every string is zero-terminated and outlives its call; buffers are passed with their length.
    unsafe {
        let web = get(InternetOpenW(wide("Rusel").as_ptr(), INTERNET_OPEN_TYPE_PRECONFIG, std::ptr::null(), std::ptr::null(), 0))?;
        for (o, wait) in [(INTERNET_OPTION_CONNECT_TIMEOUT, WAIT), (INTERNET_OPTION_SEND_TIMEOUT, WAIT), (INTERNET_OPTION_RECEIVE_TIMEOUT, wait)] {
            let wait = wait * 1000;
            InternetSetOptionW(web.0, o, &wait as *const u32 as _, 4);
        }
        // Several agents may be answered at once; Windows allows only a few connections to one place.
        let many = 64u32;
        InternetSetOptionW(std::ptr::null(), INTERNET_OPTION_MAX_CONNS_PER_SERVER, &many as *const u32 as _, 4);
        let to = get(InternetConnectW(web.0, wide(host).as_ptr(), port, std::ptr::null(), std::ptr::null(), INTERNET_SERVICE_HTTP, 0, 0))?;
        let verb = wide(if body.is_empty() { "GET" } else { "POST" });
        let page = get(HttpOpenRequestW(to.0, verb.as_ptr(), wide(&format!("/{path}")).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), flags, 0))?;
        if HttpSendRequestW(page.0, head.as_ptr(), head.len() as u32 - 1, body.as_ptr() as _, body.len() as u32) == 0 {
            return Err(failed());
        }
        let (mut status, mut len) = (0u32, 4u32);
        HttpQueryInfoW(page.0, HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER, &mut status as *mut u32 as _, &mut len, std::ptr::null_mut());
        if !got(Part::Status(status)) {
            return Ok(());
        }
        let mut part = [0u8; 1 << 14];
        loop {
            // Reading would wait for a full buffer, so ask first how much is there.
            let (mut have, mut n) = (0, 0);
            if InternetQueryDataAvailable(page.0, &mut have, 0, 0) == 0 {
                return Err(failed());
            }
            if have == 0 {
                return Ok(());
            }
            if InternetReadFile(page.0, part.as_mut_ptr() as _, have.min(part.len() as u32), &mut n) == 0 {
                return Err(failed());
            }
            if n == 0 || !got(Part::Bytes(&part[..n as usize])) {
                return Ok(());
            }
        }
    }
}

/// curl, told everything through its input: a command line can be read by other programs.
#[cfg(not(windows))]
pub fn stream(url: &str, head: &[(&str, &str)], body: Option<&str>, wait: u32, got: &mut dyn FnMut(Part) -> bool) -> Result<(), String> {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Command, Stdio};
    let q = |t: &str| t.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
    let mut say = format!("url = \"{}\"\nheader = \"Expect:\"\n", q(url));
    head.iter().for_each(|(k, v)| say += &format!("header = \"{}: {}\"\n", q(k), q(v)));
    if let Some(b) = body {
        say += &format!("data-raw = \"{}\"\n", q(b));
    }
    let mut c = Command::new("curl")
        .args(["-q", "-sSNi", "--suppress-connect-headers", "--proto", "=http,https", "--globoff", "--connect-timeout", &WAIT.to_string(), "--speed-limit", "1", "--speed-time", &wait.to_string(), "-K", "-"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| tr("没有找到 curl"))?;
    c.stdin.take().unwrap().write_all(say.as_bytes()).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(c.stdout.take().unwrap());
    let (mut line, mut status) = (vec![], 0u32);
    let mut on = true;
    while matches!(r.read_until(b'\n', &mut line), Ok(n) if n > 0) {
        let t = String::from_utf8_lossy(&line);
        if t.starts_with("HTTP/") {
            status = t.split(' ').nth(1).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        }
        let end = t.trim().is_empty();
        line.clear();
        if end && status >= 200 {
            on = got(Part::Status(status));
            let mut part = [0u8; 1 << 14];
            while on {
                match r.read(&mut part) {
                    Ok(n) if n > 0 => on = got(Part::Bytes(&part[..n])),
                    _ => break,
                }
            }
            break;
        }
    }
    if !on {
        let _ = c.kill();
        let _ = c.wait();
        return Ok(());
    }
    let mut said = String::new();
    let _ = c.stderr.take().unwrap().read_to_string(&mut said);
    match c.wait().map_err(|e| e.to_string())?.code() {
        Some(0) => Ok(()),
        Some(6) => Err(tr("找不到这个网址").into()),
        Some(7) => Err(tr("连不上").into()),
        Some(28) => Err(tr("一直没有回应").into()),
        Some(35 | 51 | 58..=60) => Err(tr("网站的安全证书有问题").into()),
        _ => Err(tf!("连不上（{}）", said.trim())),
    }
}
