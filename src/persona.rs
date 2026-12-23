//! Personas: how Claude talks and works in a conversation. They are Claude Code's own "output
//! styles", files in ~/.claude/output-styles, so one made here also works in a terminal and back.
use crate::tf;
use crate::i18n::tr;
use crate::personas::{Own, OURS};
use crate::settings::note;
use crate::store::claude_dir;
use crate::theme::*;
use crate::App;
use egui::{pos2, vec2, FontId, Rect, RichText, Sense, Stroke, Ui, UiBuilder};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Nothing is passed on; Claude Code's own setting decides.
    Plain,
    Official,
    Ours,
    Mine,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Persona {
    /// What Claude Code calls it, and what is remembered for a conversation. Empty is the default.
    pub value: String,
    pub name: String,
    pub kind: Kind,
    /// What one of ours is for, such as 编程.
    pub field: &'static str,
    pub about: String,
    pub text: String,
    /// Claude Code's own rules for software work stay in force.
    pub keep: bool,
    pub path: Option<PathBuf>,
    /// Header lines of the file this program does not know, kept as they are.
    rest: String,
}

/// (Claude Code's name, ours, what it does). https://code.claude.com/docs/en/output-styles
const OFFICIAL: [(&str, &str, &str); 4] = [
    ("Concise", "简洁", "回答更短，少做铺垫，只留要点。"),
    ("Explanatory", "讲解", "一边做一边讲为什么这样做，适合想看懂代码的时候。"),
    ("Learning", "陪练", "把一些小段留给你自己写，边做边学。适合代码。"),
    ("Proactive", "主动", "少问多做，遇到小决定自己拿主意，直接往下推进。适合代码。"),
];

fn folder() -> Option<PathBuf> {
    Some(claude_dir()?.join("output-styles"))
}

fn own_file(o: &Own) -> Option<PathBuf> {
    Some(folder()?.join(o.value() + ".md"))
}

/// Everything to choose from: the default, Claude Code's, ours, then the user's own by name.
pub fn all() -> Vec<Persona> {
    let new = |value: &str, name: &str, kind, about: &str| Persona { value: value.into(), name: name.into(), kind, field: "", about: about.into(), text: String::new(), keep: true, path: None, rest: String::new() };
    let mut v = vec![new("", tr("默认"), Kind::Plain, tr("Claude 原本的样子。在 Claude Code 里另外设过输出风格的话，就用那个。"))];
    v.extend(OFFICIAL.iter().map(|o| new(o.0, tr(o.1), Kind::Official, tr(o.2))));
    v.extend(OURS.iter().map(|o| {
        let w = o.words();
        Persona { text: w.text.trim().into(), field: tr(o.field), keep: o.keep, ..new(&o.value(), w.name, Kind::Ours, w.about) }
    }));
    let mut mine: Vec<Persona> = folder().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().filter_map(|e| {
        let p = e.path();
        if p.extension()? != "md" || OURS.iter().any(|o| own_file(o).as_ref() == Some(&p)) || e.metadata().ok()?.len() > 1 << 20 {
            return None;
        }
        Some(parse(&p, &std::fs::read_to_string(&p).ok()?))
    }).collect();
    mine.sort_by_key(|p| p.name.to_lowercase());
    v.extend(mine);
    v
}

/// The name to show for a remembered value, without reading the disk.
pub fn name(value: &str) -> &str {
    let ours = || value.strip_prefix("rusel-").and_then(|id| OURS.iter().find(|o| o.id == id));
    match OFFICIAL.iter().find(|o| o.0 == value) {
        Some(o) => tr(o.1),
        None if value.is_empty() => tr("默认"),
        None => ours().map_or(value, |o| o.words().name),
    }
}

