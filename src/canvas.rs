//! Turns egui's shapes into pixels, but only where the picture differs from the last one.
//! While Claude answers, that is the line being written and a spinner, not the whole window.
use egui::epaint::{ClippedShape, Mesh, Shape, Vertex};
use egui::{Color32, Context, Rect, TextureId, TexturesDelta, lerp, pos2};
use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use std::sync::Arc;

/// Left, top, right and bottom in pixels.
pub type Area = [usize; 4];

/// Everything that changes the whole picture at once.
#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub width: usize,
    pub height: usize,
    pub scale: f32,
    pub dark: bool,
    /// One plain colour instead of the soft light.
    pub plain: Option<[u8; 3]>,
}

pub struct Canvas {
    /// Without its own cache, which would keep a copy of every shape on screen.
    render: EguiSoftwareRender,
    look: Option<Look>,
    /// What the last picture was made of. Keeping it also keeps its texts alive, so an equal address is an equal text.
    last: Vec<ClippedShape>,
}

/// So many shapes ahead a match is searched after something was added or removed.
const AHEAD: usize = 24;
/// Comparisons spent on that per picture; afterwards more is painted than needed.
const PATIENCE: usize = 6000;
/// More separate places than this are joined.
const PLACES: usize = 6;
/// Pixels a batch may measure before it is cut to the window. Beyond this the renderer gets less exact,
/// and beyond twice as many it leaves out the whole batch without a word.
const LONGEST: f32 = 4096.0;

impl Default for Canvas {
    fn default() -> Self {
        Self { render: EguiSoftwareRender::new(ColorFieldOrder::Bgra).with_caching(false), look: None, last: vec![] }
    }
}

impl Canvas {
    /// Nothing is on screen: forgets the last picture, but still takes in new glyphs.
    pub fn away(&mut self, delta: &TexturesDelta) {
        (self.look, self.last) = (None, vec![]);
        self.render.render(&mut BufferMutRef::new(&mut [[0; 4]], 1, 1), &[], delta, 1.0);
    }

    /// Brings `buf` up to date and says how many pixels that took. `kept`: it still holds the last picture.
    pub fn draw(&mut self, ctx: &Context, buf: &mut [u32], kept: bool, look: Look, mut shapes: Vec<ClippedShape>, delta: &TexturesDelta) -> usize {
        shapes.retain(|s| !matches!(s.shape, Shape::Noop));
        let whole = [0, 0, look.width, look.height];
        // New glyphs go to free places of the font's picture. Anything else may change what is already drawn.
        let same_pictures = delta.set.iter().all(|(id, d)| *id == TextureId::default() && d.pos.is_some());
        let areas = if kept && same_pictures && self.look == Some(look) { changes(&self.last, &shapes, look) } else { vec![whole] };
        for a in &areas {
            match look.plain {
                Some([r, g, b]) => (a[1]..a[3]).for_each(|y| buf[y * look.width..][a[0]..a[2]].fill(u32::from_be_bytes([255, r, g, b]))),
                None => rusel_glow::fill(buf, look.width, look.height, look.dark, *a),
            }
        }
        let mut prims = vec![];
        for a in &areas {
            // Slightly inside the pixels' edges, so that rounding never reaches a neighbour, which would be painted twice.
            let edge = |v: usize, d: f32| (v as f32 + d) / look.scale;
            let window = Rect::from_min_max(pos2(edge(a[0], 0.02), edge(a[1], 0.02)), pos2(edge(a[2], -0.02), edge(a[3], -0.02)));
            // egui leaves out what lies beside the window, but forgets that soft edges reach further. So it gets a wider one first.
            let wide = window.expand(4.0);
            let part = shapes.iter().filter(|s| *a == whole || bounds(s, look).is_some_and(|b| meet(&b, a))).map(|s| ClippedShape { clip_rect: s.clip_rect.intersect(wide), shape: s.shape.clone() });
            let from = prims.len();
            prims.extend(ctx.tessellate(part.collect(), look.scale));
            for p in &mut prims[from..] {
                p.clip_rect = p.clip_rect.intersect(window);
            }
        }
        for p in &mut prims {
            // The renderer paints the last rectangle of a batch another way than the others, slightly
            // off. An empty triangle behind it keeps every shape the same, whatever is painted with it.
            if let egui::epaint::Primitive::Mesh(m) = &mut p.primitive {
                trim(m, look);
                m.indices.extend([0; 3]);
            }
        }
        self.render.render(&mut BufferMutRef::new(bytemuck::cast_slice_mut(buf), look.width, look.height), &prims, delta, look.scale);
        (self.look, self.last) = (Some(look), shapes);
        areas.iter().map(size).sum()
    }
}

