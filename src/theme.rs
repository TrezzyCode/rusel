//! Colours, fonts, icons and the few controls the whole window shares.
pub use crate::motion::{arrow, follow, mix, fade_in, touch, wash};
use egui::{pos2, vec2, Color32, FontFamily, FontId, Rect, Response, RichText, Sense, Stroke, Ui};

pub const CLAY: Color32 = Color32::from_rgb(183, 87, 57);
const CLAY_OVER: Color32 = Color32::from_rgb(166, 75, 47);
/// Of the sign and the program icon only.
const RUST: Color32 = Color32::from_rgb(163, 67, 31);
pub const CREAM: Color32 = Color32::from_rgb(255, 252, 246);

#[derive(Clone, Copy)]
pub struct Look {
    pub ink: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub red: Color32,
    pub green: Color32,
    /// Panels over the light behind the window.
    pub glass: Color32,
    pub edge: Color32,
    pub sheen: Color32,
    pub shade: Color32,
    /// Quiet fill for hover, selection and the user's own messages.
    pub soft: Color32,
    pub code: Color32,
    pub line: Color32,
    pub menu: Color32,
    pub add: Color32,
    pub del: Color32,
}

pub fn look(ui: &Ui) -> Look {
    look_for(ui.visuals().dark_mode)
}

pub fn look_for(dark: bool) -> Look {
    let c = Color32::from_rgb;
    let a = Color32::from_rgba_unmultiplied;
    if dark {
        Look {
            ink: c(240, 237, 229), dim: c(195, 189, 177), accent: c(228, 141, 109), red: c(241, 146, 128), green: c(143, 193, 134),
            glass: a(255, 246, 236, 12), edge: a(255, 246, 236, 26), sheen: a(255, 250, 244, 46), shade: Color32::from_black_alpha(60),
            soft: a(255, 246, 236, 20), code: a(0, 0, 0, 66), line: a(255, 246, 236, 22), menu: c(47, 45, 42),
            add: a(120, 190, 110, 38), del: a(230, 110, 90, 40),
        }
    } else {
        Look {
            ink: c(41, 38, 34), dim: c(92, 86, 77), accent: c(170, 76, 45), red: c(170, 48, 32), green: c(48, 104, 52),
            glass: a(255, 254, 250, 150), edge: a(255, 255, 255, 220), sheen: a(255, 255, 255, 255), shade: a(96, 66, 44, 26),
            soft: a(112, 82, 54, 24), code: a(255, 254, 250, 170), line: a(96, 70, 46, 34), menu: c(252, 250, 245),
            add: a(70, 150, 70, 34), del: a(200, 70, 50, 30),
        }
    }
}

/// claude.ai's own background, so the window around the chat page looks like part of it.
pub fn page_color(dark: bool) -> Color32 {
    if dark { Color32::from_rgb(25, 25, 25) } else { Color32::from_rgb(250, 249, 245) }
}

/// claude.ai's sidebar, continued through the title bar so both read as one frame, and its divider.
/// The dark values are measured from the page; the light ones are an approximation.
pub fn frame_colors(dark: bool) -> (Color32, Color32) {
    if dark {
        (Color32::from_rgb(31, 31, 31), Color32::from_rgb(48, 48, 48))
    } else {
        (Color32::from_rgb(245, 244, 239), Color32::from_rgb(226, 224, 216))
    }
}

