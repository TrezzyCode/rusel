//! The models of a line: asked from the service by itself, each switched on or off by the user, and more
//! added by name where a service has no list.
use crate::i18n::tr;
use crate::lines::{self, Line};
use crate::settings::note;
use crate::tf;
use crate::theme::*;
use crate::{App, Done};
use egui::{pos2, vec2, FontId, Rect, RichText, Sense, Ui, UiBuilder};
use std::time::{SystemTime, UNIX_EPOCH};

/// The box with a line's models while it is open.
#[derive(Default)]
pub struct Pick {
    pub id: String,
    find: String,
    add: String,
    said: String,
}

const DAY: u64 = 86_400;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A model's name as the user types it. It becomes an argument of Claude Code, so nothing that could read as an option.
fn named(t: &str) -> bool {
    !t.is_empty() && t.len() <= 120 && !t.starts_with('-') && t.chars().all(|c| c.is_ascii_graphic())
}

/// "128K", "1M".
fn size(n: u32) -> String {
    if n >= 1_000_000 { format!("{}M", (n as f32 / 100_000.0).round() / 10.0) } else { format!("{}K", n / 1000) }
}

enum Do {
    Turn(String),
    Main(String),
    Drop(String),
    Add,
    All(bool),
}

impl App {
    pub fn pick_models(&mut self, id: &str) {
        self.lines.pick = Some(Pick { id: id.into(), ..Default::default() });
        self.fresh_models(id);
    }

    /// Asks for the list again when it is more than a day old.
    pub fn fresh_models(&mut self, id: &str) {
        if self.sh.saved.lines.iter().any(|l| l.id == id && l.listed + DAY < now()) {
            self.ask_models(id);
        }
    }

    fn ask_models(&mut self, id: &str) {
        let (Some(l), Some(k)) = (self.sh.saved.lines.iter().find(|l| l.id == id).cloned(), self.sh.keys.get(id).cloned()) else { return };
        // A test asks for the list as well.
        if !self.lines.testing.contains(id) && self.lines.asking.insert(id.into()) {
            self.lines.failed.remove(id);
            self.off(move || Done::Models(l.id.clone(), l.url.clone(), lines::fetch(&l, &k)));
        }
    }

    pub fn got_models(&mut self, id: String, url: String, got: Result<Line, String>) {
        self.lines.asking.remove(&id);
        let Some(have) = self.sh.saved.lines.iter_mut().find(|l| l.id == id && l.url == url) else { return };
        match got {
            Ok(l) => {
                let was = have.clone();
                (have.models, have.reads, have.x_key, have.listed) = (l.models, l.reads, l.x_key, l.listed);
                self.models_changed(&was);
            }
            Err(e) => { self.lines.failed.insert(id, e); }
        }
    }

    /// Keeps the result, and starts Claude Code again where it would now be started differently.
    pub fn models_changed(&mut self, was: &Line) {
        self.sh.saved.save();
        if self.sh.saved.line != was.id {
            return;
        }
        self.drop_gone();
        let Some(l) = self.sh.saved.lines.iter().find(|l| l.id == was.id) else { return };
        if (l.main(), l.foreign(), l.x_key, l.api, &l.reads) != (was.main(), was.foreign(), was.x_key, was.api, &was.reads) {
            self.reload_engines();
        }
    }