pub fn parse(p: &Path, t: &str) -> Persona {
    let t = t.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut me = Persona { value: stem.clone(), name: stem, kind: Kind::Mine, field: "", about: String::new(), text: t.trim().into(), keep: false, path: Some(p.into()), rest: String::new() };
    let Some((head, body)) = t.strip_prefix("---\n").and_then(|r| r.split_once("\n---")) else { return me };
    me.text = body.split_once('\n').map_or("", |b| b.1).trim().into();
    let mut lines = head.lines().peekable();
    while let Some(l) = lines.next() {
        let (k, v) = l.split_once(':').unwrap_or((l, ""));
        let mut v = v.trim().to_string();
        let mut raw = l.to_string();
        // A value may go on in indented lines, with or without a > or | mark.
        while let Some(more) = lines.next_if(|n| n.starts_with([' ', '\t'])) {
            raw += &format!("\n{more}");
            v = format!("{} {}", v.trim_start_matches(['>', '|', '-']).trim(), more.trim());
        }
        let v = serde_json::from_str::<String>(&v).unwrap_or_else(|_| v.trim_matches(['\'', '"']).trim().to_string());
        match k {
            "name" if !v.is_empty() => { me.name = v.clone(); me.value = v }
            "description" => me.about = v,
            "keep-coding-instructions" => me.keep = v == "true",
            _ => me.rest += &format!("{raw}\n"),
        }
    }
    me
}

/// The file's content. JSON strings are valid YAML, so any name and description survive.
fn write(name: &str, about: &str, keep: bool, rest: &str, text: &str) -> String {
    let q = |t: &str| serde_json::to_string(t.trim()).unwrap();
    format!("---\nname: {}\ndescription: {}\nkeep-coding-instructions: {keep}\n{rest}---\n\n{}\n", q(name), q(about), text.trim())
}

/// Puts one of ours where Claude Code looks for it, just before it is needed.
pub fn ready(value: &str) -> std::io::Result<()> {
    let Some(o) = OURS.iter().find(|o| o.value() == value) else { return Ok(()) };
    let p = own_file(o).ok_or_else(|| std::io::Error::other(tr("找不到用户文件夹")))?;
    let w = o.words();
    let t = write(&o.value(), w.about, o.keep, tr("# 由 Rusel 生成，会被更新。想改的话，在 Rusel 里复制一份。\n"), w.text);
    if std::fs::read_to_string(&p).is_ok_and(|now| now == t) {
        return Ok(());
    }
    std::fs::create_dir_all(p.parent().unwrap())?;
    std::fs::write(p, t)
}

/// The box to write one's own in.
#[derive(Default)]
pub struct Draft {
    name: String,
    about: String,
    text: String,
    keep: bool,
    /// The one being changed; None makes a new one.
    from: Option<Persona>,
    sure: bool,
    said: String,
}

pub enum Dialog {
    See(Persona),
    Edit(Draft),
}

impl Draft {
    fn new() -> Self {
        Self { keep: true, ..Default::default() }
    }

    pub fn of(p: Persona) -> Self {
        Self { name: p.name.clone(), about: p.about.clone(), text: p.text.clone(), keep: p.keep, from: Some(p), ..Default::default() }
    }

    /// A copy of one that cannot be changed.
    fn copy(p: &Persona, all: &[Persona]) -> Self {
        let name = (1..).map(|n| if n == 1 { tf!("{} 我的版本", p.name) } else { tf!("{} 我的版本 {}", p.name, n) }).find(|n| !all.iter().any(|x| x.name == *n)).unwrap();
        Self { name, about: p.about.clone(), text: p.text.clone(), keep: p.keep, ..Default::default() }
    }