/// Plain greys that sit on claude.ai's background, for the controls around the chat page.
pub fn page_look(dark: bool) -> Look {
    let mut l = look_for(dark);
    let a = Color32::from_rgba_unmultiplied;
    if dark {
        l.ink = Color32::from_rgb(245, 244, 239);
        l.dim = Color32::from_rgb(160, 159, 153);
        l.soft = a(255, 255, 255, 14);
        l.line = a(255, 255, 255, 22);
        l.menu = Color32::from_rgb(48, 48, 46);
    } else {
        l.ink = Color32::from_rgb(31, 30, 29);
        l.dim = Color32::from_rgb(102, 101, 95);
        l.soft = a(0, 0, 0, 12);
        l.line = a(0, 0, 0, 22);
        l.menu = Color32::WHITE;
    }
    l
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// A soft shadow around `r`. Rings outside it only, because a filled one would show through the glass.
pub fn shadow(r: Rect, radius: u8, l: &Look) -> Vec<egui::Shape> {
    const N: i32 = 7;
    (0..N).map(|i| {
        let k = 1.0 - i as f32 / N as f32;
        let grow = 1.0 + 2.0 * i as f32;
        let at = r.expand(grow).translate(vec2(0.0, 0.35 * i as f32));
        egui::Shape::rect_stroke(at, radius as f32 + grow, Stroke::new(2.0_f32, l.shade.gamma_multiply(0.62 * k * k)), egui::StrokeKind::Middle)
    }).collect()
}

/// Draws a glass panel: tint, soft shadow below, thin rim that is brightest along the top.
pub fn glass(ui: &Ui, r: Rect, radius: u8, l: &Look) {
    let p = ui.painter();
    p.add(egui::Shape::Vec(shadow(r, radius, l)));
    p.rect(r, radius, l.glass, Stroke::new(1.0_f32, l.edge), egui::StrokeKind::Inside);
    let k = radius as f32;
    p.hline(r.left() + k..=r.right() - k, r.top() + 0.5, Stroke::new(1.0_f32, l.sheen));
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Laptop, Cloud, Machine, Plus, Folder, Send, Stop, Close, Min, Max, Down, Right, Left, Check, Search, Gear, Copy, Terminal, Globe, Key, Mail, Side, Shield, Chart, Export, Import, Face, Link, Info, Fold, More, Plug, Undo, Branch, File,
}

pub fn icon(p: &egui::Painter, center: egui::Pos2, size: f32, i: Icon, color: Color32) {
    // Drawn on a 16 by 16 grid with one line weight.
    let k = size / 16.0;
    let o = center - vec2(8.0, 8.0) * k;
    let at = |x: f32, y: f32| o + vec2(x, y) * k;
    let st = Stroke::new(1.35 * k.max(0.9), color);
    let line = |pts: &[(f32, f32)]| {
        p.add(egui::Shape::line(pts.iter().map(|&(x, y)| at(x, y)).collect(), st));
    };
    let shut = |pts: &[(f32, f32)]| {
        p.add(egui::Shape::closed_line(pts.iter().map(|&(x, y)| at(x, y)).collect(), st));
    };
    let ring = |x: f32, y: f32, r: f32| {
        p.circle_stroke(at(x, y), r * k, st);
    };
    let frame = |a: f32, b: f32, c: f32, d: f32, r: f32| {
        p.rect_stroke(Rect::from_min_max(at(a, b), at(c, d)), r * k, st, egui::StrokeKind::Middle);
    };
    match i {
        Icon::Laptop => { frame(3.2, 3.4, 12.8, 10.4, 1.2); line(&[(1.6, 12.8), (14.4, 12.8)]) }
        Icon::Cloud => shut(&[(4.4, 12.4), (2.6, 11.6), (1.9, 9.8), (2.7, 8.0), (4.5, 7.2), (5.2, 5.0), (7.2, 3.7), (9.6, 4.0), (11.2, 5.7), (11.5, 7.4), (13.3, 8.0), (14.1, 9.7), (13.4, 11.6), (11.7, 12.4)]),
        Icon::Machine => { frame(2.6, 2.8, 13.4, 7.4, 1.2); frame(2.6, 8.6, 13.4, 13.2, 1.2); for y in [5.1, 10.9] { p.circle_filled(at(5.0, y), 0.9 * k, color); } }
        Icon::Plus => { line(&[(8.0, 3.0), (8.0, 13.0)]); line(&[(3.0, 8.0), (13.0, 8.0)]) }
        Icon::Folder => shut(&[(2.0, 4.0), (6.0, 4.0), (7.6, 5.8), (14.0, 5.8), (14.0, 12.6), (2.0, 12.6)]),
        Icon::File => { shut(&[(3.6, 2.2), (9.2, 2.2), (12.4, 5.4), (12.4, 13.8), (3.6, 13.8)]); line(&[(9.2, 2.2), (9.2, 5.4), (12.4, 5.4)]) }
        Icon::Send => { line(&[(8.0, 13.0), (8.0, 3.4)]); line(&[(3.8, 7.4), (8.0, 3.2), (12.2, 7.4)]) }
        Icon::Stop => { p.rect_filled(Rect::from_min_max(at(4.2, 4.2), at(11.8, 11.8)), 1.5 * k, color); }
        Icon::Close => { line(&[(4.0, 4.0), (12.0, 12.0)]); line(&[(12.0, 4.0), (4.0, 12.0)]) }
        Icon::Min => line(&[(3.5, 8.0), (12.5, 8.0)]),
        Icon::Max => frame(3.4, 3.4, 12.6, 12.6, 1.0),
        Icon::Down => line(&[(4.6, 6.4), (8.0, 9.8), (11.4, 6.4)]),
        Icon::Right => line(&[(6.4, 4.6), (9.8, 8.0), (6.4, 11.4)]),
        Icon::Left => line(&[(9.6, 4.6), (6.2, 8.0), (9.6, 11.4)]),
        Icon::Check => line(&[(3.4, 8.4), (6.6, 11.6), (12.8, 4.8)]),
        Icon::Search => { ring(7.0, 7.0, 4.2); line(&[(10.2, 10.2), (13.4, 13.4)]) }
        Icon::Gear => { ring(8.0, 8.0, 2.2); for n in 0..8 { let a = n as f32 * std::f32::consts::FRAC_PI_4; let d = vec2(a.cos(), a.sin()); p.line_segment([at(8.0, 8.0) + d * 4.2 * k, at(8.0, 8.0) + d * 6.2 * k], st); } }
        Icon::Copy => { frame(5.6, 5.6, 13.0, 13.0, 1.6); line(&[(3.2, 10.0), (3.2, 3.2), (10.0, 3.2)]) }
        Icon::Terminal => { frame(1.8, 3.0, 14.2, 13.0, 1.8); line(&[(4.6, 6.2), (6.6, 8.0), (4.6, 9.8)]); line(&[(8.4, 10.0), (11.2, 10.0)]) }
        Icon::Globe => { ring(8.0, 8.0, 5.8); line(&[(2.2, 8.0), (13.8, 8.0)]); p.add(egui::Shape::ellipse_stroke(at(8.0, 8.0), vec2(2.6, 5.8) * k, st)); }
        Icon::Key => { ring(5.2, 10.6, 2.8); line(&[(7.2, 8.6), (13.0, 2.8)]); line(&[(10.6, 5.2), (12.6, 7.2)]) }
        Icon::Mail => { frame(2.0, 3.6, 14.0, 12.4, 1.4); line(&[(2.6, 4.6), (8.0, 8.8), (13.4, 4.6)]) }
        Icon::Side => { frame(2.0, 3.0, 14.0, 13.0, 1.8); line(&[(10.0, 3.0), (10.0, 13.0)]) }
        Icon::Fold => { frame(2.0, 3.0, 14.0, 13.0, 1.8); line(&[(6.0, 3.0), (6.0, 13.0)]) }
        Icon::More => for x in [3.6, 8.0, 12.4] { p.circle_filled(at(x, 8.0), 1.15 * k, color); },
        // Blocks, with room for one more.
        Icon::Plug => { frame(2.4, 2.4, 7.0, 7.0, 1.2); frame(2.4, 9.0, 7.0, 13.6, 1.2); frame(9.0, 9.0, 13.6, 13.6, 1.2); line(&[(11.3, 2.2), (11.3, 7.2)]); line(&[(8.8, 4.7), (13.8, 4.7)]) }
        Icon::Shield => shut(&[(8.0, 2.0), (13.0, 3.8), (13.0, 8.0), (11.4, 11.4), (8.0, 14.0), (4.6, 11.4), (3.0, 8.0), (3.0, 3.8)]),
        Icon::Export => { line(&[(8.0, 2.6), (8.0, 9.6)]); line(&[(5.2, 5.2), (8.0, 2.4), (10.8, 5.2)]); line(&[(2.8, 9.0), (2.8, 13.2), (13.2, 13.2), (13.2, 9.0)]) }
        Icon::Import => { line(&[(8.0, 2.4), (8.0, 9.4)]); line(&[(5.2, 6.8), (8.0, 9.6), (10.8, 6.8)]); line(&[(2.8, 9.0), (2.8, 13.2), (13.2, 13.2), (13.2, 9.0)]) }
        Icon::Face => { ring(8.0, 8.0, 5.8); line(&[(5.4, 9.6), (6.5, 10.7), (8.0, 11.1), (9.5, 10.7), (10.6, 9.6)]); for x in [6.0, 10.0] { p.circle_filled(at(x, 6.6), 0.9 * k, color); } }
        Icon::Link => { ring(4.2, 8.0, 2.2); ring(11.8, 4.2, 2.0); ring(11.8, 11.8, 2.0); line(&[(6.2, 7.0), (10.0, 5.1)]); line(&[(6.2, 9.0), (10.0, 10.9)]) }
        Icon::Info => { ring(8.0, 8.0, 5.8); line(&[(8.0, 4.8), (8.0, 8.8)]); p.circle_filled(at(8.0, 11.2), 0.9 * k, color); }
        Icon::Undo => { line(&[(6.2, 2.8), (3.0, 6.0), (6.2, 9.2)]); line(&[(3.2, 6.0), (9.6, 6.0), (11.4, 6.6), (12.6, 7.9), (13.0, 9.6), (12.6, 11.3), (11.4, 12.6), (9.6, 13.2), (6.4, 13.2)]) }
        Icon::Branch => { ring(4.4, 3.8, 1.8); ring(4.4, 12.2, 1.8); ring(11.6, 4.6, 1.8); line(&[(4.4, 5.6), (4.4, 10.4)]); line(&[(11.6, 6.4), (11.2, 7.8), (10.0, 8.6), (6.0, 9.0), (4.8, 9.8)]) }
        Icon::Chart => { line(&[(3.6, 13.0), (3.6, 8.4)]); line(&[(8.0, 13.0), (8.0, 3.4)]); line(&[(12.4, 13.0), (12.4, 6.0)]) }
    }
}

pub fn focus(ui: &Ui, r: &Response, radius: u8, l: &Look) {
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.expand(1.0), radius + 1, Stroke::new(1.5_f32, l.accent), egui::StrokeKind::Outside);
    }
}

