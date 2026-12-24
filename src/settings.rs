//! The settings screen and the offer to bring in memory. Everything here is Rusel's own or Claude
//! Code's; pages that only exist on claude.ai open in the browser and never replace this window's view.
use crate::tf;
use crate::i18n::{self, tr, LANGS};
use crate::chat::MODES;
use crate::guide::{self, Guide};
use crate::memory::{self, Kept, Memo};
use crate::persona::{self, Persona};
use crate::motion;
use crate::theme::*;
use crate::thinking::LEVELS;
use crate::{engine, import, models, App, Done, Panel};
use egui::{pos2, vec2, Align2, FontId, Rect, RichText, Sense, Stroke, Ui, UiBuilder};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    General,
    Persona,
    Personal,
    Memory,
    Model,
    Lines,
    Skills,
    Tools,
    Usage,
    Data,
    Account,
    About,
}

pub const PAGES: [(Page, Icon, &str); 12] = [
    (Page::General, Icon::Gear, "通用"), (Page::Persona, Icon::Face, "人格"), (Page::Personal, Icon::Copy, "个人指令"), (Page::Memory, Icon::Import, "记忆"), (Page::Model, Icon::Shield, "模型和权限"),
    (Page::Lines, Icon::Link, "线路"), (Page::Skills, Icon::Plug, "技能和插件"), (Page::Tools, Icon::Globe, "连接器"), (Page::Usage, Icon::Chart, "用量"), (Page::Data, Icon::Folder, "数据和隐私"), (Page::Account, Icon::Key, "账号"),
    (Page::About, Icon::Info, "关于"),
];

/// What the settings screen holds while it is open.
#[derive(Default)]
pub struct Open {
    /// The text box of "个人指令", and what the file said when it was read.
    text: String,
    was: String,
    kept: Vec<Kept>,
    forget: Option<usize>,
    pub version: Option<String>,
    pub personas: Vec<Persona>,
    said: String,
}

/// The steps of bringing in memory.
pub enum Bring {
    Ask(Vec<Memo>),
    Paste(String),
    Pick(Vec<Memo>),
}

/// One setting: what it is on the left, its control on the right.
pub fn line(ui: &mut Ui, title: &str, about: &str, room: f32, add: impl FnOnce(&mut Ui)) {
    let l = look(ui);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
    let w = r.width() - room - 12.0;
    let g = cut(ui, title, FontId::proportional(14.5), l.ink, w);
    ui.painter().galley(pos2(r.left(), if about.is_empty() { r.center().y - g.size().y / 2.0 } else { r.top() + 9.0 }), g, l.ink);
    if !about.is_empty() {
        let g = cut(ui, about, FontId::proportional(12.5), l.dim, w);
        ui.painter().galley(pos2(r.left(), r.top() + 31.0), g, l.dim);
    }
    // Not a scope: one without anything in it would pull the next row up.
    add(&mut ui.new_child(UiBuilder::new().id_salt(title).max_rect(r.with_min_x(r.right() - room)).layout(egui::Layout::right_to_left(egui::Align::Center))));
    ui.painter().hline(r.x_range(), r.bottom() + 3.0, Stroke::new(1.0_f32, l.line));
}