    pub fn models_dialog(&mut self, ui: &Ui) {
        let l = look(ui);
        let Some(mut p) = self.lines.pick.take() else { return };
        let Some(x) = self.sh.saved.lines.iter().find(|x| x.id == p.id).cloned() else { return };
        let busy = self.lines.asking.contains(&x.id) || self.lines.testing.contains(&x.id);
        let failed = self.lines.failed.get(&x.id).cloned();
        let all: Vec<String> = x.all().cloned().collect();
        let on = x.on().count();
        let (main, foreign) = (x.main(), x.foreign());
        let (mut act, mut again, mut done) = (None, false, false);
        let r = egui::Modal::new("line models".into()).frame(egui::Frame::popup(ui.style()).inner_margin(24).corner_radius(16)).show(ui.ctx(), |ui| {
            const W: f32 = 480.0;
            ui.set_width(W);
            ui.spacing_mut().item_spacing.y = 8.0;
            let g = cut(ui, &tf!("“{}”的模型", x.name), bold(18.0), l.ink, W);
            ui.label(g);
            note(ui, tr("打勾的会出现在模型菜单里，不用的取消打勾。列表会自动更新。"));
            ui.horizontal(|ui| {
                if button(ui, None, tr("重新获取"), false, None, 32.0).clicked() {
                    again = true;
                }
                let (t, c) = if busy { (tr("正在获取…").to_string(), l.dim) }
                    else if let Some(e) = &failed { (tf!("没有取到：{}", e), l.red) }
                    else if all.is_empty() { (tr("对方没有给出模型列表").into(), l.dim) }
                    else { (tf!("{} 个模型，启用了 {} 个", all.len(), on), l.dim) };
                let g = cut(ui, &t, FontId::proportional(13.0), c, ui.available_width() - 4.0);
                ui.label(g).on_hover_text(t);
            });
            let field = |ui: &mut Ui, t: &mut String, hint: &str, w: f32| ui.add(egui::TextEdit::singleline(t).hint_text(RichText::new(hint).color(l.dim)).desired_width(w).margin(vec2(10.0, 7.0)));
            if all.len() > 8 {
                field(ui, &mut p.find, tr("找模型"), f32::INFINITY);
                ui.horizontal(|ui| {
                    if text_button(ui, tr("全部启用")).clicked() { act = Some(Do::All(true)) }
                    if text_button(ui, tr("全部禁用")).clicked() { act = Some(Do::All(false)) }
                });
            }
            let find = p.find.trim().to_lowercase();
            let shown: Vec<_> = all.iter().filter(|m| find.is_empty() || m.to_lowercase().contains(&find)).collect();
            let most = (ui.ctx().content_rect().height() - 400.0).clamp(120.0, 380.0);
            const TALL: f32 = 40.0;
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().max_height(most).auto_shrink([false, true]).show_rows(ui, TALL, shown.len(), |ui, rows| {
                    for m in &shown[rows] {
                        ui.push_id(m, |ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, TALL), Sense::hover());
                            let lit = !x.off.contains(*m);
                            let mine = x.own.contains(m);
                            let left = r.with_max_x(r.right() - 130.0);
                            let hit = ui.interact(left, ui.id().with("on"), Sense::click());
                            hit.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, lit, m.as_str()));
                            wash(ui, &hit, left, 8, l.soft, hit.has_focus());
                            if hit.clicked() {
                                act = Some(Do::Turn(m.to_string()));
                            }
                            tick_box(ui, hit.id, pos2(r.left() + 18.0, r.center().y), lit);
                            let about = match x.reads.get(*m) { Some(n) => tf!("一次能读 {}", size(*n)), None if mine => tr("手动添加的").into(), None => String::new() };
                            let g = cut(ui, m, FontId::proportional(14.0), if lit { l.ink } else { l.dim }, left.width() - 46.0);
                            let y = if about.is_empty() { r.center().y - g.size().y / 2.0 } else { r.top() + 3.0 };
                            ui.painter().galley(pos2(r.left() + 38.0, y), g, l.ink);
                            let g = cut(ui, &about, FontId::proportional(11.5), l.dim, left.width() - 46.0);
                            ui.painter().galley(pos2(r.left() + 38.0, r.top() + 22.0), g, l.dim);
                            hit.on_hover_text(m.as_str());
                            ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_max(pos2(left.right(), r.top()), r.max)).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                if foreign && **m == main {
                                    ui.add_space(6.0);
                                    let w = chip_width(ui, tr("默认"));
                                    let (c, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
                                    chip(ui, pos2(c.left(), c.center().y), tr("默认"), true);
                                } else if foreign && lit && text_button(ui, tr("设为默认")).clicked() {
                                    act = Some(Do::Main(m.to_string()));
                                }
                                if mine && text_button(ui, tr("删除")).clicked() {
                                    act = Some(Do::Drop(m.to_string()));
                                }
                            });
                        });
                    }
                });
            });
            if shown.is_empty() && !find.is_empty() {
                note(ui, tr("没有找到。"));
            }
            ui.label(small(tr("列表里没有的，可以在这里写上"), l.dim));
            ui.horizontal(|ui| {
                let r = field(ui, &mut p.add, tr("对方网站上写的模型名"), W - 110.0);
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if button(ui, None, tr("添加"), false, None, 34.0).clicked() || enter {
                    act = Some(Do::Add);
                }
            });
            if !p.said.is_empty() {
                ui.add(egui::Label::new(RichText::new(&p.said).size(13.0).color(l.red)).wrap());
            }
            ui.add_space(2.0);
            if button(ui, None, tr("完成"), true, None, 34.0).clicked() {
                done = true;
            }
        });
        if again {
            self.ask_models(&x.id);
        }
        if let Some(a) = act {
            self.turn_models(&mut p, a);
        }
        if !done && !r.should_close() {
            self.lines.pick = Some(p);
        }
    }

    fn turn_models(&mut self, p: &mut Pick, act: Do) {
        let Some(x) = self.sh.saved.lines.iter_mut().find(|x| x.id == p.id) else { return };
        let was = x.clone();
        p.said.clear();
        let mut test = false;
        match act {
            Do::Turn(m) => if !x.off.remove(&m) {
                if x.on().count() < 2 {
                    p.said = tr("至少要留一个模型。").into();
                    return;
                }
                x.off.insert(m);
            },
            Do::Main(m) => x.model = m,
            Do::Drop(m) => {
                if x.all().count() > 1 && x.on().all(|o| *o == m) {
                    p.said = tr("至少要留一个模型。").into();
                    return;
                }
                x.own.retain(|o| *o != m);
                x.off.remove(&m);
                if x.model == m { x.model.clear() }
            }
            Do::Add => {
                let m = p.add.trim().to_string();
                if !named(&m) {
                    p.said = tr("模型名不对，请从对方网站上复制，例如 deepseek-v4-pro。").into();
                    return;
                }
                x.off.remove(&m);
                if !x.all().any(|o| *o == m) { x.own.push(m) }
                p.add.clear();
                // It may be what the line was missing.
                test = x.ok != Some(true);
            }
            // Those the search leaves, or all; the usual one stays on.
            Do::All(on) => {
                let (find, main) = (p.find.trim().to_lowercase(), x.main());
                let these: Vec<String> = x.all().filter(|m| m.to_lowercase().contains(&find) && (on || **m != main)).cloned().collect();
                for m in these {
                    if on { x.off.remove(&m); } else { x.off.insert(m); }
                }
            }
        }
        self.models_changed(&was);
        if test {
            self.test_line(&was.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_sizes() {
        assert!(named("deepseek/deepseek-v4-pro:free") && !named("--resume") && !named("a b") && !named(""));
        assert_eq!((size(128_000), size(1_000_000), size(1_048_576), size(983_616)), ("128K".into(), "1M".into(), "1M".into(), "983K".into()));
    }
}