/// Cuts off what lies far outside the window. The box around a message of a few hundred lines is longer
/// than the renderer takes. Always cut at the same place, so that a part looks like the whole.
fn trim(m: &mut Mesh, look: Look) {
    let size = m.calc_bounds().size() * look.scale;
    if size.x.max(size.y) <= LONGEST {
        return;
    }
    let keep = Rect::from_min_max(pos2(0.0, 0.0), pos2(look.width as f32, look.height as f32)).expand(64.0) / look.scale;
    let old = std::mem::take(m);
    m.texture_id = old.texture_id;
    let mut moved = vec![u32::MAX; old.vertices.len()];
    for t in old.indices.chunks_exact(3) {
        if t.iter().all(|i| keep.contains(old.vertices[*i as usize].pos)) {
            for i in t {
                let to = &mut moved[*i as usize];
                if *to == u32::MAX {
                    *to = m.vertices.len() as u32;
                    m.vertices.push(old.vertices[*i as usize]);
                }
                m.indices.push(*to);
            }
            continue;
        }
        let mut shape: Vec<Vertex> = t.iter().map(|i| old.vertices[*i as usize]).collect();
        for (axis, at, side) in [(0, keep.min.x, 1.0), (0, keep.max.x, -1.0), (1, keep.min.y, 1.0), (1, keep.max.y, -1.0)] {
            shape = cut(&shape, axis, at, side);
        }
        let first = m.vertices.len() as u32;
        for i in 2..shape.len() as u32 {
            m.indices.extend([first, first + i - 1, first + i]);
        }
        m.vertices.extend(shape);
    }
}

/// The part of a convex shape on one side of a line.
fn cut(shape: &[Vertex], axis: usize, at: f32, side: f32) -> Vec<Vertex> {
    let inside = |v: &Vertex| (v.pos[axis] - at) * side >= 0.0;
    let mut out = Vec::with_capacity(shape.len() + 1);
    for (i, b) in shape.iter().enumerate() {
        let a = &shape[(i + shape.len() - 1) % shape.len()];
        if inside(a) != inside(b) {
            // From the same end for both neighbours of an edge, so that no gap opens between them.
            let (a, b) = if inside(a) { (a, b) } else { (b, a) };
            let t = (at - a.pos[axis]) / (b.pos[axis] - a.pos[axis]);
            let (c, d) = (a.color.to_array(), b.color.to_array());
            let [r, g, blue, alpha] = std::array::from_fn(|i| lerp(c[i] as f32..=d[i] as f32, t).round() as u8);
            let mut pos = a.pos + (b.pos - a.pos) * t;
            pos[axis] = at;
            out.push(Vertex { pos, uv: a.uv + (b.uv - a.uv) * t, color: Color32::from_rgba_premultiplied(r, g, blue, alpha) });
        }
        if inside(b) {
            out.push(*b);
        }
    }
    out
}

