//! Which models can be chosen. Claude Code names the newest of each family; the exact versions come
//! from Anthropic's list, so an older one that still runs can be picked too.
use crate::tf;
use crate::i18n::tr;
use crate::engine::Model;
use crate::theme::*;
use egui::{pos2, vec2, FontId, RichText, Sense, Ui};
use std::time::{SystemTime, UNIX_EPOCH};

pub const EFFORTS: [(&str, &str); 5] = [("low", "低"), ("medium", "中"), ("high", "高"), ("xhigh", "很高"), ("max", "最高")];
const ALL: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const NO_XHIGH: &[&str] = &["low", "medium", "high", "max"];

struct Version {
    id: &'static str,
    name: &'static str,
    efforts: &'static [&'static str],
    /// Unix time after which Anthropic no longer serves it, once that is announced.
    ends: u64,
}

const fn v(id: &'static str, name: &'static str, efforts: &'static [&'static str]) -> Version {
    Version { id, name, efforts, ends: u64::MAX }
}

/// (Claude Code's name for the newest one, family, versions). Checked on 2026-12-22 against
/// https://platform.claude.com/docs/en/about-claude/model-deprecations
const FAMILIES: [(&str, &str, &[Version]); 4] = [
    ("opus", "Opus", &[
        v("claude-opus-5-6", "Opus 5.6", ALL), v("claude-opus-5-5", "Opus 5.5", ALL), v("claude-opus-5", "Opus 5", ALL),
        v("claude-opus-4-8", "Opus 4.8", ALL), v("claude-opus-4-7", "Opus 4.7", ALL), v("claude-opus-4-6", "Opus 4.6", NO_XHIGH),
        Version { id: "claude-opus-4-5", name: "Opus 4.5", efforts: &["low", "medium", "high"], ends: 1_800_576_000 }, // 2027-01-22
    ]),
    ("fable", "Fable", &[v("claude-fable-5-2", "Fable 5.2", ALL), v("claude-fable-5-1", "Fable 5.1", ALL), v("claude-fable-5", "Fable 5", ALL)]),
    ("sonnet", "Sonnet", &[
        v("claude-sonnet-5-6", "Sonnet 5.6", ALL), v("claude-sonnet-5-5", "Sonnet 5.5", ALL), v("claude-sonnet-5", "Sonnet 5", ALL),
        v("claude-sonnet-4-6", "Sonnet 4.6", NO_XHIGH),
    ]),
    ("haiku", "Haiku", &[v("claude-haiku-5-5", "Haiku 5.5", ALL), v("claude-haiku-4-5", "Haiku 4.5", &[])]),
];

fn known(id: &str) -> Option<&'static Version> {
    FAMILIES.iter().flat_map(|f| f.2).find(|v| v.id == id)
}

/// "Opus 5.6" out of "Opus 5.6 · For complex work".
fn lead(m: &Model) -> &str {
    m.about.split(" · ").next().unwrap_or("").trim()
}

/// Every version of one family: a newer one Claude Code reports first, then the list above.
fn versions(alias: &str, from: &[Model], now: u64) -> Vec<(String, String, bool)> {
    let Some(f) = FAMILIES.iter().find(|f| f.0 == alias) else { return vec![] };
    let mut all: Vec<_> = f.2.iter().filter(|v| v.ends > now).map(|v| (v.id.to_string(), v.name.to_string(), v.ends < u64::MAX)).collect();
    if let Some(m) = from.iter().find(|m| m.value == alias && !m.resolved.is_empty() && known(&m.resolved).is_none()) {
        all.insert(0, (m.resolved.clone(), lead(m).to_string(), false));
    }
    all
}

/// The short name for a chosen value; an id nobody knows is shown as it is.
pub fn name(value: &str, from: &[Model]) -> String {
    if value.is_empty() || value == "default" {
        return tr("默认模型").into();
    }
    known(value).map(|v| v.name.to_string())
        .or_else(|| FAMILIES.iter().find(|f| f.0 == value).map(|f| f.1.to_string()))
        .or_else(|| from.iter().find(|m| m.value == value).map(|m| m.name.clone()))
        .or_else(|| from.iter().find(|m| m.resolved == value).map(|m| lead(m).to_string()))
        .unwrap_or_else(|| value.into())
}

