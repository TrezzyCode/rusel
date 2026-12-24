//! The window: winit for events, a CPU rasterizer for pixels. No OpenGL, so no graphics driver
//! is loaded into the process. Draws only when something changed.
use egui::{Context, ViewportBuilder, ViewportId};
use crate::canvas::{Canvas, Look};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle};
use winit::window::{CursorIcon, ResizeDirection, Theme, UserAttentionType, Window, WindowId};

/// What the drawn title bar asks of the window.
#[derive(Clone, Copy)]
pub enum Ask {
    Drag,
    Min,
    Max,
    /// The cross: into the tray where the app stays there, else the end.
    Close,
    Quit,
    Show,
    /// Up if it is not in front, else away.
    Toggle,
    /// Flash in the taskbar.
    Notice,
}

/// What becomes of the program when its window is closed.
#[derive(Clone, Copy, PartialEq)]
pub enum Stay {
    No,
    Hidden,
    /// The app asks the user first.
    Asking,
}

pub trait App {
    fn update(&mut self, ui: &mut egui::Ui) -> Vec<Ask>;
    /// Ctrl+V was pressed; the clipboard may hold a picture.
    fn on_paste(&mut self);
    fn on_exit(&mut self);
    fn dark(&self) -> bool;
    /// The user closes the window. True keeps the program running without it.
    fn stay(&mut self) -> Stay {
        Stay::No
    }
    /// Told before each frame whether the window is put away in the tray.
    fn away(&mut self, _hidden: bool) {}
    /// A plain background colour instead of the soft light, while the chat page is shown.
    fn backdrop(&self) -> Option<[u8; 3]> {
        None
    }
    /// Seconds after which the hidden chat page is closed.
    fn web_keep(&self) -> u32 {
        crate::web::KEEP
    }
    /// Where the chat page starts (logical pixels from the top) while it should be on screen.
    fn web(&self) -> Option<f32> {
        None
    }
    /// The chat page's state, for the screen drawn under it: Some(reason) when it failed.
    fn web_state(&mut self, _alive: bool, _error: Option<&str>) {}
    /// A page the chat should open, taken once.
    fn web_goto(&mut self) -> Option<String> {
        None
    }
    /// True once when the user asked to try opening the page again.
    fn web_retry(&mut self) -> bool {
        false
    }
}

struct Win {
    surface: softbuffer::Surface<OwnedDisplayHandle, Rc<Window>>,
    input: egui_winit::State,
    window: Rc<Window>,
    dark: Option<bool>,
    edge: Option<ResizeDirection>,
    ctrl: bool,
}

struct Shell<A, F> {
    ctx: Context,
    make: Option<F>,
    app: Option<A>,
    view: ViewportBuilder,
    small: bool,
    /// The window is away; the program runs on.
    hidden: bool,
    display: softbuffer::Context<OwnedDisplayHandle>,
    win: Option<Win>,
    canvas: Canvas,
    next: Option<Instant>,
    error: Option<String>,
    quit: bool,
    /// When the font files can leave memory, if characters were drawn since they last did.
    rest: Option<Instant>,
    timing: bool,
    frames: bool,
    web: crate::web::Web,
}

/// `small` starts it as a button in the taskbar.
pub fn run<A: App, F: FnOnce(&Context, bool) -> A>(view: ViewportBuilder, small: bool, make: F) -> Result<(), String> {
    let el = EventLoop::<Instant>::with_user_event().build().map_err(|e| e.to_string())?;
    let display = softbuffer::Context::new(el.owned_display_handle()).map_err(|e| e.to_string())?;
    let ctx = Context::default();
    let proxy = el.create_proxy();
    ctx.set_request_repaint_callback(move |i| {
        if let Some(at) = Instant::now().checked_add(i.delay) {
            let _ = proxy.send_event(at);
        }
    });
    let web = crate::web::Web::new({
        let c = ctx.clone();
        move || c.request_repaint()
    });
    let mut s = Shell {
        ctx, make: Some(make), app: None, view: if small { view.with_visible(false) } else { view }, small, hidden: false, display, win: None,
        canvas: Canvas::default(),
        next: None, error: None, quit: false, rest: None, timing: std::env::var_os("RUSEL_TIMING").is_some(), frames: std::env::var_os("RUSEL_TIMING").is_some_and(|v| v == "frames"), web,
    };
    let r = el.run_app(&mut s).map_err(|e| e.to_string());
    if let Some(a) = &mut s.app {
        a.on_exit();
    }
    s.error.map_or(r, Err)
}