fn meet(a: &Area, b: &Area) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn join(a: &Area, b: &Area) -> Area {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn size(a: &Area) -> usize {
    (a[2] - a[0]) * (a[3] - a[1])
}

/// As egui tells it, but for texts it leaves out the colour behind selected ones, which is as high as the
/// line and reaches a little past its end.
fn extent(s: &Shape) -> Rect {
    match s {
        Shape::Vec(v) => v.iter().fold(Rect::NOTHING, |r, s| r.union(extent(s))),
        Shape::Text(t) if t.angle == 0.0 => {
            let line = t.galley.rows.iter().map(|r| r.height()).fold(0.0, f32::max);
            t.visual_bounding_rect().union(t.galley.rect.expand2(egui::vec2(line / 2.0, 0.0)).translate(t.pos.to_vec2()))
        }
        _ => s.visual_bounding_rect(),
    }
}

/// The pixels a shape can touch, with room for soft edges and pointed corners.
fn bounds(s: &ClippedShape, look: Look) -> Option<Area> {
    let r = extent(&s.shape).expand(3.0).intersect(s.clip_rect);
    if !r.is_positive() {
        return None;
    }
    let at = |v: f32, max: usize| (v * look.scale).clamp(0.0, max as f32);
    let a = [at(r.min.x, look.width).floor() as usize, at(r.min.y, look.height).floor() as usize, at(r.max.x, look.width).ceil() as usize, at(r.max.y, look.height).ceil() as usize];
    (a[0] < a[2] && a[1] < a[3]).then_some(a)
}

fn same_shape(a: &Shape, b: &Shape) -> bool {
    match (a, b) {
        (Shape::Text(a), Shape::Text(b)) => {
            Arc::ptr_eq(&a.galley, &b.galley) && a.pos == b.pos && a.fallback_color == b.fallback_color && a.override_text_color == b.override_text_color && a.opacity_factor == b.opacity_factor && a.angle == b.angle && a.underline == b.underline
        }
        (Shape::Mesh(a), Shape::Mesh(b)) => Arc::ptr_eq(a, b) || a == b,
        (Shape::Vec(a), Shape::Vec(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_shape(a, b)),
        (Shape::Callback(_), _) => false,
        _ => a == b,
    }
}

fn same(a: &ClippedShape, b: &ClippedShape) -> bool {
    a.clip_rect == b.clip_rect && same_shape(&a.shape, &b.shape)
}

/// The places that differ, none of them overlapping. Shapes that are in both pictures in the same order
/// can't make a difference, whatever was added or removed between them.
fn changes(old: &[ClippedShape], new: &[ClippedShape], look: Look) -> Vec<Area> {
    let (mut areas, mut i, mut j, mut left) = (vec![], 0, 0, PATIENCE);
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && same(&old[i], &new[j]) {
            (i, j) = (i + 1, j + 1);
            continue;
        }
        // The nearest pair that fits again, else just the next one of each.
        let mut skip = (1, 1);
        'search: for d in 1..=AHEAD {
            for k in 0..=d {
                if left == 0 {
                    break 'search;
                }
                left -= 1;
                if old.get(i + k).zip(new.get(j + d - k)).is_some_and(|(a, b)| same(a, b)) {
                    skip = (k, d - k);
                    break 'search;
                }
            }
        }
        let (to_i, to_j) = ((i + skip.0).min(old.len()), (j + skip.1).min(new.len()));
        for s in old[i..to_i].iter().chain(&new[j..to_j]) {
            if let Some(b) = bounds(s, look) {
                add(&mut areas, b);
            }
        }
        (i, j) = (to_i, to_j);
        if most(&areas, look) {
            break;
        }
    }
    // Pictures between pixels would shift a little when cut.
    let dots: Vec<Area> = new.iter().filter(|s| pictured(&s.shape)).filter_map(|s| bounds(s, look)).collect();
    while let Some(d) = dots.iter().find(|d| areas.iter().any(|a| meet(a, d) && join(a, d) != *a)) {
        add(&mut areas, *d);
    }
    if most(&areas, look) { vec![[0, 0, look.width, look.height]] } else { areas }
}

