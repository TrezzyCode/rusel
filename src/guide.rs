//! Short picture guides for things that take several steps outside Rusel. A small "!" opens one.
//! The pictures are drawn, not screenshots: they follow the theme and the language and take no memory
//! while closed. Labels on other companies' pages stay as those pages write them.
use crate::i18n::tr;
use crate::memory;
use crate::theme::*;
use crate::{import, lines};
use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Guide {
    Memory,
    Chats,
    Key,
    Line,
}

/// One picture with its words, and the page it is about.
struct Step {
    title: &'static str,
    about: &'static str,
    draw: fn(&Pic),
    page: Option<&'static str>,
}

pub const KEYS: &str = "https://platform.claude.com/settings/keys";

const MEMORY: [Step; 4] = [
    Step { title: "打开 claude.ai 的设置", about: "登录 claude.ai，点左下角自己的名字，再点 Settings。", draw: open_settings, page: Some(memory::EXPORT_PAGE) },
    Step { title: "导出记忆", about: "左边选 Your Claude，找到 Export memory，点 Export。没有这一项，多半是记忆功能没有打开。", draw: export_memory, page: Some(memory::EXPORT_PAGE) },
    Step { title: "在 Rusel 里选这个压缩包", about: "浏览器会下载一个压缩包，不用解压。回到这里点“从 claude.ai 的导出文件导入…”，选中它。", draw: pick_zip, page: None },
    Step { title: "勾选要带来的内容", about: "看一遍列表，去掉不想要的，再点导入。从下一条消息起生效。", draw: tick_memos, page: None },
];

const CHATS: [Step; 5] = [
    Step { title: "申请导出数据", about: "在 claude.ai 的设置里选 Privacy，点 Export data。", draw: export_data, page: Some(import::EXPORT_PAGE) },
    Step { title: "从邮件里下载", about: "收到邮件后点 Download data，会得到一个名字以 manifest 开头的小文件。它是下载清单，24 小时内有效。", draw: mail, page: None },
    Step { title: "在 Rusel 里选这份清单", about: "点左边的“导入聊天记录…”，选中清单，再点“下载聊天记录”。要用登录了 claude.ai 的浏览器下载。", draw: open_list, page: None },
    Step { title: "再选下载好的压缩包", about: "选中名字以 conversations 开头的压缩包，不用解压。有好几个时，可以一起选。", draw: import_row, page: None },
    Step { title: "勾选要带来的聊天", about: "勾选的会出现在左边的“聊天”列表，能看到过往内容，也能接着聊。", draw: pick_chat, page: None },
];

const KEY: [Step; 3] = [
    Step { title: "在 Claude Console 创建密钥", about: "登录 Claude Console，打开 API keys 页面，创建一个密钥。Console 和 claude.ai 分开计费，账号里要先有余额。", draw: create_key, page: Some(KEYS) },
    Step { title: "马上复制", about: "密钥以 sk-ant- 开头，只会完整显示一次。不要发给别人。", draw: copy_key, page: None },
    Step { title: "粘贴到 Rusel", about: "粘贴以后点“继续”。", draw: paste_key, page: None },
];

const LINE: [Step; 3] = [
    Step { title: "在对方网站创建密钥", about: "登录你要用的服务，找到“API Key”或“令牌”页面，创建一个密钥并复制。", draw: other_key, page: None },
    Step { title: "选择服务", about: "点服务的名字，网址会自动填好。列表里没有就选“其他”，自己填网址。", draw: pick_service, page: None },
    Step { title: "填密钥，保存", about: "粘贴密钥，模型可以不填。保存后会自动测试能不能用。", draw: save_service, page: None },
];

fn steps(g: Guide) -> (&'static str, &'static [Step]) {
    match g {
        Guide::Memory => ("怎样带来 claude.ai 的记忆", &MEMORY),
        Guide::Chats => ("怎样导入 claude.ai 的聊天记录", &CHATS),
        Guide::Key => ("怎样得到 API Key", &KEY),
        Guide::Line => ("怎样添加线路", &LINE),
    }
}

fn id() -> egui::Id {
    egui::Id::new("guide")
}

pub fn open(ctx: &egui::Context, g: Guide) {
    ctx.data_mut(|d| { d.insert_temp(id(), (g, 0_usize)); });
}

pub fn shown(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<(Guide, usize)>(id())).is_some()
}