/// A few exclusive options side by side. Returns the one clicked. Laid out from the right.
pub fn pills<T: Copy + PartialEq>(ui: &mut Ui, now: T, all: &[(T, &str)]) -> Option<T> {
    let l = look(ui);
    let mut hit = None;
    let wide: Vec<_> = all.iter().map(|(v, t)| ui.painter().layout_no_wrap((*t).into(), if *v == now { bold(13.0) } else { FontId::proportional(13.0) }, if *v == now { l.ink } else { l.dim })).collect();
    let w: f32 = wide.iter().map(|g| g.size().x + 22.0).sum::<f32>() + 4.0;
    let (r, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
    ui.painter().rect(r, 9, l.soft, Stroke::new(1.0_f32, l.line), egui::StrokeKind::Inside);
    let mut x = r.left() + 2.0;
    if let Some(n) = all.iter().position(|(v, _)| *v == now) {
        let from = x + wide[..n].iter().map(|g| g.size().x + 22.0).sum::<f32>();
        let b = motion::thumb(ui, ui.id().with("thumb"), r.right(), Rect::from_min_size(pos2(from, r.top() + 2.0), vec2(wide[n].size().x + 22.0, 28.0)));
        ui.painter().rect(b, 7, l.menu, Stroke::new(1.0_f32, l.line), egui::StrokeKind::Inside);
    }
    for ((v, t), g) in all.iter().zip(wide) {
        let b = Rect::from_min_size(pos2(x, r.top() + 2.0), vec2(g.size().x + 22.0, 28.0));
        x = b.right();
        let resp = ui.interact(b, ui.id().with(("pill", t)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, *v == now, *t));
        if *v != now { wash(ui, &resp, b, 7, l.soft, false); }
        ui.painter().galley(b.center() - g.size() / 2.0, g, l.ink);
        if resp.clicked() {
            hit = Some(*v);
        }
    }
    hit
}

pub fn note(ui: &mut Ui, t: &str) {
    let l = look(ui);
    ui.add(egui::Label::new(RichText::new(t).size(13.5).color(l.dim).line_height(Some(20.0))).wrap());
}

/// Characters, the way people count a text's length.
fn length(n: usize) -> String {
    if n < 10_000 { tf!("{} 字", n) } else { tf!("{:.1} 万字", n as f64 / 10_000.0, n / 1000) }
}

impl App {
    pub fn open_settings(&mut self, p: Page) {
        let text = memory::personal();
        let version = self.set.take().and_then(|s| s.version);
        if version.is_none() {
            self.off(|| Done::Version(engine::version()));
        }
        self.set = Some(Open { was: text.clone(), text, kept: memory::kept(&self.sh.saved.folders), version, personas: persona::all(), ..Default::default() });
        self.panel = None;
        self.own = Default::default();
        self.lines.look();
        self.go_page(p);
    }

    fn set_lang(&mut self, code: &str) {
        self.sh.saved.lang = code.into();
        // What a test said is kept in the language of that day.
        for l in &mut self.sh.saved.lines {
            l.balance.clear();
            if !std::mem::take(&mut l.said).is_empty() { l.ok = None }
        }
        self.sh.saved.save();
        i18n::choose(code);
        fonts(&self.sh.ctx);
        // The lists of this screen hold names in the old language.
        if let Some(s) = &mut self.set {
            (s.personas, s.kept) = (persona::all(), memory::kept(&self.sh.saved.folders));
        }
    }

    fn go_page(&mut self, p: Page) {
        self.page = p;
        match p {
            Page::Tools => self.ask_panel(Panel::Tools),
            Page::Skills => self.look_skills(),
            Page::Usage => {
                self.ask_panel(Panel::Usage);
                self.count_up();
            }
            Page::Data => {
                self.keep_fresh();
                self.count_up()
            }
            _ => {}
        }
    }

    /// The list that takes the place of the conversations.
    pub fn settings_side(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        if row(ui, Some(Icon::Left), tr("返回"), false, 0.0).on_hover_text("Esc").clicked() {
            self.set = None;
            return;
        }
        ui.add_space(10.0);
        if !self.with_claude() {
            ui.horizontal(|ui| { ui.add_space(10.0); ui.label(small(tr("Rusel 设置"), look(ui).dim)); });
            ui.add_space(4.0);
        }
        for (p, i, t) in PAGES {
            let r = row(ui, Some(i), self.page_name(p, t), self.page == p, if p == Page::Lines { 50.0 } else { 0.0 });
            if p == Page::Lines {
                chip(ui, pos2(r.rect.right() - 10.0 - chip_width(ui, tr("实验")), r.rect.center().y), tr("实验"), false);
            }
            if r.clicked() {
                self.go_page(p);
            }
        }
    }

    pub fn settings_view(&mut self, ui: &mut Ui, r: Rect) {
        let w = (r.width() - 48.0).min(680.0);
        let left = r.center().x - w / 2.0;
        let inner = Rect::from_min_max(pos2(left, r.top()), pos2(left + w, r.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(inner).id_salt(("settings", self.page as u8)), |ui| {
            let (_, _, title) = PAGES[self.page as usize];
            ui.add_space(14.0);
            ui.label(RichText::new(self.page_name(self.page, title)).font(bold(22.0)));
            ui.add_space(8.0);
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_width(w - 10.0);
                match self.page {
                    Page::General => self.general(ui),
                    Page::Persona => self.persona_page(ui),
                    Page::Lines => self.lines_page(ui),
                    Page::Personal => self.own_words(ui),
                    Page::Memory => self.kept_memory(ui),
                    Page::Model => self.model_page(ui),
                    Page::Skills => self.skills_page(ui),
                    Page::Tools => self.tools_view(ui),
                    Page::Usage if !self.with_claude() => self.own_usage(ui),
                    Page::Usage => {
                        self.usage_view(ui);
                        self.models_used(ui);
                    }
                    Page::Data => self.data_page(ui),
                    Page::Account if !self.with_claude() => self.connection(ui),
                    Page::Account => self.account(ui),
                    Page::About => self.about(ui),
                }
                ui.add_space(20.0);
            });
        });
    }

    fn general(&mut self, ui: &mut Ui) {
        line(ui, tr("语言"), tr("不影响用什么语言回答"), 280.0, |ui| {
            let all: Vec<_> = std::iter::once(("", tr("跟随系统"))).chain(LANGS.iter().map(|l| (l.code, l.name))).collect();
            if let Some(v) = pills(ui, LANGS.iter().find(|l| l.code == self.sh.saved.lang).map_or("", |l| l.code), &all) {
                self.set_lang(v);
            }
        });
        line(ui, tr("外观"), "", 250.0, |ui| {
            if let Some(v) = pills(ui, self.sh.saved.dark, &[(None, tr("跟随系统")), (Some(false), tr("浅色")), (Some(true), tr("深色"))]) {
                self.sh.saved.dark = v;
                self.sh.saved.save();
            }
        });
        line(ui, tr("动效"), tr("菜单、切换和新消息的过渡。用键盘时不播放"), 250.0, |ui| {
            if let Some(v) = pills(ui, self.sh.saved.motion, &[(None, tr("跟随系统")), (Some(true), tr("开")), (Some(false), tr("关"))]) {
                self.sh.saved.motion = v;
                self.sh.saved.save();
            }
        });
        line(ui, tr("思考过程"), tr("Ctrl+O 可以随时切换"), 290.0, |ui| {
            let all = LEVELS.map(|(v, t)| (v, tr(t)));
            if let Some(v) = pills(ui, self.sh.saved.thinking(), &all) {
                self.set_think(v);
            }
        });
        ui.add_space(8.0);
        note(ui, tr("“关键思考”只留下得出结论和转折的几句，点一下能展开。“全部”取决于模型：DeepSeek 等会给出完整的思考，Claude 和 GPT 只给摘要。"));
        ui.add_space(4.0);
        line(ui, tr("每一步操作"), tr("读文件、改文件、运行命令的内容"), 250.0, |ui| {
            if let Some(v) = pills(ui, self.sh.saved.steps, &[(false, tr("收起")), (true, tr("展开"))]) {
                self.sh.saved.steps = v;
                self.sh.saved.save();
            }
        });
        line(ui, tr("点“聊天”时打开"), tr("官方网页要登录 Claude 账号，免费的也行"), 220.0, |ui| {
            if let Some(v) = pills(ui, self.sh.saved.rust_chat, &[(true, tr("Rust 界面")), (false, tr("官方网页"))]) {
                self.sh.saved.rust_chat = v;
                self.sh.saved.save();
            }
        });
        if crate::setup::HERE {
            line(ui, tr("切到代码后关闭官方网页"), tr("关掉就释放内存，没发出去的字会丢"), 290.0, |ui| {
                if let Some(v) = pills(ui, self.sh.saved.web_keep.unwrap_or(crate::web::KEEP), &[(crate::web::KEEP, tr("10 分钟")), (60, tr("1 分钟")), (0, tr("立即"))]) {
                    self.sh.saved.web_keep = Some(v);
                    self.sh.saved.save();
                }
            });
        }
        self.away_lines(ui);
        self.start_line(ui);
        self.icon_line(ui);
        line(ui, tr("键盘快捷键"), "", 90.0, |ui| {
            if button(ui, None, tr("查看"), false, None, 32.0).clicked() {
                self.keys = true;
            }
        });
    }

    fn own_words(&mut self, ui: &mut Ui) {
        let l = look(ui);
        note(ui, tr("写下你希望它一直记得的事：怎么称呼你、用什么语气、有哪些习惯。聊天和代码里的每个对话都会读。"));
        ui.add_space(8.0);
        let Some(s) = &mut self.set else { return };
        let h = (ui.ctx().content_rect().height() - 300.0).clamp(160.0, 460.0);
        egui::Frame::new().fill(l.code).stroke(Stroke::new(1.0_f32, l.line)).corner_radius(10).inner_margin(12).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("own words").max_height(h).min_scrolled_height(h).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut s.text).hint_text(RichText::new(tr("例如：用中文回答，先给结论。我在用 Windows，主要写 Rust。")).color(l.dim)).frame(egui::Frame::NONE).desired_width(f32::INFINITY).min_size(vec2(0.0, h)));
            });
        });
        ui.add_space(8.0);
        let mut saved = false;
        ui.horizontal(|ui| {
            let new = s.text != s.was;
            if button(ui, None, tr("保存"), new, None, 34.0).clicked() && new {
                s.said = match memory::save_personal(&s.text) {
                    Ok(()) => { s.was = s.text.clone(); saved = true; tr("已保存，下一条消息起生效。").into() }
                    Err(e) => tf!("没有保存成功：{}", e),
                };
            }
            ui.label(small(if new { tr("还没有保存") } else { s.said.as_str() }, l.dim));
        });
        ui.add_space(4.0);
        note(ui, tr("存在 Claude Code 的 CLAUDE.md 里，在终端里用 Claude Code 也会读到。每次保存会把上一版留在旁边。"));
        if saved {
            self.reload_engines();
        }
    }

    fn kept_memory(&mut self, ui: &mut Ui) {
        let l = look(ui);
        note(ui, tr("从 claude.ai、其他 AI 或其他工具带来的内容，以及 Claude Code 自己在项目里记下的。"));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if button(ui, Some(Icon::Import), tr("导入记忆…"), true, None, 36.0).clicked() {
                self.bring = Some(Bring::Ask(memory::here()));
            }
            guide::hint(ui, Guide::Memory);
        });
        ui.add_space(8.0);
        let Some(s) = &mut self.set else { return };
        if s.kept.is_empty() {
            note(ui, tr("现在还没有。"));
        }
        let mut gone = None;
        for (i, k) in s.kept.iter().enumerate() {
            let about = tf!("{}，{}，约 {:.1} KB", k.place, if k.own { tr("Claude 自己记的") } else { tr("导入的") }, k.size as f64 / 1024.0);
            ui.push_id(i, |ui| line(ui, &k.name, &about, 190.0, |ui| {
                let sure = s.forget == Some(i);
                if button(ui, None, if sure { tr("确认删除") } else { tr("删除") }, sure, None, 30.0).clicked() {
                    if sure { gone = Some(i) } else { s.forget = Some(i) }
                }
                if button(ui, None, tr("打开"), false, None, 30.0).clicked() {
                    crate::open_file(&k.path);
                }
            }));
        }
        if let Some(i) = gone {
            s.forget = None;
            match std::fs::remove_file(&s.kept[i].path) {
                Ok(()) => { s.kept.remove(i); s.said.clear(); }
                Err(e) => s.said = tf!("没有删掉：{}", e),
            }
            self.reload_engines();
        } else if !s.said.is_empty() {
            ui.label(RichText::new(&s.said).size(13.0).color(l.red));
        }
    }

    fn model_page(&mut self, ui: &mut Ui) {
        note(ui, tr("新对话用这里的选择。已经打开的对话，在它的输入框下面改。"));
        ui.add_space(4.0);
        let from = self.sh.models().into_owned();
        line(ui, tr("模型"), tr("可以固定用某一个版本"), 200.0, |ui| {
            let (own, hidden, via) = (self.sh.own_model(), self.sh.hidden(), self.sh.via().is_some());
            let b = picker(ui, None, &self.sh.model_name(&self.sh.saved.model), false);
            match egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| models::menu(ui, &self.sh.saved.model, &from, own.as_deref(), &hidden, via)).and_then(|r| r.inner) {
                Some(models::Hit::Manage) => self.sh.manage = true,
                None => {}
                Some(models::Hit::Model(v)) => {
                if !self.sh.efforts(&v).contains(&self.sh.saved.effort) {
                    self.sh.saved.effort.clear();
                }
                self.sh.saved.model = v;
                self.fresh_chats();
                }
            }
        });
        let can = self.sh.efforts(&self.sh.saved.model);
        line(ui, tr("思考力度"), if can.is_empty() { tr("这个模型不能调") } else { tr("越高想得越久，用量也越多") }, 200.0, |ui| {
            if can.is_empty() {
                return;
            }
            let b = picker(ui, None, &models::effort_name(&self.sh.saved.effort), false);
            if let Some(v) = egui::Popup::menu(&b).show(|ui| models::effort_menu(ui, &self.sh.saved.effort, &can)).and_then(|r| r.inner) {
                self.sh.saved.effort = v.into();
                self.fresh_chats();
            }
        });
        line(ui, tr("改文件和运行命令"), tr("只影响代码对话"), 200.0, |ui| {
            let now = MODES.iter().find(|m| m.0 == self.sh.saved.mode).unwrap_or(&MODES[0]);
            let b = picker(ui, Some(Icon::Shield), tr(now.1), false);
            egui::Popup::menu(&b).show(|ui| {
                ui.set_width(290.0);
                for (id, name, about) in MODES.into_iter().filter(|m| m.0 != "bypassPermissions") {
                    if choice(ui, id == now.0, tr(name), tr(about)) {
                        self.sh.saved.mode = id.into();
                        self.fresh_chats();
                    }
                }
            });
        });
    }

    fn account(&mut self, ui: &mut Ui) {
        self.accounts_view(ui);
        self.versions(ui);
        ui.add_space(14.0);
        note(ui, tr("下面这些由 claude.ai 管理，会在浏览器里打开，不影响这个窗口："));
        for (t, about, u) in [
            (tr("订阅和账单"), tr("换套餐、看发票"), "https://claude.ai/settings/billing"),
            (tr("隐私和数据导出"), tr("导出聊天记录和账号数据"), import::EXPORT_PAGE),
            (tr("云端任务"), tr("在云端运行的 Claude Code"), "https://claude.ai/code"),
        ] {
            line(ui, t, about, 110.0, |ui| {
                if button(ui, Some(Icon::Globe), tr("打开"), false, None, 32.0).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(u));
                }
            });
        }
    }

    pub fn versions(&self, ui: &mut Ui) {
        let version = self.set.as_ref().and_then(|s| s.version.clone()).unwrap_or_else(|| tr("正在读取…").into());
        line(ui, "Claude Code", tr("官方组件，会自己更新"), 150.0, |ui| { ui.label(RichText::new(version).size(13.5).color(look(ui).dim)); });
        line(ui, "Rusel", "", 150.0, |ui| { ui.label(RichText::new(env!("CARGO_PKG_VERSION")).size(13.5).color(look(ui).dim)); });
    }

    /// Defaults changed: conversations nothing was said in yet take them over.
    pub fn fresh_chats(&mut self) {
        self.sh.saved.save();
        for c in self.chats.iter_mut().filter(|c| c.items.is_empty()) {
            c.take_defaults(&self.sh);
        }
    }

    /// Instructions are read when Claude Code starts, so idle ones start again with the next message.
    pub fn reload_engines(&mut self) {
        self.chats.iter_mut().for_each(|c| c.renew());
    }

    // ---- bringing in memory ----

    pub fn bring_view(&mut self, ui: &Ui) {
        let l = look(ui);
        let Some(mut step) = self.bring.take() else { return };
        self.sh.saved.asked_memory = true;
        let full = ui.ctx().content_rect();
        let r = egui::Modal::new("bring".into()).frame(egui::Frame::popup(ui.style()).inner_margin(24).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(480.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            let head = |ui: &mut Ui, t: &str, s: &str| {
                ui.label(RichText::new(t).font(bold(18.0)));
                note(ui, s);
                ui.add_space(4.0);
            };
            let mut next = None;
            match &mut step {
                Bring::Ask(found) => {
                    head(ui, tr("要把以前的记忆带过来吗？"), tr("可以带来个人指令、人格设定、记忆和项目说明，新对话会直接知道。只存在这台电脑上，之后也能在“设置 > 记忆”里导入或删除。"));
                    let w = ui.available_width();
                    if button(ui, Some(Icon::Import), tr("从 claude.ai 的导出文件导入…"), true, Some(w), 40.0).clicked() {
                        next = self.pick_memory();
                    }
                    if !self.problem.is_empty() {
                        ui.add(egui::Label::new(RichText::new(&self.problem).size(13.0).color(l.red)).wrap());
                    }
                    ui.add(egui::Label::new(small(tr("claude.ai 的记忆要单独导出：在“设置 > Your Claude”里找到 Export memory，点 Export。找不到时可以用下面的“粘贴”，请 Claude 把记忆写出来。"), l.dim)).wrap());
                    if button(ui, Some(Icon::Copy), tr("从 Claude、ChatGPT、Gemini 等粘贴"), false, Some(w), 40.0).clicked() {
                        self.problem.clear();
                        next = Some(Bring::Paste(String::new()));
                    }
                    if !found.is_empty() {
                        let names = found.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(tr("、"));
                        if button(ui, Some(Icon::Folder), tr("带来这台电脑上其他工具的指令"), false, Some(w), 40.0).clicked() {
                            self.problem.clear();
                            next = Some(Bring::Pick(std::mem::take(found)));
                        }
                        ui.label(small(tf!("找到：{}", names), l.dim));
                    }
                    if memory::personal_file().is_some_and(|p| p.is_file()) {
                        ui.label(small(tr("这台电脑上已有的 Claude Code 指令（CLAUDE.md）会自动生效，不用导入。"), l.dim));
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if button(ui, None, tr("以后再说"), false, None, 34.0).clicked() {
                            ui.close();
                        }
                        ui.add_space(6.0);
                        if ui.link(small(tr("去 claude.ai 导出记忆（打开浏览器）"), l.accent)).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(memory::EXPORT_PAGE));
                        }
                        guide::hint(ui, Guide::Memory);
                    });
                }
                Bring::Paste(t) => {
                    head(ui, tr("粘贴以前的记忆"), tr("把提示词发给原来的助手，再把它的回答粘贴到这里。也可以直接写你的个人指令。"));
                    if button(ui, Some(Icon::Copy), tr("复制提示词"), false, None, 34.0).clicked() {
                        ui.ctx().copy_text(memory::PROMPT.into());
                    }
                    let h = (full.height() - 380.0).clamp(140.0, 260.0);
                    egui::Frame::new().fill(l.code).stroke(Stroke::new(1.0_f32, l.line)).corner_radius(9).inner_margin(10).show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).show(ui, |ui| {
                            ui.add(egui::TextEdit::multiline(t).hint_text(RichText::new(tr("粘贴到这里")).color(l.dim)).frame(egui::Frame::NONE).desired_width(f32::INFINITY).min_size(vec2(0.0, h)));
                        });
                    });
                    ui.horizontal(|ui| {
                        let ok = !t.trim().is_empty();
                        if button(ui, None, tr("继续"), ok, None, 34.0).clicked() && ok {
                            next = memory::pasted(t).map(|m| Bring::Pick(vec![m]));
                        }
                        if button(ui, None, tr("返回"), false, None, 34.0).clicked() {
                            next = Some(Bring::Ask(memory::here()));
                        }
                    });
                }
                Bring::Pick(list) => {
                    head(ui, tr("选择要带来的内容"), tr("右边可以选在哪些对话里生效。同名的会更新。"));
                    let places = memory::places(&self.sh.saved.folders);
                    egui::ScrollArea::vertical().max_height((full.height() - 330.0).clamp(150.0, 380.0)).auto_shrink([false, true]).show(ui, |ui| {
                        for (i, m) in list.iter_mut().enumerate() {
                            ui.push_id(i, |ui| memo_row(ui, m, &places));
                        }
                    });
                    ui.add_space(6.0);
                    let n = list.iter().filter(|m| m.on).count();
                    let size: usize = list.iter().filter(|m| m.on && m.to == 0).map(|m| m.text.chars().count()).sum();
                    if size > 20_000 {
                        ui.add(egui::Label::new(RichText::new(tf!("每个对话都会先读这 {}，会多占不少用量。可以少选几项，或只放在一个地方。", length(size))).size(12.5).color(l.red)).wrap());
                    }
                    if !self.problem.is_empty() {
                        ui.label(RichText::new(&self.problem).size(13.0).color(l.red));
                    }
                    ui.horizontal(|ui| {
                        if button(ui, None, &tf!("导入 {} 项", n), n > 0, None, 34.0).clicked() && n > 0 {
                            self.problem.clear();
                            for m in list.iter().filter(|m| m.on) {
                                if let Err(e) = memory::save(m, places[m.to].1.as_deref()) {
                                    self.problem = tf!("“{}”没有存成功：{}", m.name, e);
                                }
                            }
                            self.reload_engines();
                            if self.problem.is_empty() {
                                if let Some(s) = &mut self.set { s.kept = memory::kept(&self.sh.saved.folders) }
                                if let Some(c) = self.chat() { c.tell(tf!("已导入 {} 项记忆，从下一条消息起生效。可以在“设置 > 记忆”里查看或删除。", n), false) }
                                ui.close();
                            }
                        }
                        if button(ui, None, tr("返回"), false, None, 34.0).clicked() {
                            self.problem.clear();
                            next = Some(Bring::Ask(memory::here()));
                        }
                    });
                }
            }
            next
        });
        if r.should_close() {
            self.sh.saved.save();
            self.problem.clear();
            if let Some(c) = self.chat() { c.focus = true }
        } else {
            self.bring = Some(r.inner.unwrap_or(step));
        }
    }

    fn pick_memory(&mut self) -> Option<Bring> {
        let p = rfd::FileDialog::new().set_title(tr("选择导出的记忆或指令")).add_filter(tr("导出文件"), &["zip", "json", "md", "txt"]).pick_file()?;
        self.problem.clear();
        match memory::read(&p) {
            Ok(mut v) => {
                // A project that has the same name as an open folder belongs there.
                let names = memory::places(&self.sh.saved.folders);
                for m in v.iter_mut().filter(|m| m.kind == memory::Kind::Project) {
                    let here = names.iter().position(|(_, d)| d.as_ref().and_then(|d| d.file_name()).is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case(&m.name)));
                    m.on = here.is_some();
                    m.to = here.unwrap_or(1);
                }
                Some(Bring::Pick(v))
            }
            Err(e) => {
                self.problem = e;
                None
            }
        }
    }
}

