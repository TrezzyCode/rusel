//! The icon next to the clock, notifications, and the keys that bring Rusel up from anywhere. Only Windows has them
//! here; elsewhere closing the window ends the program as before.
use std::sync::{Mutex, OnceLock};

/// What the user did outside the window.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    /// The keys: up if it is away, away if it is in front.
    Toggle,
    /// Started once more, or a click on a message that belongs to no conversation.
    Show,
    /// An entry of the menu, by its place in `State::talks`.
    Talk(usize),
    /// A click on the notification of this conversation.
    Open(u64),
    /// Allowed or declined in a notification: the conversation, the question and the answer.
    Answer(u64, String, bool),
    /// A relay's link was clicked in the browser.
    Link(String),
    /// From the menu.
    New,
    Quit,
    /// Another copy asks to close, to remove the program.
    Leave,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Dot { #[default] None, Working, Waiting, Done }

#[derive(Clone, Default, PartialEq, Debug)]
pub struct State {
    pub dot: Dot,
    pub tip: String,
    pub talks: Vec<String>,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Note {
    pub talk: u64,
    pub title: String,
    pub body: String,
    /// The question that can be answered right there.
    pub ask: Option<String>,
}

/// The keys to choose from, with what Windows calls them (Ctrl is 2, Alt 1).
pub const KEYS: [(&str, u32, u32); 2] = [("Ctrl+Alt+R", 3, 0x52), ("Ctrl+Alt+Space", 3, 0x20)];

/// Whether this system has any of it.
pub const HERE: bool = cfg!(windows) || cfg!(test);

static HITS: Mutex<Vec<Hit>> = Mutex::new(vec![]);
static WAKE: OnceLock<egui::Context> = OnceLock::new();

#[cfg_attr(not(windows), allow(dead_code))]
pub fn hit(h: Hit) {
    HITS.lock().unwrap().push(h);
    if let Some(c) = WAKE.get() { c.request_repaint() }
}

/// What happened since the last call.
pub fn take() -> Vec<Hit> {
    std::mem::take(&mut HITS.lock().unwrap())
}

/// The message a notification is made of. Its buttons and itself carry what `read` understands.
#[cfg(any(windows, test))]
fn xml(n: &Note, allow: &str, decline: &str) -> String {
    let safe = |t: &str| t.chars().filter(|c| !c.is_control()).collect::<String>().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let button = |t: &str, yes: u8, id: &str| format!("<action content=\"{}\" arguments=\"answer {} {yes} {}\"/>", safe(t), n.talk, safe(id));
    let actions = n.ask.as_ref().map_or(String::new(), |id| format!("<actions>{}{}</actions>", button(allow, 1, id), button(decline, 0, id)));
    format!("<toast launch=\"open {}\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual>{actions}</toast>", n.talk, safe(&n.title), safe(&n.body))
}

#[cfg(any(windows, test))]
fn read(t: &str) -> Hit {
    let p: Vec<_> = t.splitn(4, ' ').collect();
    match p[..] {
        ["open", n] => n.parse().map_or(Hit::Show, Hit::Open),
        ["answer", n, yes, id] => n.parse().map_or(Hit::Show, |n| Hit::Answer(n, id.into(), yes == "1")),
        _ => Hit::Show,
    }
}

/// The program's icon at this size with a dot for the state, as blue, green, red and alpha.
#[cfg(any(windows, test))]
fn picture(size: usize, dot: Dot) -> Vec<u8> {
    const N: usize = 64;
    let from = include_bytes!("../assets/icon64.rgba");
    let mut out = Vec::with_capacity(size * size * 4);
    let c = match dot { Dot::None => None, Dot::Working => Some([0xE8, 0xB9, 0x4A]), Dot::Waiting => Some([0xE5, 0x4B, 0x3C]), Dot::Done => Some([0x4C, 0xB9, 0x6B]) };
    let (mid, r) = (size as f32 * 0.72, size as f32 * 0.28);
    for y in 0..size {
        for x in 0..size {
            // The mean of the part this pixel covers, weighted by how solid it is.
            let (x0, x1, y0, y1) = (x * N / size, ((x + 1) * N).div_ceil(size), y * N / size, ((y + 1) * N).div_ceil(size));
            let mut s = [0f32; 4];
            for j in y0..y1 {
                for i in x0..x1 {
                    let p = &from[(j * N + i) * 4..][..4];
                    let a = p[3] as f32;
                    for k in 0..3 { s[k] += p[k] as f32 * a }
                    s[3] += a;
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as f32;
            let mut p = if s[3] > 0.0 { [s[0] / s[3], s[1] / s[3], s[2] / s[3], s[3] / n] } else { [0.0; 4] };
            if let Some(c) = c {
                let d = ((x as f32 + 0.5 - mid).powi(2) + (y as f32 + 0.5 - mid).powi(2)).sqrt();
                // A gap around the dot keeps it apart from the icon.
                p[3] *= (d - r).clamp(0.0, 1.0);
                let a = (r - 0.6 - d + 0.5).clamp(0.0, 1.0);
                if a > 0.0 { p = [c[0] as f32, c[1] as f32, c[2] as f32, 255.0 * a] }
            }
            out.extend([p[2], p[1], p[0], p[3]].map(|v| v.round().clamp(0.0, 255.0) as u8));
        }
    }
    out
}

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use super::*;
    use crate::i18n::tr;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering::Relaxed};
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW, Threading::*};
    use windows_sys::Win32::UI::{Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey}, Shell::*, WindowsAndMessaging::*};

    const ICON: u32 = WM_APP + 1;
    const SHOW: u32 = WM_APP + 2;
    const LEAVE: u32 = WM_APP + 3;
    const LINK: usize = 0x5275_736c;
    /// The name notifications come from.
    pub const APP: &str = "TrezzyCode.Rusel";

    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static AGAIN: AtomicU32 = AtomicU32::new(0);
    static SHOWN: AtomicBool = AtomicBool::new(false);
    /// The conversation of the last plain notification.
    static LAST: AtomicU64 = AtomicU64::new(0);
    static NOW: Mutex<State> = Mutex::new(State { dot: Dot::None, tip: String::new(), talks: vec![] });
    static TOASTS: Mutex<Vec<windows::UI::Notifications::ToastNotification>> = Mutex::new(vec![]);

    fn wide(t: &str) -> Vec<u16> {
        t.encode_utf16().chain([0]).collect()
    }

    fn window() -> HWND {
        WINDOW.load(Relaxed) as HWND
    }

    /// Copies a text into a field of fixed size.
    fn put<const N: usize>(to: &mut [u16; N], t: &str) {
        let mut n = 0;
        for c in t.chars() {
            let mut b = [0; 2];
            let c = c.encode_utf16(&mut b);
            if n + c.len() >= N { break }
            to[n..n + c.len()].copy_from_slice(c);
            n += c.len();
        }
        to[n..].fill(0);
    }

    /// Makes the window that hears the icon and the keys. It is never seen.
    pub fn start(ctx: &egui::Context) {
        let _ = WAKE.set(ctx.clone());
        unsafe {
            let (class, me) = (wide("RuselTray"), GetModuleHandleW(std::ptr::null()));
            let c = WNDCLASSW { lpfnWndProc: Some(heard), hInstance: me, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&c);
            AGAIN.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Relaxed);
            let w = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), class.as_ptr(), WS_POPUP, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), me, std::ptr::null());
            WINDOW.store(w as isize, Relaxed);
        }
    }

    unsafe extern "system" fn heard(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
        match m {
            ICON => match b as u32 & 0xffff {
                WM_LBUTTONUP => hit(Hit::Show),
                WM_RBUTTONUP => unsafe { menu(w) },
                NIN_BALLOONUSERCLICK => hit(Hit::Open(LAST.load(Relaxed))),
                _ => {}
            },
            WM_HOTKEY => hit(Hit::Toggle),
            SHOW => hit(Hit::Show),
            LEAVE => hit(Hit::Leave),
            WM_COPYDATA => unsafe {
                // Any program can send this, so it only opens a question.
                let d = &*(b as *const COPYDATASTRUCT);
                if d.dwData == LINK && d.cbData <= 64_000 && !d.lpData.is_null() {
                    hit(Hit::Link(String::from_utf8_lossy(std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize)).into_owned()));
                }
            },
            // The taskbar was started anew and has forgotten the icon.
            _ if m != 0 && m == AGAIN.load(Relaxed) => if SHOWN.load(Relaxed) { tell(NIM_ADD, None); },
            _ => return unsafe { DefWindowProcW(w, m, a, b) },
        }
        0
    }

    unsafe fn menu(w: HWND) {
        unsafe {
            let m = CreatePopupMenu();
            let add = |id: usize, t: &str| AppendMenuW(m, MF_STRING, id, wide(&t.replace('&', "&&")).as_ptr());
            let line = || AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
            add(1, tr("打开 Rusel"));
            SetMenuDefaultItem(m, 1, 0);
            let talks = NOW.lock().unwrap().talks.clone();
            if !talks.is_empty() { line(); }
            for (i, t) in talks.iter().enumerate() { add(10 + i, t); }
            line();
            add(3, tr("新对话"));
            add(2, tr("退出"));
            let mut p = POINT { x: 0, y: 0 };
            GetCursorPos(&mut p);
            // Without this the menu stays open when the user clicks elsewhere.
            SetForegroundWindow(w);
            let n = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, w, std::ptr::null());
            PostMessageW(w, WM_NULL, 0, 0);
            DestroyMenu(m);
            match n { 1 => hit(Hit::Show), 2 => hit(Hit::Quit), 3 => hit(Hit::New), n if n >= 10 => hit(Hit::Talk(n as usize - 10)), _ => {} }
        }
    }

    /// Tells the taskbar about the icon, with a message if there is one.
    fn tell(what: u32, note: Option<&Note>) -> bool {
        let s = NOW.lock().unwrap().clone();
        unsafe {
            let mut d: NOTIFYICONDATAW = std::mem::zeroed();
            d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            (d.hWnd, d.uID, d.uFlags, d.uCallbackMessage) = (window(), 1, NIF_MESSAGE | NIF_ICON | NIF_TIP, ICON);
            put(&mut d.szTip, if s.tip.is_empty() { "Rusel" } else { &s.tip });
            if what != NIM_DELETE {
                let n = GetSystemMetrics(SM_CXSMICON).clamp(16, 64);
                let (p, mask) = (picture(n as usize, s.dot), vec![0u8; (n * n) as usize]);
                d.hIcon = CreateIcon(GetModuleHandleW(std::ptr::null()), n, n, 1, 32, mask.as_ptr(), p.as_ptr());
            }
            if let Some(x) = note {
                d.uFlags |= NIF_INFO;
                put(&mut d.szInfoTitle, &x.title);
                put(&mut d.szInfo, if x.body.is_empty() { " " } else { &x.body });
                d.dwInfoFlags = NIIF_USER;
            }
            let ok = Shell_NotifyIconW(what, &d) != 0;
            if !d.hIcon.is_null() { DestroyIcon(d.hIcon); }
            ok
        }
    }

    /// Shows or removes the icon.
    pub fn icon(on: bool) {
        if window().is_null() || SHOWN.swap(on, Relaxed) == on { return }
        tell(if on { NIM_ADD } else { NIM_DELETE }, None);
    }

    fn shown() -> bool {
        SHOWN.load(Relaxed)
    }

    pub fn state(s: State) {
        let mut now = NOW.lock().unwrap();
        if *now == s { return }
        let same = now.dot == s.dot && now.tip == s.tip;
        *now = s;
        drop(now);
        if !same && shown() { tell(NIM_MODIFY, None); }
    }

    /// Takes these keys everywhere in Windows. False when another program has them.
    pub fn keys(which: Option<usize>) -> bool {
        unsafe {
            UnregisterHotKey(window(), 1);
            which.and_then(|n| KEYS.get(n)).is_none_or(|k| RegisterHotKey(window(), 1, k.1 | 0x4000, k.2) != 0)
        }
    }

    pub fn notify(n: Note) {
        static NAMED: std::sync::Once = std::sync::Once::new();
        NAMED.call_once(crate::setup::sender);
        if toast(&n).is_ok() { return }
        // Windows without notifications of the newer kind: a plain one from the icon, without buttons.
        LAST.store(n.talk, Relaxed);
        if shown() { tell(NIM_MODIFY, Some(&n)); }
    }

    fn toast(n: &Note) -> windows::core::Result<()> {
        use windows::core::{Interface, HSTRING};
        use windows::{Data::Xml::Dom::XmlDocument, Foundation::TypedEventHandler, UI::Notifications::*};
        let d = XmlDocument::new()?;
        d.LoadXml(&HSTRING::from(xml(n, tr("允许一次"), tr("拒绝"))))?;
        let t = ToastNotification::CreateToastNotification(&d)?;
        // One per conversation: a newer one takes the place of the last.
        t.SetTag(&HSTRING::from(n.talk.to_string()))?;
        t.Activated(&TypedEventHandler::new(|_, a: windows::core::Ref<'_, windows::core::IInspectable>| {
            let args = a.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok()).and_then(|a| a.Arguments().ok());
            hit(args.map_or(Hit::Show, |t| read(&t.to_string())));
            Ok(())
        }))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP))?.Show(&t)?;
        let mut all = TOASTS.lock().unwrap();
        all.push(t);
        if all.len() > 8 { all.remove(0); }
        Ok(())
    }

    /// The user is looking: nothing has to wait in the list of notifications.
    pub fn seen() {
        let had = !std::mem::take(&mut *TOASTS.lock().unwrap()).is_empty();
        if had {
            let _ = windows::UI::Notifications::ToastNotificationManager::History().and_then(|h| h.ClearWithId(&windows::core::HSTRING::from(APP)));
        }
    }

    /// Takes the icon and the window away, before a new version starts or the program ends.
    pub fn gone() {
        icon(false);
        let w = WINDOW.swap(0, Relaxed) as HWND;
        if !w.is_null() { unsafe { DestroyWindow(w); } }
    }

    /// The running Rusel that was started from this file.
    fn other(exe: &Path) -> Option<HWND> {
        unsafe {
            let class = wide("RuselTray");
            let mut w = std::ptr::null_mut();
            loop {
                w = FindWindowExW(std::ptr::null_mut(), w, class.as_ptr(), std::ptr::null());
                if w.is_null() { return None }
                let mut pid = 0;
                GetWindowThreadProcessId(w, &mut pid);
                let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if p.is_null() { continue }
                let (mut b, mut n) = ([0u16; 1024], 1024);
                let ok = QueryFullProcessImageNameW(p, 0, b.as_mut_ptr(), &mut n) != 0;
                CloseHandle(p);
                let same = |a: &Path, b: &Path| a == b || a.canonicalize().is_ok_and(|a| b.canonicalize().is_ok_and(|b| a == b));
                if ok && pid != std::process::id() && same(Path::new(&String::from_utf16_lossy(&b[..n as usize])), exe) {
                    AllowSetForegroundWindow(pid);
                    return Some(w);
                }
            }
        }
    }

    /// Brings up the Rusel that already runs from this file, instead of a second one.
    /// With `show` false it is only left alone.
    pub fn already(exe: &Path, show: bool) -> bool {
        other(exe).is_some_and(|w| !show || unsafe { PostMessageW(w, SHOW, 0, 0) != 0 })
    }

    /// Gives a link to the Rusel that already runs from this file.
    pub fn hand(exe: &Path, link: &str) -> bool {
        let d = COPYDATASTRUCT { dwData: LINK, cbData: link.len() as u32, lpData: link.as_ptr() as _ };
        other(exe).is_some_and(|w| unsafe {
            SendMessageTimeoutW(w, WM_COPYDATA, 0, &d as *const _ as isize, SMTO_ABORTIFHUNG, 5000, std::ptr::null_mut());
            true
        })
    }

    /// Asks the Rusel that runs from this file to close.
    pub fn ask_to_leave(exe: &Path) {
        if let Some(w) = other(exe) { unsafe { PostMessageW(w, LEAVE, 0, 0); } }
    }
}