/// The small "!" that opens a guide.
pub fn hint(ui: &mut Ui, g: Guide) {
    if icon_button(ui, Icon::Info, 28.0, tr("看图片教程")).clicked() {
        open(ui.ctx(), g);
    }
}

/// The open guide, over everything else.
pub fn view(ui: &Ui) {
    let Some((g, n)) = ui.ctx().data(|d| d.get_temp::<(Guide, usize)>(id())) else { return };
    let l = look(ui);
    let (title, all) = steps(g);
    let s = &all[n];
    let mut to = Some(n);
    let r = egui::Modal::new("guide-box".into()).frame(egui::Frame::popup(ui.style()).inner_margin(24).corner_radius(16)).show(ui.ctx(), |ui| {
        ui.set_width(W);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(title)).font(bold(18.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, 28.0, tr("关闭")).clicked() {
                    to = None;
                }
            });
        });
        let (r, _) = ui.allocate_exact_size(vec2(W, H), Sense::hover());
        ui.painter().rect(r, 12, l.code, Stroke::new(1.0_f32, l.line), egui::StrokeKind::Inside);
        (s.draw)(&Pic { ui, o: r.min, l: look(ui) });
        ui.label(RichText::new(format!("{}. {}", n + 1, tr(s.title))).font(bold(15.0)));
        // Room for three lines, so the buttons stay in place from step to step.
        ui.allocate_ui(vec2(W, 62.0), |ui| {
            ui.set_min_height(62.0);
            ui.add(egui::Label::new(RichText::new(tr(s.about)).size(13.5).color(l.ink).line_height(Some(20.0))).wrap());
        });
        ui.horizontal(|ui| {
            if n > 0 && button(ui, None, tr("上一步"), false, None, 34.0).clicked() {
                to = Some(n - 1);
            }
            let last = n + 1 == all.len();
            if button(ui, None, if last { tr("知道了") } else { tr("下一步") }, true, None, 34.0).clicked() {
                to = (!last).then_some(n + 1);
            }
            ui.add_space(4.0);
            ui.label(small(format!("{} / {}", n + 1, all.len()), l.dim));
            if let Some(page) = s.page {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.link(small(tr("打开这个页面"), l.accent)).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(page));
                    }
                });
            }
        });
        ui.label(small(tr("图是示意图，官方页面的样子可能有变化。"), l.dim));
    });
    match to.filter(|_| !r.should_close()) {
        Some(n) => ui.ctx().data_mut(|d| { d.insert_temp(id(), (g, n)); }),
        None => ui.ctx().data_mut(|d| d.remove::<(Guide, usize)>(id())),
    }
}

// ---- pictures ----

const W: f32 = 480.0;
const H: f32 = 206.0;

/// Draws in points from the picture's top left corner.
struct Pic<'a> {
    ui: &'a Ui,
    o: Pos2,
    l: Look,
}

