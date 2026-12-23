//! Settings pages for those who use Rusel without a Claude account: what answers, how much was used and
//! where everything is, without anything that only claude.ai can do.
use crate::chat::Connect;
use crate::foot::count;
use crate::guide::{self, Guide};
use crate::i18n::tr;
use crate::ledger::{self, Ledger};
use crate::settings::{line, note, pills, Page};
use crate::theme::*;
use crate::{store, tf, App, Done};
use egui::{pos2, vec2, Align2, FontId, RichText, Sense, Stroke, Ui};

/// What the pages of this file remember while settings are open.
#[derive(Default)]
pub struct Own {
    pub ledger: Option<Ledger>,
    span: usize,
    /// The model whose conversations are all listed, and the conversation of a model whose calls are.
    all: String,
    calls: (String, String),
    sure: bool,
    /// What happened last, and whether it went wrong.
    pub said: Option<(String, bool)>,
}

fn megabytes(n: u64) -> String {
    format!("{:.1} MB", n as f64 / 1_048_576.0)
}

impl App {
    /// Signed in to Claude itself, so what claude.ai manages applies.
    pub fn with_claude(&self) -> bool {
        !self.sh.out && self.sh.via().is_none() && self.sh.key.is_none()
    }

    /// A page's name; some mean something else without a Claude account.
    pub fn page_name(&self, p: Page, usual: &'static str) -> &'static str {
        match p {
            Page::Account if !self.with_claude() => tr("连接"),
            _ => tr(usual),
        }
    }

    pub fn count_up(&self) {
        self.off(|| Done::Ledger(ledger::read()));
    }

    /// Who answers, and what else could.
    pub fn connection(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let via = self.sh.via().map(|v| (v.line.name.clone(), v.line.url.clone(), v.line.balance.clone()));
        let key = self.sh.key.is_some();
        let (who, about) = match &via {
            Some((n, url, b)) => {
                let site = url.split("://").last().unwrap_or(url).split('/').next().unwrap_or("").to_string();
                (n.clone(), if b.is_empty() { site } else { format!("{site}{}{b}", tr("，")) })
            }
            None if key => ("Anthropic API Key".into(), tr("用 API Key，按用量付费").into()),
            None => (tr("还没有连接").into(), tr("选下面任意一种，就能开始对话").into()),
        };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
        let on = via.is_some() || key;
        ui.painter().rect(r, 12, l.glass, Stroke::new(if on { 1.5_f32 } else { 1.0 }, if on { l.accent } else { l.line }), egui::StrokeKind::Inside);
        ui.painter().text(pos2(r.left() + 16.0, r.top() + 12.0), Align2::LEFT_TOP, tr("现在由谁回答"), FontId::proportional(12.0), l.dim);
        let g = cut(ui, &who, bold(16.0), l.ink, r.width() * 0.5);
        let end = r.left() + 16.0 + g.size().x;
        ui.painter().galley(pos2(r.left() + 16.0, r.top() + 34.0), g, l.ink);
        let g = cut(ui, &about, FontId::proportional(13.0), l.dim, r.right() - end - 32.0);
        ui.painter().galley(pos2(end + 12.0, r.top() + 37.0), g, l.dim);
        ui.add_space(12.0);

        let mut to = None;
        line(ui, tr("第三方 API 或本机模型"), tr("DeepSeek、OpenAI、Kimi、中转站、Ollama 等"), 250.0, |ui| {
            if button(ui, None, if self.sh.saved.lines.is_empty() { tr("添加") } else { tr("管理线路") }, via.is_none() && !key, None, 32.0).clicked() {
                to = Some(Connect::Line);
            }
            if via.is_some() && button(ui, None, tr("停用"), false, None, 32.0).clicked() {
                self.use_line("");
            }
            guide::hint(ui, Guide::Line);
        });
        line(ui, "Anthropic API Key", tr("用 Claude，按用量付费，不用买套餐"), 250.0, |ui| {
            if key {
                if button(ui, None, tr("移除 API Key"), false, None, 32.0).clicked() {
                    self.sh.key = None;
                    store::key::clear("");
                    self.reload_engines();
                    self.check_login();
                }
            } else if button(ui, None, tr("填写"), false, None, 32.0).clicked() {
                to = Some(Connect::Key);
            }
            guide::hint(ui, Guide::Key);
        });
        line(ui, tr("Claude 付费账号"), if key { tr("要先移除上面的 API Key") } else { tr("可以用套餐额度和 claude.ai 的功能") }, 250.0, |ui| {
            if !key && button(ui, None, tr("登录"), false, None, 32.0).clicked() {
                to = Some(Connect::Account);
            }
        });
        ui.add_space(10.0);
        self.versions(ui);
        match to {
            Some(Connect::Line) if !self.sh.saved.lines.is_empty() => self.open_settings(Page::Lines),
            Some(Connect::Line) => self.lines.draft = Some(Default::default()),
            Some(how) => {
                // The sign-in screen shows only while nothing answers. The line stays in the list.
                if via.is_some() { self.use_line("") }
                self.set = None;
                self.connect(how);
            }
            None => {}
        }
    }

    /// What was used, from Claude Code's own records on this computer.
    pub fn own_usage(&mut self, ui: &mut Ui) {
        if let Some((name, b)) = self.sh.via().map(|v| (v.line.name.clone(), v.line.balance.clone())).filter(|x| !x.1.is_empty()) {
            line(ui, &name, tr("上次测试线路时查到的"), 240.0, |ui| { ui.label(RichText::new(b).size(14.0)); });
        }
        let context = self.chat().and_then(|c| c.context.clone());
        if let Some(x) = context {
            let k = |n: &str| format!("{:.0}k", x[n].as_f64().unwrap_or(0.0) / 1000.0);
            line(ui, tr("这个对话的上下文"), tr("快满时会自动压缩"), 240.0, |ui| { ui.label(RichText::new(format!("{} / {}", k("used"), k("max"))).size(14.0)); });
        }
        self.models_used(ui);
    }

    /// Every model with the conversations that called it, from Claude Code's own records on this computer.
    pub fn models_used(&mut self, ui: &mut Ui) {
        let l = look(ui);
        ui.add_space(12.0);
        let Some(book) = self.own.ledger.take() else { return note(ui, tr("正在统计…")) };
        let mut go = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("各模型的用量")).font(bold(15.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(v) = pills(ui, self.own.span, &[(0, tr("24 小时")), (1, tr("7 天")), (2, tr("30 天"))]) { self.own.span = v }
            });
        });
        ui.add_space(4.0);
        let span = self.own.span;
        let most = book.models.iter().map(|m| m.sum[span].0 + m.sum[span].1).max().unwrap_or(0);
        if most == 0 { note(ui, tr("这段时间没有用过。")) }
        for m in book.models.iter().filter(|m| m.sum[span] != (0, 0)) {
            let (get, put) = m.sum[span];
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
            let t = ui.painter().text(pos2(r.right(), r.top() + 8.0), Align2::RIGHT_TOP, tf!("读 {}，写 {}", count(get), count(put)), FontId::proportional(13.0), l.dim);
            let g = cut(ui, &m.name, bold(14.0), l.ink, t.left() - r.left() - 12.0);
            ui.painter().galley(pos2(r.left(), r.top() + 6.0), g, l.ink);
            let bar = egui::Rect::from_min_size(pos2(r.left(), r.top() + 32.0), vec2(r.width(), 5.0));
            ui.painter().rect_filled(bar, 2, l.line);
            let part = (get + put) as f32 / most as f32;
            ui.painter().rect_filled(bar.with_max_x(bar.left() + (bar.width() * part).max(4.0)), 2, l.accent);
            let talks: Vec<_> = m.talks.iter().filter(|t| t.sum[span].2 > 0).collect();
            let few = if self.own.all == m.name { talks.len() } else { 3 };
            for t in talks.iter().take(few) { go = go.or(self.talk_used(ui, &m.name, t, span)) }
            if talks.len() > few && ui.add(egui::Label::new(small(tf!("显示全部 {} 个对话", talks.len()), l.dim)).sense(Sense::click())).clicked() {
                self.own.all = m.name.clone();
            }
            ui.add_space(12.0);
        }
        ui.add_space(6.0);
        note(ui, tr("单位是 token，“读”包含命中缓存的部分。这是这台电脑上 Claude Code 的全部记录，在终端里用掉的也算。实际费用以对方网站的账单为准。"));
        note(ui, tr("数字由服务自己报。点开一个对话，可以拿每次调用的时间和用量去和中转站的日志逐条核对。回答的模型和你选的不一样时会标出来，但名字相同不能证明是真的。"));
        self.own.ledger = Some(book);
        if let Some(t) = go { self.open_used(t) }
    }

    /// A conversation under a model, and its latest calls once it is clicked. Returns it when it should be opened.
    fn talk_used(&mut self, ui: &mut Ui, model: &str, t: &ledger::Talk, span: usize) -> Option<ledger::Talk> {
        let l = look(ui);
        let key = (model.to_string(), t.id.clone());
        let open = self.own.calls == key;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
        wash(ui, &resp, r, 8, l.soft, resp.has_focus() || open);
        let v = follow(ui.ctx(), ui.id().with(("open", &key)), open);
        arrow(ui.painter(), pos2(r.left() + 12.0, r.center().y), 11.0, v, l.dim);
        let title = self.sh.saved.titles.get(&t.id).unwrap_or(&t.title);
        let title = if title.is_empty() { tr("新对话") } else { title };
        let (get, put, n) = t.sum[span];
        let ago = crate::ago(std::time::UNIX_EPOCH + std::time::Duration::from_secs(t.at));
        let a = ui.painter().text(pos2(r.right() - 40.0, r.top() + 5.0), Align2::RIGHT_TOP, tf!("读 {}，写 {}", count(get), count(put)), FontId::proportional(12.5), l.dim);
        let b = ui.painter().text(pos2(r.right() - 40.0, r.top() + 23.0), Align2::RIGHT_TOP, format!("{}  ·  {ago}", tf!("{} 次调用", n)), FontId::proportional(11.5), l.dim);
        let odd = t.calls.iter().find_map(|c| c.asked.as_ref());
        let room = a.left().min(b.left()) - r.left() - 36.0;
        let g = cut(ui, title, FontId::proportional(13.5), l.ink, room);
        ui.painter().galley(pos2(r.left() + 24.0, r.top() + 4.0), g, l.ink);
        let place = if t.dir == store::talk_dir() { tr("聊天").to_string() } else { crate::place::title(&t.dir) };
        let mut about = place;
        match t.calls.iter().find_map(|c| c.line.as_deref()) {
            Some("") => about += &format!("  ·  {}", tr("官方")),
            Some(n) => about += &format!("  ·  {n}"),
            None => {}
        }
        let mut at = pos2(r.left() + 24.0, r.top() + 23.0);
        let mut room = room;
        if let Some(m) = odd {
            let g = cut(ui, &tf!("要的是 {}", m), FontId::proportional(11.5), l.red, room);
            let w = g.size().x;
            ui.painter().galley(at, g, l.red);
            about = format!("  ·  {about}");
            at.x += w;
            room -= w;
        }
        if room > 30.0 {
            let g = cut(ui, &about, FontId::proportional(11.5), l.dim, room);
            ui.painter().galley(at, g, l.dim);
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
        let to = egui::Rect::from_center_size(pos2(r.right() - 18.0, r.center().y), vec2(28.0, 28.0));
        let go = icon_button(&mut ui.new_child(egui::UiBuilder::new().id_salt(("go", &key)).max_rect(to)), Icon::Export, 28.0, tr("打开这个对话")).clicked();
        if resp.on_hover_text(t.dir.to_string_lossy()).clicked() { self.own.calls = if open { Default::default() } else { key } }
        if open { fade_in(ui, v, vec2(0.0, -6.0), |ui| calls(ui, t)) }
        go.then(|| t.clone())
    }

    fn open_used(&mut self, t: ledger::Talk) {
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(t.at);
        let title = self.sh.saved.titles.get(&t.id).unwrap_or(&t.title).clone();
        self.show(t.dir != store::talk_dir(), false);
        self.open_past(t.dir, &store::Past { id: t.id, title: t.title, at }, title);
    }

    /// Where conversations are, who gets what is sent, and getting them out or rid of.
    pub fn data_page(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let to = match self.sh.via() {
            Some(v) => tf!("你发送的内容会交给“{}”（{}），由对方的隐私政策管", v.line.name, v.line.url.split("://").last().unwrap_or("").split('/').next().unwrap_or("")),
            None if self.sh.out => tr("现在没有连接，什么都不会发出去").into(),
            None => tr("你发送的内容会交给 Anthropic").into(),
        };
        note(ui, &to);
        note(ui, tr("对话记录只存在这台电脑上。Rusel 没有自己的服务器，也不收集任何使用数据。"));
        ui.add_space(6.0);
        let stats = match &self.own.ledger {
            None => tr("正在统计…").to_string(),
            Some(b) => tf!("{} 个聊天，{} 个代码对话，共 {}", b.count.0, b.count.1, megabytes(b.bytes)),
        };
        line(ui, tr("对话记录"), &stats, 130.0, |ui| {
            if button(ui, Some(Icon::Folder), tr("打开"), false, None, 32.0).clicked() {
                if let Some(d) = store::claude_dir().map(|d| d.join("projects")) { crate::reveal(&d) }
            }
        });
        self.keep_line(ui);
        line(ui, tr("设置和线路"), if cfg!(windows) { tr("密钥不在里面，单独存在 Windows 凭据管理器") } else { tr("密钥不在里面") }, 130.0, |ui| {
            if button(ui, Some(Icon::Folder), tr("打开"), false, None, 32.0).clicked() {
                if let Some(d) = store::talk_dir().parent() { crate::reveal(d) }
            }
        });
        line(ui, tr("导出全部对话"), tr("每个对话一个 Markdown 文件，不含思考过程"), 130.0, |ui| {
            if button(ui, Some(Icon::Export), tr("导出…"), false, None, 32.0).clicked() {
                if let Some(d) = rfd::FileDialog::new().set_title(tr("导出到哪个文件夹")).pick_folder() { self.export_to(d) }
            }
        });
        let busy = self.chats.iter().any(|c| c.talk && c.busy);
        line(ui, tr("删除全部聊天"), if busy { tr("有聊天正在回答，等它结束") } else { tr("只删“聊天”里的，不删代码对话，删了找不回来") }, 130.0, |ui| {
            let sure = self.own.sure;
            if button(ui, None, if sure { tr("确认删除") } else { tr("删除") }, sure, None, 32.0).clicked() && !busy {
                if sure { self.delete_chats() }
                self.own.sure = !sure;
            }
        });
        if let Some((t, bad)) = &self.own.said {
            ui.add_space(8.0);
            ui.add(egui::Label::new(RichText::new(t).size(13.5).color(if *bad { l.red } else { l.green })).wrap());
        }
    }

    pub fn export_to(&mut self, to: std::path::PathBuf) {
        let dirs: Vec<_> = std::iter::once(store::talk_dir()).chain(self.sh.saved.folders.clone()).collect();
        let titles = self.sh.saved.titles.clone();
        self.own.said = Some((tr("正在导出…").into(), false));
        self.off(move || Done::Exported(ledger::export(&dirs, &titles, &to)));
    }

    fn delete_chats(&mut self) {
        // Claude Code may still hold the file of a chat it answered in.
        self.chats.iter_mut().filter(|c| c.talk).for_each(|c| c.release());
        self.chats.retain(|c| !c.talk);
        let left = ledger::delete_chats();
        let d = store::talk_dir();
        let gone = |n: Option<u64>, all: &[crate::chat::Chat]| n.is_some_and(|n| !all.iter().any(|c| c.no == n));
        let (now, parked) = (self.now, self.parked);
        self.new_chat(d.clone());
        let fresh = self.now;
        self.now = if gone(now, &self.chats) { fresh } else { now };
        self.parked = if gone(parked, &self.chats) { fresh } else { parked };
        self.load_past(d);
        self.count_up();
        self.own.said = Some(if left == 0 { (tr("已删除全部聊天。").into(), false) } else { (tf!("有 {} 个没有删掉，可能正被别的程序使用。", left), true) });
    }
}

