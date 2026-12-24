//! Checks the real screens without a window: draws them at several sizes, light and dark, and looks
//! for text that is cut off, text over text, weak contrast, small click targets and needless redraws.
//! Run by `bench/`, which sets HOME to its fixtures. Writes a report and pictures to $RUSEL_UI_OUT.
use crate::tf;
use crate::i18n::{self, tr};
use crate::memory::{Kind, Memo};
use crate::settings::{Bring, PAGES};
use crate::{shell, App};
use egui::{Color32, Event, FullOutput, Key, Modifiers, PointerButton, Pos2, Rect, Shape};
use crate::canvas::{Canvas, Look};
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};

struct Screen {
    ctx: egui::Context,
    app: App,
    /// The window that removes Rusel is on screen instead.
    leave: Option<crate::setup::Leave>,
    size: egui::Vec2,
    scale: f32,
    canvas: Canvas,
    /// The picture as the window would have it, painted over and over.
    shown: Vec<u32>,
    at: f64,
    shift: bool,
    /// Another window is in front.
    away: bool,
    /// Seconds from one picture to the next.
    step: f64,
    /// Pages sent to the browser.
    opened: Vec<String>,
    /// Files over the window, and let go there.
    held: Vec<egui::HoveredFile>,
    dropped: Vec<egui::DroppedFile>,
}

struct Text {
    ink: Rect,
    clip: Rect,
    mono: bool,
    /// Did not fit and ends in "…".
    cut: bool,
    text: String,
    glyphs: Vec<(Pos2, Color32, bool)>,
}

thread_local! {
    /// Pixels painted, and how many whole pictures would have been.
    static PAINTED: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

impl Drop for Screen {
    fn drop(&mut self) {
        let (part, whole) = PAINTED.take();
        if whole > 0 {
            println!("painted {} % of the pixels", part * 100 / whole);
        }
    }
}

impl Screen {
    fn new(size: [f32; 2], scale: f32, dark: bool) -> Self {
        // RUSEL_COMPARE also says at which scale, such as 1.25.
        let scale = std::env::var("RUSEL_COMPARE").ok().and_then(|v| v.parse().ok()).filter(|v| *v > 1.0).unwrap_or(scale);
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, dark);
        app.sh.saved.dark = Some(dark);
        let mut s = Self { ctx, app, leave: None, size: size.into(), scale, canvas: Canvas::default(), shown: vec![], at: 0.0, shift: false, away: false, step: 0.05, opened: vec![], held: vec![], dropped: vec![] };
        s.until("登录检查没有完成", |s| s.app.login != crate::engine::Login::Checking);
        s
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.at += self.step;
        let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.at), focused: !self.away, events, modifiers: if self.shift { Modifiers::SHIFT } else { Modifiers::NONE }, max_texture_side: Some(crate::theme::SHEET), hovered_files: self.held.clone(), dropped_files: std::mem::take(&mut self.dropped), ..Default::default() };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.scale);
        let out = self.ctx.run_ui(raw, |ui| _ = match &mut self.leave {
            Some(l) => shell::App::update(l, ui),
            None => shell::App::update(&mut self.app, ui),
        });
        shell::App::web_state(&mut self.app, false, Some(tr("这个系统上的 Rusel 没有内置网页，聊天请在浏览器里打开。")));
        self.opened.extend(out.platform_output.commands.iter().filter_map(|c| match c { egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()), _ => None }));
        let look = self.look(&out);
        // Font pictures arrive piece by piece, so every frame's changes have to be kept.
        let film = std::env::var_os("RUSEL_FILM").is_some();
        if std::env::var_os("RUSEL_COMPARE").is_none() && !film {
            self.canvas.away(&out.textures_delta);
            return out;
        }
        // As in the window: painted only where it changed. It has to look as if all of it was.
        let kept = self.shown.len() == look.width * look.height;
        self.shown.resize(look.width * look.height, 0);
        let part = self.canvas.draw(&self.ctx, &mut self.shown, kept, look, out.shapes.clone(), &out.textures_delta);
        if film { return out }
        let whole = self.paint(&out, out.shapes.clone());
        let off = |a: u32, b: u32| (0..3).map(|k| (a >> (k * 8) & 255).abs_diff(b >> (k * 8) & 255)).max().unwrap();
        // Soft edges may round differently.
        let bad: Vec<_> = self.shown.iter().zip(&whole).enumerate().filter(|(_, (a, b))| off(**a, **b) > 3).map(|(i, (a, b))| (i % look.width, i / look.width, *a, *b)).collect();
        if !bad.is_empty() {
            let (x, y) = (bad.iter().map(|p| p.0), bad.iter().map(|p| p.1));
            panic!("{} pixels differ from the whole picture, {}..{} x {}..{} at {:.2} s, first {:x?}", bad.len(), x.clone().min().unwrap(), x.max().unwrap(), y.clone().min().unwrap(), y.max().unwrap(), self.at, bad[0]);
        }
        PAINTED.with(|p| p.set((p.get().0 + part, p.get().1 + self.shown.len())));
        out
    }

    fn look(&self, out: &FullOutput) -> Look {
        Look { width: (self.size.x * self.scale) as usize, height: (self.size.y * self.scale) as usize, scale: out.pixels_per_point, dark: shell::App::dark(&self.app), plain: shell::App::backdrop(&self.app) }
    }

    fn paint(&mut self, out: &FullOutput, shapes: Vec<egui::epaint::ClippedShape>) -> Vec<u32> {
        let look = self.look(out);
        let mut buf = vec![0u32; look.width * look.height];
        self.canvas.draw(&self.ctx, &mut buf, false, look, shapes, &Default::default());
        buf
    }

    /// Points at something long enough for its explanation.
    fn rest_on(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.at += 1.0;
        self.settle();
    }

    /// Draws until `done`, giving background threads and Claude Code time to answer.
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let t = Instant::now();
        while !done(self) {
            if t.elapsed() > Duration::from_secs(20) {
                let out = self.settle();
                panic!("{what}：{}", texts(&out.shapes).iter().rev().take(24).map(|t| t.text.as_str()).collect::<Vec<_>>().join(" / "));
            }
            self.frame(vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn settle(&mut self) -> FullOutput {
        for _ in 0..6 {
            self.frame(vec![]);
            std::thread::sleep(Duration::from_millis(5));
        }
        self.frame(vec![])
    }

    fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
        }
    }

    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
        self.frame(vec![Event::PointerGone]);
    }

    /// Clicks the text a person would click.
    fn press(&mut self, label: &str) {
        let out = self.settle();
        let t = texts(&out.shapes).into_iter().find(|t| t.text.starts_with(tr(label))).unwrap_or_else(|| panic!("界面上没有“{label}”"));
        self.click(t.ink.center());
    }

    /// The same for a text that others start with.
    fn press_all(&mut self, label: &str) {
        let out = self.settle();
        let t = texts(&out.shapes).into_iter().find(|t| t.text == tr(label)).unwrap_or_else(|| panic!("界面上没有“{label}”"));
        self.click(t.ink.center());
    }

    /// So far to the side of a text's left edge.
    fn beside(&mut self, label: &str, by: f32) -> Pos2 {
        let out = self.settle();
        let t = texts(&out.shapes).into_iter().find(|t| t.text == tr(label)).unwrap_or_else(|| panic!("界面上没有“{label}”"));
        Pos2::new(t.ink.left() + by, t.ink.center().y)
    }

    fn press_last(&mut self, label: &str) {
        let out = self.settle();
        let t = texts(&out.shapes).into_iter().rfind(|t| t.text == tr(label)).unwrap_or_else(|| panic!("界面上没有“{label}”"));
        self.click(t.ink.center());
    }

    /// Opens the menu of a conversation in the list.
    fn dots(&mut self, title: &str) {
        let out = self.settle();
        let t = texts(&out.shapes).into_iter().find(|t| t.text.starts_with(title) && t.ink.left() < 60.0).unwrap_or_else(|| panic!("列表里没有“{title}”"));
        self.click(Pos2::new(crate::SIDE - 24.0, t.ink.center().y));
        self.settle();
    }

    fn says(&mut self, part: &str) -> bool {
        let out = self.frame(vec![]);
        texts(&out.shapes).iter().any(|t| t.text.contains(tr(part)))
    }

    /// Where a text is right now.
    fn shown_at(&mut self, label: &str) -> Pos2 {
        let out = self.frame(vec![]);
        texts(&out.shapes).into_iter().rfind(|t| t.text.starts_with(label)).unwrap_or_else(|| panic!("界面上没有“{label}”")).ink.center()
    }

    fn say(&mut self, t: &str) {
        self.app.chat().unwrap().focus = true;
        self.settle();
        self.frame(vec![Event::Text(t.into())]);
        self.key(Key::Enter);
    }
}

fn walk(s: &Shape, clip: Rect, out: &mut Vec<Text>) {
    match s {
        Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
        Shape::Text(t) => {
            let mut glyphs = vec![];
            let mut ink = Rect::NOTHING;
            for row in &t.galley.rows {
                for g in &row.row.glyphs {
                    let v = &row.row.visuals.mesh.vertices;
                    let Some(q) = v.get(g.first_vertex as usize..g.first_vertex as usize + 4).filter(|_| !g.chr.is_whitespace() && g.uv_rect.size.x > 0.0) else { continue };
                    let b = Rect::from_points(&[q[0].pos, q[3].pos]).translate(t.pos.to_vec2() + row.pos.to_vec2());
                    ink = ink.union(b);
                    let c = t.override_text_color.unwrap_or(if q[0].color == Color32::PLACEHOLDER { t.fallback_color } else { q[0].color }).gamma_multiply(t.opacity_factor);
                    if clip.contains(b.center()) {
                        glyphs.push((b.center(), c, b.height() > 18.0));
                    }
                }
            }
            let mono = t.galley.job.sections.iter().all(|s| s.format.font_id.family == egui::FontFamily::Monospace);
            if ink.is_positive() && !glyphs.is_empty() {
                out.push(Text { ink, clip, mono, cut: t.galley.elided, text: t.galley.job.text.clone(), glyphs });
            }
        }
        _ => {}
    }
}

fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<Text> {
    let mut v = vec![];
    shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut v));
    v
}

fn no_text(s: Shape) -> Shape {
    match s {
        Shape::Vec(v) => Shape::Vec(v.into_iter().map(no_text).collect()),
        Shape::Text(_) => Shape::Noop,
        s => s,
    }
}