/// So much that painting everything is as quick.
fn most(areas: &[Area], look: Look) -> bool {
    areas.iter().map(size).sum::<usize>() * 4 > look.width * look.height * 3
}

/// Painted from a stored picture at any place, unlike letters, which start at whole pixels. Filled circles are too.
fn pictured(s: &Shape) -> bool {
    match s {
        Shape::Vec(v) => v.iter().any(pictured),
        Shape::Circle(c) => c.fill.a() > 0,
        Shape::Rect(r) => r.brush.is_some(),
        Shape::Mesh(m) => m.texture_id != TextureId::default(),
        _ => false,
    }
}

/// Joins places that overlap, or that cost little more as one.
fn add(areas: &mut Vec<Area>, mut a: Area) {
    loop {
        let waste = |b: &Area| size(&join(&a, b)) as isize - size(&a) as isize - size(b) as isize;
        let near = areas.iter().position(|b| meet(&a, b) || waste(b) < 2000);
        let near = near.or_else(|| (areas.len() >= PLACES).then(|| (0..areas.len()).min_by_key(|i| waste(&areas[*i])).unwrap()));
        let Some(n) = near else { break };
        a = join(&a, &areas.swap_remove(n));
    }
    areas.push(a);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CornerRadius, Stroke, epaint::RectShape, vec2};

    /// The box around a message of thousands of lines looks like one that just fills the window.
    #[test]
    fn a_very_tall_box_is_painted() {
        for scale in [1.0, 1.5, 2.0] {
            let look = Look { width: 600, height: 400, scale, dark: true, plain: Some([20, 20, 20]) };
            let paint = |top: f32, bottom: f32, wide: f32| {
                let ctx = Context::default();
                let out = ctx.run_ui(Default::default(), |_| {});
                let r = |x: f32, w: f32| Rect::from_min_max(pos2(x, top), pos2(x + w, bottom));
                let all = [
                    RectShape::new(r(20.3, 100.0), CornerRadius::same(18), Color32::from_rgba_unmultiplied(200, 90, 40, 120), Stroke::new(1.0_f32, Color32::WHITE), egui::StrokeKind::Inside),
                    RectShape::filled(r(140.0, 3.0), 0.0, Color32::LIGHT_BLUE),
                    // Beside them something of ordinary size, which vanished together with the rest.
                    RectShape::filled(Rect::from_min_size(pos2(160.0, 20.0), vec2(30.0, 30.0)), 6.0, Color32::GREEN),
                    RectShape::filled(Rect::from_min_size(pos2(10.0, 100.0), vec2(wide, 8.0)), 2.0, Color32::RED),
                ];
                let shapes = all.into_iter().map(|s| ClippedShape { clip_rect: Rect::from_min_size(pos2(5.0, 5.0), vec2(190.0, 180.0)), shape: Shape::Rect(s) }).collect();
                let mut buf = vec![0u32; look.width * look.height];
                Canvas::default().draw(&ctx, &mut buf, false, look, shapes, &out.textures_delta);
                buf
            };
            let right = paint(-300.0, 700.0, 900.0);
            assert!(right.iter().collect::<std::collections::HashSet<_>>().len() > 5);
            for (top, bottom, wide) in [(-300.0, 9_000.0, 900.0), (-60_000.0, 700.0, 900.0), (-200_000.0, 200_000.0, 90_000.0)] {
                let tall = paint(top, bottom, wide);
                // Soft edges are worked out from another corner, so they may be off by a trace.
                let off = |a: u32, b: u32| a.to_be_bytes().iter().zip(b.to_be_bytes()).any(|(a, b)| a.abs_diff(b) > 3);
                let n = tall.iter().zip(&right).filter(|(a, b)| off(**a, **b)).count();
                assert_eq!(n, 0, "{top} {bottom} at {scale}");
            }
        }
    }
}
