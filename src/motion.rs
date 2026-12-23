//! Motion: what is pointed at, switched or opened changes within a few frames instead of at once.
//!
//! egui's own `animation_time` stays 0: it would also fade the shade behind a dialog, which is the whole window
//! in every frame. Here only small things move, frames are asked for only while something does, and what was done
//! with the keyboard happens at once.
use egui::{pos2, vec2, Color32, Context, CornerRadius, Id, Order, Pos2, Rect, Response, Shape, Stroke, Ui, Vec2};
use std::collections::HashMap;
use std::hash::Hash;
use std::time::Duration;

/// From one frame to the next while something moves. egui takes the length of a frame at 60 Hz off this.
const TICK: Duration = Duration::from_millis(28);
/// The first frame already shows a little of the change.
const HEAD: f64 = 1.0 / 60.0;
/// Above so many pixels a change of the whole page is not worth painting several times.
const MOST: f32 = 2_600_000.0;

const HOVER: f32 = 0.12;
const SLIDE: f32 = 0.22;
const PAGE: f32 = 0.2;
const POPUP: f32 = 0.16;

#[derive(Clone, Copy)]
struct Run {
    from: f32,
    to: f32,
    start: f64,
    long: f32,
    seen: u64,
}

impl Run {
    fn at(&self, now: f64) -> f32 {
        let t = ((now - self.start) as f32 / self.long).clamp(0.0, 1.0);
        if t >= 1.0 { self.to } else { self.from + (self.to - self.from) * (1.0 - (1.0 - t).powi(4)) }
    }
}

#[derive(Clone, Copy)]
struct Shown {
    key: Id,
    start: f64,
    seen: u64,
    /// Where it was, and how far from there it still is drawn.
    x: f32,
    off: f32,
}

#[derive(Clone, Default)]
struct State {
    off: bool,
    big: bool,
    now: f64,
    frame: u64,
    /// The frame of the last key.
    typed: u64,
    focused: bool,
    system: bool,
    moving: bool,
    runs: HashMap<Id, Run>,
    shown: HashMap<Id, Shown>,
    /// When a tooltip was last on the screen: the next one follows at once.
    tip: f64,
}

impl State {
    fn quiet(&self) -> bool {
        self.off || self.typed > 0 && self.frame <= self.typed + 1
    }

    /// On the way to `to`. Unknown things start at `rest`, or have arrived.
    fn run(&mut self, id: Id, to: f32, rest: Option<f32>, long: f32) -> f32 {
        if self.off { return to }
        let known = self.runs.get(&id).filter(|r| r.seen + 1 >= self.frame).copied();
        if known.is_none() && rest == Some(to) { return to }
        let from = rest.unwrap_or(to);
        let mut r = known.unwrap_or(Run { from, to: from, start: self.now, long, seen: 0 });
        if r.to != to {
            r = Run { from: if self.quiet() { to } else { r.at(self.now) }, to, start: self.now - HEAD, long, seen: 0 };
        }
        r.seen = self.frame;
        let v = r.at(self.now);
        self.moving |= v != to;
        if v == to && rest == Some(to) { self.runs.remove(&id); } else { self.runs.insert(id, r); }
        v
    }

    /// How much of `key` has arrived since it took the place of something else. `new` when it also comes from nothing.
    fn enter(&mut self, id: Id, key: Id, new: bool, long: f32, still: bool) -> f32 {
        let known = self.shown.get(&id).filter(|s| s.seen + 1 >= self.frame).copied();
        let past = f64::NEG_INFINITY;
        let start = |still| if still { past } else { self.now - HEAD };
        let s = match known {
            Some(s) if s.key == key => s,
            Some(_) => Shown { key, start: start(still || self.quiet()), seen: 0, x: 0.0, off: 0.0 },
            None => Shown { key, start: start(still || !new || self.quiet()), seen: 0, x: 0.0, off: 0.0 },
        };
        self.shown.insert(id, Shown { seen: self.frame, ..s });
        let v = Run { from: 0.0, to: 1.0, start: s.start, long, seen: 0 }.at(self.now);
        self.moving |= v < 1.0;
        v
    }
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut State) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default(Id::new("motion"))))
}

/// Whether Windows itself shows animations: Settings > Accessibility > Visual effects.
#[cfg(windows)]
fn system() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};
    let mut on: i32 = 1;
    // Safe: this question writes one BOOL.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut i32 as _, 0) };
    on != 0
}

#[cfg(not(windows))]
fn system() -> bool {
    true
}