/// WCAG contrast of two colours.
fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let lum = |c: [f32; 3]| {
        let [r, g, b] = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn short(t: &str) -> String {
    t.lines().next().unwrap_or("").chars().take(24).collect()
}

/// Problems on the current screen, and a picture of it. `over` is true when a dialog covers the rest.
fn check(s: &mut Screen, name: &str, still: bool, over: bool, dir: &Path) -> Vec<Value> {
    let delay = |o: &FullOutput| o.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
    let mut out = s.settle();
    // A result from a background thread may ask for one more picture. An animation keeps asking.
    for _ in 0..30 {
        if !still || delay(&out) > Duration::from_millis(900) {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
        out = s.frame(vec![]);
    }
    let wait = delay(&out);
    let mut bad = vec![];
    let mut say = |kind: &str, what: String| bad.push(json!({"screen": name, "kind": kind, "what": what}));
    if still && wait < Duration::from_millis(900) {
        say("redraw", format!("静止画面每 {} 毫秒重画一次", wait.as_millis()));
    }
    let screen = Rect::from_min_size(Pos2::ZERO, s.size);
    let all = texts(&out.shapes);
    for t in all.iter().filter(|t| !i18n::is("zh") && !i18n::LANGS.iter().any(|l| l.name == t.text)) {
        if t.text.chars().any(|c| matches!(c, '\u{3000}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}')) {
            say("untranslated", format!("“{}”", short(&t.text)));
        }
    }
    for t in &all {
        let seen = t.clip.intersect(screen);
        let cut = (t.ink.right() - seen.right()).max(seen.left() - t.ink.left());
        if !t.mono && cut > 1.0 {
            say("overflow", format!("“{}”超出 {cut:.0}px", short(&t.text)));
        }
        // Names people chose may be cut, and so may the descriptions in the persona menu, which its page
        // shows in full; the interface's other words have to fit.
        if t.cut && !name.contains("personas-") && i18n::is_ours(&t.text) {
            say("shortened", format!("“{}”没有显示完", t.text));
        }
    }
    for (i, a) in all.iter().enumerate().filter(|_| !over) {
        for b in &all[i + 1..] {
            let x = a.ink.intersect(a.clip).intersect(b.ink.intersect(b.clip));
            if x.width() > 1.5 && x.height() > 1.5 {
                say("overlap", format!("“{}”和“{}”重叠", short(&a.text), short(&b.text)));
            }
        }
    }
    let (w, h) = ((s.size.x * s.scale) as usize, (s.size.y * s.scale) as usize);
    let bare = out.shapes.iter().cloned().map(|mut c| { c.shape = no_text(c.shape); c }).collect();
    let back = s.paint(&out, bare);
    let mut worst = f32::MAX;
    for t in all.iter().filter(|_| !over) {
        let mut low = (f32::MAX, 0.0);
        for (p, c, large) in t.glyphs.iter().filter(|g| screen.contains(g.0)) {
            let px = back[((p.y * s.scale) as usize).min(h - 1) * w + ((p.x * s.scale) as usize).min(w - 1)];
            let b = [16, 8, 0].map(|k| (px >> k & 255) as f32 / 255.0);
            let a = c.a() as f32 / 255.0;
            let f = [c.r(), c.g(), c.b()]; // premultiplied
            let f = [0, 1, 2].map(|i| (f[i] as f32 / 255.0 + b[i] * (1.0 - a)).min(1.0));
            let r = contrast(f, b);
            if r < low.0 { low = (r, if *large { 3.0 } else { 4.5 }) }
        }
        worst = worst.min(low.0);
        if low.0 < low.1 {
            say("contrast", format!("“{}”对比度 {:.2}，要求 {}", short(&t.text), low.0, low.1));
        }
    }
    s.ctx.viewport(|v| {
        for (_, list) in v.prev_pass.widgets.layers() {
            for r in list.iter().filter(|r| r.enabled && r.sense.senses_click() && !r.sense.senses_drag()) {
                // Links inside text are as tall as the text; only free-standing controls count.
                let link = v.prev_pass.widgets.info(r.id).is_some_and(|i| i.typ == egui::WidgetType::Link);
                let min = r.rect.width().min(r.rect.height());
                let info = v.prev_pass.widgets.info(r.id).and_then(|i| i.label.clone()).unwrap_or_default();
                if !link && min > 0.0 && min < 21.9 {
                    say("target", format!("“{info}”只有 {:.0}×{:.0}px", r.rect.width(), r.rect.height()));
                }
                if r.interact_rect.is_positive() && r.rect.width() < screen.width() && (r.rect.right() > screen.right() + 0.5 || r.rect.left() < -0.5) {
                    say("offscreen", format!("“{info}”伸出窗口"));
                }
            }
        }
    });
    let shapes = out.shapes.clone();
    let buf = s.paint(&out, shapes);
    // The last picture was another one for the parts to be compared with.
    s.shown.clear();
    save(&buf, [w, h], &dir.join(format!("{name}.png")));
    bad.sort_by_key(|b| b.to_string());
    bad.dedup();
    bad
}

fn save(picture: &[u32], [w, h]: [usize; 2], to: &Path) {
    let rgb: Vec<u8> = picture.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
    let mut e = png::Encoder::new(std::fs::File::create(to).unwrap(), w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_compression(png::Compression::Fast);
    e.write_header().unwrap().write_image_data(&rgb).unwrap();
}

/// Test data in the interface's language.
fn by(zh: &'static str, en: &'static str) -> &'static str {
    if i18n::is("zh") { zh } else { en }
}

fn memo(kind: Kind, name: &str, from: &str, to: usize) -> Memo {
    Memo { kind, name: name.into(), from: from.into(), text: by("喜欢先看结论。", "Wants the conclusion first. ").repeat(if i18n::is("zh") { 60 } else { 15 }), on: to != 1, to }
}

const SIZES: [(&str, [f32; 2], f32); 4] = [("narrow", [860.0, 560.0], 1.0), ("normal", [1160.0, 780.0], 1.0), ("wide", [2560.0, 1440.0], 1.0), ("hidpi", [1160.0, 780.0], 1.5)];

fn screens(size: usize, dark: bool, dir: &Path) -> (usize, Vec<Value>) {
    let (label, dim, scale) = SIZES[size];
    let tag = |n: &str| format!("{}{n}-{label}-{}", by("", "en-"), if dark { "dark" } else { "light" });
    let mut s = Screen::new(dim, scale, dark);
    let mut n = 0;
    let mut bad = vec![];
    let mut see = |s: &mut Screen, name: &str, still: bool, over: bool| {
        n += 1;
        bad.extend(check(s, &tag(name), still, over, dir));
    };
    s.app.show(true, false);
    see(&mut s, "code-empty", true, false);
    s.until("没有读到历史对话", |s| s.app.past.values().any(|v| !v.is_empty()));
    s.press(by("整理导入流程", "Tidy up the import"));
    see(&mut s, "code-history", true, false);
    let (mark, older) = marks(&mut s);
    s.frame(vec![Event::PointerMoved(mark)]);
    see(&mut s, "code-rail", true, true);
    s.frame(vec![Event::PointerMoved(older)]);
    see(&mut s, "code-older", true, false);
    s.frame(vec![Event::PointerGone]);
    let i = s.app.chat().unwrap().items.iter().position(|i| matches!(i, crate::chat::Item::End(_))).unwrap();
    s.app.chat().unwrap().ask_back = Some((i, true, 11));
    see(&mut s, "code-back", true, true);
    s.app.chat().unwrap().ask_back = None;
    s.app.open_panel(crate::Panel::Usage);
    see(&mut s, "code-panel", false, false);
    // The list makes room in a small window and is back with one key.
    assert_eq!(s.says("搜索对话"), size != 0);
    if size == 0 {
        s.frame(vec![Event::Key { key: Key::B, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL | Modifiers::SHIFT }]);
        assert!(s.says("搜索对话") && s.app.panel.is_none() && !s.app.sh.saved.side_hidden);
    }
    s.app.panel = None;
    s.settle();
    let ring = s.app.chat().unwrap().gauge.unwrap().center();
    s.click(ring);
    s.until("没有读到额度", |s| s.says(by("重置", "resets")) && s.says(by("次调用", " calls")));
    see(&mut s, "usage-ring", false, true);
    s.app.sh.saved.line = "line-1".into();
    s.app.sh.keys.insert("line-1".into(), "k".into());
    see(&mut s, "usage-ring-line", false, true);
    s.app.sh.saved.line.clear();
    s.app.sh.keys.remove("line-1");
    s.key(Key::Escape);
    s.settle();
    assert!(!s.app.chat().unwrap().gauge_open);
    let zip = exported(&std::env::temp_dir().join(format!("rusel-pic-{}", std::process::id())), 60);
    s.app.got_import(crate::import::open(std::slice::from_ref(&zip)));
    see(&mut s, "import-chats", true, true);
    s.app.imports = None;
    s.app.got_import(crate::import::open(&[parts_list(zip.parent().unwrap(), crate::foot::now())]));
    see(&mut s, "import-list", true, true);
    s.app.got_import(crate::import::open(&[parts_list(zip.parent().unwrap(), crate::foot::now() - 90_000)]));
    see(&mut s, "import-list-old", true, true);
    s.key(Key::Escape);
    s.say("ask");
    s.until("没有等到权限确认", |s| s.says("允许一次"));
    see(&mut s, "code-ask", false, false);
    s.press("拒绝");
    s.until("拒绝后这一轮没有结束", |s| !s.app.chat().unwrap().busy);
    s.say("wait");
    s.until("没有开始回答", |s| s.says("正在工作"));
    see(&mut s, "code-busy", false, false);
    s.key(Key::Escape);
    s.until("Esc 没有停下这一轮", |s| !s.app.chat().unwrap().busy);
    s.app.chat().unwrap().focus = true;
    s.settle();
    s.frame(vec![Event::Text("@serv".into())]);
    see(&mut s, "code-files", true, true);
    s.key(Key::Escape);
    s.app.keys = true;
    see(&mut s, "keys", true, true);
    s.app.keys = false;
    places(&mut |s, name, over| see(s, name, true, over), &mut s);
    s.app.use_rust_chat(true);
    see(&mut s, "chat-empty", true, false);
    s.say("turn");
    s.until("聊天没有回答完", |s| !s.app.chat().unwrap().busy && s.app.chat().unwrap().items.len() > 1);
    see(&mut s, "chat-reply", true, false);
    let c = s.app.chat().unwrap();
    c.items.push(crate::chat::Item::User(by("为什么登录不上？", "Why does signing in fail?").into(), 0));
    c.items.push(crate::chat::Item::Think(crate::thinking::Thought::new(by(THOUGHT_ZH, THOUGHT_EN).into())));
    c.items.push(crate::chat::Item::Reply(by("请求里没有带令牌，加上就好了。", "The request carries no token. Adding it fixes the sign-in.").into()));
    s.app.set_think(crate::thinking::KEY);
    see(&mut s, "think-key", true, false);
    s.app.set_think(crate::thinking::ALL);
    see(&mut s, "think-all", true, false);
    s.app.set_think(crate::thinking::HIDDEN);
    see(&mut s, "think-hidden", true, false);
    s.app.set_think(crate::thinking::KEY);
    s.app.use_rust_chat(false);
    see(&mut s, "web-frame", true, false);
    s.app.sh.saved.web_note_read = true;
    see(&mut s, "web-frame-read", true, false);
    s.app.sh.saved.web_note_read = false;
    s.app.use_rust_chat(true);
    s.press("默认模型");
    s.press("Opus");
    see(&mut s, "models", true, true);
    s.key(Key::Escape);
    s.press("人格");
    see(&mut s, "personas", true, true);
    s.key(Key::Escape);
    s.settle();
    for l in ["line-1", "line-2", "line-3"] {
        s.app.sh.keys.insert(l.into(), "sk-test-123456".into());
    }
    for (p, _, title) in PAGES {
        s.app.open_settings(p);
        s.until("设置页没有读完", |s| s.app.set.as_ref().is_some_and(|x| x.version.is_some()) && !s.says("正在读取…"));
        see(&mut s, &format!("set-{}", format!("{p:?}").to_lowercase()), true, false);
        assert!(s.says(title) && !s.app.sh.saved.web_view);
    }
    s.app.open_settings(crate::settings::Page::Persona);
    let all = crate::persona::all();
    let find = |n: &str| all.iter().find(|p| p.value == n).unwrap().clone();
    s.app.persona_box = Some(crate::persona::Dialog::See(find("rusel-friend")));
    see(&mut s, "persona-see", true, true);
    s.app.persona_box = Some(crate::persona::Dialog::Edit(crate::persona::Draft::of(find(by("严格的英语老师", "Strict writing teacher")))));
    see(&mut s, "persona-edit", true, true);
    s.app.persona_box = None;
    s.app.open_settings(crate::settings::Page::Lines);
    s.app.lines.draft = Some(Default::default());
    see(&mut s, "line-add", true, true);
    s.press("Kimi");
    see(&mut s, "line-kimi", true, true);
    s.app.lines.draft = None;
    s.app.use_line("line-1");
    s.app.open_settings(crate::settings::Page::Lines);
    see(&mut s, "line-used", true, false);
    let l = s.app.sh.saved.lines.iter_mut().find(|l| l.id == "line-3").unwrap();
    (l.models, l.said, l.api) = (["deepseek-v4-pro", "deepseek-flash"].map(String::from).into(), String::new(), crate::bridge::Api::Chat);
    l.listed = crate::line_models::now(); // so nothing is asked from the web
    s.app.use_line("line-3");
    s.app.open_settings(crate::settings::Page::Model);
    s.settle();
    s.press("deepseek-v4-pro");
    see(&mut s, "models-own", true, true);
    s.key(Key::Escape);
    use crate::settings::Page;
    two_accounts(&mut s);
    s.app.sh.saved.line.clear();
    s.app.open_settings(Page::Account);
    s.until("没有读到额度", |s| s.app.set.as_ref().unwrap().version.is_some() && s.says("39%") && !s.says("正在读取…"));
    see(&mut s, "accounts", true, false);
    s.app.accounts.drop = Some(s.app.sh.saved.accounts[0].clone());
    see(&mut s, "account-drop", true, true);
    s.app.accounts.drop = None;
    s.app.use_line("line-3");
    for p in [Page::General, Page::Tools, Page::Usage, Page::Data, Page::Account] {
        s.app.open_settings(p);
        s.until("没有统计完", |s| s.app.set.as_ref().unwrap().version.is_some() && (s.app.own.ledger.is_some() || ![Page::Usage, Page::Data].contains(&p)) && !s.says("正在读取…"));
        if let Some(b) = s.app.own.ledger.as_mut().filter(|_| p == Page::Usage) {
            b.models = used(&s.app.sh.saved.folders[0].clone());
        }
        see(&mut s, &format!("own-{p:?}"), true, false);
        if p == Page::Usage {
            s.press(by("修复登录超时", "Fix the login timeout"));
            see(&mut s, "own-calls", true, false);
        }
        if p == Page::General {
            // The last lines, and what the "!" next to the desktop icon says.
            let at = Pos2::new(s.size.x * 0.65, s.size.y * 0.5);
            s.frame(vec![Event::PointerMoved(at)]);
            s.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -4000.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }]);
            // In English the steps have a "Show" too, further up.
            let out = s.settle();
            let b = texts(&out.shapes).into_iter().rfind(|t| t.text == by("放在桌面", "Show")).unwrap().ink;
            let b = Pos2::new(b.left() - 28.0, b.center().y);
            s.click(b);
            assert!(s.says("关于桌面图标"));
            see(&mut s, "icon-facts", true, true);
            s.key(Key::Escape);
        }
        if p == Page::Data {
            let b = s.beside(by("永久保留", "Forever"), -28.0);
            s.click(b);
            see(&mut s, "keep-where", true, true);
            s.key(Key::Escape);
            s.press(by("按天数", "For some days"));
            see(&mut s, "keep-days", true, false);
            s.app.keep.ask = Some((90, 1234));
            see(&mut s, "keep-ask", true, true);
            s.app.keep_fresh();
        }
    }
    s.app.open_settings(Page::Lines);
    s.app.pick_models("line-3");
    s.until("还在取模型列表", |s| s.app.lines.asking.is_empty());
    see(&mut s, "line-models", true, true);
    s.app.lines.pick = None;
    s.app.open_settings(Page::Skills);
    s.until("插件目录没有读完", |s| s.app.skills.mine.is_some() && s.app.skills.offers.is_some());
    see(&mut s, "skills", true, false);
    s.app.skills.mine.as_mut().unwrap().git = false;
    see(&mut s, "no-git", true, false);
    s.app.skills.mine.as_mut().unwrap().git = true;
    let set = desktop_config("http://127.0.0.1:15721/claude-desktop", serde_json::json!({"inferenceModels": [{"name": "claude-opus-5", "labelOverride": "DeepSeek V4 Pro"}, {"name": "claude-sonnet-5", "labelOverride": "Kimi K3"}]}));
    s.until("没有发现 Claude Desktop 的设置", |s| s.app.desktop.ask);
    see(&mut s, "desktop-ask", true, true);
    s.press_all("不用");
    s.settle();
    see(&mut s, "desktop-tools", true, false);
    s.app.open_settings(Page::Lines);
    see(&mut s, "desktop-found", true, false);
    for d in ["Claude", "Claude-3p"] {
        std::fs::remove_dir_all(set.join(d)).unwrap();
    }
    s.app.open_link("ccswitch://v1/import?resource=provider&app=claude&name=Relay&endpoint=https%3A%2F%2Fapi.example.com&apiKey=sk-0123456789abcdef&model=claude-opus-5-6,claude-sonnet-5-6");
    see(&mut s, "link-add", true, true);
    s.app.open_link("hello");
    see(&mut s, "link-none", true, true);
    s.app.lines.link = None;
    s.app.away.ask = true;
    see(&mut s, "close-ask", true, true);
    s.app.away.ask = false;
    s.app.open_settings(Page::Skills);
    s.until("插件目录没有读完", |s| s.says("查看并安装"));
    checks(&mut |s, name| see(s, name, !["check-get", "check-run"].contains(&name), true), &mut s);
    s.app.set = None;
    s.app.show(false, false);
    talks(&mut s);
    s.app.new_chat(crate::store::talk_dir());
    see(&mut s, "talks", true, false);
    s.dots(by("周末去哪里", "A plan for the weekend"));
    see(&mut s, "talk-menu", true, true);
    s.key(Key::Escape);
    s.app.remove = Some((crate::store::talk_dir(), "x".into(), by("周末去哪里", "A plan for the weekend").into()));
    see(&mut s, "talk-delete", true, true);
    s.app.remove = None;
    s.app.fold_side();
    see(&mut s, "folded", true, false);
    s.app.fold_side();
    s.app.chat().unwrap().input = "/".into();
    s.until("技能没有出来", |s| s.says("/weekly-report"));
    see(&mut s, "slash", true, true);
    s.app.chat().unwrap().input.clear();
    s.app.set = None;
    s.app.open_settings(Page::Lines);
    s.app.pick_models("line-3");
    s.until("还在取模型列表", |s| s.app.lines.asking.is_empty());
    let l = s.app.sh.saved.lines.iter_mut().find(|l| l.id == "line-3").unwrap();
    l.models.extend((1..90).map(|n| format!("maker-{}/a-model-with-a-rather-long-name-{n}-instruct-preview:free", n % 7)));
    l.reads.insert("deepseek-v4-pro".into(), 1_000_000);
    l.own.push("my-own-model".into());
    l.off.insert("deepseek-flash".into());
    see(&mut s, "line-models-many", true, true);
    s.app.lines.pick = None;
    s.app.open_settings(Page::Model);
    s.press("deepseek-v4-pro");
    see(&mut s, "models-many", true, true);
    s.key(Key::Escape);
    s.app.use_line("");
    s.until("没有换回官方", |s| s.app.login == crate::engine::Login::LoggedIn("me@example.com".into()));
    s.app.bring = Some(Bring::Ask(vec![memo(Kind::Personal, by("Codex 的全局指令", "Codex global instructions"), ".codex/AGENTS.md", 0)]));
    see(&mut s, "bring-ask", true, true);
    s.app.problem = tr("这是账号数据的导出，里面有聊天记录，没有记忆。聊天记录请用左边的“导入聊天记录…”。").into();
    see(&mut s, "bring-wrong-file", true, true);
    s.app.problem.clear();
    s.app.bring = None;
    for (g, n) in crate::guide::ALL {
        for i in 0..n {
            crate::guide::show(&s.ctx, Some((g, i)));
            see(&mut s, &format!("guide-{g:?}-{}", i + 1), true, true);
        }
    }
    crate::guide::show(&s.ctx, None);
    s.app.bring = Some(Bring::Paste(String::new()));
    see(&mut s, "bring-paste", false, true);
    s.app.bring = Some(Bring::Pick(vec![
        memo(Kind::Memory, by("claude.ai 的记忆", "claude.ai memory"), "claude.ai", 0), memo(Kind::Personal, by("Codex 的全局指令", "Codex global instructions"), ".codex/AGENTS.md", 0),
        memo(Kind::Project, by("一个名字特别长的网站改版项目，用来看文字会不会挤到右边", "A website redesign with a very long name, to see whether the text runs into the right side"), by("claude.ai 的项目，缺 3 份文件", "claude.ai project, 3 files missing"), 1), memo(Kind::Project, "project", by("claude.ai 的项目", "claude.ai project"), 2),
    ]));
    see(&mut s, "bring-pick", true, true);
    s.app.bring = None;
    s.app.set = None;
    s.app.login = crate::engine::Login::LoggedOut;
    see(&mut s, "login", true, false);
    s.app.window = Some(std::process::Command::new("sleep").arg("60").spawn().unwrap());
    see(&mut s, "login-waiting", true, false);
    s.press("不登录，先进去");
    s.app.sh.saved.guest = true;
    s.app.set = None;
    s.app.show(false, false);
    s.app.new_chat(crate::store::talk_dir());
    see(&mut s, "guest", true, false);
    s.app.open_settings(Page::Account);
    s.until("版本没有读完", |s| s.app.set.as_ref().unwrap().version.is_some());
    see(&mut s, "guest-connection", true, false);
    s.app.set = None;
    s.say(by("你好", "Hello"));
    see(&mut s, "guest-ask", true, false);
    s.app.sh.saved.guest = false;
    s.app.login = crate::engine::Login::Missing;
    s.app.next = Some(Some(crate::engine::Way::Account));
    s.app.install = Some(crate::install::Install::sample(128_000_000, 328_425_120));
    see(&mut s, "installing", false, false);
    s.app.install = None;
    s.app.problem = tr("连不上下载服务器。请检查网络或代理后重试。").into();
    see(&mut s, "install-failed", true, false);
    shell::App::on_exit(&mut s.app);
    // Chats brought over from claude.ai, one of them open.
    let mut s = Screen::new(dim, scale, dark);
    s.app.show(true, false);
    let all = std::fs::read_to_string(&zip).unwrap()
        .replace("Q0 old", by("想周末带家人去海边玩两天，自己开车，有个五岁的孩子。帮我排一下。", "Two days at the sea with the family, by car, with a five-year-old. Can you plan it?"))
        .replace("A0 old", by("可以这样安排：\\n\\n1. **周六上午**出发，中午到，先吃饭再办入住\\n2. **周六下午**在浅滩玩沙，四点以后太阳没那么晒\\n3. **周日上午**去看灯塔，路上有一段木栈道，孩子走得动\\n\\n防晒、换洗衣服和小铲子记得带上。", "Here is a plan:\\n\\n1. **Saturday morning**: drive, arrive by noon, lunch, then check in\\n2. **Saturday afternoon**: play in the shallow part, after four the sun is milder\\n3. **Sunday morning**: walk to the lighthouse, the path is easy for a child\\n\\nTake sunscreen, spare clothes and a small spade."))
        .replace("<div>x</div>", by("下雨的话呢？", "And if it rains?"))
        .replace("<div> ok", by("下雨就换成海洋馆，离住的地方二十分钟车程，周日上午人比较少。", "Then go to the aquarium, twenty minutes away and quiet on Sunday morning."));
    std::fs::write(&zip, all).unwrap();
    s.app.got_import(crate::import::open(std::slice::from_ref(&zip)));
    s.press(&tf!("放进聊天列表（{}）", 60));
    s.until("没有放进列表", |s| s.app.imports.is_none());
    see(&mut s, "import-done", true, false);
    let _ = std::fs::remove_dir_all(zip.parent().unwrap());
    shell::App::on_exit(&mut s.app);
    (n, bad)
}

fn out_dir() -> Option<std::path::PathBuf> {
    let d = std::path::PathBuf::from(std::env::var_os("RUSEL_UI_OUT")?);
    std::fs::create_dir_all(&d).unwrap();
    Some(d)
}

/// One size and theme per process ($RUSEL_UI_CASE), because the home folder belongs to the process.
/// From 8 on in English; `bench/ui.py` makes a home folder in that language.
#[test]
fn screens_meet_the_checklist() {
    let Some(dir) = out_dir() else { return }; // needs the fixtures
    let i: usize = std::env::var("RUSEL_UI_CASE").unwrap().parse().unwrap();
    let (n, bad) = screens(i / 2 % 4, i % 2 == 0, &dir);
    std::fs::write(dir.join(format!("ui-{i}.json")), serde_json::to_vec_pretty(&json!({"screens": n, "problems": bad})).unwrap()).unwrap();
}

const THOUGHT_ZH: &str = "用户说登录不上，先看看登录的代码。\n\n文件里有三个函数，第一个读配置，第二个发请求，第三个写日志。配置读得没有问题，网址是对的。日志里能看到服务器回了 401。\n\n但是第二个函数里没有设置令牌。所以服务器把每个请求都当成陌生人。也有可能是令牌过期了，不过日志里从来没有出现过令牌。\n\n我应该在发请求的地方加上令牌，再补一个测试。改动只有一行。";
const THOUGHT_EN: &str = "The user can't sign in, so I look at the sign-in code first.\n\nThe file has three functions. One reads the settings. One sends the request. One writes the log. The settings are read correctly and the address is right. The log shows that the server answered 401.\n\nBut the second function never sets the token. So the server takes every request for a stranger. The token might have run out, however the log never shows one at all.\n\nI should add the token where the request is sent and write a test. It is a change of one line.";

/// Saved chats, as Claude Code leaves them.
/// The first mark at the right edge, and a place in an answer that is not the last.
fn marks(s: &mut Screen) -> (Pos2, Pos2) {
    s.settle();
    let right = s.size.x - 8.0;
    let r = s.ctx.viewport(|v| v.prev_pass.widgets.layers().flat_map(|(_, l)| l.iter()).map(|r| r.rect).find(|r| r.width() == 26.0 && r.right() == right));
    let r = r.expect("右边没有导航");
    (Pos2::new(r.center().x, r.top() + 4.0), Pos2::new(crate::SIDE + (s.size.x - crate::SIDE) / 2.0, 120.0))
}

/// Clicks a button of the line under the last answer: 0 copies, 1 takes back, 2 branches.
#[track_caller]
fn foot(s: &mut Screen, n: usize, shift: bool) {
    let out = s.settle();
    let t = texts(&out.shapes).into_iter().rfind(|t| t.text.starts_with(by("用量 ", "tokens"))).unwrap_or_else(|| panic!("回答下面没有用量，第 {} 行", std::panic::Location::caller().line()));
    let at = Pos2::new(t.ink.left() - 94.0 + 28.0 * n as f32, t.ink.center().y);
    let modifiers = if shift { Modifiers::SHIFT } else { Modifiers::NONE };
    s.shift = shift;
    s.frame(vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers }]);
    }
    s.shift = false;
    s.frame(vec![Event::PointerGone]);
}

/// Taking messages back, with their files too, branching, and the marks that jump between messages.
#[test]
fn messages_can_be_taken_back() {
    use crate::chat::Item;
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.until("没有读到历史对话", |s| s.app.past.values().any(|v| !v.is_empty()));
    s.press("整理导入流程");
    let ends = |s: &mut Screen| s.app.chat().unwrap().items.iter().filter(|i| matches!(i, Item::End(_))).count();
    let answer = |s: &mut Screen| s.app.chat().unwrap().items.iter().rev().find_map(|i| match i { Item::Reply(t) => Some(t.clone()), _ => None }).unwrap();
    assert_eq!(ends(&mut s), 12);
    assert!(s.says("用量 1.7M") || s.says("用量 1."), "没有显示用量");
    let session = s.app.chat().unwrap().session.clone().unwrap();

    // The last one goes back at once, and the next message goes on from the one before it.
    foot(&mut s, 1, false);
    assert_eq!(ends(&mut s), 11);
    assert!(s.app.chat().unwrap().input.starts_with("第 12 步"), "{}", s.app.chat().unwrap().input);
    s.app.chat().unwrap().input.clear();
    s.say("where");
    s.until("撤回后没有回答", |s| !s.app.chat().unwrap().busy);
    assert_eq!(answer(&mut s), format!("resume={session} at=00000000-0000-4000-8000-000000000032 fork=False"));
    assert_eq!(ends(&mut s), 12);

    // The button beside the send button explains itself, then asks how far. With one message in the round both are the same.
    let undo = |s: &mut Screen| s.app.chat().unwrap().undo.unwrap().center();
    let at = undo(&mut s);
    s.rest_on(at);
    assert!(s.says("你的话会回到输入框") && s.says("点击选择回退一步"));
    s.click(at);
    assert!(s.says("“where”") && ends(&mut s) == 12);
    s.press("回退上一步");
    assert_eq!((ends(&mut s), s.app.chat().unwrap().input.as_str()), (11, "where"));
    // Further back: what the last one put into the box makes room, what was typed stays.
    let at = undo(&mut s);
    s.click(at);
    s.press("回退上一轮");
    let first = s.app.chat().unwrap().input.clone();
    assert!(ends(&mut s) == 10 && first.starts_with("第 11 步") && !first.contains("where"), "{first}");
    s.app.chat().unwrap().input += "！";
    let at = undo(&mut s);
    s.click(at);
    s.press("回退上一步");
    let both = s.app.chat().unwrap().input.clone();
    assert!(ends(&mut s) == 9 && both.starts_with("第 10 步") && both.ends_with(&format!("{first}！")), "{both}");

    // Back to the whole conversation.
    s.app.chat().unwrap().input.clear();
    for n in 10..=12 {
        s.say("where");
        s.until("没有回答", |s| !s.app.chat().unwrap().busy);
        assert_eq!(ends(&mut s), n);
    }

    // An older one asks first.
    let (mark, older) = marks(&mut s);
    s.click(mark);
    s.settle();
    assert!(s.says("第 1 步：把导入流程"), "没有跳到第一句");
    s.frame(vec![Event::PointerMoved(older)]);
    let i = s.app.chat().unwrap().items.iter().position(|i| matches!(i, Item::End(_))).unwrap();
    let sh = &mut s.app.sh as *mut crate::chat::Shared;
    // SAFETY: the conversation doesn't hold on to what is shared.
    s.app.chat().unwrap().foot_act(unsafe { &mut *sh }, i, crate::foot::Act::Back(false));
    s.settle();
    assert!(s.says("撤回到这句话？") && ends(&mut s) == 12);
    s.press_last("取消");
    assert_eq!(ends(&mut s), 12);

    // A branch is a conversation of its own.
    s.click(mark + egui::vec2(0.0, 121.0));
    foot(&mut s, 2, false);
    s.settle();
    let c = s.app.chat().unwrap();
    assert!(c.session.is_none() && c.title.ends_with(tr("（分支）")) && s.app.chats.len() > 1);
    assert_eq!(ends(&mut s), 12);
    s.say("where");
    s.until("分支没有回答", |s| !s.app.chat().unwrap().busy);
    let a = answer(&mut s);
    assert!(a.starts_with(&format!("resume={session} at=")) && a.ends_with("fork=True") && !a.contains("None"), "{a}");
    let id = s.app.chat().unwrap().session.clone().unwrap();
    assert!(id != session && s.app.sh.saved.titles[&id].ends_with(tr("（分支）")));

    // With Shift, the files go back too.
    s.say("ask");
    s.until("没有等到权限确认", |s| s.says("要修改"));
    s.press("允许");
    s.until("同意后没有写文件", |s| !s.app.chat().unwrap().busy);
    let made = s.app.chat().unwrap().dir.join("made-by-check.txt");
    assert!(made.exists());
    foot(&mut s, 1, true);
    s.until("文件没有还原", |_| !made.exists());
    s.until("没有说还原了什么", |s| s.says("已还原 1 个文件：made-by-check.txt"));
    assert_eq!(s.app.chat().unwrap().input, "ask");

    // The first message of all: what comes next is a new conversation.
    s.app.chat().unwrap().input.clear();
    let d = s.app.chat().unwrap().dir.clone();
    s.app.new_chat(d);
    s.say("turn");
    s.until("没有回答", |s| !s.app.chat().unwrap().busy);
    let first = s.app.chat().unwrap().session.clone().unwrap();
    foot(&mut s, 1, false);
    let c = s.app.chat().unwrap();
    assert!(c.items.is_empty() && c.session.is_none() && c.input == "turn");
    assert!(s.app.sh.saved.archived.contains(&first));
    shell::App::on_exit(&mut s.app);
}

