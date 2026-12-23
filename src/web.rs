//! Claude chat: the official claude.ai page in the system web view (WebView2 on Windows).
//!
//! Rusel does not touch the page: no scripts are injected and nothing is read from it. You sign in
//! on the official page, and its cookies stay in Rusel's own web data folder.
//!
//! WebView2 runs the page in its own browser processes. While the chat is hidden those processes
//! are asked to use less memory, and after the time set in Settings (10 minutes by default,
//! `RUSEL_WEB_IDLE_SECS` wins) they are closed. Opening the chat again reloads the page, still signed in.
use std::time::{Duration, Instant};
use winit::window::Window;

pub const HOME: &str = "https://claude.ai/new";

/// Window coordinates in physical pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// What to do with a link the page wants to open in a new window.
#[cfg(any(windows, test))]
#[derive(Debug, PartialEq)]
enum NewWindow {
    /// claude.ai's own pages (settings, projects, artifacts…) replace the current one, as in the
    /// desktop app, instead of opening a second window.
    Here,
    /// Sign-in pop-ups stay pop-ups: the page waits for them to report back.
    PopUp,
    /// Everything else goes to the system browser.
    Browser,
}

#[cfg(any(windows, test))]
fn new_window(url: &str) -> NewWindow {
    let scheme_ok = url.starts_with("https://");
    let host = url.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host).split(':').next().unwrap_or("").to_ascii_lowercase();
    let under = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    if scheme_ok && under("claude.ai") {
        NewWindow::Here
    } else if scheme_ok && ["accounts.google.com", "appleid.apple.com", "login.microsoftonline.com"].iter().any(|d| under(d)) {
        NewWindow::PopUp
    } else {
        NewWindow::Browser
    }
}

/// The usual time after which a hidden page is closed.
pub const KEEP: u32 = 600;

fn idle(keep: u32) -> Duration {
    let secs = std::env::var("RUSEL_WEB_IDLE_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(keep.into());
    Duration::from_secs(secs)
}

pub struct Web {
    imp: imp::View,
    /// Asks the window to look at the page again, from the page's own callbacks.
    wake: std::rc::Rc<dyn Fn()>,
    shown: bool,
    hidden_at: Option<Instant>,
    area: Option<Area>,
    error: Option<String>,
    /// Page to open next, instead of the start page.
    pending: Option<String>,
    dark: Option<bool>,
}

impl Web {
    pub fn new(wake: impl Fn() + 'static) -> Self {
        Self { imp: imp::View::default(), wake: std::rc::Rc::new(wake), shown: false, hidden_at: None, area: None, error: None, pending: None, dark: None }
    }

    /// Why the page could not be shown, for the screen under it.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn show(&mut self, window: &Window, area: Area) {
        self.hidden_at = None;
        if self.error.is_some() {
            return;
        }
        if !self.imp.alive() {
            let url = self.pending.take().unwrap_or_else(|| HOME.into());
            match self.imp.open(window, area, &url, self.wake.clone(), self.dark.unwrap_or(false)) {
                Ok(()) => self.error = None,
                Err(e) => {
                    self.error = Some(e);
                    return;
                }
            }
        } else if self.area != Some(area) {
            self.imp.place(area);
        }
        self.area = Some(area);
        if !self.shown {
            self.imp.visible(true);
            self.shown = true;
        }
    }

    /// The page follows Rusel's light or dark look (claude.ai's own setting "system" reads it).
    pub fn set_dark(&mut self, dark: bool) {
        if self.dark != Some(dark) {
            self.dark = Some(dark);
            self.imp.theme(dark);
        }
    }

    /// Opens `url` in the page, now if it is open, else when it opens.
    pub fn goto(&mut self, url: String) {
        if self.imp.alive() {
            self.imp.goto(&url);
        } else {
            self.pending = Some(url);
        }
    }

    /// Try again after an error.
    pub fn retry(&mut self) {
        self.error = None;
    }

    pub fn hide(&mut self) {
        if self.shown {
            self.imp.visible(false);
            self.shown = false;
            self.hidden_at = Some(Instant::now());
        }
    }

    /// Closes the page once it has been hidden long enough. Returns when to look again.
    pub fn tick(&mut self, keep: u32) -> Option<Instant> {
        self.imp.follow();
        let at = self.hidden_at? + idle(keep);
        if !self.imp.alive() {
            self.hidden_at = None;
            return None;
        }
        if Instant::now() >= at {
            self.imp.close();
            self.hidden_at = None;
            self.area = None;
            return None;
        }
        Some(at)
    }

    pub fn alive(&self) -> bool {
        self.imp.alive()
    }
}