impl Pic<'_> {
    fn at(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.o + vec2(x, y), vec2(w, h))
    }

    fn text(&self, x: f32, y: f32, t: &str, size: f32, c: Color32) {
        self.ui.painter().text(self.o + vec2(x, y), Align2::LEFT_CENTER, t, FontId::proportional(size), c);
    }

    fn head(&self, x: f32, y: f32, t: &str) {
        self.ui.painter().text(self.o + vec2(x, y), Align2::LEFT_CENTER, t, bold(14.0), self.l.ink);
    }

    fn icon(&self, x: f32, y: f32, size: f32, i: Icon) {
        icon(self.ui.painter(), self.o + vec2(x, y), size, i, self.l.dim);
    }

    fn card(&self, x: f32, y: f32, w: f32, h: f32) {
        self.ui.painter().rect(self.at(x, y, w, h), 10, self.l.menu, Stroke::new(1.0_f32, self.l.line), egui::StrokeKind::Inside);
    }

    /// A browser window that shows `site`.
    fn browser(&self, site: &str) {
        self.card(16.0, 12.0, 448.0, 182.0);
        for i in 0..3 {
            self.ui.painter().circle_filled(self.o + vec2(30.0 + i as f32 * 11.0, 26.0), 3.0, self.l.line);
        }
        self.icon(76.0, 26.0, 12.0, Icon::Globe);
        self.text(88.0, 26.0, site, 12.5, self.l.dim);
        self.ui.painter().hline(self.o.x + 16.0..=self.o.x + 464.0, self.o.y + 40.0, Stroke::new(1.0_f32, self.l.line));
    }

    /// The names on the left of a settings page, one of them chosen.
    fn side(&self, all: &[&str], on: usize) {
        for (i, t) in all.iter().enumerate() {
            let y = 62.0 + i as f32 * 30.0;
            if i == on {
                self.ui.painter().rect_filled(self.at(26.0, y - 13.0, 122.0, 26.0), 7, self.l.soft);
            }
            self.text(36.0, y, t, 13.0, if i == on { self.l.ink } else { self.l.dim });
        }
        self.ui.painter().vline(self.o.x + 158.0, self.o.y + 40.0..=self.o.y + 194.0, Stroke::new(1.0_f32, self.l.line));
    }

    /// A button; `spot` rings it and puts the pointer on it.
    fn button(&self, x: f32, y: f32, w: f32, t: &str, main: bool, spot: bool) {
        let r = self.at(x, y, w, 28.0);
        self.ui.painter().rect(r, 8, if main { CLAY } else { self.l.soft }, Stroke::new(1.0_f32, self.l.line), egui::StrokeKind::Inside);
        self.ui.painter().text(r.center(), Align2::CENTER_CENTER, t, FontId::proportional(13.0), if main { CREAM } else { self.l.ink });
        if spot {
            self.spot(r);
        }
    }

    fn spot(&self, r: Rect) {
        let p = self.ui.painter();
        p.rect_stroke(r.expand(4.0), 11, Stroke::new(2.0_f32, self.l.accent), egui::StrokeKind::Middle);
        // The pointer, at the lower right, off the words.
        let o = pos2(r.right() - 5.0, r.bottom() - 3.0);
        let tip = [(0.0, 0.0), (0.0, 15.0), (3.6, 11.8), (6.2, 17.4), (8.8, 16.2), (6.2, 10.8), (11.0, 10.4)].map(|(x, y)| o + vec2(x, y));
        // Not convex, so filled in two parts.
        p.add(egui::Shape::convex_polygon(vec![tip[0], tip[1], tip[2], tip[5], tip[6]], Color32::WHITE, Stroke::NONE));
        p.add(egui::Shape::convex_polygon(vec![tip[2], tip[3], tip[4], tip[5]], Color32::WHITE, Stroke::NONE));
        p.add(egui::Shape::closed_line(tip.to_vec(), Stroke::new(1.2_f32, Color32::from_gray(30))));
    }

    fn zip(&self, x: f32, y: f32) {
        self.card(x, y, 74.0, 88.0);
        self.icon(x + 37.0, y + 34.0, 30.0, Icon::Folder);
        self.ui.painter().text(self.o + vec2(x + 37.0, y + 68.0), Align2::CENTER_CENTER, "ZIP", bold(13.0), self.l.ink);
    }

    fn arrow(&self, x: f32, y: f32) {
        let st = Stroke::new(2.0_f32, self.l.accent);
        let o = self.o + vec2(x, y);
        self.ui.painter().line_segment([o, o + vec2(26.0, 0.0)], st);
        self.ui.painter().add(egui::Shape::line(vec![o + vec2(19.0, -7.0), o + vec2(26.0, 0.0), o + vec2(19.0, 7.0)], st));
    }

    /// An input box.
    fn field(&self, x: f32, y: f32, w: f32, t: &str) {
        self.ui.painter().rect(self.at(x, y, w, 30.0), 8, self.l.code, Stroke::new(1.0_f32, self.l.line), egui::StrokeKind::Inside);
        self.text(x + 10.0, y + 15.0, t, 13.0, self.l.ink);
    }

    fn ticked(&self, x: f32, y: f32, t: &str, on: bool) {
        tick_box(self.ui, self.ui.id().with(("tick", x as i32, y as i32)), self.o + vec2(x, y), on);
        self.text(x + 18.0, y, t, 13.5, self.l.ink);
    }
}

fn open_settings(p: &Pic) {
    p.browser("claude.ai");
    p.ui.painter().vline(p.o.x + 158.0, p.o.y + 40.0..=p.o.y + 194.0, Stroke::new(1.0_f32, p.l.line));
    p.ui.painter().circle_filled(p.o + vec2(38.0, 176.0), 9.0, p.l.soft);
    p.icon(38.0, 176.0, 12.0, Icon::Face);
    p.text(54.0, 176.0, "You", 13.0, p.l.ink);
    p.card(28.0, 88.0, 150.0, 70.0);
    p.text(42.0, 106.0, "Settings", 13.0, p.l.ink);
    p.text(42.0, 138.0, "Log out", 13.0, p.l.dim);
    p.spot(p.at(34.0, 94.0, 138.0, 24.0));
}