/// An export of claude.ai with so many chats, the newest first in the list.
fn exported(dir: &Path, n: usize) -> std::path::PathBuf {
    let names = [by("周末去海边的计划", "A weekend at the sea"), by("给妈妈写生日贺词", "Birthday words for mum"), by("怎样把一个标题写得特别特别长，长到要在列表里被截断，看看右边的按钮会不会被挡住", "How to write a title that is so very long that the list has to cut it off before the button at the right"), by("<div> 为什么不居中", "Why <div> isn't centred"), by("学做红烧肉", "Learning to cook a stew")];
    let all: Vec<_> = (0..n).map(|i| {
        let t = |m: usize| crate::store::stamp(1_797_000_000 - i as u64 * 200_000 + m as u64 * 60);
        serde_json::json!({"uuid": format!("{i:08x}-1111-4222-8333-000000000000"), "name": if i < 5 { names[i].to_string() } else { format!("{} {i}", by("旧聊天", "Old chat")) }, "created_at": t(0), "updated_at": t(3), "chat_messages": [
            {"sender": "human", "created_at": t(0), "text": format!("Q{i} old"), "attachments": [{"file_name": "notes.txt", "extracted_content": "INSIDE"}], "files": [{"file_name": "photo.png"}]},
            {"sender": "assistant", "created_at": t(1), "content": [{"type": "text", "text": format!("A{i} old")}]},
            {"sender": "human", "created_at": t(2), "content": [{"type": "text", "text": "<div>x</div>"}]},
            {"sender": "assistant", "created_at": t(3), "content": [{"type": "text", "text": "<div> ok"}]}]})
    }).collect();
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join("conversations.json");
    std::fs::write(&p, serde_json::to_vec(&all).unwrap()).unwrap();
    p
}

/// What the email of an export leads to since August 2026, made at that time.
fn parts_list(dir: &Path, at: u64) -> std::path::PathBuf {
    let part = |i: usize, kind: &str| serde_json::json!({"batch_index": i, "export_url": format!("https://claude.ai/export/00000000/download/{i}"), "category": kind, "part": 0, "filename": format!("{kind}-000.zip")});
    let p = dir.join("manifest-00000000-1.json");
    std::fs::write(&p, serde_json::to_vec(&serde_json::json!({"version": "1.0", "created_at": crate::store::stamp(at), "total_files": 2, "data_files": [part(0, "projects"), part(1, "conversations")]})).unwrap()).unwrap();
    p
}

/// Chats from claude.ai land in the list with all they said, and only once.
#[test]
fn brings_chats_over() {
    use crate::chat::Item;
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.until("没有登录", |s| s.app.connected());
    let zip = exported(&std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("export"), 1200);
    // The list from the email first: it opens the download, and only of the chats.
    let list = parts_list(zip.parent().unwrap(), crate::foot::now());
    s.app.got_import(crate::import::open(std::slice::from_ref(&list)));
    s.settle();
    assert!(s.says("这是下载清单，聊天记录还要下载") && !s.says("projects-000.zip"));
    s.opened.clear();
    s.press("下载聊天记录");
    s.settle();
    assert_eq!(s.opened, ["https://claude.ai/export/00000000/download/1"]);
    assert!(s.says("再下载一次") && s.app.imports.is_none());
    s.app.got_import(crate::import::open(&[parts_list(zip.parent().unwrap(), crate::foot::now() - 90_000)]));
    s.settle();
    assert!(s.says("这份下载清单已经过期") && s.says("重新导出") && !s.says("下载聊天记录"));
    s.app.got_import(crate::import::open(std::slice::from_ref(&zip)));
    s.settle();
    assert!(s.says(&tf!("全选（{} 段）", 1200)) && s.says("周末去海边的计划"));
    // One is left out.
    s.press("给妈妈写生日贺词");
    let t = Instant::now();
    s.press(&tf!("放进聊天列表（{}）", 1199));
    s.until("没有放进列表", |s| s.app.imports.is_none());
    println!("1199 chats {} ms", t.elapsed().as_millis());
    assert!(s.app.talk() && !s.app.sh.saved.web_view, "没有换到聊天页");
    // The newest is open, with everything that was said and nothing Claude alone needs to see.
    let said = |s: &mut Screen| s.app.chat().unwrap().items.iter().filter_map(|i| match i { Item::User(t, _) | Item::Reply(t) => Some(t.clone()), _ => None }).collect::<Vec<_>>();
    let all = said(&mut s);
    assert!(all.len() == 4 && all[0].starts_with("Q0 old") && all[0].contains("photo.png") && !all[0].contains("INSIDE") && !all[0].contains("notes.txt") && all[1] == "A0 old" && all[2] == "<div>x</div>", "{all:?}");
    assert!(s.says("学做红烧肉") && !s.says("给妈妈写生日贺词"));
    // Any other opens from the list, the time is when it was said.
    s.press_last("学做红烧肉");
    s.until("没有打开", |s| said(s)[0].starts_with("Q4 old"));
    let past = &s.app.past[&crate::store::talk_dir()];
    assert!(past.len() >= 1199 && past.iter().filter(|p| p.at.elapsed().unwrap() > Duration::from_secs(86_400)).count() >= 1198);
    // All 1200 rows, the last one too.
    s.app.more = Some(crate::store::talk_dir());
    let t = Instant::now();
    for _ in 0..20 { s.frame(vec![]); }
    println!("a frame with all of them {} ms", t.elapsed().as_millis() / 20);
    s.app.more = None;
    // Going on with it, then bringing in the same export again: it is not overwritten.
    s.say("hi");
    s.until("没有回答", |s| !s.app.chat().unwrap().busy);
    let n = said(&mut s).len();
    assert!(n > 5);
    s.app.got_import(crate::import::open(std::slice::from_ref(&zip)));
    s.settle();
    assert!(s.says(&tf!("全选（{} 段）", 1)) && s.says("已在列表里"));
    s.press(&tf!("放进聊天列表（{}）", 1));
    s.until("没有放进列表", |s| s.app.imports.is_none());
    assert!(said(&mut s)[0].starts_with("Q1 old"));
    // As an attachment only.
    s.app.got_import(crate::import::Got::Wrong("bad".into()));
    assert!(s.says("bad"));
    shell::App::on_exit(&mut s.app);
}

/// How long conversations stay: forever unless told otherwise, and nothing goes without a yes.
#[test]
fn keeps_as_long_as_told() {
    use crate::settings::Page;
    if out_dir().is_none() {
        return;
    }
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
    let set = home.join(".claude/settings.json");
    std::fs::write(&set, "{\n  \"zeta\": 1,\n  \"alpha\": 2\n}\n").unwrap();
    let days = |set: &Path| serde_json::from_slice::<Value>(&std::fs::read(set).unwrap()).unwrap()["cleanupPeriodDays"].as_u64();
    let dir = home.join(".claude/projects/-work-old");
    std::fs::create_dir_all(&dir).unwrap();
    let id = |n: u64| format!("aaaaaaaa-2222-4333-8444-{n:012}");
    let old = |n: u64, days: u64| {
        let p = dir.join(id(n) + ".jsonl");
        std::fs::write(&p, "{}\n").unwrap();
        std::fs::File::options().append(true).open(&p).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 86_400)).unwrap();
        p
    };
    let (_, far, pin) = (old(1, 50), old(2, 200), old(3, 200));
    let age = |p: &Path| p.metadata().unwrap().modified().unwrap().elapsed().unwrap_or_default().as_secs() / 86_400;
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.sh.saved.pinned = vec![id(3)];
    s.app.open_settings(Page::Data);
    s.settle();
    assert!(s.says("现在：一直留着，除非你自己删除") && s.says("也让它保留") && days(&set).is_none());
    // The "!" says where, with the real folders.
    let b = s.beside("永久保留", -28.0);
    s.click(b);
    s.settle();
    assert!(s.says("projects") && s.says("都在这台电脑上"));
    s.key(Key::Escape);
    s.settle();
    assert!(s.app.set.is_some() && !s.says("都在这台电脑上"));
    // Two are older than 90 days, one of them is pinned.
    s.press("按天数");
    s.press("应用");
    s.until("没有先问", |s| s.says(&tf!("只保留 {} 天？", 90)));
    assert!(s.says("现在有 1 个对话超过 90 天"));
    s.key(Key::Escape);
    s.settle();
    assert!(s.app.set.is_some() && days(&set).is_none() && s.app.keep.ask.is_none());
    s.press("应用");
    s.until("没有先问", |s| s.app.keep.ask.is_some());
    s.settle();
    s.press("确定，允许删除");
    s.until("没有保存", |s| s.says("已保存"));
    assert_eq!(std::fs::read_to_string(&set).unwrap(), "{\n  \"cleanupPeriodDays\": 90,\n  \"zeta\": 1,\n  \"alpha\": 2\n}\n");
    assert!(age(&pin) == 0 && age(&far) >= 199 && crate::keep::days() == 90);
    // With nothing that old there is no question.
    s.app.sh.saved.pinned.push(id(2));
    s.app.keep_said(crate::keep::Said::Going(120, 0));
    s.until("没有保存", |_| days(&set) == Some(120));
    s.until("没有显示", |s| s.says("现在：120 天没动过就删除"));
    // Back to forever, at once.
    s.press("永久保留");
    s.until("没有改回来", |_| days(&set) == Some(36_500));
    s.until("没有显示", |s| s.says("现在：一直留着，除非你自己删除"));
    assert!(!s.says("也让它保留"));
    // A file with a mistake in it stays as it is.
    std::fs::write(&set, "{ oops").unwrap();
    s.press("按天数");
    s.app.keep_said(crate::keep::Said::Going(90, 0));
    s.until("没有说明", |s| s.says("的格式有错"));
    assert_eq!(std::fs::read_to_string(&set).unwrap(), "{ oops");
    shell::App::on_exit(&mut s.app);
}

/// With the real Claude Code, long enough for it to clean up: the script outside looks which records are left.
#[test]
fn a_project_cannot_shorten_it() {
    if std::env::var("RUSEL_HOLD").is_err() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    let d = s.app.sh.saved.folders[0].clone();
    s.app.new_chat(d);
    s.say("Q1");
    s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
    for _ in 0..450 {
        s.frame(vec![]);
        std::thread::sleep(Duration::from_millis(100));
    }
    shell::App::on_exit(&mut s.app);
}

/// With the real Claude Code and a service that says what it was sent (as for `taking_back_really_forgets`).
#[test]
fn imported_chats_go_on() {
    use crate::chat::Item;
    if std::env::var("RUSEL_ECHO").is_err() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    let zip = exported(&std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("export"), 3);
    s.app.got_import(crate::import::open(std::slice::from_ref(&zip)));
    s.press(&tf!("放进聊天列表（{}）", 3));
    s.until("没有放进列表", |s| s.app.imports.is_none());
    s.say("Q9 new");
    s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
    let a = s.app.chat().unwrap().items.iter().rev().find_map(|i| match i { Item::Reply(t) => Some(t.clone()), _ => None }).unwrap_or_default();
    println!("{a}");
    assert!(a.starts_with("SAW Q0 old") && a.ends_with("Q9 new"));
    shell::App::on_exit(&mut s.app);
}