    /// Writes the file and returns the value Claude Code knows it by.
    fn save(&self, all: &[Persona]) -> Result<String, String> {
        let name = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        let same = |t: &str| t.to_lowercase() == name.to_lowercase();
        if name.is_empty() || self.text.trim().is_empty() {
            return Err(tr("名字和指令都要写。").into());
        }
        if name.chars().count() > 40 {
            return Err(tr("名字太长了，40 个字以内。").into());
        }
        let mine = self.from.as_ref().and_then(|f| f.path.as_ref());
        if same("default") || all.iter().any(|p| (same(&p.name) || same(&p.value)) && (mine.is_none() || p.path.as_ref() != mine)) {
            return Err(tr("已经有同名的人格了，换个名字吧。").into());
        }
        let bad = |e: std::io::Error| tf!("没有保存成功：{}", e);
        let p = match mine {
            Some(p) => p.clone(),
            None => {
                let d = folder().ok_or(tr("找不到用户文件夹。"))?;
                std::fs::create_dir_all(&d).map_err(bad)?;
                let stem: String = name.chars().map(|c| if c.is_alphanumeric() || "-_".contains(c) { c } else { '-' }).collect();
                (1..).map(|n| d.join(if n == 1 { format!("my-{stem}.md") } else { format!("my-{stem}-{n}.md") })).find(|p| !p.exists()).unwrap()
            }
        };
        let rest = self.from.as_ref().map_or("", |f| f.rest.as_str());
        // Written next to it first, so a full disk cannot leave half a file.
        let part = p.with_extension("part");
        std::fs::write(&part, write(&name, &self.about, self.keep, rest, &self.text)).and_then(|_| std::fs::rename(&part, &p)).map_err(bad)?;
        Ok(name)
    }
}

/// The heading a persona stands under.
fn group(p: &Persona) -> &'static str {
    if p.field.is_empty() { tag(p.kind) } else { p.field }
}

fn tag(k: Kind) -> &'static str {
    match k { Kind::Plain => "", Kind::Official => tr("官方"), Kind::Ours => tr("内置"), Kind::Mine => tr("我的") }
}

/// The menu under a conversation. Returns the chosen value; Err opens the settings page.
pub fn menu(ui: &mut Ui, now: &str, list: &[Persona]) -> Option<Result<String, ()>> {
    let l = look(ui);
    let mut hit = None;
    ui.set_width(300.0);
    let h = (ui.ctx().content_rect().height() - 190.0).min(440.0);
    egui::ScrollArea::vertical().max_height(h).show(ui, |ui| {
        ui.set_width(300.0);
        let mut last = "";
        for p in list {
            if group(p) != last {
                last = group(p);
                ui.add_space(4.0);
                ui.label(small(format!("  {last}"), l.dim));
            }
            if choice(ui, p.value == now, &p.name, &p.about) {
                hit = Some(Ok(p.value.clone()));
            }
        }
    });
    ui.separator();
    if choice(ui, false, tr("新建和管理…"), "") {
        hit = Some(Err(()));
    }
    hit
}

const TALL: f32 = 148.0;

/// What was clicked on a card.
enum Hit {
    Default,
    Open,
}

fn card(ui: &mut Ui, r: Rect, p: &Persona, default: bool) -> Option<Hit> {
    let l = look(ui);
    let mut hit = None;
    let body = ui.interact(r, ui.id().with(("persona", &p.value)), Sense::click());
    body.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, default, &p.name));
    let rim = if default { l.accent } else { mix(l.line, l.dim.gamma_multiply(0.6), touch(&body).0) };
    ui.painter().rect(r, 12, l.glass, Stroke::new(if default { 1.5_f32 } else { 1.0 }, rim), egui::StrokeKind::Inside);
    if body.clicked() && p.kind != Kind::Plain {
        hit = Some(Hit::Open);
    }
    let (left, right) = (r.left() + 14.0, r.right() - 14.0);
    let y = r.top() + 22.0;
    let mark = if default { tr("新对话默认") } else { tag(p.kind) };
    let id = match p.kind { Kind::Official => p.value.clone(), Kind::Ours => p.value.trim_start_matches("rusel-").into(), _ => String::new() };
    let id = cut(ui, if id == p.name { "" } else { &id }, FontId::monospace(11.5), l.dim, 90.0);
    let end = right - id.size().x;
    ui.painter().galley(pos2(end, y - id.size().y / 2.0), id, l.dim);
    let room = if mark.is_empty() { 0.0 } else { chip_width(ui, mark) + 8.0 };
    let g = cut(ui, &p.name, bold(15.0), l.ink, end - left - room - 8.0);
    let x = left + g.size().x + 8.0;
    ui.painter().galley(pos2(left, y - g.size().y / 2.0), g, l.ink);
    if !mark.is_empty() {
        chip(ui, pos2(x, y), mark, default);
    }
    let about = if p.about.is_empty() { p.text.lines().next().unwrap_or("") } else { &p.about };
    let mut job = egui::text::LayoutJob::single_section(about.into(), egui::TextFormat { font_id: FontId::proportional(13.0), color: l.dim, line_height: Some(19.0), ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: right - left, max_rows: 3, ..Default::default() };
    let g = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(left, r.top() + 40.0), g, l.dim);
    if default && p.kind == Kind::Plain {
        return hit;
    }
    let foot = r.bottom() - 40.0;
    ui.painter().hline(left..=right, foot, Stroke::new(1.0_f32, l.line));
    let mut c = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(left - 8.0, foot + 6.0), pos2(right, r.bottom() - 6.0))).id_salt(("foot", &p.value)).layout(egui::Layout::left_to_right(egui::Align::Center)));
    c.spacing_mut().item_spacing.x = 4.0;
    if !default && text_button(&mut c, tr("设为默认")).clicked() {
        hit = Some(Hit::Default);
    }
    if p.kind != Kind::Plain && text_button(&mut c, if p.kind == Kind::Mine { tr("编辑") } else { tr("查看") }).clicked() {
        hit = Some(Hit::Open);
    }
    hit
}