fn memo_row(ui: &mut Ui, m: &mut Memo, places: &[(String, Option<std::path::PathBuf>)]) {
    let l = look(ui);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 52.0), Sense::hover());
    let left = r.with_max_x(r.right() - 150.0);
    let hit = ui.interact(left, ui.id().with("on"), Sense::click());
    hit.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, m.on, &m.name));
    wash(ui, &hit, left, 8, l.soft, false);
    if hit.clicked() {
        m.on = !m.on;
    }
    tick_box(ui, hit.id, pos2(r.left() + 18.0, r.center().y), m.on);
    let w = left.width() - 46.0;
    let g = cut(ui, &m.name, FontId::proportional(14.0), l.ink, w);
    ui.painter().galley(pos2(r.left() + 38.0, r.top() + 7.0), g, l.ink);
    let g = cut(ui, &tf!("{}，{}", length(m.text.chars().count()), m.from), FontId::proportional(12.0), l.dim, w);
    ui.painter().galley(pos2(r.left() + 38.0, r.top() + 28.0), g, l.dim);
    let hover: String = m.text.chars().take(400).collect();
    hit.on_hover_text(hover);
    let right = Rect::from_min_max(pos2(left.right() + 4.0, r.top()), r.max);
    ui.scope_builder(UiBuilder::new().max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        let (pr, resp) = ui.allocate_exact_size(vec2(140.0, 28.0), Sense::click());
        wash(ui, &resp, pr, 8, l.soft, false);
        let g = cut(ui, &places[m.to.min(places.len() - 1)].0, FontId::proportional(13.0), l.dim, 106.0);
        ui.painter().galley(pos2(pr.left() + 8.0, pr.center().y - g.size().y / 2.0), g, l.dim);
        icon(ui.painter(), pos2(pr.right() - 12.0, pr.center().y), 12.0, Icon::Down, l.dim);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("在哪里生效")));
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_width(220.0);
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for (i, (name, _)) in places.iter().enumerate() {
                    if choice(ui, i == m.to, name, "") {
                        m.to = i;
                    }
                }
            });
        });
    });
}