pub fn efforts(value: &str, from: &[Model]) -> Vec<String> {
    let value = if value.is_empty() { "default" } else { value };
    match (known(value), from.iter().find(|m| m.value == value)) {
        (Some(v), _) => v.efforts.iter().map(|e| e.to_string()).collect(),
        (_, Some(m)) => m.efforts.clone(),
        _ => ALL.iter().map(|e| e.to_string()).collect(),
    }
}

/// It becomes an argument of Claude Code, so nothing that could read as an option.
fn usable(id: &str) -> bool {
    !id.is_empty() && id.len() <= 120 && !id.starts_with('-') && id.chars().all(|c| c.is_ascii_graphic())
}

/// Names shown at once; more are found by typing.
const MANY: usize = 60;

/// What was clicked in the menu.
pub enum Hit {
    /// The newly chosen value; empty means Claude Code's default.
    Model(String),
    /// Choose which models a line offers.
    Manage,
}

/// The menu's content. `own` is the usual model of a line without Claude, where Claude's names mean nothing;
/// `hidden` are versions switched off on the `line` in use.
pub fn menu(ui: &mut Ui, now: &str, from: &[Model], own: Option<&str>, hidden: &[String], line: bool) -> Option<Hit> {
    let l = look(ui);
    let id = ui.id().with("family");
    let today = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (mine, typing) = (FAMILIES.iter().find(|f| f.0 == now || versions(f.0, from, 0).iter().any(|v| v.0 == now)).map(|f| f.0), egui::Id::new("model id"));
    let mut open = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| mine.unwrap_or("").into());
    let (mut new, mut manage) = (None, false);
    ui.set_width(300.0);
    let gone = |v: &(String, String, bool)| hidden.contains(&v.0);
    let newest = |alias: &str| from.iter().find(|m| m.value == alias).map(|m| lead(m).to_string()).filter(|t| !t.is_empty());
    // A menu keeps the height it opened with, so it is told how tall its content is now.
    let tall = ui.id().with("height");
    let most = (ui.ctx().content_rect().height() - 210.0).min(460.0);
    let h = ui.data(|d| d.get_temp::<f32>(tall)).unwrap_or(260.0).min(most);
    let got = egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).show(ui, |ui| {
        ui.set_width(300.0);
        let (usual, about) = own.map_or((now.is_empty() || now == "default", tr("由 Claude Code 按你的套餐选择").to_string()), |o| (now == o || crate::lines::ours(now) && !from.iter().any(|m| m.value == now), from.iter().find(|m| m.value == o).map_or(o, |m| m.name.as_str()).into()));
        if choice(ui, usual, tr("默认模型"), &about) {
            new = Some(String::new());
        }
        for (alias, name, _) in FAMILIES.iter().filter(|f| own.is_none() && !versions(f.0, from, today).iter().all(gone)) {
            let shown = open == *alias;
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
            wash(ui, &resp, r, 7, l.soft, resp.has_focus());
            let v = follow(ui.ctx(), ui.id().with(("open", alias)), shown);
            arrow(ui.painter(), pos2(r.left() + 15.0, r.center().y), 12.0, v, l.dim);
            let g = cut(ui, name, if mine == Some(*alias) { bold(14.0) } else { FontId::proportional(14.0) }, l.ink, 200.0);
            ui.painter().galley(pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0), g, l.ink);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, *name));
            if resp.clicked() {
                open = if shown { "-".into() } else { alias.to_string() };
            }
            if !shown {
                continue;
            }
            ui.indent(alias, |ui| {
                let about = newest(alias).map_or(String::new(), |t| tf!("现在是 {}，出新版会自动换", t));
                if choice(ui, now == *alias, tr("总是用最新的"), &about) {
                    new = Some(alias.to_string());
                }
                for (id, name, ends) in versions(alias, from, today).into_iter().filter(|v| !gone(v)) {
                    if choice(ui, now == id, &name, if ends { tr("即将停用") } else { "" }) {
                        new = Some(id);
                    }
                }
            });
        }
        let more: Vec<_> = from.iter().filter(|m| m.value != "default" && own != Some(m.value.as_str()) && !FAMILIES.iter().any(|f| f.0 == m.value)).collect();
        let finding = egui::Id::new("find model");
        let mut find = ui.data(|d| d.get_temp::<String>(finding)).unwrap_or_default();
        if more.len() > 10 {
            ui.add_space(4.0);
            ui.add(egui::TextEdit::singleline(&mut find).hint_text(RichText::new(tr("找模型")).color(l.dim)).desired_width(f32::INFINITY).margin(vec2(10.0, 7.0)));
            ui.data_mut(|d| d.insert_temp(finding, find.clone()));
        } else {
            find.clear();
        }
        let find = find.trim().to_lowercase();
        let more: Vec<_> = more.into_iter().filter(|m| m.name.to_lowercase().contains(&find)).collect();
        for m in more.iter().take(MANY) {
            if choice(ui, now == m.value, &m.name, &m.about) {
                new = Some(m.value.clone());
            }
        }
        if more.len() > MANY {
            ui.label(small(tf!("  还有 {} 个，写名字可以找到", more.len() - MANY), l.dim));
        }
        ui.separator();
        if line && choice(ui, false, tr("启用或禁用模型…"), tr("列表来自这条线路，会自动更新")) {
            manage = true;
            ui.close();
        }
        ui.label(small(tr("  其他模型 ID，回车确认"), l.dim));
        let mut t = ui.data(|d| d.get_temp::<String>(typing)).unwrap_or_default();
        let r = ui.add(egui::TextEdit::singleline(&mut t).hint_text(RichText::new(if own.is_some() { tr("对方网站上写的模型名") } else { "claude-…" }).color(l.dim)).desired_width(f32::INFINITY).margin(vec2(10.0, 7.0)));
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && usable(t.trim()) {
            new = Some(t.trim().to_string());
            t.clear();
            ui.close();
        }
        ui.data_mut(|d| d.insert_temp(typing, t));
    });
    if (got.content_size.y.min(most) - h).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(tall, got.content_size.y));
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| if new.is_some() { d.remove::<String>(id); } else { d.insert_temp(id, open); });
    if manage { Some(Hit::Manage) } else { new.map(Hit::Model) }
}