const SIDE: [&str; 3] = ["General", "Your Claude", "Privacy"];

fn export_memory(p: &Pic) {
    p.browser("claude.ai");
    p.side(&SIDE, 1);
    p.head(178.0, 62.0, "Your Claude");
    p.text(178.0, 98.0, "Claude's memory", 13.0, p.l.dim);
    p.button(374.0, 84.0, 72.0, "Open", false, false);
    p.text(178.0, 144.0, "Export memory", 13.0, p.l.ink);
    p.button(374.0, 130.0, 72.0, "Export", false, true);
}

fn export_data(p: &Pic) {
    p.browser("claude.ai");
    p.side(&SIDE, 2);
    p.head(178.0, 62.0, "Privacy");
    p.text(178.0, 114.0, "Export data", 13.0, p.l.ink);
    p.button(346.0, 100.0, 100.0, "Export data", false, true);
}

fn pick_zip(p: &Pic) {
    p.zip(24.0, 58.0);
    p.arrow(108.0, 102.0);
    p.card(146.0, 38.0, 318.0, 130.0);
    p.head(162.0, 62.0, tr("要把以前的记忆带过来吗？"));
    p.button(162.0, 84.0, 286.0, tr("从 claude.ai 的导出文件导入…"), true, true);
    p.button(162.0, 126.0, 286.0, tr("从 Claude、ChatGPT、Gemini 等粘贴"), false, false);
}

fn tick_memos(p: &Pic) {
    p.card(76.0, 16.0, 328.0, 174.0);
    p.head(94.0, 40.0, tr("选择要带来的内容"));
    p.ticked(104.0, 70.0, tr("claude.ai 的记忆"), true);
    p.ticked(104.0, 98.0, tr("工作项目"), true);
    p.ticked(104.0, 126.0, tr("旧项目"), false);
    p.button(94.0, 148.0, 120.0, &crate::tf!("导入 {} 项", 2), true, true);
}

fn mail(p: &Pic) {
    p.card(76.0, 16.0, 328.0, 174.0);
    p.icon(100.0, 42.0, 18.0, Icon::Mail);
    p.text(120.0, 42.0, "Anthropic", 13.5, p.l.ink);
    p.ui.painter().hline(p.o.x + 76.0..=p.o.x + 404.0, p.o.y + 62.0, Stroke::new(1.0_f32, p.l.line));
    p.ui.painter().text(p.o + vec2(240.0, 92.0), Align2::CENTER_CENTER, "Your data is ready for download", bold(15.0), p.l.ink);
    p.button(170.0, 126.0, 140.0, "Download data", false, true);
}

fn open_list(p: &Pic) {
    p.card(76.0, 38.0, 328.0, 130.0);
    p.head(94.0, 64.0, tr("这是下载清单，聊天记录还要下载"));
    p.text(94.0, 90.0, "conversations-000.zip", 13.0, p.l.dim);
    p.button(94.0, 116.0, 140.0, tr("下载聊天记录"), true, true);
    p.button(244.0, 116.0, 142.0, tr("选择压缩包…"), false, false);
}

fn import_row(p: &Pic) {
    p.card(24.0, 16.0, 232.0, 174.0);
    for (i, (k, t)) in [(Icon::Plus, "新对话"), (Icon::Folder, "打开文件夹…"), (Icon::Import, "导入聊天记录…")].into_iter().enumerate() {
        let y = 48.0 + i as f32 * 40.0;
        p.icon(48.0, y, 15.0, k);
        p.text(66.0, y, tr(t), 13.5, p.l.ink);
    }
    p.spot(p.at(36.0, 114.0, 206.0, 28.0));
    p.ui.painter().add(egui::Shape::line(vec![p.o + vec2(303.0, 95.0), p.o + vec2(296.0, 102.0), p.o + vec2(303.0, 109.0)], Stroke::new(2.0_f32, p.l.accent)));
    p.ui.painter().hline(p.o.x + 296.0..=p.o.x + 324.0, p.o.y + 102.0, Stroke::new(2.0_f32, p.l.accent));
    p.zip(350.0, 58.0);
}