impl<A: App, F: FnOnce(&Context, bool) -> A> Shell<A, F> {
    /// Shows, moves or hides the chat page to match what the app wants.
    fn sync_web(&mut self) {
        let (Some(w), Some(app)) = (&self.win, &mut self.app) else { return };
        if app.web_retry() {
            self.web.retry();
        }
        if let Some(u) = app.web_goto() {
            self.web.goto(u);
        }
        let size = w.window.inner_size();
        let small = self.hidden || size.width < 4 || size.height < 4 || w.window.is_minimized() == Some(true);
        self.web.set_dark(app.dark());
        match app.web() {
            Some(top) if !small => {
                let k = w.window.scale_factor();
                let y = (top as f64 * k).round() as i32;
                // The page stays clear of the band the window is resized from (see `edges`).
                let edge = if w.window.is_maximized() { 0 } else { (5.0 * k).ceil() as i32 };
                let area = crate::web::Area { x: edge, y, w: size.width.saturating_sub(2 * edge as u32), h: size.height.saturating_sub((y + edge) as u32) };
                self.web.show(&w.window, area);
            }
            Some(_) => {}
            None => self.web.hide(),
        }
        app.web_state(self.web.alive(), self.web.error());
    }

    fn hide(&mut self, on: bool) {
        let Some(w) = &self.win else { return };
        self.hidden = on;
        w.window.set_visible(!on);
        if !on {
            w.window.set_minimized(false);
            w.window.focus_window();
            w.window.request_redraw();
        }
        self.sync_web();
        self.schedule(Instant::now());
    }

    /// The user closes the window.
    fn close(&mut self) {
        match self.app.as_mut().map_or(Stay::No, |a| a.stay()) {
            Stay::No => self.quit = true,
            Stay::Hidden => self.hide(true),
            Stay::Asking => self.schedule(Instant::now()),
        }
    }

    fn schedule(&mut self, at: Instant) {
        self.next = Some(self.next.map_or(at, |n| n.min(at)));
    }

    fn create(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let window = Rc::new(egui_winit::create_window(&self.ctx, el, &self.view).map_err(|e| e.to_string())?);
        #[cfg(windows)]
        {
            use winit::platform::windows::{CornerPreference, WindowExtWindows};
            window.set_corner_preference(CornerPreference::Round);
            window.set_undecorated_shadow(true);
        }
        let surface = softbuffer::Surface::new(&self.display, window.clone()).map_err(|e| e.to_string())?;
        let scale = Some(window.scale_factor() as f32);
        let input = egui_winit::State::new(self.ctx.clone(), ViewportId::ROOT, &window, scale, None, Some(crate::theme::SHEET));
        let dark = window.theme() == Some(Theme::Dark);
        self.win = Some(Win { surface, input, window, dark: None, edge: None, ctrl: false });
        if let Some(make) = self.make.take() {
            self.app = Some(make(&self.ctx, dark));
        }
        if std::mem::take(&mut self.small) {
            self.hidden = self.app.as_mut().is_some_and(|a| a.stay() == Stay::Hidden);
            if let (false, Some(w)) = (self.hidden, &self.win) {
                w.window.set_visible(true);
                w.window.set_minimized(true);
            }
        }
        self.schedule(Instant::now());
        Ok(())
    }

    /// The window has no system frame, so its edges are handled here. True when the event is used up.
    fn edges(&mut self, e: &WindowEvent) -> bool {
        let Some(w) = self.win.as_mut().filter(|w| !w.window.is_decorated()) else { return false };
        match e {
            WindowEvent::CursorMoved { position: p, .. } => {
                let s = w.window.inner_size();
                let near = 5.0 * w.window.scale_factor();
                let (l, r) = (p.x < near, p.x > s.width as f64 - near);
                let (t, b) = (p.y < near, p.y > s.height as f64 - near);
                use ResizeDirection::*;
                let edge = match (l, r, t, b) {
                    _ if w.window.is_maximized() => None,
                    (true, _, true, _) => Some(NorthWest),
                    (_, true, true, _) => Some(NorthEast),
                    (true, _, _, true) => Some(SouthWest),
                    (_, true, _, true) => Some(SouthEast),
                    (true, ..) => Some(West),
                    (_, true, ..) => Some(East),
                    (_, _, true, _) => Some(North),
                    (.., true) => Some(South),
                    _ => None,
                };
                if edge != w.edge {
                    w.edge = edge;
                    w.window.set_cursor(edge.map_or(CursorIcon::Default, CursorIcon::from));
                }
                false
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                w.edge.is_some_and(|d| w.window.drag_resize_window(d).is_ok())
            }
            _ => false,
        }
    }

