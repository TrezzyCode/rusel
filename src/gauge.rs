//! What is used up: a window over the ring in the message box, and the same bars in the panel and the settings.
use crate::i18n::tr;
use crate::settings::Page;
use crate::theme::*;
use crate::{foot, ledger, store, tf, App, Done, Panel};
use egui::{vec2, Align, Rect, RichText, Sense, Stroke, Ui};
use serde_json::Value;

/// A share that is used, with a line under it.
fn bar(ui: &mut Ui, name: &str, part: f64, at_right: &str, note: &str) {
    let l = look(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).size(13.5));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(format!("{:.0}%", part * 100.0)).size(13.0));
            if !at_right.is_empty() { ui.label(small(at_right, l.dim)); }
        });
    });
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ProgressIndicator, true, format!("{name} {:.0}%", part * 100.0)));
    ui.painter().rect_filled(r, 3, l.line);
    let w = r.width() * part.clamp(0.0, 1.0) as f32;
    if part > 0.0 { ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(w.max(4.0), 6.0)), 3, if part > 0.85 { l.red } else { l.accent }); }
    if !note.is_empty() { ui.label(small(note, l.dim)); }
    ui.add_space(12.0);
}

/// When a limit starts again. Claude Code has given it both as text and as seconds.
fn resets(v: &Value) -> Option<String> {
    let at = v.as_u64().or_else(|| store::seconds(v.as_str()?))?;
    Some(tf!("{} 重置", foot::day_time(at)))
}

/// The limits of a Claude plan. False when the account has none.
fn limits(ui: &mut Ui, u: &Value) -> bool {
    let Some(r) = u["rate_limits"].as_object() else { return false };
    let mut some = false;
    for (k, name) in [("five_hour", tr("5 小时额度")), ("seven_day", tr("每周额度")), ("seven_day_opus", tr("每周 Opus 额度")), ("seven_day_sonnet", tr("每周 Sonnet 额度"))] {
        if let Some((v, p)) = r.get(k).and_then(|v| Some((v, v["utilization"].as_f64()?))) {
            bar(ui, name, p / 100.0, &resets(&v["resets_at"]).unwrap_or_default(), "");
            some = true;
        }
    }
    some
}

fn context(ui: &mut Ui, x: &Value) {
    let (u, m) = (x["used"].as_f64().unwrap_or(0.0), x["max"].as_f64().unwrap_or(1.0).max(1.0));
    bar(ui, tr("这个对话的上下文"), u / m, &format!("{:.0}k / {:.0}k", u / 1000.0, m / 1000.0), "");
}