fn named(r: Response, text: &str) -> Response {
    let on = r.enabled();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, on, text));
    r
}

/// Square button with an icon only; `tip` names it.
pub fn icon_button(ui: &mut Ui, i: Icon, size: f32, tip: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let l = look(ui);
    let over = wash(ui, &resp, r, 7, l.soft, false);
    icon(ui.painter(), r.center(), 16.0, i, mix(l.dim, l.ink, over));
    focus(ui, &resp, 7, &l);
    named(resp, tip).on_hover_text(tip)
}

/// Round clay button for the one main action.
pub fn round_button(ui: &mut Ui, i: Icon, on: bool, tip: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), if on { Sense::click() } else { Sense::hover() });
    let l = look(ui);
    let (over, down) = touch(&resp);
    let fill = if on { mix(CLAY, CLAY_OVER, over) } else { l.soft };
    ui.painter().circle_filled(r.center(), 16.0 - down, fill);
    icon(ui.painter(), r.center(), 16.0, i, if on { CREAM } else { l.dim });
    focus(ui, &resp, 16, &l);
    named(resp, tip).on_hover_text(tip)
}

/// Full-width row: icon, text cut to fit, optional trailing room.
pub fn row(ui: &mut Ui, i: Option<Icon>, text: &str, selected: bool, room: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let l = look(ui);
    let ((over, down), lit) = (touch(&resp), follow(ui.ctx(), resp.id.with("lit"), selected));
    let much = lit.max(over * (0.6 + 0.5 * down));
    if much > 0.0 {
        ui.painter().rect_filled(r, 8, l.soft.gamma_multiply(much));
    }
    let mut x = r.left() + 10.0;
    if let Some(i) = i {
        icon(ui.painter(), pos2(x + 7.0, r.center().y), 15.0, i, l.dim);
        x += 24.0;
    }
    let g = cut(ui, text, FontId::proportional(14.0), l.ink, r.right() - 10.0 - room - x);
    ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, l.ink);
    focus(ui, &resp, 8, &l);
    named(resp, text)
}