    fn draw(&mut self) -> Result<(), softbuffer::SoftBufferError> {
        let (Some(w), Some(app)) = (&mut self.win, &mut self.app) else { return Ok(()) };
        // Out of sight it needs no picture, and gives its memory back.
        let size = if self.hidden { Default::default() } else { w.window.inner_size() };
        self.next = None;
        let began = Instant::now();
        let mut asks = vec![];
        app.away(self.hidden);
        let raw = w.input.take_egui_input(&w.window);
        let out = self.ctx.run_ui(raw, |ui| asks.extend(app.update(ui)));
        if w.dark != Some(app.dark()) {
            w.dark = Some(app.dark());
            // Only the title bar; the system theme was already read into the app.
            w.window.set_theme(Some(if app.dark() { Theme::Dark } else { Theme::Light }));
        }
        w.input.handle_platform_output(&w.window, out.platform_output);
        let wait = out.viewport_output.get(&ViewportId::ROOT).map(|v| v.repaint_delay);
        // A minimized window has no size, but still has to process events and texture updates.
        let (width, height) = (size.width.max(1), size.height.max(1));
        w.surface.resize(NonZeroU32::new(width).unwrap(), NonZeroU32::new(height).unwrap())?;
        let thought = began.elapsed();
        if size.width == 0 || size.height == 0 {
            self.canvas.away(&out.textures_delta);
        } else {
            let mut buf = w.surface.buffer_mut()?;
            let look = Look { width: width as usize, height: height as usize, scale: out.pixels_per_point, dark: app.dark(), plain: app.backdrop() };
            // Age 1: the buffer still holds what was shown last.
            let kept = buf.age() == 1;
            let painted = self.canvas.draw(&self.ctx, &mut buf, kept, look, out.shapes, &out.textures_delta);
            // All of it, because the system may have lost parts that didn't change.
            buf.present()?;
            // Tells bench/bench.py when the first picture is up.
            if std::mem::take(&mut self.timing) {
                eprintln!("first-frame");
            }
            // And bench/stress.py how long each one took.
            if self.frames {
                let share = painted * 100 / (width * height) as usize;
                eprintln!("frame {} thought {} painted {share} {:?}", began.elapsed().as_micros(), thought.as_micros(), self.ctx.repaint_causes());
            }
        }
        let mut after = vec![];
        for a in asks {
            match a {
                Ask::Drag => _ = w.window.drag_window(),
                Ask::Min => w.window.set_minimized(true),
                Ask::Max => w.window.set_maximized(!w.window.is_maximized()),
                Ask::Quit => self.quit = true,
                Ask::Close | Ask::Show | Ask::Toggle => after.push(a),
                Ask::Notice => w.window.request_user_attention(Some(UserAttentionType::Informational)),
            }
        }
        if out.textures_delta.set.is_empty() {
            if self.rest.is_some_and(|at| at <= Instant::now()) {
                self.rest = None;
                crate::theme::rest_fonts();
            }
        } else {
            self.rest = Some(Instant::now() + std::time::Duration::from_secs(2));
        }
        if let Some(at) = self.rest {
            self.schedule(at);
        }
        if let Some(at) = wait.and_then(|d| Instant::now().checked_add(d)) {
            self.schedule(at);
        }
        for a in after {
            let front = !self.hidden && self.win.as_ref().is_some_and(|w| w.window.has_focus());
            match a {
                Ask::Close => self.close(),
                Ask::Toggle if front => self.hide(true),
                _ => self.hide(false),
            }
        }
        self.sync_web();
        Ok(())
    }
}

impl<A: App, F: FnOnce(&Context, bool) -> A> ApplicationHandler<Instant> for Shell<A, F> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.win.is_none() {
            if let Err(e) = self.create(el) {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, at: Instant) {
        self.schedule(at);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        match e {
            WindowEvent::CloseRequested => {
                self.close();
                if self.quit { el.exit() }
            }
            WindowEvent::Resized(_) => {
                self.sync_web();
                if let Some(w) = &mut self.win {
                    if w.input.on_window_event(&w.window, &e).repaint {
                        w.window.request_redraw();
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.draw() {
                    self.error = Some(e.to_string());
                    el.exit();
                }
                if self.quit {
                    el.exit();
                }
            }
            e => {
                if self.edges(&e) {
                    return;
                }
                if let WindowEvent::KeyboardInput { event: k, .. } = &e {
                    let v = matches!(k.physical_key, PhysicalKey::Code(KeyCode::KeyV));
                    if v && k.state.is_pressed() && !k.repeat && self.win.as_ref().is_some_and(|w| w.ctrl) {
                        if let Some(a) = &mut self.app {
                            a.on_paste();
                        }
                    }
                }
                if let (WindowEvent::ModifiersChanged(m), Some(w)) = (&e, &mut self.win) {
                    w.ctrl = m.state().control_key();
                }
                if let Some(w) = &mut self.win {
                    if w.input.on_window_event(&w.window, &e).repaint {
                        w.window.request_redraw();
                    }
                }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(at) = self.web.tick(self.app.as_ref().map_or(crate::web::KEEP, |a| a.web_keep())) {
            self.schedule(at);
        }
        match (self.next, &self.win) {
            (Some(at), Some(w)) if at <= Instant::now() => {
                self.next = None;
                // Draw here: Windows sends no redraw events to a minimized window, and the app
                // must still read Claude Code's output and close it when idle.
                if self.hidden || w.window.is_minimized() == Some(true) {
                    let _ = self.draw();
                    if self.quit { return el.exit() }
                } else {
                    w.window.request_redraw();
                }
                el.set_control_flow(self.next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
            }
            (Some(at), _) => el.set_control_flow(ControlFlow::WaitUntil(at)),
            _ => el.set_control_flow(ControlFlow::Wait),
        }
    }
}