/// With the real Claude Code and a service that repeats the messages it was sent ($RUSEL_ECHO):
/// what was taken back is really gone, also after opening the conversation again.
#[test]
fn taking_back_really_forgets() {
    use crate::chat::Item;
    if std::env::var("RUSEL_ECHO").is_err() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    let d = s.app.sh.saved.folders[0].clone();
    s.app.new_chat(d.clone());
    s.app.chat().unwrap().mode = "acceptEdits".into();
    let talk = |s: &mut Screen, t: &str| {
        s.app.chat().unwrap().input.clear();
        s.say(t);
        s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
        let a = s.app.chat().unwrap().items.iter().rev().find_map(|i| match i { Item::Reply(t) => Some(t.clone()), _ => None }).unwrap_or_default();
        println!("{t} -> {a}");
        a
    };
    let file = d.join("a.txt");
    std::fs::write(&file, "old").unwrap();
    talk(&mut s, "Q1");
    assert_eq!(talk(&mut s, "Q2 write a.txt new"), "SAW Q1,Q2 write a.t");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
    // Only the conversation.
    foot(&mut s, 1, false);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
    assert_eq!(talk(&mut s, "Q3"), "SAW Q1,Q3");
    // With the files, twice in a row.
    talk(&mut s, "Q4 write a.txt newer");
    foot(&mut s, 1, true);
    s.until("文件没有还原", |s| s.says("已还原 1 个文件：a.txt"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
    foot(&mut s, 1, false);
    assert_eq!(talk(&mut s, "Q5"), "SAW Q1,Q5");
    // A branch, and taking back inside it, leave the first one alone.
    let first = s.app.chat().unwrap().session.clone().unwrap();
    foot(&mut s, 2, false);
    assert_eq!(talk(&mut s, "Q6"), "SAW Q1,Q5,Q6");
    foot(&mut s, 1, false);
    assert_eq!(talk(&mut s, "Q7"), "SAW Q1,Q5,Q7");
    let second = s.app.chat().unwrap().session.clone().unwrap();
    assert_ne!(first, second);
    shell::App::on_exit(&mut s.app);
    std::thread::sleep(Duration::from_secs(1));
    let said = |id: &str| crate::store::read_session(&d, id).into_iter().filter_map(|r| match r {
        crate::store::Row::User(t, _) => Some(t), crate::store::Row::End(_, u, at) => Some(format!("{} {}", u.all(), at > 0)), _ => None }).collect::<Vec<_>>().join(" ");
    println!("{} | {}", said(&first), said(&second));
    assert_eq!(said(&first), "Q1 4214 true Q5 2107 true");
    assert_eq!(said(&second), "Q1 4214 true Q5 2107 true Q7 2107 true");
}

/// A second account, as if it had been added on the settings page.
fn two_accounts(s: &mut Screen) {
    s.app.sh.saved.main_email = "me@example.com".into();
    let h = crate::accounts::prepare("two").unwrap();
    std::fs::write(h.join("signed-in"), "work@example.com").unwrap();
    s.app.sh.saved.accounts = vec![crate::accounts::Account { id: "two".into(), email: "work@example.com".into() }];
}

/// Adding a second account, changing over in the middle of a conversation, a folder with its own, and removing it.
#[test]
fn accounts_work() {
    use crate::chat::Item;
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    let dir = s.app.sh.saved.folders[0].clone();
    s.app.new_chat(dir.clone());
    let who = |s: &mut Screen| {
        s.say("account");
        s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
        s.app.chat().unwrap().items.iter().rev().find_map(|i| match i { Item::Reply(t) => Some(t.clone()), _ => None }).unwrap()
    };
    assert_eq!(who(&mut s), "account=main");
    let session = s.app.chat().unwrap().session.clone();
    s.app.open_settings(crate::settings::Page::Account);
    s.until("没有读到额度", |s| s.says("5 小时额度剩 66%，本周剩 39%"));
    // The heading starts the same way; its button has just this text.
    s.press_all("添加");
    s.until("没有打开登录", |s| s.app.accounts.adding.is_some());
    s.until("没有加上账号", |s| s.says("已添加 work@example.com"));
    s.until("没有读到新账号的额度", |s| s.says("5 小时额度剩 92%，本周剩 85%"));
    let id = s.app.sh.saved.accounts[0].id.clone();
    let home = crate::accounts::home(&id);
    assert!(home.join("projects").is_dir() && s.app.sh.saved.account.is_empty());
    // Once more the same one: it is not added twice.
    s.press_all("添加");
    s.until("没有说已经在列表里", |s| s.says("work@example.com 已经在列表里了"));
    assert_eq!(s.app.sh.saved.accounts.len(), 1);
    s.press_all("使用");
    s.until("没有换账号", |s| s.app.login == crate::engine::Login::LoggedIn("work@example.com".into()));
    s.app.set = None;
    // The same conversation goes on with the other account.
    assert_eq!(who(&mut s), "account=work@example.com");
    assert_eq!(s.app.chat().unwrap().session, session);
    // This folder stays with the first one.
    s.app.sh.saved.folder_account.insert(dir.clone(), String::new());
    s.app.chat().unwrap().renew();
    assert_eq!(who(&mut s), "account=main");
    let out = s.settle();
    assert!(texts(&out.shapes).iter().any(|t| t.text.ends_with("·  me@example.com")), "标题旁边没有写账号：{:?}", texts(&out.shapes).iter().filter(|t| t.ink.top() < 40.0).map(|t| t.text.clone()).collect::<Vec<_>>());
    s.app.sh.saved.folder_account.clear();
    // Signing out of it removes it and brings the main one back; what is shared stays.
    let kept = crate::store::history_dir(&dir).unwrap();
    assert!(kept.is_dir());
    s.app.open_settings(crate::settings::Page::Account);
    let a = s.app.sh.saved.accounts[0].clone();
    s.app.accounts.drop = Some(a);
    s.settle();
    s.press_last("移除");
    s.until("没有换回来", |s| s.app.login == crate::engine::Login::LoggedIn("me@example.com".into()));
    s.until("文件夹没有删掉", |_| !home.exists());
    assert!(kept.is_dir() && s.app.sh.saved.accounts.is_empty());
    shell::App::on_exit(&mut s.app);
}

fn talks(s: &mut Screen) {
    let d = crate::store::talk_dir();
    let h = crate::store::history_dir(&d).unwrap();
    std::fs::create_dir_all(&h).unwrap();
    let names = [by("周末去哪里", "A plan for the weekend"), by("一个特别长的标题用来看文字会不会挤到右边的菜单按钮和时间", "A very long title that may run into the menu button and the time on the right"), by("给妈妈的生日贺词", "Birthday words for mum"), by("/weekly-report 这周做了导入", "/weekly-report the import is done")];
    for (i, n) in names.iter().enumerate() {
        let said = match n.split_once(' ').filter(|_| n.starts_with('/')) {
            Some((k, v)) => format!("<command-message>{0}</command-message>\n<command-name>{k}</command-name>\n<command-args>{v}</command-args>", &k[1..]),
            None => n.to_string(),
        };
        let row = serde_json::json!({"type": "user", "message": {"role": "user", "content": said}});
        std::fs::write(h.join(format!("aaaaaaaa-bbbb-4ccc-8ddd-10000000000{i}.jsonl")), format!("{row}\n")).unwrap();
    }
    s.app.load_past(d.clone());
    s.until("聊天没有列出来", |s| s.app.past.get(&d).is_some_and(|v| v.len() >= names.len()));
}

/// The tray, notifications that can be answered, and closing the window.
#[test]
#[cfg(not(windows))] // where the tray only notes what it is told
fn works_out_of_sight() {
    use crate::tray::{hit, Dot, Hit, Note, LAST, NOTES};
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.sh.saved.stay = None;
    s.app.sh.saved.quiet = false;
    s.app.show(true, false);
    let dir = s.app.chat().unwrap().dir.clone();
    let no = s.app.chat().unwrap().no;
    let notes = || NOTES.with_borrow_mut(std::mem::take);
    let dot = || LAST.with_borrow(|s| s.dot);
    s.settle();
    notes();
    // Nothing is said while the user looks.
    s.say("turn");
    s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
    s.settle();
    assert_eq!((notes(), dot()), (vec![], Dot::None));
    // Looking elsewhere: working, then waiting, with the answer in the notification.
    let made = dir.join("made-by-check.txt");
    let _ = std::fs::remove_file(&made);
    // The question can come at once, so the look goes with the key.
    s.app.chat().unwrap().focus = true;
    s.settle();
    let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    s.frame(vec![Event::Text("ask".into())]);
    s.frame(vec![enter]);
    s.away = true;
    s.settle();
    s.until("没有等到权限确认", |s| !s.app.chat().unwrap().asks.is_empty());
    s.settle();
    let n = notes();
    assert!(n.len() == 1 && n[0].talk == no && n[0].ask.is_some() && n[0].title.contains("made-by-check.txt"), "{n:?}");
    assert_eq!(dot(), Dot::Waiting);
    hit(Hit::Answer(no, "stale".into(), true));
    s.settle();
    assert!(!made.exists() && s.app.chat().unwrap().asks.len() == 1, "旧的回答也算数了");
    hit(Hit::Answer(no, n[0].ask.clone().unwrap(), true));
    s.settle();
    s.until("在通知里允许后没有写文件", |s| !s.app.chat().unwrap().busy);
    s.settle();
    assert_eq!(std::fs::read_to_string(&made).unwrap(), "hello\n");
    let _ = std::fs::remove_file(&made);
    let n = notes();
    assert!(n.len() == 1 && n[0].ask.is_none() && n[0].title.starts_with("做完了："), "{n:?}");
    assert_eq!(dot(), Dot::Done);
    s.say("ask");
    s.until("没有等到权限确认", |s| !s.app.chat().unwrap().asks.is_empty());
    s.settle();
    let id = notes()[0].ask.clone().unwrap();
    hit(Hit::Answer(no, id, false));
    s.settle();
    s.until("在通知里拒绝后没有结束", |s| !s.app.chat().unwrap().busy);
    assert!(!made.exists(), "拒绝了还是写了文件");
    // Off means off.
    s.settle();
    notes();
    s.app.sh.saved.quiet = true;
    s.say("turn");
    s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
    s.settle();
    assert_eq!(notes(), Vec::<Note>::new());
    s.app.sh.saved.quiet = false;
    // From the menu to another conversation and back through a notification.
    s.app.away.at = None;
    s.until("托盘菜单里没有对话", |_| LAST.with_borrow(|s| !s.talks.is_empty()));
    hit(Hit::New);
    s.settle();
    assert!(s.app.now != Some(no) && s.app.chat().unwrap().items.is_empty());
    hit(Hit::Open(no));
    s.settle();
    assert_eq!(s.app.now, Some(no));
    let first = LAST.with_borrow(|s| s.talks[0].clone());
    hit(Hit::Talk(0));
    s.settle();
    assert!(first.starts_with(&s.app.chat().unwrap().title.chars().take(6).collect::<String>()), "{first}");
    s.away = false;
    s.settle();
    assert_eq!(dot(), Dot::None);
    // The cross asks once and remembers.
    assert!(shell::App::stay(&mut s.app) == shell::Stay::Asking);
    s.until("没有问要不要留在托盘", |s| s.says("Rusel 要留在托盘吗"));
    s.press_all("留在托盘");
    s.settle();
    assert!(!s.app.away.ask && s.app.sh.saved.stay == Some(true) && shell::App::stay(&mut s.app) == shell::Stay::Hidden);
    s.app.sh.saved.stay = Some(false);
    assert!(shell::App::stay(&mut s.app) == shell::Stay::No);
    shell::App::on_exit(&mut s.app);
}

/// Another program's settings for Claude Desktop, as `with` adds to them.
/// What three models were used for.
fn used(project: &std::path::Path) -> Vec<crate::ledger::Model> {
    use crate::ledger::{Call, Model, Talk};
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let talk = |n: u64, dir: &std::path::Path, title: &str, line: Option<&str>, asked: Option<&str>| {
        let calls: Vec<_> = (0..12).map(|i| Call { at: now - n * 5000 - i * 47, get: [1_240 + i * 31, 48_200 - i * 1_900, 2_310], put: 820 + i * 13, line: line.map(Into::into), asked: asked.filter(|_| i < 2).map(Into::into) }).collect();
        Talk { id: format!("00000000-0000-4000-8000-{n:012}"), dir: dir.into(), title: title.into(), at: calls[0].at, sum: [(402_000 / n, 12_700 / n, 34 / n as usize + 1); 3], calls }
    };
    let (free, chat) = (crate::store::free_dir(), crate::store::talk_dir());
    let relay = by("公司网关", "Company gateway");
    vec![
        Model { name: "claude-opus-5-6".into(), sum: [(1_204_000, 38_200); 3], talks: vec![talk(1, project, by("整理导入流程", "Tidy up the import flow"), Some(relay), None), talk(2, &free, by("做一个记账小工具", "A small budget tool"), Some(relay), None), talk(3, &chat, by("周末去哪里", "A plan for the weekend"), Some(""), None), talk(4, project, by("一个特别特别长的对话标题，用来看文字会不会挤到右边的用量和时间上面去", "A conversation with a very, very long title that may run into the numbers at the right"), None, None)] },
        Model { name: "deepseek-v4-flash".into(), sum: [(310_500, 9_400); 3], talks: vec![talk(2, project, by("修复登录超时", "Fix the login timeout"), Some(relay), Some("claude-opus-5-6"))] },
        Model { name: "a-provider/a-model-with-a-rather-long-name-instruct-preview".into(), sum: [(52_000, 900); 3], talks: vec![] },
    ]
}

fn desktop_config(url: &str, with: serde_json::Value) -> std::path::PathBuf {
    let d = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join(".config"), Into::into);
    let lib = d.join("Claude-3p/configLibrary");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::create_dir_all(d.join("Claude")).unwrap();
    let mut v = serde_json::json!({"disableDeploymentModeChooser": true, "inferenceProvider": "gateway", "inferenceGatewayBaseUrl": url, "inferenceGatewayApiKey": "sk-desktop-1", "inferenceGatewayAuthScheme": "bearer"});
    v.as_object_mut().unwrap().extend(with.as_object().unwrap().clone());
    std::fs::write(lib.join("0001.json"), v.to_string()).unwrap();
    std::fs::write(lib.join("_meta.json"), r#"{"appliedId":"0001","entries":[{"id":"0001","name":"CC Switch"}]}"#).unwrap();
    std::fs::write(d.join("Claude/claude_desktop_config.json"), r#"{"preferences":{},"mcpServers":{"files":{"command":"npx","args":["-y","server-files"]},"browser":{"command":"npx"}}}"#).unwrap();
    d
}

/// What others set up for Claude Desktop, and a relay's link.
#[test]
fn others_can_connect() {
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    let last = |s: &mut Screen, t: &str| {
        s.say(t);
        s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
        s.settle();
        s.app.chat().unwrap().items.iter().rev().find_map(|i| match i { crate::chat::Item::Reply(t) => Some(t.clone()), _ => None }).unwrap_or_default()
    };
    // Written while Rusel is open.
    let two = serde_json::json!({"inferenceModels": [{"name": "claude-opus-5", "labelOverride": "DeepSeek V4 Pro", "supports1m": true}, {"name": "claude-sonnet-5", "labelOverride": "Kimi K3"}], "inferenceCustomHeaders": {"X-Team": "a", "X-Org": "b"}});
    let d = desktop_config("http://127.0.0.1:9/claude-desktop", two.clone());
    s.until("没有发现 Claude Desktop 的设置", |s| s.says("也用 Claude Desktop 的模型服务吗"));
    assert!(s.says("DeepSeek V4 Pro、Kimi K3") && s.app.sh.saved.line.is_empty());
    s.press_all("使用");
    s.settle();
    assert_eq!(s.app.sh.saved.line, crate::desktop::ID);
    assert_eq!(last(&mut s, "who"), "style=None BASE_URL=http://127.0.0.1:9/claude-desktop AUTH_TOKEN=sk-desktop-1 API_KEY=None");
    assert!(last(&mut s, "tools").starts_with("mcp=None model=claude-opus-5 headers=X-Org: b"), "{}", last(&mut s, "tools"));
    // Its models under their real names, and the one picked is the one asked for.
    let names: Vec<_> = s.app.sh.models().iter().map(|m| m.name.clone()).collect();
    assert_eq!((names, s.app.sh.model_name("")), (vec!["DeepSeek V4 Pro".to_string(), "Kimi K3".into()], "DeepSeek V4 Pro".to_string()));
    let (chats, sh) = (&mut s.app.chats, &mut s.app.sh);
    chats.iter_mut().find(|c| Some(c.no) == s.app.now).unwrap().set_model(sh, "claude-sonnet-5");
    assert!(last(&mut s, "tools").contains("model=claude-sonnet-5") && s.app.sh.model_name("claude-sonnet-5") == "Kimi K3");
    // Changed over there: goes along without asking.
    desktop_config("http://127.0.0.1:9/other", serde_json::json!({}));
    s.until("没有跟着换", |s| s.app.sh.saved.lines.iter().any(|l| l.url.ends_with("/other")));
    assert!(!s.app.desktop.ask && last(&mut s, "who").contains("BASE_URL=http://127.0.0.1:9/other"));
    // Its tools only when wanted.
    s.app.open_settings(crate::settings::Page::Skills);
    s.until("没有列出工具", |s| s.says("browser、files"));
    s.app.sh.saved.desktop_tools = true;
    s.app.reload_engines();
    s.app.set = None;
    assert!(last(&mut s, "tools").starts_with(&format!("mcp={}", d.join("Claude/claude_desktop_config.json").display())));
    s.app.sh.saved.desktop_tools = false;
    // Gone over there: back to the official service.
    std::fs::write(d.join("Claude-3p/configLibrary/_meta.json"), "{}").unwrap();
    s.until("没有换回官方", |s| s.app.sh.saved.line.is_empty());
    assert!(!s.app.sh.saved.lines.iter().any(|l| l.id == crate::desktop::ID) && !s.app.sh.keys.contains_key(crate::desktop::ID));
    desktop_config("http://127.0.0.1:9/third", two);
    s.until("没有问", |s| s.app.desktop.ask);
    s.settle();
    s.press_all("不用");
    s.settle();
    s.app.desktop.at = None;
    s.settle();
    assert!(!s.app.desktop.ask && s.app.sh.saved.line.is_empty());

    // A link: nothing is added before the click, and the same one again changes that line.
    let n = s.app.sh.saved.lines.len();
    let link = |k: &str| format!("ccswitch://v1/import?resource=provider&app=claude&name=Relay&endpoint=http%3A%2F%2F127.0.0.1%3A9&apiKey={k}&model=claude-opus-5-6");
    crate::tray::hit(crate::tray::Hit::Link(link("sk-relay-0123456789")));
    s.until("没有问要不要添加", |s| s.says("添加这条线路"));
    assert!(s.says("sk-re••••••6789") && !s.says("sk-relay-0123456789") && s.app.sh.saved.lines.len() == n);
    s.press_all("只添加");
    s.settle();
    let l = s.app.sh.saved.lines.last().unwrap().clone();
    assert!(s.app.sh.saved.lines.len() == n + 1 && l.name == "Relay" && l.main() == "claude-opus-5-6" && s.app.sh.saved.line.is_empty());
    s.app.open_link(&link("sk-relay-second-key"));
    s.settle();
    assert!(s.says("更新这条线路"));
    s.press_all("添加并使用");
    s.settle();
    assert!(s.app.sh.saved.lines.len() == n + 1 && s.app.sh.saved.line == l.id && s.app.sh.keys[&l.id] == "sk-relay-second-key");
    s.app.open_link("hello");
    s.settle();
    assert!(s.says("没有导入"));
    s.press_all("知道了");
    s.settle();
    assert!(s.app.lines.link.is_none());
    let state = std::fs::read_to_string(crate::store::state_file().unwrap()).unwrap();
    assert!(!state.contains("sk-relay") && !state.contains("sk-desktop"), "密钥写进了设置文件");
    shell::App::on_exit(&mut s.app);
}

/// With the real Claude Code ($RUSEL_CLAUDE) and a stand-in for the service at $RUSEL_DESKTOP_URL, which notes what it is asked.
#[test]
fn claude_desktops_settings_really_answer() {
    let (Ok(url), Ok(tools)) = (std::env::var("RUSEL_DESKTOP_URL"), std::env::var("RUSEL_DESKTOP_TOOLS")) else { return };
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.app.sh.saved.lines.clear();
    let d = desktop_config(&url, serde_json::json!({"inferenceModels": [{"name": "claude-opus-5", "labelOverride": "DeepSeek V4 Pro", "supports1m": true}], "inferenceCustomHeaders": {"X-Team": "a"}}));
    std::fs::copy(tools, d.join("Claude/claude_desktop_config.json")).unwrap();
    s.app.sh.saved.desktop_tools = true;
    s.until("没有发现 Claude Desktop 的设置", |s| s.says("也用 Claude Desktop 的模型服务吗"));
    s.press_all("使用");
    s.until("测试没有结束", |s| s.app.lines.testing.is_empty() && s.app.sh.saved.lines[0].ok.is_some());
    assert_eq!(s.app.sh.saved.lines[0].ok, Some(true), "{:#?}", s.app.sh.saved.lines[0]);
    let dir = s.app.sh.saved.folders[0].clone();
    s.app.new_chat(dir);
    s.say("Q1");
    s.until("没有回答", |s| !s.app.chat().unwrap().busy);
    assert!(s.app.chat().unwrap().items.iter().any(|i| matches!(i, crate::chat::Item::Reply(t) if t == "ok")));
    shell::App::on_exit(&mut s.app);
}

/// A conversation's menu, putting the list away, and skills from the message box and their page.
#[test]
fn lists_and_skills_work() {
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(false, false);
    talks(&mut s);
    let d = crate::store::talk_dir();
    let id = |i: usize| format!("aaaaaaaa-bbbb-4ccc-8ddd-10000000000{i}");
    assert!(s.says("/weekly-report 这周做了导入"), "用技能开头的聊天没有列出来");
    let saved = |s: &Screen| (s.app.sh.saved.pinned.clone(), s.app.sh.saved.unread.clone(), s.app.sh.saved.archived.clone());

    s.dots("周末去哪里");
    s.press_all("置顶");
    assert!(saved(&s).0 == [id(0)] && s.says("已置顶") && s.says("最近"));
    // By key, with the message box in focus: the letter must not land there.
    s.app.chat().unwrap().focus = true;
    s.settle();
    s.dots("给妈妈的生日贺词");
    s.frame(vec![Event::Key { key: Key::P, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }, Event::Text("p".into())]);
    assert!(saved(&s).0 == [id(2), id(0)] && s.app.chat().unwrap().input.is_empty());
    s.settle();
    s.dots("周末去哪里");
    s.press_all("上移");
    assert_eq!(saved(&s).0, [id(0), id(2)]);
    s.dots("周末去哪里");
    s.press_all("标记为未读");
    assert!(saved(&s).1.contains(&id(0)));
    s.press("周末去哪里");
    assert!(saved(&s).1.is_empty() && s.app.chat().unwrap().session == Some(id(0)));
    s.dots("给妈妈的生日贺词");
    s.press_all("归档");
    assert!(saved(&s).2.contains(&id(2)) && saved(&s).0 == [id(0)] && !s.says("给妈妈的生日贺词"));
    s.press("已归档 1 个");
    s.dots("给妈妈的生日贺词");
    s.press_all("取消归档");
    assert!(saved(&s).2.is_empty());
    s.dots("给妈妈的生日贺词");
    s.press_all("重命名");
    s.settle();
    s.frame(vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL | Modifiers::COMMAND }]);
    s.frame(vec![Event::Text("贺词".into())]);
    s.key(Key::Enter);
    assert_eq!(s.app.sh.saved.titles.get(&id(2)).map(String::as_str), Some("贺词"));
    // Deleting asks first, and only then the file goes.
    let file = |i: usize| crate::store::history_dir(&d).unwrap().join(id(i) + ".jsonl");
    s.dots("周末去哪里");
    s.press_all("删除");
    s.until("没有先问", |s| s.says("删除这个对话？"));
    s.press("取消");
    s.settle();
    assert!(s.app.remove.is_none() && file(0).is_file());
    s.dots("周末去哪里");
    s.press_all("删除");
    s.settle();
    s.press_all("删除");
    s.settle();
    assert!(!file(0).exists() && file(2).is_file() && saved(&s).0.is_empty() && !s.says("周末去哪里"));

    let both = Modifiers::CTRL | Modifiers::SHIFT;
    s.frame(vec![Event::Key { key: Key::B, physical_key: None, pressed: true, repeat: false, modifiers: both }]);
    s.settle();
    assert!(s.app.sh.saved.side_hidden && s.app.panel.is_none() && !s.says("搜索对话"));
    s.frame(vec![Event::Key { key: Key::B, physical_key: None, pressed: true, repeat: false, modifiers: both }]);
    assert!(s.says("搜索对话"));

    // Skills come first, and Claude Code's own commands stay out of a chat.
    s.app.new_chat(d.clone());
    s.app.chat().unwrap().focus = true;
    s.settle();
    s.frame(vec![Event::Text("/".into())]);
    s.until("聊天里没有技能", |s| s.says("/weekly-report"));
    s.settle();
    assert!(s.says("/compact") && !s.says("/review") && s.says("/frontend-design:frontend-design"));
    s.frame(vec![Event::Text("front".into())]);
    s.settle();
    s.key(Key::Tab);
    assert_eq!(s.app.chat().unwrap().input, "/frontend-design:frontend-design ");
    s.app.chat().unwrap().input = "/".into();
    s.settle();
    s.press("添加或管理技能和插件");
    s.until("插件目录没有读完", |s| s.app.skills.mine.is_some() && s.app.skills.offers.is_some());
    assert!(s.says("/weekly-report") && s.says("notes") && s.says("frontend-design"));
    let on = |s: &Screen| s.app.skills.mine.as_ref().unwrap().plugins.iter().map(|p| (p.id.clone(), p.on)).collect::<Vec<_>>();
    s.press_all("停用");
    s.until("没有停用", |s| s.app.skills.mine.as_ref().is_some_and(|m| m.plugins.iter().any(|p| !p.on)));
    assert!(s.says("已停用“notes”"));
    for (name, works) in [("broken", false), ("frontend-design", true)] {
        let o = s.app.skills.offers.as_ref().unwrap().as_ref().unwrap().iter().find(|o| o.id == format!("{name}@shop")).unwrap().clone();
        s.app.look_at_offer(&o);
        s.until("没有先说明来源", |s| s.says("github.com/example/") && (s.says("文件总数") || s.says("没有成功") || s.says("Failed to clone")));
        assert_eq!(s.says("文件总数"), works);
        s.press_last(if works { "安装" } else { "关闭" });
        s.until("没有结果", |s| s.app.skills.pick.is_none() && (!works || s.says("已安装“")));
    }
    s.until("列表没有更新", |s| on(s).iter().any(|p| p.0 == "frontend-design@shop"));
    let zip = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("tidy.md");
    std::fs::write(&zip, "---\nname: tidy-notes\ndescription: x\n---\nHi").unwrap();
    s.app.import_skill(&zip);
    s.until("没有先看内容", |s| s.says("tidy.md") && s.says("文件总数"));
    assert!(!s.says("/tidy-notes"));
    s.press_last("安装");
    s.until("没有导入", |s| s.says("/tidy-notes"));
}

/// The menus under the message box and the windows behind them, and a new version.
fn places(see: &mut dyn FnMut(&mut Screen, &str, bool), s: &mut Screen) {
    use crate::place::{Far, Machine, View};
    use crate::spots::{Dialog, Reach};
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
    let project = s.app.sh.saved.folders[0].clone();
    let folders = s.app.sh.saved.folders.clone();
    let box1 = crate::place::machine("dev@build.example.com").unwrap();
    let box2 = crate::place::machine("ssh -p 2222 somebody@a-server-with-a-very-long-name.europe.example.net").unwrap();
    s.app.sh.saved.machines = vec![box1.clone(), box2.clone()];
    crate::place::know(&s.app.sh.saved.machines);
    for (m, d) in [(&box1, "/srv/shop-frontend"), (&box2, "/home/somebody/work/a-project-with-quite-a-long-name-too"), (&Machine { name: "Ubuntu".into(), wsl: true, args: vec![] }, "/home/dev/tide-clock")] {
        s.app.sh.saved.folders.push(Far::path(m, d));
    }
    s.app.sh.saved.folders.extend(["website", "design-system", "weather-map"].map(|n| home.join(n)));
    *s.app.sh.around.lock().unwrap() = crate::spots::Around { systems: Some(vec!["Ubuntu".into(), "Debian".into()]), repos: vec![(project.clone(), "example/tide-clock".into()), (home.join("website"), "example/website".into())], asking: true };
    s.app.new_chat(project.clone());
    let under = |s: &mut Screen, on: &str| {
        let out = s.settle();
        let t = texts(&out.shapes).into_iter().filter(|t| t.text == tr(on)).max_by(|a, b| a.ink.top().total_cmp(&b.ink.top())).unwrap_or_else(|| panic!("没有“{on}”"));
        s.click(t.ink.center());
        s.settle();
    };
    under(s, "project");
    see(s, "place-folders", true);
    s.press_all("仓库");
    see(s, "place-repos", true);
    s.press_all("环境");
    see(s, "place-environments", true);
    s.key(Key::Escape);
    s.settle();
    s.app.new_chat(crate::store::free_dir());
    see(s, "no-folder", false);
    under(s, "不用文件夹");
    see(s, "no-folder-menu", true);
    s.key(Key::Escape);
    s.app.new_chat(project.clone());
    s.settle();
    under(s, "本地");
    see(s, "place-where", true);
    s.press_all("其他机器");
    see(s, "place-machines", true);
    s.key(Key::Escape);
    s.settle();
    s.app.chat().unwrap().cloud = true;
    see(s, "place-cloud", false);
    s.app.chat().unwrap().cloud = false;
    s.app.new_chat(Far::path(&box2, "/home/somebody/work/a-project-with-quite-a-long-name-too"));
    see(s, "place-far", false);
    s.app.new_chat(project);
    s.app.spot = Some(Dialog::Fresh { name: "tide-clock".into(), into: home.clone(), bad: tr("这个文件夹已经有了，换个名称。").into() });
    see(s, "spot-fresh", true);
    s.app.spot = Some(Dialog::Clone { from: String::new(), into: home.clone(), bad: String::new(), run: None });
    see(s, "spot-clone", true);
    s.app.spot = Some(Dialog::Reach(Reach::default()));
    see(s, "spot-ssh", true);
    s.app.spot = Some(Dialog::Reach(Reach { typed: "dev@build.example.com".into(), bad: crate::place::why("Permission denied"), ..Default::default() }));
    see(s, "spot-refused", true);
    s.app.spot = Some(Dialog::Reach(Reach { machine: Some(box1.clone()), key: Some("ED25519 SHA256:Zk3h0exampleexampleexampleexampleexample0000".into()), ..Default::default() }));
    see(s, "spot-key", true);
    let view = View { dir: "/srv".into(), subs: ["shop-backend", "shop-frontend", "shared-components", "tools", "docs", "infrastructure", "old"].map(String::from).into(), version: Some("2.1.355".into()), ..Default::default() };
    s.app.spot = Some(Dialog::Reach(Reach { machine: Some(box1), view: Some(view.clone()), ..Default::default() }));
    see(s, "spot-folder", true);
    s.app.spot = Some(Dialog::Reach(Reach { machine: Some(box2), view: Some(View { version: None, ..view }), bad: crate::place::why("x: Connection timed out"), ..Default::default() }));
    see(s, "spot-no-claude", true);
    s.app.spot = None;
    s.app.sh.saved.folders = folders;
    s.app.sh.saved.machines.clear();
    *s.app.update.phase.lock().unwrap() = crate::update::Phase::Ready("0.12.0".into(), home);
    see(s, "update-ready", false);
    *s.app.update.phase.lock().unwrap() = crate::update::Phase::ByHand("0.12.0".into());
    see(s, "update-by-hand", false);
    *s.app.update.phase.lock().unwrap() = Default::default();
    s.app.news = crate::update::news("0.11.5");
    see(s, "news", true);
    s.app.setup.open = true;
    s.app.news.clear();
    see(s, "setup", true);
    crate::setup::pretend(Some("0.11.1"));
    see(s, "setup-older", true);
    crate::setup::pretend(None);
    s.app.setup.open = false;
    let whole = std::mem::replace(&mut s.size, egui::vec2(480.0, 320.0));
    s.leave = Some(crate::setup::Leave::new(&s.ctx, s.app.sh.saved.dark == Some(true), std::env::temp_dir()));
    see(s, "leave", false);
    s.size = whole;
    s.leave = None;
    s.app.news.clear();
}

/// Installed from its question, seen in Settings, switched on for the computer's start and removed.
#[test]
fn installs_and_leaves() {
    let Some(apps) = std::env::var_os("RUSEL_APPS").map(std::path::PathBuf::from) else { return };
    let mut s = Screen::new([1160.0, 900.0], 1.0, true);
    s.until("没有登录", |s| s.app.connected());
    s.app.setup.open = true;
    s.settle();
    s.press("安装");
    s.settle();
    let new = apps.join("Rusel").join(crate::update::EXE);
    assert!(new.is_file() && s.app.setup.go.take() == Some(new.clone()) && s.app.sh.saved.asked_setup);
    assert!(apps.join("menu/Rusel test.lnk").is_file() && apps.join("desktop/Rusel test.lnk").is_file());
    // The unpacked one still runs, so it is not called installed; the new one is.
    assert!(crate::setup::installed().is_none());
    std::env::set_var("RUSEL_SELF", &new);
    s.app.open_settings(crate::settings::Page::About);
    s.settle();
    assert!(s.says("已经安装") && s.says("卸载…"));
    s.app.open_settings(crate::settings::Page::General);
    s.settle();
    use crate::setup::{start, Start};
    s.press_all("最小化");
    assert_eq!(start(), Some(Start::Small));
    s.press("打开窗口");
    assert_eq!(start(), Some(Start::Open));
    // The icon on the desktop goes and comes back, and opens the installed program.
    s.size.y = 1040.0;
    let icon = apps.join("desktop/Rusel test.lnk");
    let b = s.beside("放在桌面", -28.0);
    s.click(b);
    assert!(s.says("改过名字的图标"));
    s.key(Key::Escape);
    s.press_all("不放");
    assert!(!icon.exists());
    s.press_all("放在桌面");
    assert_eq!(std::fs::read_to_string(&icon).unwrap(), new.display().to_string());
    // One that can't be made says why: here a file lies where the desktop should be.
    s.press_all("不放");
    let desk = icon.parent().unwrap().to_path_buf();
    std::fs::remove_dir(&desk).unwrap();
    std::fs::write(&desk, "").unwrap();
    s.press_all("放在桌面");
    s.settle();
    assert!(s.says("桌面图标没有改成："));
    std::fs::remove_file(&desk).unwrap();
    s.press_all("放在桌面");
    s.settle();
    assert!(icon.is_file() && !s.says("桌面图标没有改成："));
    s.press("立即");
    assert_eq!(s.app.sh.saved.web_keep, Some(0));
    // Something of the user's lies next to the program and in the folder of its chats.
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
    let (note, own) = (new.with_file_name("note.txt"), crate::store::talk_dir().join("own.txt"));
    std::fs::write(&note, "mine").unwrap();
    std::fs::write(&own, "mine").unwrap();
    let code = crate::store::history_dir(&s.app.sh.saved.folders[0]).unwrap();
    assert!(home.join(".rusel/state.json").is_file() && code.is_dir());
    s.leave = Some(crate::setup::Leave::new(&s.ctx, true, new.parent().unwrap().into()));
    s.settle();
    s.press("同时删除设置、聊天记录和保存的密钥");
    s.press_all("卸载");
    s.settle();
    assert!(s.says("已经卸载") && s.says("程序和它的数据都删掉了。"));
    assert!(!new.exists() && note.is_file() && own.is_file() && start().is_none());
    assert!(!apps.join("menu/Rusel test.lnk").exists() && !apps.join("desktop/Rusel test.lnk").exists());
    assert!(!home.join(".rusel/state.json").exists() && code.is_dir(), "代码对话要留着");
}

/// The list under "/" stays where it was scrolled to, and the two menus under the box do what they say.
#[test]
fn places_and_updates_work() {
    if out_dir().is_none() {
        return;
    }
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.app.sh.slash = (0..40).map(|i| crate::engine::Slash { name: format!("skill-{i:02}"), about: "x".into(), hint: String::new(), builtin: false }).collect();
    s.app.chat().unwrap().focus = true;
    s.settle();
    s.frame(vec![Event::Text("/".into())]);
    s.settle();
    assert!(s.says("/skill-00") && !s.says("/skill-12"));
    let out = s.settle();
    let at = texts(&out.shapes).into_iter().find(|t| t.text == "/skill-02").unwrap().ink.center();
    s.frame(vec![Event::PointerMoved(at)]);
    for _ in 0..12 {
        s.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -60.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }]);
    }
    let seen = |s: &mut Screen| { let out = s.settle(); texts(&out.shapes).into_iter().filter(|t| t.text.starts_with("/skill")).map(|t| t.text).collect::<Vec<_>>() };
    let far = seen(&mut s);
    for _ in 0..60 { s.frame(vec![]); }
    assert!(!far.contains(&"/skill-00".to_string()) && seen(&mut s) == far, "列表弹回去了：{far:?}");
    // By key the marked row comes into view, wherever the list was.
    s.key(Key::ArrowDown);
    for _ in 0..30 { s.frame(vec![]); }
    assert!(s.says("/skill-01"));
    s.key(Key::Enter);
    assert_eq!(s.app.chat().unwrap().input, "/skill-01 ");
    s.app.chat().unwrap().input.clear();
    s.app.sh.slash.clear();
    s.frame(vec![Event::PointerGone]);

    // From scratch: a new folder, and what was typed comes along.
    let project = s.app.chat().unwrap().dir.clone();
    s.app.sh.saved.projects = Some(home.clone());
    s.app.chat().unwrap().input = "先写个说明".into();
    // The lowest text with these words is the one under the box.
    let menu = |s: &mut Screen, on: &str| {
        let out = s.settle();
        let t = texts(&out.shapes).into_iter().filter(|t| t.text == on).max_by(|a, b| a.ink.top().total_cmp(&b.ink.top())).unwrap();
        s.click(t.ink.center());
        s.settle();
    };
    menu(&mut s, "project");
    s.until("没有文件夹菜单", |s| s.says("最近使用"));
    s.press_all("从头开始");
    s.until("没有问名称", |s| s.says("新建一个空文件夹"));
    s.frame(vec![Event::Text("a/b".into())]);
    s.press_all("新建并打开");
    assert!(s.says("名称里有不能用的符号"));
    let Some(crate::spots::Dialog::Fresh { name, .. }) = &mut s.app.spot else { panic!() };
    *name = "tide-clock".into();
    s.press_all("新建并打开");
    s.settle();
    let now = |s: &mut Screen| (s.app.chat().unwrap().dir.clone(), s.app.chat().unwrap().input.clone());
    assert!(now(&mut s) == (home.join("tide-clock"), "先写个说明".into()) && home.join("tide-clock").is_dir() && s.app.spot.is_none());
    // Back through the search.
    menu(&mut s, "tide-clock");
    s.frame(vec![Event::Text("proj".into())]);
    s.settle();
    assert!(!s.says("最近使用"));
    menu(&mut s, "project");
    assert_eq!(now(&mut s).0, project);

    // A repository: cloned, then the question whether to trust it.
    let repo = |a: &[&str]| assert!(std::process::Command::new("git").current_dir(&project).args(a).status().unwrap().success());
    if !project.join(".git").exists() { repo(&["init", "-q"]) }
    let _ = std::process::Command::new("git").current_dir(&project).args(["remote", "remove", "origin"]).output();
    repo(&["remote", "add", "origin", "git@github.com:example/tide-clock.git"]);
    menu(&mut s, "project");
    s.press("仓库");
    s.press("把仓库克隆到这台电脑");
    s.until("没有问地址", |s| s.says("仓库地址"));
    for (from, says) in [("not a repository", "这不像仓库地址"), ("example/missing", "没有克隆成功")] {
        let Some(crate::spots::Dialog::Clone { from: f, .. }) = &mut s.app.spot else { panic!() };
        *f = from.into();
        s.press_all("克隆");
        s.until("没有说错在哪", |s| s.says(says));
        assert!(!home.join("missing").exists());
    }
    let Some(crate::spots::Dialog::Clone { from: f, .. }) = &mut s.app.spot else { panic!() };
    *f = "https://github.com/example/one-skill".into();
    s.press_all("克隆");
    s.until("没有问信不信任", |s| s.says("信任这个文件夹吗"));
    assert!(home.join("one-skill/SKILL.md").is_file());
    s.press("信任并打开");
    s.settle();
    assert_eq!(now(&mut s).0, home.join("one-skill"));

    // The cloud: the page opens with the task and the repository, and nothing runs here.
    s.app.move_to(project.clone());
    s.app.chat().unwrap().input.clear();
    s.settle();
    s.press_last("本地");
    s.press_last("云端");
    s.app.chat().unwrap().input = "fix the clock".into();
    s.app.chat().unwrap().focus = true;
    s.settle();
    let mut urls = vec![];
    for pressed in [true, false] {
        let out = s.frame(vec![Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
        urls.extend(out.platform_output.commands.into_iter().filter_map(|c| match c { egui::OutputCommand::OpenUrl(u) => Some(u.url), _ => None }));
    }
    assert_eq!(urls, ["https://claude.ai/code?prompt=fix%20the%20clock&repositories=example/tide-clock"]);
    let c = s.app.chat().unwrap();
    assert!(c.engine.is_none() && c.items.is_empty() && c.input.is_empty() && s.says("在那里点发送才会开始"));
    s.press_last("云端");
    s.press_last("本地");
    assert!(!s.app.chat().unwrap().cloud);
    s.say("turn");
    s.until("没有回答", |s| !s.app.chat().unwrap().busy && s.app.chat().unwrap().items.len() > 1);
    assert!(!s.app.chat().unwrap().fresh());

    // A new version: fetched, checked, tried, put in place, and its news shown once.
    let dir = home.join("program");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rusel"), "old").unwrap();
    std::env::set_var("RUSEL_SELF", dir.join("rusel"));
    let zip = |body: &str| {
        let mut b = std::io::Cursor::new(vec![]);
        let mut z = zip::ZipWriter::new(&mut b);
        for (n, t) in [("rusel-v9.0.0-test/rusel", body), ("rusel-v9.0.0-test/../../evil", "x"), ("rusel-v9.0.0-test/guide.md", "new")] {
            z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut z, t.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        b.into_inner()
    };
    let good = zip("#!/bin/sh\n[ \"$1 $2\" = \"--try-update 9.0.0\" ]\n");
    let state: std::sync::Arc<std::sync::Mutex<(u32, Vec<u8>, String)>> = Default::default();
    let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", door.local_addr().unwrap());
    std::env::set_var("RUSEL_UPDATES", &base);
    let (st, b) = (state.clone(), base.clone());
    std::thread::spawn(move || for mut c in door.incoming().flatten() {
        use std::io::{Read, Write};
        let mut q = [0u8; 4096];
        let n = c.read(&mut q).unwrap_or(0);
        let (code, z, sum) = st.lock().unwrap().clone();
        let body = if String::from_utf8_lossy(&q[..n]).starts_with("GET /releases/latest") {
            json!({"tag_name": "v9.0.0", "assets": [{"name": "rusel-v9.0.0-test.zip", "size": z.len(), "digest": format!("sha256:{sum}"), "browser_download_url": format!("{b}/p.zip")}]}).to_string().into_bytes()
        } else { z };
        let _ = c.write_all(format!("HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
        let _ = c.write_all(&body);
    });
    let sum = |b: &[u8]| { use sha2::Digest; sha2::Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>() };
    s.app.open_settings(crate::settings::Page::About);
    let check = |s: &mut Screen, code: u32, z: &[u8], sum: String, says: &str| {
        *state.lock().unwrap() = (code, z.to_vec(), sum);
        s.press_all("检查更新");
        s.until(says, |s| s.says(says));
    };
    let old = zip("#!/bin/sh\nexit 1\n");
    check(&mut s, 404, &[], String::new(), "已经是最新的");
    check(&mut s, 500, &[], String::new(), "GitHub 没有回答");
    check(&mut s, 200, &good, sum(b"other"), "对不上");
    check(&mut s, 200, &old, sum(&old), "打不开，没有更新");
    assert_eq!(std::fs::read(dir.join("rusel")).unwrap(), b"old");
    check(&mut s, 200, &good, sum(&good), "已经准备好");
    assert!(std::fs::read(dir.join("rusel")).unwrap() == b"old" && !home.join("evil").exists() && !home.join(".rusel/evil").exists());
    s.app.set = None;
    assert!(s.says("新版 9.0.0"));
    // Put away in the tray, it takes over by itself after a while, but not over a message that is being answered.
    let mut asks = vec![];
    s.app.update_unseen(&mut asks);
    s.app.update.unseen = Some(Instant::now() - Duration::from_secs(300));
    s.app.update_unseen(&mut asks);
    s.app.update.unseen = Some(Instant::now() - Duration::from_secs(900));
    s.app.chat().unwrap().busy = true;
    s.app.update_unseen(&mut asks);
    assert!(asks.is_empty() && !s.app.update.again && std::fs::read(dir.join("rusel")).unwrap() == b"old");
    s.app.chat().unwrap().busy = false;
    s.app.update.unseen = None;
    s.press(by("整理导入流程", "Tidy up the import"));
    s.app.chat().unwrap().input = "half a sentence".into();
    s.press_all("重启更新");
    assert!(s.app.update.again && std::fs::read(dir.join("rusel")).unwrap() != b"old" && dir.join("rusel.old").is_file() && !dir.join("guide.md").exists());
    s.app.update.again = false;
    s.app.sh.saved.seen = "0.11.5".into();
    s.app.sh.saved.save();
    shell::App::on_exit(&mut s.app);
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    let c = s.app.chat().unwrap();
    assert!(c.input == "half a sentence" && c.session.is_some() && !c.items.is_empty() && s.app.sh.saved.reopen.is_empty(), "更新后没有回到原来的对话");
    s.app.show(false, true);
    assert!(s.says("已更新到 Rusel") && shell::App::web(&s.app).is_none(), "网页会盖住更新内容");
    s.press_all("知道了");
    s.settle();
    assert!(!s.says("已更新到 Rusel") && s.app.sh.saved.seen == crate::update::VERSION && shell::App::web(&s.app).is_some());
    let high = shell::App::web(&s.app).unwrap();
    assert!(s.says("这里是官方 claude.ai 网页"));
    s.app.sh.saved.web_note_read = true;
    assert!(s.says("网页账户，和 Rusel") && shell::App::web(&s.app).unwrap() < high);
    shell::App::on_exit(&mut s.app);
}

/// Coding without choosing a folder, for someone who never opened one and for someone who did.
#[test]
fn codes_without_a_folder() {
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.until("没有登录", |s| s.app.connected());
    let free = crate::store::free_dir();
    let project = s.app.sh.saved.folders[0].clone();
    s.press_last("project");
    s.settle();
    s.press_last("不用文件夹");
    s.settle();
    assert!(s.app.chat().unwrap().dir == free && !free.exists(), "还没有发消息就建了文件夹");
    assert!(s.says("今天想做什么") && s.says(&free.display().to_string()));
    s.say("run");
    s.until("没有回答", |s| !s.app.chat().unwrap().busy);
    assert!(free.is_dir() && !s.app.chat().unwrap().talk);
    shell::App::on_exit(&mut s.app);
    // Nobody ever opened a folder.
    s.app.sh.saved.folders.clear();
    s.app.sh.saved.save();
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    assert!(s.app.chat().is_some_and(|c| c.dir == free) && s.says("今天想做什么"));
    s.say("run");
    s.until("没有回答", |s| !s.app.chat().unwrap().busy);
    // The last folder taken off the list leaves no empty window.
    s.app.new_chat(project.clone());
    s.app.sh.saved.folders.clear();
    s.app.chats.clear();
    s.settle();
    assert!(s.app.chat().is_some_and(|c| c.dir == free));
    shell::App::on_exit(&mut s.app);
}

/// Usage: what Claude Code wrote down joined with what Rusel noted, on the page.
#[test]
fn usage_names_its_conversations() {
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.until("没有登录", |s| s.app.connected());
    let project = s.app.sh.saved.folders[0].clone();
    let id = "bbbbbbbb-0000-4000-8000-000000000001";
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    crate::ledger::asked(id, "Relay", "claude-opus-5-6");
    let (y, m, d) = crate::setup::date(now as i64 / 86_400);
    let at = format!("{y}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", now % 86_400 / 3600, now % 3600 / 60, now % 60);
    let line = |n: u32, model: &str| serde_json::json!({"type": "assistant", "sessionId": id, "cwd": project, "timestamp": at, "uuid": format!("u{n}"), "message": {"id": format!("m{n}"), "role": "assistant", "model": model, "content": [{"type": "text", "text": "hi"}], "usage": {"input_tokens": 1000, "cache_read_input_tokens": 20_000, "output_tokens": 77}}}).to_string();
    let ask = serde_json::json!({"type": "user", "sessionId": id, "cwd": project, "uuid": "q", "timestamp": at, "message": {"role": "user", "content": "Sort the invoices"}}).to_string();
    std::fs::write(crate::store::history_dir(&project).unwrap().join(format!("{id}.jsonl")), [ask, line(1, "claude-opus-5-6"), line(2, "cheap-model-mini"), line(3, "claude-opus-5-6")].join("\n") + "\n").unwrap();
    s.app.open_settings(crate::settings::Page::Usage);
    s.until("没有统计", |s| s.says("cheap-model-mini") && s.says("Sort the invoices"));
    let l = s.app.own.ledger.as_ref().unwrap();
    let m = l.models.iter().find(|m| m.name == "claude-opus-5-6").unwrap();
    assert_eq!((m.sum[0], m.talks[0].sum[0].2, m.talks[0].dir.clone(), m.talks[0].calls[0].line.as_deref()), ((42_000, 154), 2, project, Some("Relay")));
    assert!(s.app.own.ledger.as_ref().unwrap().models.iter().any(|m| m.name == "cheap-model-mini" && m.talks[0].calls[0].asked.as_deref() == Some("claude-opus-5-6")));
    s.press("Sort the invoices");
    assert!(s.says("20000") && s.says("77"));
    let out = s.settle();
    let t = texts(&out.shapes).into_iter().find(|t| t.text.contains(&tf!("{} 次调用", 2))).unwrap();
    s.click(t.ink.right_center() + egui::vec2(22.0, -8.0)); // its button to open it
    s.settle();
    assert!(s.app.set.is_none() && s.app.chat().unwrap().session.as_deref() == Some(id));
    shell::App::on_exit(&mut s.app);
}

/// Sixteen tasks at once: each answer lands in its own conversation, whole.
#[test]
fn many_tasks_stay_apart() {
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.until("没有登录", |s| s.app.connected());
    let dir = s.app.sh.saved.folders[0].clone();
    let mut nos = vec![];
    for i in 1..=16 {
        s.app.new_chat(dir.clone());
        let (sh, now) = (&s.app.sh, s.app.now);
        let c = s.app.chats.iter_mut().find(|c| Some(c.no) == now).unwrap();
        c.input = format!("storm 4 {i}");
        c.send(sh);
        nos.push((c.no, format!("S{i}")));
    }
    s.until("没有都做完", |s| nos.iter().all(|n| s.app.chats.iter().any(|c| c.no == n.0 && !c.busy)));
    for (no, word) in &nos {
        let c = s.app.chats.iter().find(|c| c.no == *no).unwrap();
        let said: Vec<_> = c.items.iter().filter_map(|i| match i { crate::chat::Item::Reply(t) => Some(t.as_str()), _ => None }).collect();
        assert_eq!(said.len(), 4, "{word}");
        for (k, t) in said.iter().enumerate() { assert!(t.starts_with(&format!("### {word} round {k}\n")), "{word} {k}: {}", t.lines().next().unwrap_or("")) }
    }
    // Once their processes have ended, all but a few are let go; those nobody has looked at stay.
    s.app.sh.idle = Duration::ZERO;
    for c in &mut s.app.chats { c.unread = c.no == nos[2].0 }
    s.until("没有放掉", |s| s.app.chats.len() == 6);
    assert!(s.app.chats.iter().any(|c| c.no == nos[2].0) && s.app.chats.iter().any(|c| Some(c.no) == s.app.now));
    shell::App::on_exit(&mut s.app);
}

/// Run by bench/real_tasks.py: the real Claude Code, $RUSEL_TASKS times at once, each building and testing a program
/// the way the stand-in model tells it to. Everything that asks is allowed.
#[test]
fn real_tasks_at_once() {
    let Some(n) = std::env::var("RUSEL_TASKS").ok().and_then(|n| n.parse::<u64>().ok()) else { return };
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.until("没有连上", |s| s.app.connected());
    let free = crate::store::free_dir();
    let mut nos = vec![];
    for i in 1..=n {
        s.app.new_chat(free.clone());
        let (sh, now) = (&s.app.sh, s.app.now);
        let c = s.app.chats.iter_mut().find(|c| Some(c.no) == now).unwrap();
        c.input = format!("TASK{i} write the program, test it and fix what fails");
        c.send(sh);
        nos.push((c.no, i));
    }
    let (t, mut worst, mut asked) = (Instant::now(), Duration::ZERO, 0);
    while nos.iter().any(|n| s.app.chats.iter().any(|c| c.no == n.0 && c.busy)) {
        assert!(t.elapsed() < Duration::from_secs(240), "没有都做完");
        let f = Instant::now();
        s.frame(vec![]);
        worst = worst.max(f.elapsed());
        for c in &mut s.app.chats {
            for id in c.asks.iter().map(|a| a.id.clone()).collect::<Vec<_>>() {
                assert!(c.answered(&id, true));
                asked += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(33));
    }
    println!("tasks {n} seconds {:.1} asked {asked} worst_frame_ms {}", t.elapsed().as_secs_f32(), worst.as_millis());
    for (no, i) in nos {
        let c = s.app.chats.iter().find(|c| c.no == no).unwrap();
        let said: Vec<_> = c.items.iter().filter_map(|i| match i { crate::chat::Item::Reply(t) => Some(t.as_str()), _ => None }).collect();
        assert!(said.last().is_some_and(|t| t.contains(&format!("TASK{i} finished"))), "{i}: {said:?}");
        assert!(said.iter().all(|t| !t.contains("TASK") || t.contains(&format!("TASK{i} "))), "{i} 混进了别的对话的内容");
    }
    shell::App::on_exit(&mut s.app);
}

/// The real Claude Code in a folder behind a real SSH server, over a line that needs the converter here.
#[test]
fn another_computer_works() {
    let (Ok(url), Ok(there)) = (std::env::var("RUSEL_OPENAI_URL"), std::env::var("RUSEL_FAR_DIR")) else { return };
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.app.sh.saved.lines = vec![crate::lines::Line { id: "line-9".into(), name: "替身".into(), url, api: crate::bridge::Api::Chat, models: vec!["gpt-small".into()], ok: Some(true), listed: crate::line_models::now(), ..Default::default() }];
    s.app.sh.keys.insert("line-9".into(), "sk-good".into());
    s.app.use_line("line-9");
    s.app.set = None;
    s.app.sh.saved.model.clear();
    s.app.wanted(crate::spots::Want::Ssh);
    s.until("没有问地址", |s| s.says("添加 SSH 连接"));
    let write = |s: &mut Screen, t: &str| {
        s.frame(vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL | Modifiers::COMMAND }]);
        s.frame(vec![Event::Text(t.into())]);
        s.press_all("连接");
    };
    s.settle();
    write(&mut s, "-oProxyCommand=x");
    assert!(s.says("看不懂这个地址"));
    let Some(crate::spots::Dialog::Reach(r)) = &mut s.app.spot else { panic!() };
    r.typed = "farbox".into();
    s.press_all("连接");
    s.until("没有给指纹看", |s| s.says("ED25519 SHA256:"));
    s.press_all("信任并连接");
    s.until("没有列出文件夹", |s| s.says("已有 Claude Code 2.") && s.says("还没有登录账号"));
    s.press_all("it's work");
    s.until("没有进去", |s| s.says("it's work") && s.says("上一级") && s.says("inner"));
    s.press_all("上一级");
    s.until("没有出来", |s| s.says("other") && !s.says("正在连接"));
    s.press_all("it's work");
    s.until("没有再进去", |s| s.says("inner") && !s.says("正在连接"));
    s.press_all("信任并打开");
    s.settle();
    let d = s.app.chat().unwrap().dir.clone();
    assert_eq!(d.to_str().unwrap(), format!("ssh://farbox{there}/it's work"));
    assert!(s.says("it's work · farbox"));
    s.app.chat().unwrap().mode = "bypassPermissions".into();
    s.app.chat().unwrap().model.clear();
    for (t, want) in [("first", "这是替身模型"), ("again", "这是替身模型")] {
        let from = s.app.chat().unwrap().items.len();
        s.say(t);
        s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
        let all: String = s.app.chat().unwrap().items[from..].iter().map(|i| match i { crate::chat::Item::Reply(t) => t.clone(), crate::chat::Item::Note(t, _) => format!("NOTE {t}"), _ => String::new() }).collect();
        println!("{t}: {all}");
        assert!(all.contains(want) && !all.contains("NOTE"), "{all}");
        s.app.chat().unwrap().release(); // the next one has to find the conversation again
    }
    s.until("对话没有抄回来", |s| s.app.past.get(&d).is_some_and(|v| v.len() == 1 && v[0].title == "first"));
    let (id, title) = { let p = &s.app.past[&d][0]; (p.id.clone(), p.title.clone()) };
    // The conversation lies there, and only a copy here; the change shows up from there.
    s.until("没有抄全", |_| crate::store::read_session(&d, &id).len() >= 4);
    std::fs::write(std::path::Path::new(&there).join("it's work/new.txt"), "x").unwrap();
    s.app.load_changes(d.clone());
    s.until("没有读到改动", |s| s.app.changes.as_ref().is_some_and(|c| c.iter().any(|c| c.path == "new.txt")) && s.app.branch.as_deref() == Some("main"));
    let c = s.app.chat().unwrap();
    c.input = "@ne".into();
    c.focus = true;
    s.until("没有列出那边的文件", |s| s.says("new.txt"));
    s.app.chat().unwrap().input.clear();
    let far = crate::place::far(&d).unwrap();
    let file = std::path::PathBuf::from(std::env::var("RUSEL_FAR_HOME").unwrap()).join(".claude/projects").join(crate::store::project_name(&far.dir)).join(format!("{id}.jsonl"));
    assert!(file.is_file(), "{file:?}");
    s.app.delete_talk(d.clone(), &id);
    s.until("那边的没有删掉", |_| !file.exists());
    assert!(title == "first" && !s.app.sh.saved.machines.is_empty());
    shell::App::on_exit(&mut s.app);
}

/// The windows on the way to a plugin from a repository, in every state.
fn checks(see: &mut dyn FnMut(&mut Screen, &str), s: &mut Screen) {
    use crate::inspector::{Now, Report, Scan};
    s.app.skills.address = "https://github.com/example/kit".into();
    s.press_all("查看并安装");
    s.until("没有列出仓库里的东西", |s| s.says("helper"));
    see(s, "repo-list");
    let look = |s: &mut Screen, n: usize| {
        s.app.skills.pick = None;
        s.press_all("查看并安装");
        s.until("没有列出仓库里的东西", |s| s.says("helper") && texts(&s.settle().shapes).iter().filter(|t| t.text == tr("查看")).count() > n);
        let out = s.settle();
        let t = texts(&out.shapes).into_iter().filter(|t| t.text == tr("查看")).nth(n).unwrap();
        s.click(t.ink.center());
        s.until("没有取到内容", |s| s.says("文件总数"));
    };
    look(s, 0);
    see(s, "plugin-install");
    s.press_all("SkillSpector 安全检查");
    s.until("检查没有做完", |s| s.says("没有发现已知风险"));
    see(s, "check-pass");
    for (name, now) in [("check-first", Now::Ask), ("check-get", Now::Getting(Some((9_300_000, 15_904_029)))), ("check-run", Now::Checking(Instant::now())), ("check-failed", Now::Done(Err(tr("检查时间太长，已经停下。").into()))),
        ("check-part", Now::Done(Ok(Report { score: 0, files: 12, whole: false, safe: false, issues: vec![] })))] {
        s.app.skills.pick.as_mut().unwrap().scan = Some(Scan::sample(now));
        see(s, name);
    }
    look(s, 1);
    s.press_all("SkillSpector 安全检查");
    s.until("没有查出风险", |s| s.says("发现风险，不建议安装"));
    see(s, "check-risk");
    s.press_last("无视风险安装…");
    s.until("没有免责声明", |s| s.says("免责声明"));
    s.press_last("我已看过检查结果和上面的声明");
    see(s, "disclaimer");
    s.app.skills.pick = None;
    s.app.skills.address.clear();
}

/// Nothing is installed before it was shown, a found risk stands in the way until the disclaimer is
/// accepted, and a check that failed never looks like a pass.
#[test]
fn plugins_are_checked_first() {
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 900.0], 1.0, true);
    s.app.show(true, false);
    s.app.open_settings(crate::settings::Page::Skills);
    s.until("插件目录没有读完", |s| s.app.skills.mine.is_some() && s.app.skills.offers.is_some());
    assert!(s.says("https://github.com/example/example-plugin"));
    let has = |s: &Screen, n: &str| s.app.skills.mine.as_ref().is_some_and(|m| m.plugins.iter().any(|p| p.id.starts_with(n)) || m.skills.iter().any(|k| k.name == n));
    for (typed, said) in [("hello", "这不像仓库地址"), ("example/empty", "这个仓库里没有插件"), ("example/not-there", "取不到这个仓库")] {
        s.app.skills.address = typed.into();
        s.press_all("查看并安装");
        s.until(typed, |s| texts(&s.settle().shapes).iter().any(|t| t.text.contains(said)));
        s.press_last("关闭");
        s.until("窗口没有关", |s| s.app.skills.pick.is_none());
    }
    let open = |s: &mut Screen, n: usize| {
        s.app.skills.address = "example/kit".into();
        s.press_all("查看并安装");
        s.until("没有列出仓库里的东西", |s| s.says("helper") && texts(&s.settle().shapes).iter().filter(|t| t.text == tr("查看")).count() > n);
        // The window has its full size at once: nothing moves under the pointer of a quick user.
        let at = |s: &mut Screen| texts(&s.settle().shapes).into_iter().filter(|t| t.text == "查看").map(|t| t.ink.center()).collect::<Vec<_>>();
        let (first, later) = (at(s), at(s));
        assert_eq!(first, later, "按钮还在移动");
        s.click(later[n]);
        s.until("没有取到内容", |s| s.says("文件总数"));
        s.press_all("SkillSpector 安全检查");
    };

    // Passed, with one small remark.
    open(&mut s, 0);
    s.until("没有通过", |s| s.says("没有发现已知风险") && s.says("过度触发"));
    s.press_last("安装");
    s.until("没有装上", |s| s.says("已安装“tidy”") && has(s, "tidy@"));

    // Risky: closing the result keeps it, and only the accepted disclaimer lets it in.
    open(&mut s, 1);
    s.until("没有查出风险", |s| s.says("发现风险，不建议安装") && s.says("下载并运行外部代码"));
    s.key(Key::Escape);
    s.until("结果没有留下", |s| !s.says("发现风险，不建议安装") && s.says("发现 7 处风险"));
    s.press_last("无视风险安装…");
    s.until("没有免责声明", |s| s.says("免责声明"));
    s.press_last("仍然安装"); // not accepted yet
    s.settle();
    assert!(s.says("免责声明") && !has(&s, "helper@") && s.app.skills.pick.is_some());
    s.press_last("我已看过检查结果和上面的声明");
    s.press_last("返回");
    s.press_last("无视风险安装…");
    s.settle();
    assert!(!s.app.skills.pick.as_ref().unwrap().agreed); // asked anew each time
    s.press_last("我已看过检查结果和上面的声明");
    s.press_last("仍然安装");
    s.until("没有装上", |s| s.says("已安装“helper”") && has(s, "helper@"));

    // Not everything could be read: no pass.
    open(&mut s, 2);
    s.until("没有说没查完", |s| s.says("没能全部查完"));
    s.press_last("没查完也要安装…");
    s.until("没有免责声明", |s| s.says("免责声明") && s.says("没能把“half”全部查完"));
    s.press_last("返回");
    s.press_last("取消安装");
    s.until("窗口没有关", |s| s.app.skills.pick.is_none());

    // A skill without a catalogue, and a scanner that breaks.
    s.app.skills.address = "https://github.com/example/one-skill".into();
    s.press_all("查看并安装");
    s.until("没有取到内容", |s| s.says("安装“tide-table”？") && s.says("文件总数"));
    s.press_all("SkillSpector 安全检查");
    s.until("没有说检查失败", |s| s.says("没有检查成"));
    s.press_last("关闭");
    s.press_last("安装");
    s.until("没有装上", |s| has(s, "tide-table"));
    let left = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!("rusel-look-{}-", std::process::id()))).count();
    assert!(left <= 1, "{left} 个临时文件夹没有删掉");
}