/// Before anything is drawn. `wish` is the user's setting, None follows the system.
pub fn begin(ctx: &Context, wish: Option<bool>) {
    let (now, focused, typed) = ctx.input(|i| {
        let key = |e: &egui::Event| matches!(e, egui::Event::Key { pressed: true, .. } | egui::Event::Text(_) | egui::Event::Ime(egui::ImeEvent::Commit(_)));
        (i.time, i.focused, i.events.iter().any(key))
    });
    let size = ctx.content_rect().size() * ctx.pixels_per_point();
    let frame = ctx.cumulative_frame_nr();
    with(ctx, |s| {
        // Looked up again when the user comes back, perhaps from changing it.
        if s.frame == 0 || focused && !s.focused { s.system = system() }
        s.off = !wish.unwrap_or(s.system);
        (s.now, s.frame, s.focused, s.big, s.moving) = (now, frame, focused, size.x * size.y > MOST, false);
        if typed { s.typed = frame }
    });
}

/// After everything is drawn: brings in what opened above the window, and asks for the next frame if there is one.
pub fn end(ctx: &Context) {
    popups(ctx);
    let moving = with(ctx, |s| {
        let frame = s.frame;
        s.runs.retain(|_, r| r.seen >= frame);
        s.shown.retain(|_, x| x.seen >= frame);
        s.moving
    });
    if moving { ctx.request_repaint_after(TICK) }
}

/// Whether things may move at all, for what moves without being touched.
pub fn on(ctx: &Context) -> bool {
    with(ctx, |s| !s.off)
}

/// 0 to 1 while `on`, and back. For what is pointed at or pressed.
pub fn glow(ctx: &Context, id: Id, on: bool) -> f32 {
    with(ctx, |s| s.run(id, on as u8 as f32, Some(0.0), HOVER))
}

/// Follows a yes or no that is there from the start, such as a tick.
pub fn follow(ctx: &Context, id: Id, on: bool) -> f32 {
    with(ctx, |s| s.run(id, on as u8 as f32, None, SLIDE))
}

/// Follows a place or a size.
pub fn slide(ctx: &Context, id: Id, to: f32) -> f32 {
    with(ctx, |s| s.run(id, to, None, SLIDE))
}

/// How far the pointer is on this, and how far it is pressed.
pub fn touch(r: &Response) -> (f32, f32) {
    let (over, down) = (r.enabled() && r.hovered(), r.enabled() && r.is_pointer_button_down_on());
    (glow(&r.ctx, r.id.with("over"), over), glow(&r.ctx, r.id.with("down"), down))
}

/// The background of what is pointed at. `held` when it stays lit, for the keyboard or an open menu.
pub fn wash(ui: &Ui, resp: &Response, r: Rect, radius: impl Into<CornerRadius>, color: Color32, held: bool) -> f32 {
    let (over, down) = touch(resp);
    let over = if held { 1.0 } else { over };
    if over > 0.0 { ui.painter().rect_filled(r, radius, color.gamma_multiply(over * (1.0 + 0.6 * down))); }
    over
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    if t <= 0.0 { a } else if t >= 1.0 { b } else { a.lerp_to_gamma(b, t) }
}

/// Where the raised part of a row of options is. It slides to the one that was chosen.
pub fn thumb(ui: &Ui, id: Id, origin: f32, b: Rect) -> Rect {
    let (x, w) = (slide(ui.ctx(), id.with("x"), b.left() - origin), slide(ui.ctx(), id.with("w"), b.width()));
    let px = ui.ctx().pixels_per_point();
    let x = if x == b.left() - origin { b.left() } else { ((origin + x) * px).round() / px };
    Rect::from_min_size(pos2(x, b.top()), vec2(w, b.height()))
}

/// The arrow of something that folds, `open` from 0 to 1.
pub fn arrow(p: &egui::Painter, c: Pos2, size: f32, open: f32, color: Color32) {
    use crate::theme::{icon, Icon};
    if open <= 0.0 { return icon(p, c, size, Icon::Right, color) }
    if open >= 1.0 { return icon(p, c, size, Icon::Down, color) }
    let k = size / 16.0;
    let turn = egui::emath::Rot2::from_angle(open * std::f32::consts::FRAC_PI_2);
    let pts = [vec2(-1.6, -3.4), vec2(1.8, 0.0), vec2(-1.6, 3.4)].map(|v| c + turn * v * k).to_vec();
    p.add(Shape::line(pts, Stroke::new(1.35 * k.max(0.9), color)));
}

/// How much of a page has arrived since `key` changed.
pub fn page(ctx: &Context, id: &str, key: impl Hash) -> f32 {
    let key = Id::new(key);
    with(ctx, |s| { let big = s.big; s.enter(Id::new(id), key, false, PAGE, big) })
}