pub fn cut(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.lines().next().unwrap_or("").into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Text button. `main` fills it with clay.
pub fn button(ui: &mut Ui, i: Option<Icon>, text: &str, main: bool, width: Option<f32>, height: f32) -> Response {
    let l = look(ui);
    let color = if main { CREAM } else { l.ink };
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(14.0), color);
    let inner = g.size().x + if i.is_some() { 24.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(width.unwrap_or(inner + 28.0), height), Sense::click());
    let (over, down) = touch(&resp);
    let fill = if main { mix(CLAY, CLAY_OVER, over) } else { mix(l.glass, l.soft, over) };
    let rim = if main { Color32::TRANSPARENT } else { l.line };
    ui.painter().rect(r.shrink(down), 9, fill, Stroke::new(1.0_f32, rim), egui::StrokeKind::Inside);
    let mut x = r.center().x - inner / 2.0;
    if let Some(i) = i {
        icon(ui.painter(), pos2(x + 8.0, r.center().y), 16.0, i, color);
        x += 24.0;
    }
    ui.painter().galley_with_override_text_color(pos2(x, r.center().y - g.size().y / 2.0), g, color);
    focus(ui, &resp, 9, &l);
    named(resp, text)
}

/// One of several to pick from. Marked by its frame, so the main button stays the only filled one.
pub fn option(ui: &mut Ui, text: &str, on: bool) -> Response {
    let l = look(ui);
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(13.5), if on { l.accent } else { l.ink });
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 24.0, 30.0), Sense::click());
    let rim = if on { Stroke::new(1.5_f32, l.accent) } else { Stroke::new(1.0_f32, l.line) };
    let (over, down) = touch(&resp);
    ui.painter().rect(r.shrink(down), 15, mix(l.glass, l.soft, over), rim, egui::StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, l.ink);
    focus(ui, &resp, 15, &l);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, text));
    resp
}