/// Without a Claude account the settings are Rusel's own, a line's models can be switched on and off, the
/// thinking has three levels, and chats can be taken out and deleted.
#[test]
fn own_settings_work() {
    if out_dir().is_none() {
        return;
    }
    use crate::settings::Page;
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.app.sh.keys.insert("line-3".into(), "sk-test-123456".into());
    let l = s.app.sh.saved.lines.iter_mut().find(|l| l.id == "line-3").unwrap();
    // Listed just now, so nothing is asked from the web.
    (l.models, l.api, l.listed) = (["model-a", "model-b", "model-c"].map(String::from).into(), crate::bridge::Api::Chat, crate::line_models::now());
    s.app.use_line("line-3");
    s.press("线路：");
    s.press("连接");
    s.until("没有打开连接页", |s| s.says("现在由谁回答"));
    assert!(s.says("Rusel 设置") && s.says("管理线路") && !s.says("订阅和账单"));
    for (p, want, not) in [(Page::Usage, "各模型的用量", "每周额度"), (Page::Tools, "claude mcp add", "在浏览器里添加连接器"), (Page::Data, "导出全部对话", "订阅和账单"), (Page::About, "github.com/TrezzyCode", "GPL")] {
        s.app.open_settings(p);
        s.until("页面没有出来", |s| s.says(want));
        assert!(!s.says(not));
    }
    // About is open: writing to the author, or taking the address along.
    assert!(s.says("反馈和联系") && s.says(crate::about::MAIL));
    s.opened.clear();
    s.press("写邮件");
    assert!(s.opened.len() == 1 && s.opened[0].starts_with(&format!("mailto:{}?subject=Rusel%20", crate::about::MAIL)), "{:?}", s.opened);
    s.press("复制地址");
    s.settle();
    assert!(s.says("已复制") && !s.says("复制地址"));

    // Switching models on and off, from the menu.
    let offered = |s: &Screen| s.app.sh.models().iter().map(|m| m.value.clone()).collect::<Vec<_>>();
    assert_eq!(offered(&s), ["model-a", "model-b", "model-c"]);
    s.app.open_settings(Page::Model);
    s.press("model-a");
    s.press("model-b");
    assert_eq!(s.app.sh.saved.model, "model-b");
    s.press("model-b");
    s.press("启用或禁用模型");
    s.until("没有打开模型列表", |s| s.says("重新获取"));
    let line = |s: &Screen| s.app.sh.saved.lines.iter().find(|l| l.id == "line-3").unwrap().clone();
    s.press("model-c");
    assert!(line(&s).off.contains("model-c") && offered(&s) == ["model-a", "model-b"]);
    // The menu's own entry of that name lies below the dialog, so turn the chosen one off by hand.
    s.press("设为默认");
    assert_eq!(line(&s).main(), "model-b");
    s.press("model-a");
    assert_eq!(offered(&s), ["model-b"]);
    s.app.pick_models("line-3");
    let was = line(&s);
    s.press("对方网站上写的模型名");
    s.frame(vec![Event::Text("my-own".into())]);
    s.press("添加");
    s.settle();
    assert_eq!(line(&s).own, ["my-own"]);
    // A new list from the service keeps what the user chose.
    let mut fresh = line(&s);
    fresh.models = ["model-a", "model-b", "model-d"].map(String::from).into();
    s.app.got_models("line-3".into(), was.url.clone(), Ok(fresh));
    assert_eq!(offered(&s), ["model-b", "model-d", "my-own"]);
    s.press("完成");
    s.settle();
    assert!(s.app.lines.pick.is_none());
    s.until("测试没有结束", |s| s.app.lines.testing.is_empty());
    // A chosen model that is switched off gives way to the line's usual one.
    s.app.sh.saved.model = "model-d".into();
    let was = line(&s);
    s.app.sh.saved.lines.iter_mut().find(|l| l.id == "line-3").unwrap().off.insert("model-d".into());
    s.app.models_changed(&was);
    assert_eq!((s.app.sh.saved.model.as_str(), s.app.sh.model_name("")), ("", "model-b".into()));

    // Three levels of thinking.
    s.app.set = None;
    s.app.use_rust_chat(true);
    s.app.chat().unwrap().items.push(crate::chat::Item::Think(crate::thinking::Thought::new(THOUGHT_ZH.into())));
    let (key, rest) = ("但是第二个函数里没有设置令牌。", "第三个写日志");
    assert_eq!(s.app.sh.saved.thinking(), crate::thinking::KEY);
    s.settle();
    assert!(s.says(key) && !s.says(rest));
    s.press("关键思考");
    s.settle();
    assert!(s.says(rest));
    s.press("思考过程");
    s.settle();
    assert!(!s.says(rest));
    s.app.set_think(crate::thinking::ALL);
    s.settle();
    assert!(s.says(rest));
    s.app.set_think(crate::thinking::HIDDEN);
    s.settle();
    assert!(!s.says(key) && !s.says("思考过程"));

    // Out as files, then gone, while the coding sessions stay.
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    let chats = crate::store::history_dir(&crate::store::talk_dir()).unwrap();
    std::fs::create_dir_all(&chats).unwrap();
    let id = "aaaaaaaa-2222-4333-8444-000000000001";
    std::fs::write(chats.join(format!("{id}.jsonl")), "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"周末去哪\"}}\n{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"thinking\",\"thinking\":\"想想\"},{\"type\":\"text\",\"text\":\"去山里\"}]}}\n").unwrap();
    assert!(matches!(&crate::store::read_session(&crate::store::talk_dir(), id)[..], [crate::store::Row::User(..), crate::store::Row::Event(crate::engine::Event::Think(_)), crate::store::Row::Event(crate::engine::Event::TextDone(_)), ..]));
    let coding = crate::ledger::read().count.1;
    assert!(coding > 0);
    let to = home.join("exported");
    s.app.open_settings(Page::Data);
    s.app.export_to(to.clone());
    s.until("没有导出", |s| s.says("已导出"));
    let text = std::fs::read_to_string(to.join("聊天/周末去哪 aaaaaaaa.md")).unwrap();
    assert!(text.contains("去山里") && !text.contains("想想"));
    s.press_all("删除");
    assert!(chats.join(format!("{id}.jsonl")).is_file(), "只点一次就删掉了");
    s.press("确认删除");
    s.until("没有删除", |s| s.says("已删除全部聊天"));
    s.until("没有重新统计", |s| s.app.own.ledger.as_ref().is_some_and(|l| l.count == (0, coding)));
    assert!(s.app.chat().is_some());
    shell::App::on_exit(&mut s.app);
}