/// How much has arrived of something that was not there before. Also after a key: it is the answer to it.
pub fn arrive(ctx: &Context, id: Id) -> f32 {
    with(ctx, |s| {
        let typed = std::mem::take(&mut s.typed);
        let still = s.frame < 3;
        let v = s.enter(id, id, true, PAGE, still);
        s.typed = typed;
        v
    })
}

/// The same for a card that asks something: the next question is a new one.
pub fn card(ctx: &Context, id: Id, key: impl Hash) -> f32 {
    let key = Id::new(key);
    with(ctx, |s| s.enter(id, key, true, PAGE, false))
}

/// The time by which `since` counts.
pub fn now(ctx: &Context) -> f64 {
    with(ctx, |s| s.now)
}

/// How much has arrived of something that came at `start`.
pub fn since(ctx: &Context, start: f64) -> f32 {
    with(ctx, |s| {
        if s.off { return 1.0 }
        let v = Run { from: 0.0, to: 1.0, start: start - HEAD, long: PAGE, seen: 0 }.at(s.now);
        s.moving |= v < 1.0;
        v
    })
}

/// How far aside something still is that jumped to `x` because `key` changed.
pub fn aside(ctx: &Context, id: &str, key: impl Hash, x: f32) -> f32 {
    let (id, key) = (Id::new(("aside", id)), Id::new(key));
    with(ctx, |s| {
        let was = s.shown.get(&id).filter(|w| w.seen + 1 >= s.frame).copied();
        let left = |w: &Shown| Run { from: w.off, to: 0.0, start: w.start, long: SLIDE, seen: 0 }.at(s.now);
        let mut w = was.unwrap_or(Shown { key, start: f64::NEG_INFINITY, seen: 0, x, off: 0.0 });
        if w.key != key {
            w.off = if s.big || s.quiet() { 0.0 } else { w.x - x + left(&w) };
            (w.key, w.start) = (key, s.now - HEAD);
        }
        let v = left(&w);
        (w.x, w.seen) = (x, s.frame);
        s.shown.insert(id, w);
        s.moving |= v != 0.0;
        v
    })
}

fn fade(s: &mut Shape, v: f32) {
    match s {
        Shape::Text(t) => t.opacity_factor *= v,
        Shape::Vec(all) => all.iter_mut().for_each(|s| fade(s, v)),
        s => egui::epaint::shape_transform::adjust_colors(s, move |c| if *c != Color32::PLACEHOLDER { *c = c.gamma_multiply(v) }),
    }
}

/// Changes what was painted into this layer from `from` on. Clicks still land where things will be.
fn change(ctx: &Context, layer: egui::LayerId, from: usize, v: f32, by: Vec2) {
    let px = ctx.pixels_per_point();
    let by = vec2((by.x * px).round(), (by.y * px).round()) / px;
    ctx.graphics_mut(|g| {
        let Some(list) = g.get_mut(layer) else { return };
        for i in from..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(i), |s| {
                if by != Vec2::ZERO { s.shape.translate(by) }
                if v < 1.0 { fade(&mut s.shape, v) }
            });
        }
    });
}

/// The rest of a way of `off` after another picture: a third of it is left after 50 ms.
pub fn settle(ctx: &Context, off: f32) -> f32 {
    let dt = ctx.input(|i| i.stable_dt).min(0.1);
    with(ctx, |s| {
        let left = if s.off || s.big { 0.0 } else { off * (-dt / 0.045).exp() };
        if left.abs() < 0.5 { return 0.0 }
        s.moving = true;
        left
    })
}

/// Draws something lower by what `add` says.
pub fn lowered<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> (R, f32)) -> R {
    let from = count(ui);
    let (r, by) = add(ui);
    if by != 0.0 { change(ui.ctx(), ui.layer_id(), from, 1.0, vec2(0.0, by)) }
    r
}

fn count(ui: &Ui) -> usize {
    ui.ctx().graphics(|g| g.get(ui.layer_id()).map_or(0, |l| l.next_idx().0))
}

/// Draws something that has arrived only by `v`, coming from `by`.
pub fn fade_in<R>(ui: &mut Ui, v: f32, by: Vec2, add: impl FnOnce(&mut Ui) -> R) -> R {
    if v >= 1.0 { return add(ui) }
    let from = count(ui);
    let r = add(ui);
    change(ui.ctx(), ui.layer_id(), from, v, by * (1.0 - v));
    r
}