/// A quiet action inside a card.
pub fn text_button(ui: &mut Ui, text: &str) -> Response {
    let l = look(ui);
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(13.0), l.ink);
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(16.0, 10.0), Sense::click());
    wash(ui, &resp, r, 7, l.soft, false);
    ui.painter().galley(r.center() - g.size() / 2.0, g, l.ink);
    focus(ui, &resp, 7, &l);
    named(resp, text)
}

pub fn chip_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.into(), FontId::proportional(11.5), Color32::WHITE).size().x + 12.0
}

/// A small label in a frame, starting at `at`, its left middle.
pub fn chip(ui: &Ui, at: egui::Pos2, text: &str, lit: bool) {
    let l = look(ui);
    let c = if lit { l.accent } else { l.dim };
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(11.5), c);
    let r = Rect::from_min_size(at - vec2(0.0, 9.0), vec2(g.size().x + 12.0, 18.0));
    ui.painter().rect_stroke(r, 6, Stroke::new(1.0_f32, c.gamma_multiply(0.5)), egui::StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, c);
}

/// The square that shows a yes or no. `id` is what it belongs to.
pub fn tick_box(ui: &Ui, id: egui::Id, center: egui::Pos2, on: bool) {
    let l = look(ui);
    let v = follow(ui.ctx(), id.with("tick"), on);
    let b = Rect::from_center_size(center, vec2(18.0, 18.0));
    ui.painter().rect(b, 5, mix(l.code, CLAY, v), Stroke::new(1.0_f32, mix(l.dim, CLAY, v)), egui::StrokeKind::Inside);
    if v > 0.0 {
        icon(ui.painter(), b.center(), 14.0 * (0.6 + 0.4 * v), Icon::Check, Color32::WHITE.gamma_multiply(v));
    }
}

/// A yes or no, with what it means under it.
pub fn tick(ui: &mut Ui, on: &mut bool, title: &str, about: &str) {
    let l = look(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if about.is_empty() { 32.0 } else { 44.0 }), Sense::click());
    wash(ui, &resp, r, 8, l.soft, false);
    if resp.clicked() {
        *on = !*on;
    }
    tick_box(ui, resp.id, pos2(r.left() + 14.0, r.center().y), *on);
    let g = cut(ui, title, FontId::proportional(14.0), l.ink, r.width() - 40.0);
    ui.painter().galley(pos2(r.left() + 32.0, if about.is_empty() { r.center().y - g.size().y / 2.0 } else { r.top() + 4.0 }), g, l.ink);
    let g = cut(ui, about, FontId::proportional(12.0), l.dim, r.width() - 40.0);
    ui.painter().galley(pos2(r.left() + 32.0, r.top() + 24.0), g, l.dim);
    focus(ui, &resp, 8, &l);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *on, title));
}

/// Small text control that opens a menu.
pub fn picker(ui: &mut Ui, i: Option<Icon>, text: &str, warn: bool) -> Response {
    let l = look(ui);
    let c = if warn { l.red } else { l.dim };
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(13.0), c);
    let lead = if i.is_some() { 20.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + lead + 32.0, 28.0), Sense::click());
    wash(ui, &resp, r, 8, l.soft, false);
    if let Some(i) = i {
        icon(ui.painter(), pos2(r.left() + 16.0, r.center().y), 14.0, i, c);
    }
    let y = r.center().y - g.size().y / 2.0;
    ui.painter().galley(pos2(r.left() + 8.0 + lead, y), g, c);
    icon(ui.painter(), pos2(r.right() - 12.0, r.center().y), 12.0, Icon::Down, c);
    focus(ui, &resp, 8, &l);
    named(resp, text)
}

/// One line of a menu, with an explanation under it.
pub fn choice(ui: &mut Ui, on: bool, title: &str, about: &str) -> bool {
    choice_with(ui, None, on, title, about)
}

pub fn choice_with(ui: &mut Ui, i: Option<Icon>, on: bool, title: &str, about: &str) -> bool {
    let hit = entry(ui, i, on, title, about);
    if hit {
        ui.close();
    }
    hit
}