/// Settings stay in this window, a model version sticks, and imported memory lands where Claude Code reads it.
#[test]
fn settings_work() {
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    for (entry, title) in [("设置", "外观"), ("记忆", "导入记忆"), ("连接器", "GitHub"), ("用量", "每周额度")] {
        s.app.show(true, false);
        s.press("me@example.com");
        s.press(entry);
        s.until("设置页没有打开", |s| s.says(title));
        assert!(s.app.set.is_some() && !s.app.sh.saved.web_view, "{entry}跳到了官方网页");
        s.press("返回");
        assert!(s.app.set.is_none());
    }
    s.press("默认模型");
    s.press("Opus");
    s.press("Opus 4.8");
    assert_eq!(s.app.chat().unwrap().model, "claude-opus-4-8");
    assert_eq!(s.app.sh.saved.model, "claude-opus-4-8");
    assert!(s.says("Opus 4.8"));

    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    s.app.open_settings(crate::settings::Page::Personal);
    s.app.bring = Some(Bring::Pick(vec![memo(Kind::Memory, "旧记忆", "粘贴", 0), memo(Kind::Project, "网站", "claude.ai", 2)]));
    s.press("导入 2 项");
    s.settle();
    assert!(s.app.bring.is_none());
    assert!(std::fs::read_to_string(home.join(".claude/rules/rusel/旧记忆.md")).unwrap().contains("喜欢先看结论"));
    assert!(home.join("project/.claude/rules/rusel/网站.md").is_file() && home.join("project/.claude/rules/rusel/.gitignore").is_file());
    s.app.open_settings(crate::settings::Page::Memory);
    assert!(s.says("旧记忆") && s.says("网站"));

    // The first sign-in offers it once.
    s.app.set = None;
    s.app.sh.saved.asked_memory = false;
    s.until("没有询问要不要导入记忆", |s| s.says("要把以前的记忆带过来吗"));
    s.press("以后再说");
    s.settle();
    assert!(s.app.bring.is_none() && s.app.sh.saved.asked_memory);
    shell::App::on_exit(&mut s.app);
}

/// Without an account the program opens all the same, and a message waits until something can answer it.
#[test]
fn goes_in_without_signing_in() {
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.sh.saved.asked_memory = false;
    s.app.login = crate::engine::Login::LoggedOut;
    s.app.show(false, false);
    s.press("不登录，先进去");
    assert!(s.app.sh.saved.guest && !s.app.at_door() && s.says("未登录"));
    s.app.new_chat(crate::store::talk_dir());
    s.say("你好");
    assert!(s.says("先选由谁来回答") && s.app.bring.is_none());
    let c = s.app.chat().unwrap();
    assert!(c.engine.is_none() && c.items.is_empty() && c.input == "你好", "没有连接时消息丢了");
    s.press("使用 API Key");
    assert!(s.app.at_door() && s.app.key_box.is_some());
    s.press("返回");
    s.press("不登录，先进去");
    s.app.sh.saved.lines.clear();
    s.press("接第三方 API");
    s.settle();
    assert!(s.app.lines.draft.take().is_some());
    // The same message goes out once there is an account.
    s.app.login = crate::engine::Login::LoggedIn("me@example.com".into());
    s.app.sh.saved.asked_memory = true;
    s.settle();
    s.app.chat().unwrap().focus = true;
    s.settle();
    s.key(Key::Enter);
    let c = s.app.chat().unwrap();
    assert!(c.engine.is_some() && c.input.is_empty());
    shell::App::on_exit(&mut s.app);
}