/// The menu for how long to think. Returns the new value; empty is the model's own default.
pub fn effort_menu(ui: &mut Ui, now: &str, can: &[String]) -> Option<&'static str> {
    let l = look(ui);
    ui.set_width(210.0);
    ui.label(small(tr("  越高想得越久，用量也越多"), l.dim));
    let mut new = choice(ui, now.is_empty(), tr("默认"), "").then_some("");
    for (v, n) in EFFORTS.into_iter().filter(|e| can.iter().any(|x| x == e.0)) {
        if choice(ui, now == v, tr(n), "") {
            new = Some(v);
        }
    }
    new
}

pub fn effort_name(v: &str) -> String {
    EFFORTS.iter().find(|e| e.0 == v).map_or(tr("力度 默认").into(), |e| tf!("力度 {}", tr(e.1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_versions_until_they_end() {
        let new = Model { value: "opus".into(), about: "Opus 6 · New".into(), resolved: "claude-opus-6".into(), ..Default::default() };
        let v = versions("opus", &[new.clone()], 1_798_000_000);
        assert_eq!((v[0].0.as_str(), v[0].1.as_str()), ("claude-opus-6", "Opus 6"));
        assert!(v.iter().any(|v| v.0 == "claude-opus-4-5"));
        assert!(!versions("opus", &[], 1_800_600_000).iter().any(|v| v.0 == "claude-opus-4-5"));
        assert_eq!(name("claude-opus-6", &[new]), "Opus 6");
        assert_eq!(name("claude-sonnet-4-6", &[]), "Sonnet 4.6");
        assert!(efforts("claude-haiku-4-5", &[]).is_empty());
        assert!(usable("claude-x[1m]") && !usable("--resume") && !usable("a b"));
    }
}