/// The same outside a menu: whatever it is in stays open.
pub fn entry(ui: &mut Ui, i: Option<Icon>, on: bool, title: &str, about: &str) -> bool {
    let l = look(ui);
    let w = ui.available_width();
    let h = if about.is_empty() { 30.0 } else { 46.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    wash(ui, &resp, r, 7, l.soft, resp.has_focus());
    let lead = if i.is_some() { 24.0 } else { 0.0 };
    if let Some(i) = i {
        icon(ui.painter(), pos2(r.left() + 17.0, if about.is_empty() { r.center().y } else { r.top() + 14.0 }), 15.0, i, l.dim);
    }
    let x = r.left() + 10.0 + lead;
    let room = r.width() - 40.0 - lead;
    let g = cut(ui, title, FontId::proportional(14.0), l.ink, room);
    let y = if about.is_empty() { r.center().y - g.size().y / 2.0 } else { r.top() + 5.0 };
    let resp = if g.elided { resp.on_hover_text(title) } else { resp };
    ui.painter().galley(pos2(x, y), g, l.ink);
    if !about.is_empty() {
        let g = cut(ui, about, FontId::proportional(12.0), l.dim, room);
        ui.painter().galley(pos2(x, r.top() + 25.0), g, l.dim);
    }
    if on {
        icon(ui.painter(), pos2(r.right() - 16.0, r.center().y), 14.0, Icon::Check, l.accent);
    }
    named(resp, title).clicked()
}

/// One line of a menu that opens another menu beside it.
pub fn submenu(ui: &mut Ui, i: Icon, title: &str, add: impl FnOnce(&mut Ui)) {
    let l = look(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    wash(ui, &resp, r, 7, l.soft, resp.has_focus());
    icon(ui.painter(), pos2(r.left() + 17.0, r.center().y), 15.0, i, l.dim);
    let g = cut(ui, title, FontId::proportional(14.0), l.ink, r.width() - 64.0);
    ui.painter().galley(pos2(r.left() + 34.0, r.center().y - g.size().y / 2.0), g, l.ink);
    icon(ui.painter(), pos2(r.right() - 16.0, r.center().y), 12.0, Icon::Right, l.dim);
    let resp = named(resp, title);
    egui::containers::menu::SubMenu::new().show(ui, &resp, |ui| {
        ui.set_width(270.0);
        add(ui);
    });
}

pub fn small(text: impl Into<String>, c: Color32) -> RichText {
    RichText::new(text).size(12.0).color(c)
}

/// Rusel's sign, an R written in one line. Same shape as assets/logo/icon.svg.
pub fn mark(ui: &Ui, center: egui::Pos2, size: f32) {
    let p = ui.painter();
    p.rect_filled(Rect::from_center_size(center, vec2(size, size)), (size * 0.24) as u8, RUST);
    let k = size * 0.83 / 256.0;
    let at = |x: f32, y: f32| center + vec2(x - 128.0, y - 128.0) * k;
    let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| (0..=16).map(move |i| {
        let a = (from + (to - from) * i as f32 / 16.0).to_radians();
        at(x + r * a.cos(), y + r * a.sin())
    });
    let (start, turn, end) = (at(64.0, 208.0), at(116.0, 140.0), at(192.0, 208.0));
    let bow = [start].into_iter().chain(arc(112.0, 96.0, 48.0, 180.0, 270.0)).chain(arc(146.0, 94.0, 46.0, -90.0, 90.0)).chain([turn]).collect();
    let pen = Stroke::new(32.0 * k, CREAM);
    p.add(egui::Shape::line(bow, pen));
    p.line_segment([turn, end], pen);
    for c in [start, turn, end] {
        p.circle_filled(c, 16.0 * k, CREAM);
    }
}

/// A line of text over the user's shoulder: +/- lines of a diff in colour, else code.
pub fn diff_text(ui: &mut Ui, body: &str) {
    let l = look(ui);
    let is_diff = body.lines().all(|x| x.is_empty() || x == "…" || x.starts_with(['+', '-', ' ']));
    code_text(ui, body, 12.5, l.ink, |line| match line.chars().next() {
        Some('+') if is_diff => l.add,
        Some('-') if is_diff => l.del,
        _ => Color32::TRANSPARENT,
    });
}

/// Code or output that may be thousands of lines long. Laying out a line takes far more memory than
/// its text, so only the parts near the visible area are laid out; the rest is empty space.
pub fn code_text(ui: &mut Ui, text: &str, size: f32, color: Color32, back: impl Fn(&str) -> Color32) {
    const PART: usize = 60;
    const HIGH: f32 = 18.0;
    let lines: Vec<&str> = text.lines().collect();
    let near = ui.clip_rect().expand(HIGH * 4.0);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if lines.len() > PART {
            // Sideways scrolling must not jump when a longer line comes into view.
            let narrow = ui.fonts_mut(|f| f.glyph_width(&FontId::monospace(size), '0'));
            let wide = |t: &&str| t.chars().map(|c| if c.is_ascii() { narrow } else { size }).sum::<f32>();
            ui.set_min_width(lines.iter().map(wide).fold(0.0, f32::max));
        }
        for (i, part) in lines.chunks(PART).enumerate() {
            let high = part.len() as f32 * HIGH;
            let top = ui.cursor().top();
            if top + high < near.top() || top > near.bottom() {
                ui.add_space(high);
                continue;
            }
            let mut job = egui::text::LayoutJob::default();
            for (n, line) in part.iter().enumerate() {
                let format = egui::TextFormat { font_id: FontId::monospace(size), color, background: back(line), line_height: Some(HIGH), ..Default::default() };
                job.append(line, 0.0, format.clone());
                if n + 1 < part.len() {
                    job.append("\n", 0.0, format);
                }
            }
            ui.push_id(i, |ui| ui.add(egui::Label::new(job).extend()));
        }
    });
}