/// The interface changes at once, the choice stays, and a conversation keeps its persona.
#[test]
fn language_works() {
    if out_dir().is_none() {
        return;
    }
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.press("人格");
    s.press("资深工程师");
    s.app.open_settings(crate::settings::Page::General);
    s.press("English");
    s.settle();
    assert!(i18n::is("en") && s.says("Appearance") && s.says("Language"));
    assert_eq!(crate::store::Saved::load().lang, "en");
    s.press("Back");
    assert!(s.says("Senior Engineer") && s.says("New chat"));
    s.say("who");
    s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
    s.settle();
    assert!(s.says("style=rusel-engineer "));
    assert!(std::fs::read_to_string(home.join(".claude/output-styles/rusel-engineer.md")).unwrap().contains("You are a steady senior software engineer"));
    s.app.open_settings(crate::settings::Page::General);
    s.press("简体中文");
    s.settle();
    assert!(i18n::is("zh") && s.says("外观"));
    s.press("跟随系统");
    assert_eq!(crate::store::Saved::load().lang, "");
    shell::App::on_exit(&mut s.app);
}

/// A persona is made, chosen, handed to Claude Code and remembered; a line gets its own key and address,
/// and a dead one is replaced without losing the message.
#[test]
fn personas_and_lines_work() {
    if out_dir().is_none() {
        return;
    }
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    let talk = |s: &mut Screen, t: &str| {
        s.say(t);
        s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
        s.settle();
    };
    let last = |s: &mut Screen| s.app.chat().unwrap().items.iter().rev().find_map(|i| match i { crate::chat::Item::Reply(t) => Some(t.clone()), _ => None }).unwrap_or_default();

    talk(&mut s, "who");
    assert_eq!(last(&mut s), "style=None BASE_URL=None AUTH_TOKEN=None API_KEY=None");
    s.press("人格");
    s.press("资深工程师");
    talk(&mut s, "who");
    assert!(last(&mut s).starts_with("style=rusel-engineer "), "{}", last(&mut s));
    assert!(std::fs::read_to_string(home.join(".claude/output-styles/rusel-engineer.md")).unwrap().contains("name: \"rusel-engineer\""));
    let id = s.app.chat().unwrap().session.clone().unwrap();
    assert_eq!(crate::store::Saved::load().personas[&id], "rusel-engineer");
    assert!(s.app.sh.saved.persona.is_empty(), "一个对话换人格，改掉了新对话的默认");

    s.press("资深工程师");
    s.press("新建和管理…");
    s.settle();
    s.press("生活");
    assert!(s.says("理财参谋") && !s.says("资深工程师"));
    s.press("全部");
    s.press("新建人格…");
    s.settle();
    s.press("例如：严格的英语老师");
    s.frame(vec![Event::Text("海盗船长".into())]);
    s.press("例如：你是一位");
    s.frame(vec![Event::Text("你是海盗船长。".into())]);
    s.press("保存");
    s.settle();
    let mine = home.join(".claude/output-styles/my-海盗船长.md");
    assert!(s.app.persona_box.is_none() && std::fs::read_to_string(&mine).unwrap().contains("keep-coding-instructions: true"));
    s.app.sh.saved.persona = "海盗船长".into();
    let p = crate::persona::all().into_iter().find(|p| p.name == "海盗船长").unwrap();
    s.app.persona_box = Some(crate::persona::Dialog::Edit(crate::persona::Draft::of(p)));
    s.press("删除");
    assert!(mine.exists(), "点一下就删掉了");
    s.press("确认删除");
    s.settle();
    assert!(!mine.exists() && s.app.sh.saved.persona.is_empty());

    s.app.set = None;
    let v = &mut s.app.sh;
    v.saved.lines[0].url = "https://dead.example.com".into();
    v.saved.lines[1].ok = None;
    v.saved.lines[2].x_key = true;
    v.keys = [("line-1", "sk-one-1"), ("line-3", "sk-three-3")].map(|(a, b)| (a.to_string(), b.to_string())).into();
    s.app.use_line("line-1");
    talk(&mut s, "who");
    assert_eq!(last(&mut s), "API Error: 503");
    assert_eq!(s.app.sh.saved.line, "line-1", "没打开自动换却换了线路");
    s.app.sh.saved.auto_line = true;
    s.say("who");
    s.until("没有换到下一条线路", |s| s.app.sh.saved.line == "line-3" && !s.app.chat().unwrap().busy);
    assert_eq!(last(&mut s), "style=rusel-engineer BASE_URL=http://127.0.0.1:3000 AUTH_TOKEN=None API_KEY=sk-three-3");
    assert!(s.says("线路：本机"));
    s.app.use_line("line-1");
    s.say("half");
    s.until("没有换线路", |s| s.app.sh.saved.line == "line-3");
    s.settle();
    assert!(s.says("上面的回答不完整") && !s.app.chat().unwrap().busy, "答了一半的消息被重发了");
    s.app.sh.keys.remove("line-3");
    s.app.use_line("line-1");
    talk(&mut s, "who");
    assert!(s.says("也没有别的线路可以换了"));
    assert_eq!(s.app.sh.saved.line, "line-1");
    s.app.use_line("");
    s.until("没有换回官方", |s| matches!(&s.app.login, crate::engine::Login::LoggedIn(n) if n == "me@example.com"));
    talk(&mut s, "who");
    assert_eq!(last(&mut s), "style=rusel-engineer BASE_URL=None AUTH_TOKEN=None API_KEY=None");
    assert!(!std::fs::read_to_string(home.join(".rusel/state.json")).unwrap().contains("sk-"), "密钥写进了设置文件");
    shell::App::on_exit(&mut s.app);
}

/// Talking, editing a file after a yes, running a command, picking a file, and coming back to a saved conversation.
#[test]
fn core_features_work() {
    if out_dir().is_none() {
        return;
    }
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    let dir = s.app.chat().unwrap().dir.clone();
    s.say("turn");
    s.until("没有回答", |s| s.says("几个小建议"));
    s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
    let made = dir.join("made-by-check.txt");
    let _ = std::fs::remove_file(&made);
    s.say("ask");
    s.until("没有等到权限确认", |s| s.says("要修改"));
    assert!(!made.exists(), "没同意就写了文件");
    s.press("允许");
    s.until("同意后没有写文件", |s| !s.app.chat().unwrap().busy);
    assert_eq!(std::fs::read_to_string(&made).unwrap(), "hello\n");
    let _ = std::fs::remove_file(&made);
    s.say("run");
    s.until("命令输出没有显示", |s| s.app.chat().unwrap().items.iter().any(|i| matches!(i, crate::chat::Item::Tool { out, .. } if out == "ran-ok")));
    s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
    s.app.chat().unwrap().focus = true;
    s.settle();
    s.frame(vec![Event::Text("@service_0007".into())]);
    s.settle();
    s.key(Key::Enter);
    let typed = s.app.chat().unwrap().input.clone();
    assert!(typed.starts_with('@') && typed.contains("service_0007"), "选文件得到 {typed:?}");
    s.app.chat().unwrap().input.clear();
    s.until("没有读到历史对话", |s| s.app.past.values().any(|v| !v.is_empty()));
    s.press("整理导入流程");
    s.until("历史没有显示", |s| s.says("导入"));
    let old = s.app.chat().unwrap().session.clone();
    s.say("turn");
    s.until("接着聊没有回答", |s| !s.app.chat().unwrap().busy);
    assert_eq!(s.app.chat().unwrap().session, old, "接着聊变成了新对话");
    shell::App::on_exit(&mut s.app);
}

/// Against a running relay ($RUSEL_LINE_URL, $RUSEL_LINE_KEYS "good,used-up") and, with $RUSEL_CLAUDE,
/// the real Claude Code: adding a line by hand, its test, its balance, a talk through it, and moving on when it is used up.
#[test]
fn a_real_relay_works() {
    let (Ok(url), Ok(keys)) = (std::env::var("RUSEL_LINE_URL"), std::env::var("RUSEL_LINE_KEYS")) else { return };
    let (good, empty) = keys.split_once(',').unwrap();
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.app.sh.saved.lines.clear();
    for (name, key) in [("用完的", empty), ("好的", good)] {
        // The first from the sign-in screen, as someone without an account would.
        let fresh = s.app.sh.saved.lines.is_empty();
        if fresh {
            s.press("用其他线路");
        } else {
            s.app.open_settings(crate::settings::Page::Lines);
            s.press("添加线路");
        }
        for (hint, text) in [("随便起", name), ("https://api", &format!("{url}/v1")), ("sk-", key)] {
            s.press(hint);
            s.frame(vec![Event::Text(text.into())]);
        }
        s.press(if fresh { "保存并使用" } else { "保存并测试" });
        s.until("测试没有结束", |s| s.app.lines.testing.is_empty() && s.app.sh.saved.lines.last().unwrap().ok.is_some());
        s.app.lines.pick = None;
    }
    let l = &s.app.sh.saved.lines;
    println!("{l:#?}");
    assert!(matches!(&s.app.login, crate::engine::Login::LoggedIn(n) if n == "线路：用完的"));
    assert!(l[0].ok == Some(false) && l[1].ok == Some(true) && l[1].models.len() > 1 && l[1].balance.starts_with("余额"));
    s.app.sh.saved.lines[0].ok = None; // used up since it was tested
    s.app.sh.saved.auto_line = true;
    s.app.use_line("line-1");
    s.app.set = None;
    s.press("人格");
    s.press("资深工程师");
    s.say("hi");
    s.until("没有换线路", |s| s.app.sh.saved.line == "line-2" && !s.app.chat().unwrap().busy);
    for i in &s.app.chat().unwrap().items {
        match i { crate::chat::Item::User(t, _) => println!("USER {t}"), crate::chat::Item::Reply(t) => println!("REPLY {}", short(t)), crate::chat::Item::Note(t, _) => println!("NOTE {t}"), _ => {} }
    }
    assert!(s.app.chat().unwrap().items.iter().any(|i| matches!(i, crate::chat::Item::Reply(t) if t.contains("三天两夜"))));
    shell::App::on_exit(&mut s.app);
}

/// Against stand-ins for services that speak OpenAI's formats ($RUSEL_OPENAI_URLS "chat,responses"), through
/// the real Claude Code ($RUSEL_CLAUDE): adding the line, tools, going on talking, another model, and failures.
#[test]
fn openai_services_work() {
    let (Ok(urls), Ok(dir)) = (std::env::var("RUSEL_OPENAI_URLS"), std::env::var("RUSEL_OPENAI_DIR")) else { return };
    let made = std::path::Path::new(&dir).join("out.txt");
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    s.app.sh.saved.lines.clear();
    for (n, url) in urls.split(',').enumerate() {
        let _ = std::fs::remove_file(&made);
        if n == 0 {
            s.press("用其他线路");
        } else {
            s.app.open_settings(crate::settings::Page::Lines);
            s.settle();
            s.press("添加线路");
        }
        for (hint, text) in [("随便起", if n == 0 { "聊天格式" } else { "回应格式" }), ("https://api", url), ("sk-", "sk-good")] {
            s.press(hint);
            s.frame(vec![Event::Text(text.into())]);
        }
        s.press(if n == 0 { "保存并使用" } else { "保存并测试" });
        s.until("测试没有结束", |s| s.app.lines.testing.is_empty() && s.app.sh.saved.lines.last().unwrap().ok.is_some());
        let l = s.app.sh.saved.lines.last().unwrap().clone();
        println!("{l:?}");
        assert_eq!(s.app.lines.pick.take().is_some(), n > 0, "加完线路没有给出模型列表");
        assert!(l.ok == Some(true) && l.api == [crate::bridge::Api::Chat, crate::bridge::Api::Responses][n] && l.models == ["gpt-small", "gpt-big"] && l.foreign());
        s.app.use_line(&l.id);
        s.app.set = None;
        s.app.show(true, false);
        s.app.sh.saved.model.clear();
        let project = s.app.sh.saved.folders[0].clone();
        s.app.new_chat(project);
        s.app.chat().unwrap().mode = "bypassPermissions".into();
        assert_eq!(s.app.sh.model_name("claude-opus-5-6"), "gpt-small");
        let talk = |s: &mut Screen, t: &str| {
            let from = s.app.chat().unwrap().items.len();
            s.say(t);
            s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
            let all: Vec<String> = s.app.chat().unwrap().items[from..].iter().filter_map(|i| match i { crate::chat::Item::Reply(t) => Some(t.clone()), crate::chat::Item::Note(t, _) => Some(format!("NOTE {t}")), _ => None }).collect();
            println!("{t}: {all:?}");
            all.join("\n")
        };
        let got = talk(&mut s, "fixture-tools please");
        // The second one refuses to sum up its thinking, as OpenAI does for organisations it has not verified.
        assert_eq!(s.app.chat().unwrap().items.iter().any(|i| matches!(i, crate::chat::Item::Think(t) if !t.unseen(crate::thinking::ALL))), n == 0, "思考内容不对");
        assert!(got.contains("都做完了") && got.contains("hello-from-bash") && got.contains("in-file-content"), "{got}");
        assert_eq!(std::fs::read_to_string(&made).unwrap(), "第一行\n\"quoted\" \\ done\n");
        assert!(talk(&mut s, "go on").contains("这是替身模型。有工具"));
        s.press("gpt-small");
        s.press("gpt-big");
        s.settle();
        assert!(talk(&mut s, "again").contains("这是替身模型。有工具"));
        assert_eq!(s.app.chat().unwrap().model, "gpt-big");
        if n == 0 {
            talk(&mut s, "too-long"); // Claude Code shortens the conversation and tries again
            assert!(talk(&mut s, "slow").contains("这是替身模型"));
        }
        s.app.sh.keys.insert(l.id.clone(), "sk-broke".into());
        s.app.use_line(&l.id);
        let got = talk(&mut s, "no money");
        assert!(got.contains("quota"), "{got}");
        s.app.sh.keys.insert(l.id.clone(), "sk-good".into());
    }
    shell::App::on_exit(&mut s.app);
}

/// A service in Anthropic's format that knows only the older way to ask for thinking ($RUSEL_OLDER_URL), through
/// the real Claude Code: the message is sent again by itself, and thinking, tools and other models still work.
#[test]
fn an_older_service_works() {
    let (Ok(url), Ok(dir)) = (std::env::var("RUSEL_OLDER_URL"), std::env::var("RUSEL_OPENAI_DIR")) else { return };
    let made = std::path::Path::new(&dir).join("out.txt");
    let _ = std::fs::remove_file(&made);
    let mut s = Screen::new([1160.0, 780.0], 1.0, true);
    s.app.show(true, false);
    let l = crate::lines::Line { id: "line-9".into(), name: "旧".into(), url, models: vec!["older-one".into(), "older-strict".into()], ok: Some(true), ..Default::default() };
    s.app.sh.saved.lines = vec![l];
    s.app.sh.keys.insert("line-9".into(), "sk-good".into());
    s.app.sh.saved.auto_line = false;
    s.app.use_line("line-9");
    s.app.set = None;
    s.app.sh.saved.model.clear();
    let project = s.app.sh.saved.folders[0].clone();
    s.app.new_chat(project);
    s.app.chat().unwrap().mode = "bypassPermissions".into();
    let talk = |s: &mut Screen, t: &str| {
        let from = s.app.chat().unwrap().items.len();
        s.say(t);
        s.until("这一轮没有结束", |s| !s.app.chat().unwrap().busy);
        let all: Vec<String> = s.app.chat().unwrap().items[from..].iter().filter_map(|i| match i {
            crate::chat::Item::User(t, _) => Some(format!("USER {t}")), crate::chat::Item::Reply(t) => Some(t.clone()), crate::chat::Item::Note(t, _) => Some(format!("NOTE {t}")),
            crate::chat::Item::Think(_) => Some("THINK".into()), _ => None,
        }).collect();
        println!("{t}: {all:?}");
        all.join("\n")
    };
    let got = talk(&mut s, "first");
    assert!(s.app.sh.saved.lines[0].older && got.matches("USER").count() == 1 && got.contains("重新发送了") && got.contains("THINK") && got.contains("这是替身模型") && !got.contains("Error"), "{got}");
    let got = talk(&mut s, "fixture-tools please");
    assert!(got.contains("都做完了") && got.contains("in-file-content") && !got.contains("NOTE"), "{got}");
    assert_eq!(std::fs::read_to_string(&made).unwrap(), "第一行\n\"quoted\" \\ done\n");
    s.press("older-one");
    s.press("older-strict");
    s.settle();
    let got = talk(&mut s, "again");
    assert!(got.contains("这是替身模型") && !got.contains("NOTE"), "{got}");
    shell::App::on_exit(&mut s.app);
}

/// The window as someone at the mouse sees it, sixty pictures a second.
struct Film {
    s: Screen,
    mouse: Pos2,
    out: Option<std::fs::File>,
    /// The controls as a screen reader hears them, and where they are.
    named: Vec<(String, Rect)>,
}

impl Film {
    fn shoot(&mut self, mut events: Vec<Event>) {
        events.insert(0, Event::PointerMoved(self.mouse));
        let out = self.s.frame(events);
        if let Some(tree) = &out.platform_output.accesskit_update {
            self.named = tree.nodes.iter().filter_map(|(_, n)| Some((n.label()?.to_string(), n.bounds()?))).map(|(l, b)| (l, Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32)))).collect();
        }
        let Some(file) = &mut self.out else { return };
        let mut buf = self.s.shown.clone();
        let (w, k) = ((self.s.size.x * self.s.scale) as i32, self.s.scale);
        // An arrow, white with a dark rim.
        const ROWS: [&str; 17] = ["#", "##", "#.#", "#..#", "#...#", "#....#", "#.....#", "#......#", "#.......#", "#........#", "#.....#####", "#..#..#", "#.# #..#", "##  #..#", "#    #..#", "     #..#", "      ##"];
        for (y, row) in ROWS.iter().enumerate() {
            for (x, c) in row.chars().enumerate().filter(|c| c.1 != ' ') {
                let at = |v: f32, n: usize| ((v + n as f32) * k) as i32;
                for py in at(self.mouse.y, y)..at(self.mouse.y, y + 1) {
                    for px in at(self.mouse.x, x)..at(self.mouse.x, x + 1) {
                        if let Some(p) = buf.get_mut((py * w + px) as usize).filter(|_| px < w) { *p = if c == '#' { 0x141413 } else { 0xffffff } }
                    }
                }
            }
        }
        // Safe: any number is four bytes. One by one they take longer than the picture.
        let bytes = unsafe { buf.align_to::<u8>().1 };
        std::io::Write::write_all(file, bytes).unwrap();
    }

    fn rest(&mut self, seconds: f64) {
        (0..(seconds / self.s.step) as usize).for_each(|_| self.shoot(vec![]));
    }

    fn go(&mut self, to: Pos2) {
        let from = self.mouse;
        let n = ((0.23 + from.distance(to) as f64 / 2400.0) / self.s.step) as usize;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            self.mouse = from + (to - from) * (t * t * (3.0 - 2.0 * t));
            self.shoot(vec![]);
        }
        self.rest(0.12);
    }

    fn click(&mut self, at: Pos2) {
        self.go(at);
        for pressed in [true, false] {
            self.shoot(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
            if pressed { self.rest(0.08) }
        }
        self.rest(0.7);
    }

    /// The button or row that says so, by what it is called for a screen reader.
    #[track_caller]
    fn find(&self, label: &str) -> Pos2 {
        let seen = |n: &&(String, Rect)| Rect::from_min_size(Pos2::ZERO, self.s.size).contains_rect(n.1);
        let r = self.named.iter().filter(seen).rfind(|n| n.0 == tr(label)).or(self.named.iter().rfind(|n| n.0.starts_with(tr(label)))).map(|n| n.1);
        let r = r.unwrap_or_else(|| panic!("没有“{label}”，第 {} 行", std::panic::Location::caller().line()));
        Pos2::new(r.left() + (r.width() / 2.0).min(60.0), r.center().y)
    }

    #[track_caller]
    fn press(&mut self, label: &str) {
        let at = self.find(label);
        self.click(at);
    }
}