/// The latest calls as a table, in the columns providers' own lists have.
fn calls(ui: &mut Ui, t: &ledger::Talk) {
    let l = look(ui);
    let heads = [tr("时间"), tr("新输入"), tr("读缓存"), tr("写缓存"), tr("输出")];
    let row = |ui: &mut Ui, cells: [String; 5], c: egui::Color32| {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let wide = (r.width() - 24.0 - 130.0 - 40.0) / 4.0;
        for (i, t) in cells.into_iter().enumerate() {
            let (x, a) = if i == 0 { (r.left() + 24.0, Align2::LEFT_CENTER) } else { (r.left() + 154.0 + wide * i as f32, Align2::RIGHT_CENTER) };
            ui.painter().text(pos2(x, r.center().y), a, t, FontId::proportional(12.0), c);
        }
    };
    ui.add_space(2.0);
    row(ui, heads.map(String::from), l.dim);
    for c in &t.calls {
        row(ui, [crate::foot::clock(c.at), c.get[0].to_string(), c.get[1].to_string(), c.get[2].to_string(), c.put.to_string()], if c.asked.is_some() { l.red } else { l.ink });
    }
    if t.sum[2].2 > t.calls.len() { ui.horizontal(|ui| { ui.add_space(24.0); ui.label(small(tf!("只列出最近 {} 次", t.calls.len()), l.dim)); }); }
    ui.add_space(6.0);
}