pub fn code_box(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, max: f32, add: impl FnOnce(&mut Ui)) {
    let l = look(ui);
    egui::Frame::new().fill(l.code).stroke(Stroke::new(1.0_f32, l.line)).corner_radius(9).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::both().id_salt(id).max_height(max).auto_shrink([false, true]).show(ui, add);
    });
}

pub fn setup(ctx: &egui::Context) {
    fonts(ctx);
    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles = [
            (Small, FontId::proportional(12.0)), (Body, FontId::proportional(15.0)), (Button, FontId::proportional(14.0)),
            (Heading, bold(20.0)), (Monospace, FontId::monospace(13.0)),
        ].into();
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.menu_margin = egui::Margin::same(6);
        s.interaction.tooltip_delay = 0.4;
        s.animation_time = 0.0; // see motion.rs
    });
    for (theme, dark) in [(egui::Theme::Dark, true), (egui::Theme::Light, false)] {
        let l = look_for(dark);
        ctx.style_mut_of(theme, |s| {
            let v = &mut s.visuals;
            v.override_text_color = None;
            v.weak_text_color = Some(l.dim); // hints in empty boxes; the default fades them below 4.5:1
            v.hyperlink_color = l.accent;
            v.selection.bg_fill = Color32::from_rgba_unmultiplied(206, 108, 74, 90);
            v.selection.stroke = Stroke::new(1.0_f32, l.accent);
            v.extreme_bg_color = l.code;
            v.window_fill = l.menu;
            v.window_stroke = Stroke::new(1.0_f32, l.line);
            v.menu_corner_radius = 11.into();
            v.popup_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if dark { 90 } else { 40 }) };
            v.text_cursor.stroke = Stroke::new(1.5_f32, l.accent);
            v.text_cursor.blink = false; // blinking redraws the window while nothing happens
            for x in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive, &mut v.widgets.open] {
                x.bg_fill = l.soft;
                x.weak_bg_fill = l.soft;
                x.bg_stroke = Stroke::new(1.0_f32, l.line);
                x.fg_stroke = Stroke::new(1.0_f32, l.ink);
                x.corner_radius = 8.into();
                x.expansion = 0.0;
            }
        });
    }
}

/// How many pixels wide and high the picture with all drawn characters may grow. It starts small. When it is four
/// fifths full, egui throws every font away and starts over; a single text with more different characters than
/// fit makes it do so for every picture. 2048 holds about 12,000 of them.
pub const SHEET: usize = 4096;