#[cfg(windows)]
mod imp {
    use super::{new_window, Area, NewWindow};
    use crate::tf;
    use std::cell::RefCell;
    use std::rc::Rc;
    use winit::window::Window;
    use wry::dpi::{PhysicalPosition, PhysicalSize};
    use wry::{MemoryUsageLevel, NewWindowResponse, Rect, Theme, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

    #[derive(Default)]
    pub struct View {
        view: Option<WebView>,
        /// claude.ai links the page asked to open in a new window, to load in this one.
        here: Rc<RefCell<Vec<String>>>,
        // Kept alive as long as the view; holds where cookies and site data are stored.
        context: Option<WebContext>,
    }

    fn rect(a: Area) -> Rect {
        Rect { position: PhysicalPosition::new(a.x, a.y).into(), size: PhysicalSize::new(a.w, a.h).into() }
    }

    fn data_dir() -> Option<std::path::PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA")?;
        let base = std::path::PathBuf::from(base);
        // Being signed in on the page moves with it.
        Some(crate::store::moved(base.join("Rlaude"), base.join("Rusel")).join("WebView"))
    }

    impl View {
        pub fn alive(&self) -> bool {
            self.view.is_some()
        }

        pub fn theme(&self, dark: bool) {
            if let Some(v) = &self.view {
                let _ = v.set_theme(if dark { Theme::Dark } else { Theme::Light });
            }
        }

        pub fn open(&mut self, window: &Window, a: Area, url: &str, wake: Rc<dyn Fn()>, dark: bool) -> Result<(), String> {
            let ctx = self.context.get_or_insert_with(|| WebContext::new(data_dir()));
            let here = self.here.clone();
            let view = WebViewBuilder::new_with_web_context(ctx)
                .with_url(url)
                .with_theme(if dark { Theme::Dark } else { Theme::Light })
                .with_background_color(if dark { (25, 25, 25, 255) } else { (250, 249, 245, 255) })
                .with_bounds(rect(a))
                .with_focused(true)
                .with_new_window_req_handler(move |url, _| match new_window(&url) {
                    NewWindow::PopUp => NewWindowResponse::Allow,
                    NewWindow::Here => {
                        here.borrow_mut().push(url);
                        wake();
                        NewWindowResponse::Deny
                    }
                    NewWindow::Browser => {
                        if url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:") {
                            let _ = webbrowser::open(&url);
                        }
                        NewWindowResponse::Deny
                    }
                })
                .build_as_child(window)
                .map_err(|e| {
                    tf!("没能打开聊天页面。电脑上可能缺少 Microsoft Edge WebView2 Runtime（Windows 11 自带，Windows 10 可能要装）。\n\n{}", e)
                })?;
            let _ = view.focus();
            self.view = Some(view);
            Ok(())
        }

        pub fn goto(&self, url: &str) {
            if let Some(v) = &self.view {
                let _ = v.load_url(url);
            }
        }

        /// Loads the last claude.ai link that asked for a new window.
        pub fn follow(&self) {
            let last = self.here.borrow_mut().drain(..).last();
            if let Some(u) = last {
                self.goto(&u);
            }
        }

        pub fn place(&self, a: Area) {
            if let Some(v) = &self.view {
                let _ = v.set_bounds(rect(a));
            }
        }

        pub fn visible(&self, on: bool) {
            if let Some(v) = &self.view {
                let _ = v.set_visible(on);
                let _ = v.set_memory_usage_level(if on { MemoryUsageLevel::Normal } else { MemoryUsageLevel::Low });
                if on {
                    let _ = v.focus();
                } else {
                    let _ = v.focus_parent();
                }
            }
        }

        pub fn close(&mut self) {
            self.view = None;
        }
    }
}

/// Other systems build without a web view; the chat opens in the browser instead.
#[cfg(not(windows))]
mod imp {
    use super::Area;
    use crate::i18n::tr;
    use winit::window::Window;

    #[derive(Default)]
    pub struct View;

    impl View {
        pub fn alive(&self) -> bool {
            false
        }
        pub fn goto(&self, _: &str) {}
        pub fn follow(&self) {}
        pub fn theme(&self, _: bool) {}
        pub fn open(&mut self, _: &Window, _: Area, _: &str, _: std::rc::Rc<dyn Fn()>, _: bool) -> Result<(), String> {
            Err(tr("这个系统上的 Rusel 没有内置网页，聊天请在浏览器里打开。").into())
        }
        pub fn place(&self, _: Area) {}
        pub fn visible(&self, _: bool) {}
        pub fn close(&mut self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::{new_window, NewWindow::*};

    #[test]
    fn new_windows() {
        assert_eq!(new_window("https://claude.ai/settings/usage"), Here);
        assert_eq!(new_window("https://claude.ai/project/abc"), Here);
        assert_eq!(new_window("https://accounts.google.com/o/oauth2/v2/auth?x=1"), PopUp);
        assert_eq!(new_window("https://www.anthropic.com/legal"), Browser);
        assert_eq!(new_window("https://example.com/claude.ai"), Browser);
        assert_eq!(new_window("https://claude.ai.evil.com/"), Browser);
        assert_eq!(new_window("https://claude.ai@evil.com/"), Browser);
        assert_eq!(new_window("https://evilclaude.ai/"), Browser);
        assert_eq!(new_window("http://claude.ai/"), Browser);
        assert_eq!(new_window("javascript:alert(1)"), Browser);
    }
}