/// Everything that moves, in the middle of moving: with $RUSEL_COMPARE each picture has to be painted right,
/// with $RUSEL_FILM the pictures are written there one after another, four bytes a pixel, blue first.
#[test]
fn moves_as_it_should() {
    if out_dir().is_none() { return } // needs the fixtures
    use crate::chat::Item;
    let film = std::env::var_os("RUSEL_FILM");
    let mut s = Screen::new([1160.0, 780.0], if film.is_some() { 1.5 } else { std::env::var("RUSEL_COMPARE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0) }, true);
    s.app.show(true, false);
    s.until("没有读到历史对话", |s| s.app.past.values().any(|v| !v.is_empty()));
    s.press(by("整理导入流程", "Tidy up the import"));
    s.app.set_think(crate::thinking::KEY);
    s.settle();
    // Fewer pictures when each is painted twice.
    s.step = if film.is_some() { 1.0 / 60.0 } else { 1.0 / 16.0 };
    s.ctx.enable_accesskit();
    let mut f = Film { s, mouse: Pos2::new(620.0, 420.0), out: film.map(|p| std::fs::OpenOptions::new().write(true).open(p).unwrap()), named: vec![] };
    f.rest(0.6);
    // Lists, tabs, the panel and the side list.
    for y in [230.0, 262.0, 294.0, 326.0] { f.go(Pos2::new(120.0, y)) }
    // Only the film has more than one.
    for t in ["修复登录超时", "整理导入流程"] {
        if f.named.iter().any(|n| n.0 == t) { f.press(t) }
    }
    f.press("聊天");
    f.press("代码");
    f.press("改动、任务、连接器和用量");
    f.press("任务");
    f.press("用量");
    f.press("改动");
    f.press("收起左侧栏");
    f.press("展开左侧栏");
    f.press("收起");
    // Menus.
    f.press("默认模型");
    let at = f.mouse;
    f.go(at - egui::vec2(0.0, 120.0));
    f.go(at - egui::vec2(0.0, 190.0));
    f.click(Pos2::new(700.0, 200.0));
    // Settings: pages, switches and a dialog.
    f.press("账号和设置");
    f.press("设置");
    f.press("展开");
    f.press("收起");
    f.press("人格");
    f.press("查看");
    f.rest(0.6);
    f.click(Pos2::new(1130.0, 740.0));
    for p in ["模型", "技能和插件", "通用"] { f.press(p) }
    f.press("返回");
    // A message, a step that opens, and an answer.
    f.go(Pos2::new(760.0, 520.0));
    let c = f.s.app.chat().unwrap();
    c.items.push(Item::User(by("把导入改成一次读完，再补一个测试", "Read the import in one go and add a test").into(), 0));
    c.busy = true;
    f.rest(1.0);
    f.s.app.chat().unwrap().items.push(Item::Tool { id: "t".into(), name: "Edit".into(), detail: "src/import.rs".into(), body: "-for line in file.lines() {\n+let all = std::fs::read_to_string(path)?;\n+for line in all.lines() {".into(), out: String::new(), ok: None, open: false });
    f.rest(0.8);
    if let Some(Item::Tool { ok, .. }) = f.s.app.chat().unwrap().items.last_mut() { *ok = Some(true) }
    f.rest(0.4);
    let r = f.s.shown_at("src/import.rs");
    f.click(r);
    f.click(r);
    f.s.app.chat().unwrap().items.push(Item::Reply(String::new()));
    let text = by("导入现在一次读完整个文件，不再逐行打开。\n\n- 读不到文件时会说明原因\n- 新的测试覆盖空文件和最后一行没有换行的情况", "The import now reads the whole file at once.\n\n- It says why when a file can't be read\n- A new test covers empty files and a last line without a line break");
    for (i, c) in text.chars().enumerate() {
        if let Some(Item::Reply(t)) = f.s.app.chat().unwrap().items.last_mut() { t.push(c) }
        if i % 2 == 0 { f.rest(f.s.step.max(1.0 / 30.0) * 1.01) }
    }
    f.s.app.chat().unwrap().busy = false;
    f.rest(1.2);
}

/// Draws what the README shows, for bench/pictures.py: the real screens with made-up conversations.
#[test]
fn pictures_for_the_readme() {
    let Some(dir) = std::env::var_os("RUSEL_PICTURES").map(std::path::PathBuf::from) else { return };
    use crate::settings::Page;
    let shoot = |s: &mut Screen, name: &str| {
        let mut out = s.settle();
        // The checks and their stand-in run here, so the memory shown at the bottom left means nothing.
        out.shapes.retain(|c| !matches!(&c.shape, Shape::Text(t) if t.galley.text().starts_with(by("界面 ", "App "))));
        let look = s.look(&out);
        let shapes = std::mem::take(&mut out.shapes);
        let picture = s.paint(&out, shapes);
        save(&picture, [look.width, look.height], &dir.join(format!("{name}.png")));
    };
    // Code: a change that waits for an OK, while others work.
    let mut s = Screen::new([1160.0, 740.0], 1.5, true);
    s.app.show(true, false);
    s.until("没有读到历史对话", |s| s.app.past.values().filter(|v| !v.is_empty()).count() == 2);
    let folders = s.app.sh.saved.folders.clone();
    for (n, text) in [(1, by("修复地图缩放时的闪烁", "Fix the flicker when zooming")), (0, by("发布新版本", "Publish the new version")), (0, by("导入大文件会卡死，帮我修一下", "Large files freeze the import. Can you fix it?"))] {
        s.app.new_chat(folders[n].clone());
        s.say(text);
        s.until("还没开始", |s| s.app.chat().unwrap().items.iter().any(|i| matches!(i, crate::chat::Item::Tool { .. })));
    }
    s.until("没有等到权限确认", |s| s.says("允许一次"));
    shoot(&mut s, "code");
    shell::App::on_exit(&mut s.app);

    // Chat, in light.
    let mut s = Screen::new([960.0, 720.0], 1.5, false);
    s.app.show(false, false);
    s.app.new_chat(crate::store::talk_dir());
    s.say(by("周末想带五岁的孩子去海边玩两天，帮我排一下。", "Two days by the sea with a five-year-old. Can you plan it?"));
    s.until("聊天没有回答完", |s| !s.app.chat().unwrap().busy && s.app.chat().unwrap().items.len() > 2);
    shoot(&mut s, "chat");
    shell::App::on_exit(&mut s.app);

    let mut s = Screen::new([960.0, 720.0], 1.5, true);
    s.app.show(false, false);
    for l in ["line-1", "line-2", "line-3"] {
        s.app.sh.keys.insert(l.into(), "sk-test-123456".into());
    }
    let open = |s: &mut Screen, p: Page| {
        s.app.open_settings(p);
        s.until("设置页没有读完", |s| s.app.set.as_ref().is_some_and(|x| x.version.is_some()) && !s.says("正在读取…"));
    };
    open(&mut s, Page::Persona);
    s.press_all("编程");
    shoot(&mut s, "personas");
    open(&mut s, Page::Model);
    s.press("默认模型");
    s.press("Opus");
    shoot(&mut s, "models");
    s.key(Key::Escape);
    s.app.set = None;
    s.app.show(true, false);
    s.app.new_chat(folders[1].clone());
    s.press_last("本地");
    shoot(&mut s, "places");
    s.key(Key::Escape);
    open(&mut s, Page::Memory);
    let at = s.app.sh.saved.folders.iter().position(|f| f.ends_with("weather-map")).unwrap();
    s.app.bring = Some(Bring::Pick(vec![
        memo(Kind::Memory, by("claude.ai 的记忆", "claude.ai memory"), "claude.ai", 0), memo(Kind::Personal, by("ChatGPT 的自定义指令", "ChatGPT custom instructions"), "ChatGPT", 0),
        memo(Kind::Personal, by("Codex 的全局指令", "Codex global instructions"), ".codex/AGENTS.md", 0), memo(Kind::Project, "weather-map", by("claude.ai 的项目", "claude.ai project"), 2 + at),
    ]));
    shoot(&mut s, "import");
    s.app.bring = None;
    open(&mut s, Page::Skills);
    s.until("插件目录没有读完", |s| s.app.skills.mine.is_some() && s.app.skills.offers.is_some());
    s.app.skills.address = "https://github.com/example/kit".into();
    s.press_all("查看并安装");
    s.until("没有列出仓库里的东西", |s| s.says("helper"));
    let t = texts(&s.settle().shapes).into_iter().filter(|t| t.text == tr("查看")).nth(1).unwrap();
    s.click(t.ink.center());
    s.until("没有取到内容", |s| s.says("文件总数"));
    s.press_all("SkillSpector 安全检查");
    s.until("没有查出风险", |s| s.says("发现风险，不建议安装"));
    shoot(&mut s, "plugins");
    s.app.skills.pick = None;
    // With a provider of one's own.
    s.app.use_line("line-2");
    open(&mut s, Page::Lines);
    shoot(&mut s, "providers");
    open(&mut s, Page::Usage);
    s.until("没有统计完", |s| s.app.own.ledger.is_some());
    s.app.own.ledger.as_mut().unwrap().models = used(&folders[0]).into_iter().take(2).map(|mut m| { m.talks.truncate(3); m }).collect();
    shoot(&mut s, "usage");
    shell::App::on_exit(&mut s.app);
}

/// One step back takes only the message that was added while Claude worked; one round takes all of it, agents included.
/// The file is what the real Claude Code writes. Its answer to `where` tells from which place it goes on.
#[test]
fn a_step_or_a_round_goes_back() {
    use crate::chat::Item;
    let Some(dir) = out_dir() else { return };
    let mut s = Screen::new([1000.0, 700.0], 1.0, true);
    s.app.show(true, false);
    let folder = s.app.sh.saved.folders[0].clone();
    let id = |n: u32| format!("bbbbbbbb-0000-4000-8000-{n:012}");
    let row = |n: u32, up: u32, kind: &str, content: Value| {
        let mut v = json!({"uuid": id(n), "parentUuid": if up == 0 { Value::Null } else { id(up).into() }, "type": kind, "timestamp": format!("2026-12-24T09:00:{n:02}.000Z"), "isSidechain": false});
        if kind == "attachment" { v["attachment"] = content } else { v["message"] = json!({"role": kind, "id": format!("m{n}"), "content": content}) }
        v.to_string()
    };
    let text = |t: &str| json!([{"type": "text", "text": t}]);
    let call = |n: u32, name: &str| json!([{"type": "tool_use", "id": format!("t{n}"), "name": name, "input": {"description": "look around", "prompt": "x", "command": "ls"}}]);
    let done = |n: u32| json!([{"type": "tool_result", "tool_use_id": format!("t{n}"), "content": "ok"}]);
    let queued = |n: u32, mode: &str, t: &str| json!({"type": "queued_command", "prompt": text(t), "source_uuid": id(n + 50), "commandMode": mode});
    let rows = [
        row(1, 0, "user", text("第一轮的问题")), row(2, 1, "assistant", text("第一轮的回答")),
        row(3, 2, "user", text("第二轮：先查一遍")), row(4, 3, "assistant", call(4, "Agent")), row(5, 4, "user", done(4)),
        row(6, 5, "attachment", json!({"type": "date", "date": "2026-12-24"})),
        row(7, 6, "attachment", queued(7, "task-notification", "agent done")), row(8, 7, "attachment", queued(8, "prompt", "补充：顺便看测试")),
        row(9, 8, "assistant", call(9, "Bash")), row(10, 9, "user", done(9)),
        row(11, 10, "attachment", queued(11, "prompt", "再补充：也看文档\n\n@\"/etc/hostname\"")), row(12, 11, "assistant", text("第二轮的回答")),
    ];
    let session = id(99);
    let file = crate::store::history_dir(&folder).unwrap().join(format!("{session}.jsonl"));
    std::fs::write(&file, rows.join("\n") + "\n").unwrap();
    let open = |s: &mut Screen| {
        let past = crate::store::Past { id: session.clone(), title: "两种撤回".into(), at: std::time::SystemTime::now() };
        let c = crate::chat::Chat::resume(900, folder.clone(), &past, past.title.clone(), &s.app.sh);
        s.app.chats.retain(|c| c.no != 900);
        s.app.chats.push(c);
        s.app.now = Some(900);
        s.settle();
    };
    let said = |s: &mut Screen| s.app.chat().unwrap().items.iter().filter_map(|i| match i { Item::User(t, _) => Some(crate::store::brief(t)), _ => None }).collect::<Vec<_>>();
    let back = |s: &mut Screen, which: &str| {
        s.settle();
        let at = s.app.chat().unwrap().undo.unwrap().center();
        s.click(at);
        s.press(which);
    };
    let ask = |s: &mut Screen| {
        s.app.chat().unwrap().input.clear();
        s.app.chat().unwrap().pictures.clear();
        s.say("where");
        s.until("没有回答", |s| !s.app.chat().unwrap().busy);
        s.app.chat().unwrap().items.iter().rev().find_map(|i| match i { Item::Reply(t) => Some(t.clone()), _ => None }).unwrap()
    };
    let all = ["第一轮的问题", "第二轮：先查一遍", "补充：顺便看测试", "再补充：也看文档"];
    let goes_on = |n: u32| format!("resume={session} at={} fork=False", id(n));

    open(&mut s);
    assert_eq!(said(&mut s), all);
    let at = s.app.chat().unwrap().undo.unwrap().center();
    s.click(at);
    assert!(s.says("“再补充：也看文档”") && s.says("“第二轮：先查一遍”") && s.says("你的话会回到输入框，文件不变"));
    let bad = check(&mut s, "undo-menu", true, true, &dir);
    assert!(bad.is_empty(), "{bad:?}");
    s.key(Key::Escape);

    // Step by step: only the last message, with its file, then the one before.
    back(&mut s, "回退上一步");
    let c = s.app.chat().unwrap();
    assert_eq!((c.input.as_str(), c.pictures.iter().map(|p| p.data.as_str()).collect::<Vec<_>>()), ("再补充：也看文档", vec!["/etc/hostname"]));
    assert_eq!(said(&mut s), all[..3]);
    back(&mut s, "回退上一步");
    let c = s.app.chat().unwrap();
    assert_eq!((c.input.as_str(), c.pictures.len()), ("补充：顺便看测试", 0));
    assert_eq!(said(&mut s), all[..2]);
    assert!(s.app.chat().unwrap().items.iter().any(|i| matches!(i, Item::Tool { name, .. } if name == "Agent")), "the agent's work went too");
    assert_eq!(ask(&mut s), goes_on(5));

    // What is left of the round can go as a whole.
    open(&mut s);
    back(&mut s, "回退上一步");
    s.app.chat().unwrap().input.clear();
    s.app.chat().unwrap().pictures.clear();
    back(&mut s, "回退上一轮");
    assert_eq!(s.app.chat().unwrap().input, "第二轮：先查一遍\n\n补充：顺便看测试");
    assert_eq!(said(&mut s), all[..1]);

    // The whole round at once: nothing typed in it is lost, and nothing of the agent stays.
    open(&mut s);
    back(&mut s, "回退上一轮");
    let c = s.app.chat().unwrap();
    assert_eq!((c.input.as_str(), c.pictures.len()), ("第二轮：先查一遍\n\n补充：顺便看测试\n\n再补充：也看文档", 1));
    assert!(!c.items.iter().any(|i| matches!(i, Item::Tool { .. })) && said(&mut s) == all[..1]);
    assert_eq!(ask(&mut s), goes_on(2));

    // Read again after going on from within the round: what was taken back stays away.
    let more = [row(20, 10, "user", text("换个方向")), row(21, 20, "assistant", text("好"))];
    std::fs::write(&file, rows.iter().chain(&more).cloned().collect::<Vec<_>>().join("\n") + "\n").unwrap();
    open(&mut s);
    assert_eq!(said(&mut s), [all[0], all[1], all[2], "换个方向"]);
    assert!(!s.app.chat().unwrap().items.iter().any(|i| matches!(i, Item::Reply(t) if t == "第二轮的回答")));
    shell::App::on_exit(&mut s.app);
}

/// Whatever is dropped or chosen becomes a card with its name. The path only goes to Claude.
#[test]
fn files_come_along() {
    use crate::chat::Item;
    let Some(dir) = out_dir() else { return };
    let mut s = Screen::new([1000.0, 700.0], 1.0, true);
    s.app.show(true, false);
    let folder = s.app.sh.saved.folders[0].clone();
    s.app.new_chat(folder);
    s.settle();
    let from = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("别处");
    std::fs::create_dir_all(from.join("资料 夹")).unwrap();
    let names = ["会议 记录.docx", "数据.xlsx", "main.rs", "资料 夹"];
    names[..3].iter().for_each(|n| std::fs::write(from.join(n), "x").unwrap());
    let drop = |s: &mut Screen, names: &[&str]| {
        s.held = names.iter().map(|n| egui::HoveredFile { path: Some(from.join(n)), ..Default::default() }).collect();
        assert!(s.says("松开鼠标，添加到对话"));
        s.held.clear();
        s.dropped = names.iter().map(|n| egui::DroppedFile { path: Some(from.join(n)), ..Default::default() }).collect();
        s.settle();
    };
    let home = from.to_string_lossy().into_owned();
    drop(&mut s, &names);
    drop(&mut s, &names[..1]);
    assert_eq!(s.app.chat().unwrap().pictures.len(), 4, "the same file twice");
    assert!(s.app.chat().unwrap().input.is_empty() && names.iter().all(|n| s.says(n)) && !s.says(&home));
    let mut bad = check(&mut s, "files-in-the-box", true, false, &dir);
    // Files alone are a message.
    s.app.chat().unwrap().focus = true;
    s.settle();
    s.key(Key::Enter);
    s.until("没有回答", |s| s.app.chat().unwrap().items.len() > 1 && !s.app.chat().unwrap().busy);
    let sent = |s: &mut Screen| s.app.chat().unwrap().items.iter().rev().find_map(|i| match i { Item::User(t, _) => Some(t.clone()), _ => None }).unwrap();
    assert_eq!(sent(&mut s), names.iter().map(|n| format!("@\"{home}/{n}\"")).collect::<Vec<_>>().join("\n"));
    assert!(s.app.chat().unwrap().title.starts_with("会议 记录.docx") && !s.says(&home));

    // With words, and gone before it was sent.
    drop(&mut s, &names[2..3]);
    std::fs::remove_file(from.join("main.rs")).unwrap();
    s.app.chat().unwrap().input = "run".into();
    s.app.chat().unwrap().focus = true;
    s.settle();
    s.key(Key::Enter);
    assert!(s.says("找不到“main.rs”") && s.app.chat().unwrap().input == "run");
    s.app.chat().unwrap().pictures.clear();
    drop(&mut s, &names[1..2]);
    s.app.chat().unwrap().input = "看一下这个表".into();
    s.app.chat().unwrap().focus = true;
    s.settle();
    s.key(Key::Enter);
    s.until("没有回答", |s| !s.app.chat().unwrap().busy);
    assert_eq!(sent(&mut s), format!("看一下这个表\n\n@\"{home}/数据.xlsx\""));
    let at = Pos2::new(s.size.x * 0.6, s.size.y * 0.4);
    s.frame(vec![Event::PointerMoved(at)]);
    s.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 9000.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }]);
    bad.extend(check(&mut s, "files-sent", true, false, &dir));
    assert!(bad.is_empty(), "{bad:?}");

    // Taken back, they are cards again.
    let at = s.app.chat().unwrap().undo.unwrap().center();
    s.click(at);
    s.press("回退上一步");
    let c = s.app.chat().unwrap();
    assert_eq!((c.input.as_str(), c.pictures.len(), c.pictures[0].name.as_str()), ("看一下这个表", 1, "数据.xlsx"));
    shell::App::on_exit(&mut s.app);
}

/// Every letter in view has to be in the picture. The renderer leaves out a whole batch once a box in it is too tall.
#[test]
fn long_messages_stay() {
    use crate::chat::Item;
    if std::env::var_os("RUSEL_UI_OUT").is_none() {
        return;
    }
    let lines = |n: usize| (1..=n).map(|i| format!("{i} 行：ab①★12３")).collect::<Vec<_>>().join("\n");
    // More different characters than the picture of all characters once held; that made every frame take seconds.
    let many: String = (0..12_500).map(|i| char::from_u32(0x4e00 + i).unwrap()).collect();
    for (scale, texts_of) in [(1.0, vec![lines(3000), many]), (1.5, vec![lines(400), lines(9)]), (2.0, vec![lines(300), format!("```\n{}\n```", lines(700))])] {
        let mut s = Screen::new([1000.0, 640.0], scale, true);
        s.app.show(true, false);
        let folder = s.app.sh.saved.folders[0].clone();
        s.app.new_chat(folder);
        s.app.chat().unwrap().items = vec![Item::User("第一句".into(), 0), Item::Reply("好的，**这是**回答。".into())];
        for t in texts_of {
            let quote = format!("> {}\n\n```\n{}\n```\n\n说完了。", lines(500).replace('\n', "\n> "), lines(500));
            s.app.chat().unwrap().items.extend([Item::User(t, 0), Item::Reply(quote)]);
        }
        let look = |s: &mut Screen, place: &str| {
            let mut out = s.settle();
            let shapes = std::mem::take(&mut out.shapes);
            let all = texts(&shapes);
            let w = s.look(&out).width;
            let picture = s.paint(&out, shapes);
            assert!(s.ctx.fonts(|f| f.font_atlas_fill_ratio()) < 0.7, "the picture of all characters is nearly full");
            let mut seen = 0;
            for t in &all {
                let view = t.clip.shrink(24.0).intersect(Rect::from_min_size(Pos2::ZERO, s.size).shrink(24.0));
                for (at, _, _) in t.glyphs.iter().filter(|g| view.contains(g.0)).step_by(7) {
                    // Around the letter's middle lie at least two shades, unless it is missing.
                    let (x, y) = ((at.x * scale) as usize, (at.y * scale) as usize);
                    let r = (9.0 * scale) as usize;
                    let around = (y - r..y + r).flat_map(|y| picture[y * w + x - r..y * w + x + r].iter());
                    let light = around.map(|p| p >> 8 & 255);
                    let (low, high) = (light.clone().min().unwrap(), light.max().unwrap());
                    assert!(high - low > 40, "{place}, scale {scale}: nothing painted at {at:?} for {}", short(&t.text));
                    seen += 1;
                }
            }
            assert!(seen > 40, "{place}: only {seen} letters in view");
        };
        look(&mut s, "bottom");
        for k in 0..12 {
            let at = Pos2::new(s.size.x * 0.6, s.size.y * 0.4);
            let by = if k == 0 { 500.0 } else { 7000.0 };
            s.frame(vec![Event::PointerMoved(at)]);
            s.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, by), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }]);
            look(&mut s, &format!("step {k}"));
        }
        let t = Instant::now();
        s.frame(vec![]);
        assert!(t.elapsed() < Duration::from_secs(2), "a frame takes {:?}", t.elapsed());
    }
}