fn pick_chat(p: &Pic) {
    p.card(76.0, 16.0, 328.0, 174.0);
    for (i, t) in [tr("网站改版的想法"), tr("数据表设计"), tr("周报")].into_iter().enumerate() {
        let y = 48.0 + i as f32 * 52.0;
        // The last one stays behind.
        let r = egui::Rect::from_center_size(p.o + vec2(108.0, y), vec2(16.0, 16.0));
        if i < 2 {
            p.ui.painter().rect_filled(r, 5.0, p.l.accent);
            p.ui.painter().add(egui::Shape::line(vec![r.center() + vec2(-4.0, 0.0), r.center() + vec2(-1.0, 3.0), r.center() + vec2(4.0, -3.0)], Stroke::new(1.6_f32, egui::Color32::WHITE)));
        } else {
            p.ui.painter().rect_stroke(r, 5.0, Stroke::new(1.0_f32, p.l.dim), egui::StrokeKind::Inside);
        }
        p.text(128.0, y, t, 13.5, p.l.ink);
        if i > 0 {
            p.ui.painter().hline(p.o.x + 92.0..=p.o.x + 388.0, p.o.y + y - 26.0, Stroke::new(1.0_f32, p.l.line));
        }
    }
    p.spot(p.at(90.0, 30.0, 300.0, 88.0));
}

fn create_key(p: &Pic) {
    p.browser("platform.claude.com");
    p.side(&["Billing", "API keys"], 1);
    p.head(178.0, 62.0, "API keys");
    p.button(340.0, 88.0, 106.0, "Create key", true, true);
}

fn copy_key(p: &Pic) {
    p.browser("platform.claude.com");
    p.head(60.0, 72.0, "API key");
    p.field(60.0, 96.0, 264.0, "sk-ant-api03-••••••••••");
    p.button(340.0, 97.0, 80.0, "Copy", false, true);
}

fn paste_key(p: &Pic) {
    p.card(110.0, 16.0, 260.0, 174.0);
    p.head(130.0, 44.0, tr("使用 API Key"));
    p.field(130.0, 70.0, 220.0, "••••••••••••••••");
    p.button(130.0, 122.0, 220.0, tr("继续"), true, true);
}

fn other_key(p: &Pic) {
    p.browser("platform.example.com");
    p.head(60.0, 68.0, "API Keys");
    p.field(60.0, 92.0, 264.0, "sk-••••••••••••••••");
    p.button(340.0, 93.0, 80.0, "Copy", false, true);
}

fn pick_service(p: &Pic) {
    p.card(60.0, 16.0, 360.0, 174.0);
    p.head(80.0, 44.0, tr("添加线路"));
    let (mut x, mut y) = (80.0, 68.0);
    let names = lines::PRESETS.iter().map(|s| tr(s.name)).chain([tr("其他")]);
    for (i, t) in names.enumerate() {
        let w = p.ui.painter().layout_no_wrap(t.into(), FontId::proportional(13.0), p.l.ink).size().x + 22.0;
        if x + w > 404.0 {
            (x, y) = (80.0, y + 40.0);
        }
        p.button(x, y, w, t, false, i == 1);
        x += w + 12.0;
    }
}

fn save_service(p: &Pic) {
    p.card(76.0, 12.0, 328.0, 182.0);
    p.text(94.0, 32.0, tr("网址"), 12.5, p.l.dim);
    p.field(94.0, 44.0, 292.0, "https://api.example.com");
    p.text(94.0, 90.0, tr("密钥"), 12.5, p.l.dim);
    p.field(94.0, 102.0, 292.0, "••••••••••••••••");
    p.button(94.0, 150.0, 140.0, tr("保存并测试"), true, true);
}

#[cfg(test)]
pub const ALL: [(Guide, usize); 4] = [(Guide::Memory, MEMORY.len()), (Guide::Chats, CHATS.len()), (Guide::Key, KEY.len()), (Guide::Line, LINE.len())];

#[cfg(test)]
pub fn show(ctx: &egui::Context, g: Option<(Guide, usize)>) {
    ctx.data_mut(|d| match g {
        Some(g) => { d.insert_temp(id(), g); }
        None => d.remove::<(Guide, usize)>(id()),
    });
}