impl App {
    /// In the panel at the right and in the settings.
    pub fn usage_view(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let quiet = |ui: &mut Ui, t: &str| { ui.label(RichText::new(t).size(13.5).color(l.dim)); };
        let out = self.sh.out;
        let Some(c) = self.chat() else { return quiet(ui, tr("先打开一个项目文件夹，或到“聊天”里看。")) };
        if let Some(x) = &c.context { context(ui, x) }
        let Some(u) = &c.usage else { return quiet(ui, if out { tr("登录或接上 API 以后，这里才有内容。") } else { tr("正在读取…") }) };
        if !limits(ui, u) { quiet(ui, tr("使用订阅账号登录后，这里会显示套餐额度。")) }
        if c.cost > 0.0 {
            ui.add_space(6.0);
            ui.label(small(tf!("这个对话按 API 价格折算约 ${:.2}", c.cost), l.dim)).on_hover_text(tr("订阅账号不会为此另外付费"));
        }
        if button(ui, Some(Icon::Globe), tr("在浏览器里看完整用量"), false, None, 32.0).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab("https://claude.ai/settings/usage"));
        }
    }

    /// The window over the ring in the message box.
    pub fn gauge_view(&mut self, ui: &Ui) {
        let claude = self.with_claude();
        let out = self.sh.out;
        let line = self.sh.via().map(|v| (v.line.name.clone(), v.line.balance.clone()));
        let Some(c) = self.chat() else { return };
        let Some(at) = c.gauge else { return };
        if std::mem::take(&mut c.gauge_new) {
            let ask = c.session.clone().filter(|_| !crate::place::is_far(&c.dir)).map(|id| (c.dir.clone(), id));
            if let Some((d, id)) = ask { self.off(move || Done::Spent(id.clone(), ledger::spent(&d, &id))) }
            if !out { self.ask_panel(Panel::Usage) }
        }
        let Some(c) = self.chat() else { return };
        let mut open = c.gauge_open;
        if !open { return }
        let (x, u, id, title) = (c.context.clone(), c.usage.clone(), c.session.clone(), c.title.clone());
        let far = crate::place::is_far(&c.dir);
        let sum = self.spent.as_ref().filter(|s| Some(&s.0) == id.as_ref()).map(|s| s.1);
        let l = look(ui);
        let mut all = false;
        let edge = |ui: &mut Ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0_f32, l.line));
            ui.add_space(10.0);
        };
        egui::Popup::new(ui.id().with("gauge"), ui.ctx().clone(), at.expand(4.0), ui.layer_id())
            .align(egui::RectAlign::TOP_END).align_alternatives(&[]).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).open_bool(&mut open)
            .frame(egui::Frame::popup(ui.style()).inner_margin(16).corner_radius(14)).show(|ui| {
                ui.set_width(324.0);
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.label(small(tr("这个对话"), l.dim));
                if id.is_some() {
                    let g = cut(ui, if title.is_empty() { tr("新对话") } else { &title }, bold(14.0), l.ink, ui.available_width());
                    ui.label(g);
                }
                match sum {
                    Some((get, put, n)) if n > 0 => { ui.label(small(format!("{}  ·  {}", tf!("读 {}，写 {}", foot::count(get), foot::count(put)), tf!("{} 次调用", n)), l.dim)); }
                    // Its record is on the other computer.
                    None if far => {}
                    None if id.is_some() => { ui.label(small(tr("正在读取…"), l.dim)); }
                    _ => { ui.label(small(tr("还没有用量"), l.dim)); }
                }
                ui.add_space(6.0);
                match &x {
                    Some(x) => context(ui, x),
                    None => { ui.add_space(4.0); }
                }
                edge(ui);
                ui.horizontal(|ui| {
                    ui.label(small(line.as_ref().map_or(tr("套餐额度"), |_| tr("线路")), l.dim));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let r = ui.add(egui::Label::new(RichText::new(tr("查看全部")).size(13.0).color(l.accent)).sense(Sense::click()));
                        all = r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                    });
                });
                ui.add_space(4.0);
                if let Some((name, left)) = &line {
                    ui.label(RichText::new(name).size(13.5));
                    ui.label(small(if left.is_empty() { tr("用线路时没有套餐额度，费用看对方网站。").to_string() } else { tf!("{}（上次测试时）", left) }, l.dim));
                } else {
                    match &u {
                        _ if out => { ui.label(small(tr("登录或接上 API 以后，这里才有内容。"), l.dim)); }
                        _ if !claude => { ui.label(small(tr("用 API Key 时按量计费，没有套餐额度。"), l.dim)); }
                        None => { ui.label(small(tr("正在读取…"), l.dim)); }
                        Some(u) => if !limits(ui, u) { ui.label(small(tr("使用订阅账号登录后，这里会显示套餐额度。"), l.dim)); },
                    }
                }
            });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) { open = false }
        if let Some(c) = self.chat() { c.gauge_open = open && !all }
        if all { self.open_settings(Page::Usage) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_of_giving_a_time() {
        let a = resets(&"2026-12-24T10:00:00Z".into());
        assert!(a.is_some() && a == resets(&1_798_106_400_u64.into()));
        assert!(resets(&Value::Null).is_none() && resets(&"soon".into()).is_none());
    }
}