impl App {
    /// While Claude Code is being downloaded, in the sign-in card.
    pub fn install_view(&mut self, ui: &mut Ui, w: f32) {
        let l = look(ui);
        let Some(s) = self.install.as_ref().map(|i| i.now()) else { return };
        ui.label(RichText::new(tr("正在准备 Claude Code")).font(bold(21.0)).color(l.ink));
        ui.label(RichText::new(tr("第一次登录要下载官方组件，只需要一次。好了以后会自动继续登录。")).size(14.0).color(l.dim).line_height(Some(21.0)));
        ui.add_space(10.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, 8.0), Sense::hover());
        ui.painter().rect_filled(r, 4, l.line);
        let part = if s.all > 0 { s.got as f32 / s.all as f32 } else { 0.0 };
        let part = motion::slide(ui.ctx(), ui.id().with("part"), part);
        if part > 0.0 {
            ui.painter().rect_filled(Rect::from_min_size(r.min, vec2((r.width() * part).max(8.0), 8.0)), 4, CLAY);
        }
        let mb = |b: u64| b / 1_000_000;
        let t = if s.all == 0 { tr("正在连接下载服务器…").to_string() } else if s.got >= s.all { tr("正在核对文件…").into() } else { format!("{} / {} MB", mb(s.got), mb(s.all)) };
        let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        ui.painter().text(r.center(), Align2::CENTER_CENTER, t, FontId::proportional(13.0), l.dim);
        ui.add_space(6.0);
        if button(ui, None, tr("取消"), false, Some(w), 38.0).clicked() {
            self.install = None;
            self.back_to_login();
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    }
}