#[cfg(not(windows))]
pub use none::*;

/// Nothing of it. The checks read what would have been shown.
#[cfg(not(windows))]
mod none {
    use super::*;

    #[cfg(test)]
    thread_local! {
        pub static NOTES: std::cell::RefCell<Vec<Note>> = const { std::cell::RefCell::new(vec![]) };
        pub static LAST: std::cell::RefCell<State> = const { std::cell::RefCell::new(State { dot: Dot::None, tip: String::new(), talks: vec![] }) };
    }

    pub fn start(ctx: &egui::Context) { let _ = WAKE.set(ctx.clone()); }
    pub fn icon(_: bool) {}
    pub fn state(_s: State) {
        #[cfg(test)]
        LAST.set(_s);
    }
    pub fn keys(_: Option<usize>) -> bool { true }
    pub fn notify(_n: Note) {
        #[cfg(test)]
        NOTES.with_borrow_mut(|v| v.push(_n));
    }
    pub fn seen() {}
    pub fn gone() {}
    pub fn already(_: &std::path::Path, _: bool) -> bool { false }
    pub fn hand(_: &std::path::Path, _: &str) -> bool { false }
    pub fn ask_to_leave(_: &std::path::Path) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifications_carry_the_answer() {
        let mut n = Note { talk: 7, title: "a <b> & \"c\"".into(), body: "x\ny".into(), ask: None };
        let t = xml(&n, "Y", "N");
        assert!(t.contains("a &lt;b&gt; &amp; &quot;c&quot;") && t.contains("launch=\"open 7\"") && !t.contains("<actions>") && !t.contains('\n'), "{t}");
        n.ask = Some("toolu 1".into());
        assert!(xml(&n, "Y", "N").contains("arguments=\"answer 7 1 toolu 1\""));
        assert_eq!([read("answer 7 1 toolu 1"), read("answer 7 0 q"), read("open 7"), read("")], [Hit::Answer(7, "toolu 1".into(), true), Hit::Answer(7, "q".into(), false), Hit::Open(7), Hit::Show]);
    }

    #[test]
    fn draws_the_icon() {
        for n in [16, 20, 24, 32, 48, 64] {
            let (a, b) = (picture(n, Dot::None), picture(n, Dot::Waiting));
            assert!(a.len() == n * n * 4 && b.len() == a.len() && a != b);
            let m = (n as f32 * 0.72) as usize;
            assert_eq!(b[(m * n + m) * 4..][..4], [0x3C, 0x4B, 0xE5, 255]);
        }
    }
}