/// Draws something `by` aside, cut to `r`.
pub fn moved<R>(ui: &mut Ui, r: Rect, by: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    if by == 0.0 { return add(ui) }
    let from = count(ui);
    let out = add(ui);
    let px = ui.ctx().pixels_per_point();
    let by = vec2((by * px).round() / px, 0.0);
    ui.ctx().graphics_mut(|g| {
        let Some(list) = g.get_mut(ui.layer_id()) else { return };
        for i in from..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(i), |s| {
                s.shape.translate(by);
                s.clip_rect = s.clip_rect.translate(by).intersect(r);
            });
        }
    });
    out
}

/// Menus, dialogs and tooltips: each comes from where it was opened. The shade behind a dialog is there at once.
fn popups(ctx: &Context) {
    let layers: Vec<_> = ctx.memory(|m| m.areas().visible_layer_ids().into_iter().filter(|l| l.order != Order::Background).filter_map(|l| m.area_rect(l.id).map(|r| (l, r))).collect());
    let (screen, at) = (ctx.content_rect(), ctx.input(|i| i.pointer.latest_pos()));
    for (layer, r) in layers {
        // egui measures a new one without showing it.
        let first = ctx.graphics(|g| g.get(layer).and_then(|l| l.all_entries().enumerate().find(|(_, s)| s.shape != Shape::Noop).map(|(i, s)| (i, matches!(&s.shape, Shape::Rect(b) if b.rect.contains_rect(screen))))));
        let Some((i, dialog)) = first else { continue };
        let tip = layer.order == Order::Tooltip;
        let v = with(ctx, |s| {
            let still = tip && s.now - s.tip < 0.3;
            let v = s.enter(layer.id.with("opened"), layer.id, true, POPUP, still);
            if tip { s.tip = s.now }
            v
        });
        if v >= 1.0 { continue }
        let far = if tip { 3.0 } else { 6.0 };
        let by = match at {
            _ if dialog => vec2(0.0, 8.0),
            Some(p) if r.top() >= p.y - 6.0 => vec2(0.0, -far),
            Some(p) if r.bottom() <= p.y + 6.0 => vec2(0.0, far),
            Some(p) if r.left() >= p.x - 6.0 => vec2(-far, 0.0),
            Some(p) if r.right() <= p.x + 6.0 => vec2(far, 0.0),
            _ => Vec2::ZERO,
        };
        change(ctx, layer, if dialog { i + 1 } else { i }, v, by * (1.0 - v));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(now: f64, frame: u64) -> State {
        State { now, frame, ..Default::default() }
    }

    #[test]
    fn goes_there_and_back() {
        let (mut s, id) = (state(1.0, 5), Id::new("x"));
        assert_eq!(s.run(id, 0.0, Some(0.0), 0.1), 0.0);
        assert!(s.runs.is_empty() && !s.moving);
        let a = s.run(id, 1.0, Some(0.0), 0.1);
        assert!(a > 0.0 && a < 1.0 && s.moving);
        (s.now, s.frame, s.moving) = (1.05, 6, false);
        let b = s.run(id, 1.0, Some(0.0), 0.1);
        assert!(b > a && b < 1.0);
        // Turned round halfway, it goes back from where it is.
        let c = s.run(id, 0.0, Some(0.0), 0.1);
        assert!(c < b && c > 0.0);
        (s.now, s.frame, s.moving) = (2.0, 7, false);
        assert_eq!(s.run(id, 0.0, Some(0.0), 0.1), 0.0);
        assert!(s.runs.is_empty() && !s.moving);
    }

    #[test]
    fn keys_and_the_setting_change_things_at_once() {
        let id = Id::new("x");
        let mut s = State { typed: 5, ..state(1.0, 6) };
        s.run(id, 0.0, None, 0.1);
        assert_eq!(s.run(id, 9.0, None, 0.1), 9.0);
        assert_eq!(s.enter(id, Id::new("a"), true, 0.1, false), 1.0);
        s.frame = 7;
        assert!(s.run(id, 0.0, None, 0.1) > 0.0);
        assert!(s.enter(id, Id::new("b"), true, 0.1, false) < 1.0);
        s.off = true;
        assert_eq!(s.run(id, 4.0, None, 0.1), 4.0);
        assert_eq!(s.enter(id, Id::new("c"), true, 0.1, false), 1.0);
    }

    #[test]
    fn what_was_out_of_sight_does_not_go_on_moving() {
        let (mut s, id) = (state(1.0, 5), Id::new("x"));
        s.run(id, 0.0, None, 0.1);
        s.frame = 9;
        assert_eq!(s.run(id, 1.0, None, 0.1), 1.0);
        assert!(!s.moving);
    }
}