impl App {
    pub fn persona_page(&mut self, ui: &mut Ui) {
        let l = look(ui);
        note(ui, tr("人格决定 Claude 用什么语气、按什么方式做事。这里选的是新对话的默认，每个对话还能在输入框下面单独换。"));
        ui.add_space(8.0);
        let Some(s) = &self.set else { return };
        let mut list = s.personas.clone();
        let mut open = None;
        if button(ui, Some(Icon::Plus), tr("新建人格…"), true, None, 36.0).clicked() {
            open = Some(Dialog::Edit(Draft::new()));
        }
        ui.add_space(8.0);
        let title = |p: &Persona| match p.kind { Kind::Plain | Kind::Official => tr("Claude Code 自带"), Kind::Ours => p.field, Kind::Mine => tr("我的") };
        let at = egui::Id::new("persona field");
        let mut only = ui.data(|d| d.get_temp::<&'static str>(at)).unwrap_or(tr("全部"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let mut all = vec![tr("全部")];
            list.iter().for_each(|p| if all.last() != Some(&title(p)) { all.push(title(p)) });
            if !all.contains(&only) { only = tr("全部") }
            for t in all {
                if option(ui, t, only == t).clicked() {
                    only = t;
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(at, only));
        let mine = list.iter().any(|p| p.kind == Kind::Mine);
        list.retain(|p| only == tr("全部") || title(p) == only);
        let mut group: Option<&str> = None;
        let wide = ui.available_width();
        let cols = if wide >= 500.0 { 2 } else { 1 };
        let w = (wide - 12.0 * (cols - 1) as f32) / cols as f32;
        let mut chosen = None;
        let mut i = 0;
        while i < list.len() {
            let t = title(&list[i]);
            if group != Some(t) {
                group = Some(t);
                ui.add_space(12.0);
                ui.label(RichText::new(t).size(13.5).color(l.dim));
                ui.add_space(4.0);
            }
            let n = list[i..].iter().take(cols).take_while(|p| title(p) == t).count();
            let (r, _) = ui.allocate_exact_size(vec2(wide, TALL), Sense::hover());
            for (c, p) in list[i..i + n].iter().enumerate() {
                let r = Rect::from_min_size(r.min + vec2((w + 12.0) * c as f32, 0.0), vec2(w, TALL));
                match card(ui, r, p, p.value == self.sh.saved.persona) {
                    Some(Hit::Default) => chosen = Some(p.value.clone()),
                    Some(Hit::Open) => open = Some(if p.kind == Kind::Mine { Dialog::Edit(Draft::of(p.clone())) } else { Dialog::See(p.clone()) }),
                    None => {}
                }
            }
            ui.add_space(6.0);
            i += n;
        }
        if !mine {
            ui.add_space(12.0);
            note(ui, tr("你自己写的会列在这里。也可以打开一个内置的，复制一份再改。"));
        }
        ui.add_space(6.0);
        note(ui, tr("用的是 Claude Code 官方的输出风格功能，文件在 ~/.claude/output-styles 里，在终端里也能用。"));
        if let Some(v) = chosen {
            self.sh.saved.persona = v;
            self.fresh_chats();
        }
        if open.is_some() {
            self.persona_box = open;
        }
    }

    pub fn persona_dialog(&mut self, ui: &Ui) {
        let l = look(ui);
        let Some(mut now) = self.persona_box.take() else { return };
        let list = all();
        let full = ui.ctx().content_rect();
        let mut next = None;
        let mut start = None;
        let r = egui::Modal::new("persona".into()).frame(egui::Frame::popup(ui.style()).inner_margin(24).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(520.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            match &mut now {
                Dialog::See(p) => {
                    let (r, _) = ui.allocate_exact_size(vec2(520.0, 26.0), Sense::hover());
                    let g = cut(ui, &p.name, bold(18.0), l.ink, 400.0);
                    let x = r.left() + g.size().x + 10.0;
                    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, l.ink);
                    chip(ui, pos2(x, r.center().y + 1.0), tag(p.kind), false);
                    note(ui, &p.about);
                    if p.kind == Kind::Official {
                        note(ui, tr("由 Claude Code 提供，具体指令随它更新，这里看不到原文。"));
                    } else {
                        let h = (full.height() - 330.0).clamp(160.0, 340.0);
                        code_box(ui, "persona text", h, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(egui::Label::new(RichText::new(&p.text).size(13.5).line_height(Some(21.0))).wrap());
                        });
                        note(ui, if p.keep { tr("写代码时仍然遵守 Claude Code 的工程规则。") } else { tr("会换掉 Claude Code 写代码的规则，适合聊天。") });
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if button(ui, None, tr("用它开始新对话"), true, None, 34.0).clicked() {
                            start = Some(p.value.clone());
                            ui.close();
                        }
                        if p.kind == Kind::Ours && button(ui, Some(Icon::Copy), tr("复制一份来改"), false, None, 34.0).clicked() {
                            next = Some(Dialog::Edit(Draft::copy(p, &list)));
                        }
                        if button(ui, None, tr("关闭"), false, None, 34.0).clicked() {
                            ui.close();
                        }
                    });
                }
                Dialog::Edit(d) => {
                    ui.label(RichText::new(if d.from.is_some() { tr("修改人格") } else { tr("新建人格") }).font(bold(18.0)));
                    let field = |ui: &mut Ui, t: &mut String, hint: &str| ui.add(egui::TextEdit::singleline(t).hint_text(RichText::new(hint).color(l.dim)).desired_width(f32::INFINITY).margin(vec2(10.0, 8.0)));
                    ui.label(small(tr("名字"), l.dim));
                    field(ui, &mut d.name, tr("例如：严格的英语老师"));
                    ui.label(small(tr("一句话说明（可以不写）"), l.dim));
                    field(ui, &mut d.about, tr("在选择时显示"));
                    ui.label(small(tr("指令"), l.dim));
                    let h = (full.height() - 440.0).clamp(110.0, 280.0);
                    egui::Frame::new().fill(l.code).stroke(Stroke::new(1.0_f32, l.line)).corner_radius(9).inner_margin(10).show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).show(ui, |ui| {
                            ui.add(egui::TextEdit::multiline(&mut d.text).hint_text(RichText::new(tr("例如：你是一位严格的英语老师。我写的每句英文，先改正，再用一句中文说明为什么。")).color(l.dim)).frame(egui::Frame::NONE).desired_width(f32::INFINITY).min_size(vec2(0.0, h)));
                        });
                    });
                    tick(ui, &mut d.keep, tr("写代码时保留 Claude Code 的工程规则"), tr("只用来聊天的人格可以关掉"));
                    if !d.said.is_empty() {
                        ui.label(RichText::new(&d.said).size(13.0).color(l.red));
                    }
                    ui.horizontal(|ui| {
                        let ok = !d.name.trim().is_empty() && !d.text.trim().is_empty();
                        if button(ui, None, tr("保存"), ok, None, 34.0).clicked() {
                            match d.save(&list) {
                                Ok(v) => {
                                    let old = d.from.as_ref().map(|f| f.value.clone());
                                    self.persona_changed(old.as_deref(), &v);
                                    ui.close();
                                }
                                Err(e) => d.said = e,
                            }
                        }
                        if button(ui, None, tr("取消"), false, None, 34.0).clicked() {
                            ui.close();
                        }
                        let Some(p) = d.from.as_ref() else { return };
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if button(ui, None, if d.sure { tr("确认删除") } else { tr("删除") }, d.sure, None, 34.0).clicked() {
                                if !d.sure {
                                    d.sure = true;
                                } else if let Err(e) = std::fs::remove_file(p.path.as_ref().unwrap()) {
                                    d.said = tf!("没有删掉：{}", e);
                                } else {
                                    self.persona_changed(Some(&p.value), "");
                                    ui.close();
                                }
                            }
                        });
                    });
                }
            }
        });
        if let Some(v) = start {
            self.set = None;
            if let Some(d) = self.chat().map(|c| c.dir.clone()).or_else(|| self.talk().then(crate::store::talk_dir)) {
                self.new_chat(d);
                if let Some(c) = self.now.and_then(|n| self.chats.iter_mut().find(|c| c.no == n)) {
                    c.set_persona(&mut self.sh, &v);
                }
            }
        } else if !r.should_close() {
            self.persona_box = Some(next.unwrap_or(now));
        }
    }

    /// One of the user's own was saved under a new name, changed, or removed (`new` is empty).
    fn persona_changed(&mut self, old: Option<&str>, new: &str) {
        if let Some(old) = old {
            let s = &mut self.sh.saved;
            if s.persona == old {
                s.persona = new.into();
            }
            s.personas.values_mut().filter(|v| *v == old).for_each(|v| *v = new.into());
            s.personas.retain(|_, v| !v.is_empty());
            s.save();
            for c in self.chats.iter_mut().filter(|c| c.persona == old) {
                c.persona = new.into();
                c.renew();
            }
        }
        if let Some(s) = &mut self.set {
            s.personas = all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_style_files() {
        let t = write("他说: \"好\" # 1", "第一行", true, "model: x\n", "你好\n\n---\n正文");
        let p = parse(Path::new("/x/my-a.md"), &t);
        assert_eq!((p.name.as_str(), p.about.as_str(), p.keep, p.text.as_str(), p.rest.as_str()), ("他说: \"好\" # 1", "第一行", true, "你好\n\n---\n正文", "model: x\n"));
        let p = parse(Path::new("/x/old.md"), "---\r\ndescription: >\r\n  one\r\n  two\r\n---\r\n\r\nBe brief.\r\n");
        assert_eq!((p.value.as_str(), p.about.as_str(), p.keep, p.text.as_str()), ("old", "one two", false, "Be brief."));
        assert_eq!(parse(Path::new("/x/bare.md"), "只有正文").text, "只有正文");
    }

    #[test]
    fn names_do_not_clash() {
        let have = all();
        let d = |n: &str, t: &str| Draft { name: n.into(), text: t.into(), ..Draft::new() }.save(&have);
        assert!(d("concise", "x").is_err() && d("简洁", "x").is_err() && d("毒舌损友", "x").is_err() && d("", "x").is_err() && d("新的", " ").is_err() && d("Default", "x").is_err());
        for o in &OURS {
            let o = o.words();
            assert!(!o.text.contains("\n---") && o.about.chars().count() < 45 && o.text.contains("怎么做：") && (300..1100).contains(&o.text.chars().count()), "{}: {} {}", o.name, o.about.chars().count(), o.text.chars().count());
            assert!(o.text.matches("<example>").count() == o.text.matches("</example>").count());
        }
        // Each field stands together under one heading.
        let mut fields: Vec<_> = OURS.iter().map(|o| o.field).collect();
        fields.dedup();
        assert_eq!(fields, ["编程", "写作", "学习", "研究与数据", "设计与产品", "商业与职场", "生活", "陪伴"]);
        assert_eq!(Draft::copy(&have[6], &have).name, format!("{} 我的版本", have[6].name));
    }
}