/// The font files in use by path, mapped for as long as the program runs.
static MAPS: std::sync::Mutex<Vec<(String, &'static memmap2::Mmap)>> = std::sync::Mutex::new(vec![]);

/// Takes the font files out of memory. Characters that were drawn are kept as pictures, so the files
/// are only needed again for a new character; the system then reads those pages back by itself.
pub fn rest_fonts() {
    for (_, m) in MAPS.lock().unwrap().iter() {
        // Safe: the map is read-only and backed by a file, so a dropped page comes back unchanged.
        #[cfg(unix)]
        let _ = unsafe { m.unchecked_advise(memmap2::UncheckedAdvice::DontNeed) };
        // Safe: the range is the map itself. For pages that are not locked, Windows documents this
        // call as removing them from the working set; it reports an error, which does not matter.
        #[cfg(windows)]
        let _ = unsafe { windows_sys::Win32::System::Memory::VirtualUnlock(m.as_ptr() as _, m.len()) };
    }
}

/// Also called when the interface changes its language: Chinese comes first in Chinese, where the
/// quotation marks are as wide as a character, and after the Latin letters otherwise.
pub fn fonts(ctx: &egui::Context) {
    let win = std::env::var("WINDIR").unwrap_or("C:\\Windows".into());
    // Where Debian and Ubuntu, Fedora, and Arch keep the same font.
    let noto = |n: &str, i: u32| ["opentype/noto", "google-noto-sans-cjk-fonts", "noto-cjk"].map(|d| (format!("/usr/share/fonts/{d}/NotoSansCJK-{n}.ttc"), i));
    let mac = |n: &str, i: u32| (format!("/System/Library/Fonts/{n}"), i);
    let linux = |n: &str| (format!("/usr/share/fonts/truetype/{n}.ttf"), 0);
    let w = |n: &str| format!("{win}\\Fonts\\{n}");
    // (name, candidates with their index inside a font collection)
    let want = [
        ("cjk", vec![(w("msyh.ttc"), 1), (w("Deng.ttf"), 0), (w("simsun.ttc"), 0), mac("STHeiti Light.ttc", 1)].into_iter().chain(noto("Regular", 2)).collect()),
        ("cjk-bold", vec![(w("msyhbd.ttc"), 1), (w("Dengb.ttf"), 0), mac("STHeiti Medium.ttc", 1)].into_iter().chain(noto("Bold", 2)).collect()),
        ("latin", vec![(w("segoeui.ttf"), 0), mac("HelveticaNeue.ttc", 0), linux("noto/NotoSans-Regular"), linux("dejavu/DejaVuSans"), linux("liberation/LiberationSans-Regular")]),
        ("latin-bold", vec![(w("segoeuib.ttf"), 0), mac("HelveticaNeue.ttc", 1), linux("noto/NotoSans-Bold"), linux("dejavu/DejaVuSans-Bold"), linux("liberation/LiberationSans-Bold")]),
        // What people write in other languages. Noto's Chinese font has Korean letters itself.
        ("korean", vec![(w("malgun.ttf"), 0), mac("AppleSDGothicNeo.ttc", 0)]),
        ("thai", vec![(w("LeelawUI.ttf"), 0), mac("Supplemental/Thonburi.ttc", 0), linux("noto/NotoSansThai-Regular")]),
        ("mono", vec![(w("CascadiaMono.ttf"), 0), (w("consola.ttf"), 0), mac("Menlo.ttc", 0)]),
    ];
    // egui's own set also has a Latin text font, which the system fonts above make unnecessary.
    let mut f = egui::FontDefinitions::empty();
    let built_in = [("hack", epaint_default_fonts::HACK_REGULAR, 1.0), ("emoji", epaint_default_fonts::NOTO_EMOJI_REGULAR, 0.81), ("symbols", epaint_default_fonts::EMOJI_ICON, 0.9)];
    for (name, bytes, scale) in built_in {
        let d = egui::FontData::from_static(bytes).tweak(egui::FontTweak { scale, ..Default::default() });
        f.font_data.insert(name.into(), std::sync::Arc::new(d));
    }
    f.families.insert(FontFamily::Proportional, ["emoji", "symbols", "hack"].map(String::from).into());
    f.families.insert(FontFamily::Monospace, ["hack", "emoji", "symbols"].map(String::from).into());
    let mut got = vec![];
    for (name, list) in want {
        // Mapped, not read: only the pages holding glyphs in use take memory. System fonts are not
        // rewritten in place while a program has them open, and the map lives as long as the process.
        let map = |(p, i): (String, u32)| {
            let mut maps = MAPS.lock().unwrap();
            if let Some((_, m)) = maps.iter().find(|(x, _)| *x == p) {
                return Some((*m, i));
            }
            let m = unsafe { memmap2::Mmap::map(&std::fs::File::open(&p).ok()?).ok()? };
            #[cfg(unix)]
            let _ = m.advise(memmap2::Advice::Random); // glyphs are scattered; do not read ahead
            let m: &'static memmap2::Mmap = Box::leak(Box::new(m));
            maps.push((p, m));
            Some((m, i))
        };
        let Some((map, index)) = list.into_iter().find_map(map) else { continue };
        let bytes: &'static [u8] = map;
        let mut d = egui::FontData::from_static(bytes);
        d.index = index;
        f.font_data.insert(name.into(), std::sync::Arc::new(d));
        got.push(name);
    }
    // Those found, in this order, before the ones egui brings along.
    let first = |names: &[&str], then: &[String]| names.iter().filter(|n| got.contains(n)).map(|n| n.to_string()).chain(then.iter().cloned()).collect::<Vec<_>>();
    let zh = crate::i18n::is("zh");
    let (text, heavy): (&[&str], &[&str]) = if zh { (&["cjk", "latin"], &["cjk-bold", "cjk", "latin-bold"]) } else { (&["latin", "cjk"], &["latin-bold", "cjk-bold", "cjk"]) };
    let rest = first(&["korean", "thai"], &f.families[&FontFamily::Proportional]);
    let code = first(&["mono"], &[&f.families[&FontFamily::Monospace][..], &first(&["cjk", "korean", "thai"], &[])].concat());
    f.families = [(FontFamily::Proportional, first(text, &rest)), (FontFamily::Name("bold".into()), first(heavy, &rest)), (FontFamily::Monospace, code)].into();
    ctx.set_fonts(f);
}
