//! The part of Markdown that replies use: headings, lists, tables, quotes, code, bold, links.
use crate::tf;
use crate::theme::*;
use egui::{text::LayoutJob, Color32, FontFamily, FontId, TextFormat, Ui};

#[derive(Debug, PartialEq)]
enum Block<'a> {
    Code(&'a str, String),
    Head(usize, &'a str),
    Item(usize, String, &'a str),
    Quote(&'a str),
    Table(Vec<Vec<String>>),
    Rule,
    Text(String),
}

fn blocks(t: &str) -> Vec<Block<'_>> {
    let mut v = vec![];
    let mut lines = t.lines().peekable();
    while let Some(raw) = lines.next() {
        let line = raw.trim_end();
        let s = line.trim_start();
        let pad = line.len() - s.len();
        if let Some(lang) = s.strip_prefix("```") {
            let mut code = String::new();
            for l in lines.by_ref() {
                if l.trim_start().starts_with("```") {
                    break;
                }
                code.push_str(l.get(pad.min(l.len() - l.trim_start().len())..).unwrap_or(l));
                code.push('\n');
            }
            code.truncate(code.trim_end().len());
            v.push(Block::Code(lang.trim(), code));
        } else if s.is_empty() {
        } else if s.starts_with('#') && s.trim_start_matches('#').starts_with(' ') {
            let n = s.len() - s.trim_start_matches('#').len();
            v.push(Block::Head(n, s[n..].trim()));
        } else if ["---", "***", "___"].contains(&s) {
            v.push(Block::Rule);
        } else if let Some(r) = s.strip_prefix("- ").or(s.strip_prefix("* ")).or(s.strip_prefix("+ ")) {
            v.push(Block::Item(pad / 2, "•".into(), r));
        } else if let Some((n, r)) = s.split_once(". ").filter(|(n, _)| !n.is_empty() && n.len() < 4 && n.bytes().all(|b| b.is_ascii_digit())) {
            v.push(Block::Item(pad / 2, format!("{n}."), r));
        } else if let Some(r) = s.strip_prefix('>') {
            v.push(Block::Quote(r.trim()));
        } else if s.starts_with('|') && lines.peek().is_some_and(|n| n.contains("--") && n.trim_start().starts_with('|')) {
            let cells = |l: &str| l.trim().trim_matches('|').split('|').map(|c| c.trim().to_string()).collect::<Vec<_>>();
            let mut rows = vec![cells(s)];
            lines.next();
            while let Some(l) = lines.next_if(|l| l.trim_start().starts_with('|')) {
                rows.push(cells(l));
            }
            v.push(Block::Table(rows));
        } else if let Some(Block::Text(p)) = v.last_mut().filter(|_| !t[..raw.as_ptr() as usize - t.as_ptr() as usize].trim_end_matches([' ', '\r']).ends_with("\n\n")) {
            p.push('\n');
            p.push_str(s);
        } else {
            v.push(Block::Text(s.into()));
        }
    }
    v
}

#[derive(Debug, PartialEq)]
enum Bit<'a> {
    Plain(&'a str),
    Bold(&'a str),
    Code(&'a str),
    Link(&'a str, &'a str),
}

fn bits(t: &str) -> Vec<Bit<'_>> {
    let mut v = vec![];
    let (mut from, mut i) = (0, 0);
    while i < t.len() {
        let r = &t[i..];
        let hit = if let Some(x) = r.strip_prefix("**") {
            x.find("**").filter(|n| *n > 0).map(|n| (Bit::Bold(&x[..n]), n + 4))
        } else if let Some(x) = r.strip_prefix('`') {
            x.find('`').filter(|n| *n > 0).map(|n| (Bit::Code(&x[..n]), n + 2))
        } else if let Some(x) = r.strip_prefix('[') {
            x.find("](").and_then(|a| {
                let u = &x[a + 2..];
                let b = u.find(')')?;
                (!x[..a].contains('\n') && u.starts_with("http")).then_some((Bit::Link(&x[..a], &u[..b]), a + b + 4))
            })
        } else {
            None
        };
        if let Some((b, n)) = hit {
            if from < i {
                v.push(Bit::Plain(&t[from..i]));
            }
            v.push(b);
            i += n;
            from = i;
        } else {
            i += r.chars().next().map_or(1, char::len_utf8);
        }
    }
    if from < t.len() {
        v.push(Bit::Plain(&t[from..]));
    }
    v
}

fn inline(ui: &mut Ui, t: &str, size: f32, heavy: bool, color: Color32) {
    let l = look(ui);
    let fam = |b: bool| if b { FontFamily::Name("bold".into()) } else { FontFamily::Proportional };
    let format = |font: FontId, color| TextFormat { font_id: font, color, line_height: Some(size * 1.6), valign: egui::Align::Center, ..Default::default() };
    let all = bits(t);
    let mut job = LayoutJob::default();
    let mut links = vec![];
    for b in all {
        match b {
            Bit::Plain(s) => job.append(s, 0.0, format(FontId::new(size, fam(heavy)), color)),
            Bit::Bold(s) => job.append(s, 0.0, format(FontId::new(size, fam(true)), color)),
            Bit::Code(s) => job.append(s, 0.0, TextFormat { background: l.soft, expand_bg: 2.0, line_height: None, ..format(FontId::monospace(size - 1.5), l.ink) }),
            Bit::Link(s, u) => {
                let a = job.text.len();
                job.append(s, 0.0, TextFormat { underline: egui::Stroke::new(1.0_f32, l.accent), ..format(FontId::new(size, fam(heavy)), l.accent) });
                links.push((a..job.text.len(), u.to_string()));
            }
        }
    }
    let r = ui.add(egui::Label::new(job.clone()).wrap());
    if links.is_empty() {
        return;
    }
    // Find which link, if any, is under the pointer.
    job.wrap.max_width = r.rect.width();
    if let Some(p) = r.hover_pos() {
        let g = ui.fonts_mut(|f| f.layout_job(job));
        let at = g.cursor_from_pos(p - r.rect.min).index;
        let byte = g.text().char_indices().nth(at.into()).map_or(g.text().len(), |x| x.0);
        if let Some((_, u)) = links.iter().find(|(s, _)| s.contains(&byte)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if ui.input(|i| i.pointer.primary_clicked()) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(u));
            }
            r.on_hover_text(u);
        }
    }
}

pub fn show(ui: &mut Ui, text: &str) {
    let l = look(ui);
    let list = blocks(text);
    for (i, b) in list.iter().enumerate() {
        let tight = matches!(b, Block::Item(..)) && i > 0 && matches!(list[i - 1], Block::Item(..));
        if i > 0 {
            // Boxes and new sections stand apart; a list reads as one piece.
            let boxed = |b: &Block| matches!(b, Block::Code(..) | Block::Table(..));
            ui.add_space(match b {
                _ if tight => 2.0,
                Block::Head(..) => 16.0,
                _ if boxed(b) || boxed(&list[i - 1]) => 10.0,
                _ => 8.0,
            });
        }
        match b {
            Block::Code(lang, code) => {
                let id = ui.next_auto_id();
                let top = ui.cursor().min;
                code_box(ui, id, 460.0, |ui| code_text(ui, code, 13.0, l.ink, |_| Color32::TRANSPARENT));
                let right = ui.min_rect().right();
                let r = egui::Rect::from_min_size(egui::pos2(right - 34.0, top.y + 5.0), egui::vec2(28.0, 28.0));
                // A separate child, so the button does not move what follows.
                let mut over = ui.new_child(egui::UiBuilder::new().max_rect(r));
                if icon_button(&mut over, Icon::Copy, 28.0, &tf!("复制代码{}", if lang.is_empty() { String::new() } else { tf!("（{}）", lang) })).clicked() {
                    ui.ctx().copy_text(code.clone());
                }
            }
            Block::Head(n, t) => inline(ui, t, [20.0, 18.0, 16.0][(*n).clamp(1, 3) - 1], true, l.ink),
            Block::Item(depth, dot, t) => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_space(4.0 + *depth as f32 * 18.0);
                    let j = LayoutJob::single_section(dot.clone(), TextFormat { font_id: FontId::proportional(15.0), color: l.dim, line_height: Some(24.0), valign: egui::Align::Center, ..Default::default() });
                    ui.add_sized([16.0, 24.0], egui::Label::new(j));
                    ui.vertical(|ui| inline(ui, t, 15.0, false, l.ink));
                });
            }
            Block::Quote(t) => {
                let r = ui.horizontal_top(|ui| {
                    ui.add_space(16.0);
                    ui.vertical(|ui| inline(ui, t, 15.0, false, l.dim));
                }).response.rect;
                ui.painter().rect_filled(egui::Rect::from_min_max(r.min + egui::vec2(3.0, 2.0), egui::pos2(r.left() + 6.0, r.bottom() - 2.0)), 1.5, l.accent.gamma_multiply(0.55));
            }
            Block::Table(rows) => {
                let id = ui.next_auto_id();
                code_box(ui, id, 460.0, |ui| {
                    egui::Grid::new(id.with("grid")).spacing([24.0, 8.0]).show(ui, |ui| {
                        for (n, row) in rows.iter().enumerate() {
                            for c in row {
                                ui.scope(|ui| {
                                    ui.set_max_width(320.0);
                                    inline(ui, c, 14.0, n == 0, l.ink);
                                });
                            }
                            ui.end_row();
                        }
                    });
                });
            }
            Block::Rule => {
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 9.0), egui::Sense::hover());
                ui.painter().hline(r.x_range(), r.center().y, egui::Stroke::new(1.0_f32, l.line));
            }
            Block::Text(t) => inline(ui, t, 15.0, false, l.ink),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_blocks() {
        let b = blocks("# 标题\n正文\n接着\n\n- 一\n  - 二\n1. 三\n```rust\nfn a() {}\n```\n| a | b |\n|---|---|\n| 1 | 2 |");
        assert_eq!(b, [
            Block::Head(1, "标题"), Block::Text("正文\n接着".into()), Block::Item(0, "•".into(), "一"), Block::Item(1, "•".into(), "二"),
            Block::Item(0, "1.".into(), "三"), Block::Code("rust", "fn a() {}".into()),
            Block::Table(vec![vec!["a".into(), "b".into()], vec!["1".into(), "2".into()]]),
        ]);
        blocks("```没有结束\n  字");
    }

    #[test]
    fn splits_inline() {
        assert_eq!(bits("改 **这里** 的 `x[0]`，见[文档](https://a.b)*"), [
            Bit::Plain("改 "), Bit::Bold("这里"), Bit::Plain(" 的 "), Bit::Code("x[0]"), Bit::Plain("，见"), Bit::Link("文档", "https://a.b"), Bit::Plain("*"),
        ]);
        assert_eq!(bits("**没关 `也没关 [x](javascript:1)").len(), 1);
    }
}
