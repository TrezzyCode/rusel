//! The line under each answer (copy, take back, branch, usage, time) and the marks at the right edge that jump between messages.
use crate::chat::{Chat, Item, Picture, Shared};
use crate::engine::Tokens;
use crate::i18n::{self, tr};
use crate::store::{self, Said};
use crate::tf;
use crate::theme::*;
use egui::{pos2, vec2, Align2, FontId, Rect, RichText, Sense, Ui};
use serde_json::{json, Value};

/// The end of a turn.
#[derive(Clone)]
pub struct Foot {
    /// The item with the message this turn answers; None when Claude went on by itself or the message isn't loaded.
    pub from: Option<usize>,
    pub said: Said,
    /// The last message of the turn; a branch goes on after it.
    pub upto: String,
    pub used: Tokens,
    /// Seconds since 1970.
    pub at: u64,
}

pub enum Act {
    Copy,
    /// With the files it changed.
    Back(bool),
    Branch,
}

/// Taking a message back together with its files: first asks which files, then restores them.
pub struct Undoing {
    item: usize,
    /// With every message of the turn, not only the one it began with.
    whole: bool,
    files: Option<Vec<String>>,
}

pub const HEIGHT: f32 = 28.0;

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A random id of the form Claude Code gives messages.
pub fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let n = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    let (a, b) = (n(), n());
    format!("{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, (a >> 16) & 0xffff, a & 0xfff, (b >> 48) & 0x3fff | 0x8000, b & 0xffff_ffff_ffff)
}

/// 820, 12.3K, 2.5M.
pub fn count(n: u64) -> String {
    let x = n as f64;
    match n {
        0..1_000 => n.to_string(),
        1_000..999_950 => format!("{:.1}K", x / 1e3),
        _ => format!("{:.1}M", x / 1e6),
    }
}

/// Year, month, day, hour and minute on this computer's clock.
fn local(at: u64) -> (i32, u32, u32, u32, u32) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::{Foundation::{FILETIME, SYSTEMTIME}, System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime}};
        let t = (at + 11_644_473_600) * 10_000_000;
        let (mut utc, mut here): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
        FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut utc);
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here);
        (here.wYear as i32, here.wMonth as u32, here.wDay as u32, here.wHour as u32, here.wMinute as u32)
    }
    #[cfg(unix)]
    unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&(at as libc::time_t), &mut t);
        (t.tm_year + 1900, t.tm_mon as u32 + 1, t.tm_mday as u32, t.tm_hour as u32, t.tm_min as u32)
    }
}

/// The date and time, with the year when it isn't this one.
fn when(at: u64) -> String {
    let (y, m, d, h, min) = local(at);
    let time = format!("{h:02}:{min:02}");
    let names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let m = if i18n::is("zh") { m.to_string() } else { names[(m as usize).clamp(1, 12) - 1].into() };
    if local(now()).0 == y { tf!("{}月{}日 {}", m, d, time) } else { tf!("{}年{}月{}日 {}", y, m, d, time) }
}

/// The day of the week and the time, for something within the next days.
pub fn day_time(at: u64) -> String {
    let (y, m, d, h, min) = local(at);
    // Sakamoto's way to the day of the week, 0 for Sunday.
    let y = if m < 3 { y - 1 } else { y } as u32;
    let w = (y + y / 4 - y / 100 + y / 400 + [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][(m as usize).clamp(1, 12) - 1] + d) % 7;
    let day = [tr("周日"), tr("周一"), tr("周二"), tr("周三"), tr("周四"), tr("周五"), tr("周六")][w as usize];
    format!("{day} {h:02}:{min:02}")
}

/// Day and time to the second, as lists of calls have it.
pub fn clock(at: u64) -> String {
    let (_, m, d, h, min) = local(at);
    format!("{m:02}-{d:02} {h:02}:{min:02}:{:02}", at % 60)
}

/// Draws the line. It takes its room even while hidden, so nothing moves when it appears.
pub fn show(ui: &mut Ui, f: &Foot, shown: bool, busy: bool) -> Option<Act> {
    let l = look(ui);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let y = r.center().y;
    let shift = ui.input(|i| i.modifiers.shift);
    let back = f.from.is_some();
    let list = [
        (Icon::Copy, tr("复制回答").to_string(), true, true),
        (Icon::Undo, if busy { tr("Claude 正在工作，先停止再撤回").into() } else { tr("撤回这句话，放回输入框重新编辑\n按住 Shift：同时还原从这句起改过的文件").into() }, back, !busy),
        (Icon::Branch, tr("在新对话中分支").to_string(), !f.upto.is_empty(), true),
    ];
    let mut x = r.left() - 5.0;
    let buttons: Vec<_> = list.into_iter().enumerate().filter(|(_, b)| b.2).map(|(n, (i, tip, _, on))| {
        let at = Rect::from_min_size(pos2(x, y - 13.0), vec2(26.0, 26.0));
        x += 28.0;
        let resp = ui.interact(at, ui.id().with(("foot", n)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, on, tip.split('\n').next().unwrap_or("")));
        (n, i, tip, on, resp)
    }).collect();
    if !shown && !buttons.iter().any(|b| b.4.has_focus()) {
        return None;
    }
    let mut act = None;
    for (n, i, tip, on, resp) in buttons {
        let over = on && (resp.hovered() || resp.has_focus());
        let v = if on { wash(ui, &resp, resp.rect, 7, l.soft, resp.has_focus()) } else { 0.0 };
        let done = ui.id().with("copied");
        let copied = n == 0 && ui.data(|d| d.get_temp(done)).unwrap_or(false);
        if copied && !resp.hovered() { ui.data_mut(|d| d.remove::<bool>(done)) }
        // Red-brown while Shift says that files change too.
        let c = if copied { l.green } else if over && n == 1 && shift { l.accent } else { mix(l.dim, l.ink, v) };
        icon(ui.painter(), resp.rect.center(), 15.0, if copied { Icon::Check } else { i }, if on { c } else { c.gamma_multiply(0.5) });
        if resp.clicked() && on {
            if n == 0 { ui.data_mut(|d| d.insert_temp(done, true)); }
            act = Some(match n { 0 => Act::Copy, 1 => Act::Back(shift), _ => Act::Branch });
        }
        resp.on_hover_text(if copied { tr("已复制").into() } else { tip });
    }
    x += 6.0;
    let font = FontId::proportional(12.5);
    if f.used.all() > 0 {
        icon(ui.painter(), pos2(x + 6.0, y), 13.0, Icon::Chart, l.dim);
        let g = cut(ui, &tf!("用量 {}", count(f.used.all())), font.clone(), l.dim, 160.0);
        let w = g.size().x;
        ui.painter().galley(pos2(x + 17.0, y - g.size().y / 2.0), g, l.dim);
        ui.interact(Rect::from_min_size(pos2(x, y - 11.0), vec2(w + 17.0, 22.0)), ui.id().with("used"), Sense::hover())
            .on_hover_text(tf!("这一轮用掉的 tokens\n新输入 {}，缓存 {}，输出 {}", count(f.used.fresh), count(f.used.cached), count(f.used.out)));
        x += w + 35.0;
    }
    if f.at > 0 {
        ui.painter().text(pos2(x, y), Align2::LEFT_CENTER, when(f.at), font, l.dim);
    }
    act
}

/// Text without most of the signs Markdown uses, on one line.
fn plain(t: &str) -> String {
    let t: String = t.chars().take(400).filter(|c| !matches!(c, '#' | '*' | '`' | '|' | '>')).collect();
    t.split_whitespace().filter(|w| !w.chars().all(|c| c == '-')).collect::<Vec<_>>().join(" ")
}

/// One short line at the right edge for every message of the user. Pointing at one shows what it is about.
/// `tops` are the items with their places in the list; returns where to scroll to.
pub fn rail(ui: &mut Ui, r: Rect, tops: &[(usize, f32)], offset: f32, height: f32, items: &[Item]) -> Option<f32> {
    const STEP: f32 = 11.0;
    if tops.len() < 2 || height <= r.height() + 1.0 {
        return None;
    }
    let l = look(ui);
    let at_end = offset + r.height() >= height - 2.0;
    let now = if at_end { tops.len() - 1 } else { tops.iter().rposition(|t| t.1 <= offset + r.height() * 0.3).unwrap_or(0) };
    // A long conversation shows the marks around the place it is at.
    let room = ((r.height() * 0.6 / STEP) as usize).max(3).min(tops.len());
    let first = now.saturating_sub(room / 2).min(tops.len() - room);
    let (right, top) = (r.right() - 12.0, r.center().y - room as f32 * STEP / 2.0);
    // One control for all of them: each mark is thin, so the nearest one counts.
    let all = Rect::from_min_size(pos2(right - 22.0, top), vec2(26.0, room as f32 * STEP));
    let resp = ui.interact(all, ui.id().with("rail"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("跳到某句话")));
    let at = resp.hover_pos().map(|p| first + (((p.y - top) / STEP) as usize).min(room - 1));
    let mut to = None;
    for (n, (i, y)) in tops.iter().enumerate().skip(first).take(room) {
        let line = Rect::from_min_size(pos2(right - 22.0, top + (n - first) as f32 * STEP), vec2(26.0, STEP));
        let Item::User(said, files) = &items[*i] else { continue };
        let title = if said.is_empty() { tf!("附带 {} 个图片或 PDF", files) } else { plain(&store::brief(said)) };
        let over = at == Some(n);
        let v = follow(ui.ctx(), ui.id().with(("mark", i)), over || n == now);
        let w = 11.0 + 7.0 * v;
        let c = if over { l.accent } else if n == now { l.ink } else { l.dim.gamma_multiply(0.7) };
        ui.painter().line_segment([pos2(right - w, line.center().y), pos2(right, line.center().y)], egui::Stroke::new(if over || n == now { 2.0_f32 } else { 1.5 }, c));
        if over && resp.clicked() { to = Some((y - 6.0).max(0.0)) }
        if over {
            let answer = items[i + 1..].iter().take_while(|x| !matches!(x, Item::User(..))).find_map(|x| match x { Item::Reply(t) => Some(plain(t)), _ => None });
            egui::Area::new(ui.id().with("rail-card")).order(egui::Order::Tooltip).interactable(false).pivot(Align2::RIGHT_CENTER)
                .fixed_pos(pos2(line.left() - 8.0, line.center().y)).constrain_to(r.shrink(8.0)).show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(14, 11)).corner_radius(12).show(ui, |ui| {
                        ui.set_width(290.0);
                        ui.spacing_mut().item_spacing.y = 5.0;
                        let g = cut(ui, &title, bold(14.0), l.ink, 290.0);
                        ui.label(g);
                        if let Some(t) = answer.filter(|t| !t.is_empty()) {
                            let mut job = egui::text::LayoutJob::single_section(t, egui::TextFormat { font_id: FontId::proportional(13.0), color: l.dim, line_height: Some(19.0), ..Default::default() });
                            job.wrap = egui::text::TextWrapping { max_width: 290.0, max_rows: 3, ..Default::default() };
                            let g = ui.fonts_mut(|f| f.layout_job(job));
                            ui.label(g);
                        }
                    });
                });
        }
    }
    to
}

impl Chat {
    /// Marks the end of a turn.
    pub fn end_turn(&mut self, upto: String, used: Tokens, at: u64) {
        let (from, said) = self.turn.take().map_or((None, Said::default()), |(i, s)| (Some(i), s));
        // Without an id, as in files from very old versions, there is no place to cut at.
        let from = from.filter(|_| !said.id.is_empty());
        self.items.push(Item::End(Foot { from, said, upto, used, at }));
    }

    /// The latest turn that can be taken back.
    pub fn last_turn(&self) -> Option<usize> {
        self.items.iter().rposition(|x| matches!(x, Item::End(f) if f.from.is_some()))
    }

    pub fn foot_act(&mut self, sh: &mut Shared, i: usize, act: Act) {
        let Some(Item::End(f)) = self.items.get(i) else { return };
        match act {
            Act::Copy => {
                let from = self.items[..i].iter().rposition(|x| matches!(x, Item::User(..) | Item::End(_))).map_or(0, |n| n + 1);
                let t: Vec<_> = self.items[from..i].iter().filter_map(|x| match x { Item::Reply(t) => Some(t.trim()), _ => None }).collect();
                sh.ctx.copy_text(t.join("\n\n"));
            }
            Act::Branch => self.branch = Some(i),
            Act::Back(files) => {
                // Later messages go too, which is worth a question.
                let later = f.from.map_or(0, |n| self.items[n + 1..].iter().filter(|x| matches!(x, Item::User(..))).count());
                if later > 0 { self.ask_back = Some((i, files, later)) } else { self.take_back(sh, i, files, false) }
            }
        }
    }

    pub fn take_back(&mut self, sh: &mut Shared, i: usize, files: bool, whole: bool) {
        let Some(Item::End(f)) = self.items.get(i) else { return };
        if self.busy || self.undoing.is_some() {
            return;
        }
        if !files || self.talk {
            return self.taken_back(sh, i, whole);
        }
        let ask = json!({"user_message_id": f.said.id, "dry_run": true});
        self.undoing = Some(Undoing { item: i, whole, files: None });
        self.request(sh, "rewind_files", ask);
        if self.engine.is_none() { self.undoing = None }
    }

    /// Claude Code has answered about the files.
    pub fn files_back(&mut self, sh: &mut Shared, r: Result<Value, String>) {
        let Some(u) = self.undoing.take().filter(|_| !self.busy) else { return };
        let r = r.and_then(|v| if v["canRewind"] == false { Err(v["error"].as_str().unwrap_or("").into()) } else { Ok(v) });
        match (r, u.files) {
            (Err(_), _) => self.tell(tr("没有撤回：这句话没有留下文件记录，还原不了。不按 Shift 可以只撤回对话。"), true),
            (Ok(v), None) => {
                let names: Vec<String> = v["filesChanged"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
                let Some(Item::End(f)) = self.items.get(u.item) else { return };
                if names.is_empty() {
                    self.taken_back(sh, u.item, u.whole);
                    return self.tell(tr("没有需要还原的文件。"), false);
                }
                let ask = json!({"user_message_id": f.said.id});
                self.undoing = Some(Undoing { item: u.item, whole: u.whole, files: Some(names) });
                self.request(sh, "rewind_files", ask);
            }
            (Ok(_), Some(names)) => {
                self.taken_back(sh, u.item, u.whole);
                self.touched = true;
                let short: Vec<_> = names.iter().take(5).map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n)).collect();
                self.tell(tf!("已还原 {} 个文件：{}", names.len(), short.join(", ") + if names.len() > 5 { "…" } else { "" }), false);
            }
        }
    }

    /// Takes the message of this turn, and all after it, out of the conversation and puts it into the box.
    fn taken_back(&mut self, sh: &mut Shared, i: usize, whole: bool) {
        let Some(Item::End(f)) = self.items.get(i) else { return };
        let (Some(from), said) = (f.from, f.said.clone()) else { return };
        self.into_box(from, &said, whole);
        self.release();
        self.cut_at(from);
        self.cut = said.before;
        if self.cut.is_none() {
            // Nothing is left to go on from: the next message begins anew. The old file stays, out of the way.
            self.fork = None;
            self.title.clear();
            if let Some(id) = self.session.take() {
                sh.saved.archived.insert(id);
                sh.saved.save();
            }
        }
    }

    /// Puts a message that is about to go into the box, or it and all the user sent after it.
    fn into_box(&mut self, from: usize, said: &Said, whole: bool) {
        // Going back step by step: the one before takes the place of the last one, unless something was changed.
        if self.undone != Default::default() && self.undone == (self.input.clone(), self.pictures.len()) {
            self.input.clear();
            self.pictures.clear();
        }
        let more = if whole { self.items.len() } else { from + 1 };
        let texts: Vec<_> = self.items[from..more].iter().filter_map(|x| match x { Item::User(t, _) => Some(store::split_files(t)), _ => None }).collect();
        let files: Vec<_> = texts.iter().flat_map(|t| t.1.iter().map(|f| Picture::path(f, std::path::Path::new(f).is_dir()))).collect();
        let mut texts: Vec<_> = texts.iter().filter(|t| !t.0.is_empty()).map(|t| t.0.to_string()).collect();
        let mine = std::mem::take(&mut self.input);
        if !mine.trim().is_empty() { texts.push(mine) }
        self.input = texts.join("\n\n");
        if let Some(id) = self.fork.as_ref().or(self.session.as_ref()) {
            let with = std::iter::once(said).chain(self.added.iter().filter(|a| a.0 > from && a.0 < more).map(|a| &a.1)).filter(|s| s.files > 0);
            let back: Vec<_> = with.flat_map(|s| store::files_of(&self.dir, id, &s.id)).map(Picture::saved).collect();
            self.pictures.splice(0..0, back);
        }
        self.pictures.splice(0..0, files);
        self.undone = (self.input.clone(), self.pictures.len());
    }

    /// The last message if it joined a turn that was already running.
    fn joined(&self) -> Option<&(usize, Said)> {
        let last = self.items.iter().rposition(|x| matches!(x, Item::User(..)))?;
        self.added.iter().find(|a| a.0 == last)
    }

    /// Takes back only what was sent last. What Claude did in the same turn before that stays.
    fn step_back(&mut self, sh: &mut Shared, i: usize, files: bool) {
        let Some((at, said)) = self.joined().cloned() else { return self.take_back(sh, i, files, true) };
        if self.busy || self.undoing.is_some() {
            return;
        }
        // Only Claude Code knows between which two of its steps the message arrived.
        let found = if said.before.is_some() { Some(said) } else { self.fork.as_ref().or(self.session.as_ref()).and_then(|id| store::find_added(&self.dir, id, &said.id)) };
        let Some(said) = found.filter(|s| s.before.is_some()) else {
            return self.tell(tr("没有撤回：找不到这句话在记录里的位置。可以用“回退上一轮”。"), true);
        };
        let Some(Item::End(f)) = self.items.get(i) else { return };
        let left = Foot { upto: said.before.clone().unwrap_or_default(), ..f.clone() };
        self.into_box(at, &said, true);
        self.release();
        self.cut_at(at);
        // What is left of the turn can be taken back as well. If it had already ended, its own line is still there.
        if !self.items[left.from.unwrap_or(0)..].iter().any(|x| matches!(x, Item::End(_))) { self.items.push(Item::End(left)) }
        self.leaf = said.before.clone();
        self.cut = said.before;
        if files { self.tell(tr("只撤回了对话。中途补发的话没有自己的文件记录，要还原文件请按住 Shift 点“回退上一轮”。"), false) }
    }

    /// The button beside the send button: how far to go back.
    pub fn undo_menu(&mut self, ui: &mut Ui, sh: &mut Shared, i: usize) {
        let l = look(ui);
        let on = !self.busy && self.undoing.is_none();
        let tip = if self.busy { tr("Claude 正在工作，先停止再撤回") } else { tr("撤回\n你的话会回到输入框，可以改了再发\n点击选择回退一步，还是整轮") };
        let b = ui.add_enabled_ui(on, |ui| icon_button(ui, Icon::Undo, 30.0, tip)).inner.on_disabled_hover_text(tip);
        self.undo = Some(b.rect);
        let Some(Item::End(Foot { from: Some(from), .. })) = self.items.get(i) else { return };
        let joined = self.joined().map(|a| a.0);
        let says = |n: usize| match self.items.get(n) { Some(Item::User(t, _)) => format!("“{}”", store::brief(t).chars().take(80).collect::<String>()), _ => String::new() };
        let (step, round) = (says(joined.unwrap_or(*from)), says(*from));
        let mut go = None;
        egui::Popup::menu(&b).show(|ui| {
            ui.set_width(350.0);
            let list = [(tr("回退上一步"), tr("撤回最后发的那一句和它之后的内容，前面的都保留"), step), (tr("回退上一轮"), tr("撤回上一整轮，包括子代理和中途补发的话"), round)];
            for (n, (title, about, text)) in list.into_iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::click());
                wash(ui, &resp, r, 7, l.soft, resp.has_focus());
                for (t, size, c, y) in [(title, 14.0, l.ink, 6.0), (about, 12.0, l.dim, 27.0), (&text, 12.0, l.dim, 45.0)] {
                    let g = cut(ui, t, FontId::proportional(size), c, r.width() - 20.0);
                    ui.painter().galley(r.min + vec2(10.0, y), g, c);
                }
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
                if resp.clicked() {
                    go = Some((n, ui.input(|i| i.modifiers.shift)));
                    ui.close();
                }
            }
            ui.separator();
            let about = if self.talk { tr("你的话会回到输入框，可以改了再发。") } else if joined.is_some() { tr("你的话会回到输入框，文件不变。\n要还原文件，按住 Shift 点“回退上一轮”。") } else { tr("你的话会回到输入框，文件不变。\n按住 Shift 点，会同时还原改过的文件。") };
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.add(egui::Label::new(RichText::new(about).size(12.0).color(l.dim)).wrap());
            });
            ui.add_space(4.0);
        });
        match go {
            Some((0, files)) => self.step_back(sh, i, files),
            Some((_, files)) => self.take_back(sh, i, files, true),
            None => {}
        }
        if go.is_some() { self.focus = true }
    }

    /// The same conversation up to the end of this turn, to go on in another direction.
    pub fn branched(&self, no: u64, i: usize, sh: &Shared) -> Option<Chat> {
        let Item::End(f) = self.items.get(i)? else { return None };
        let mut c = Chat::new(no, self.dir.clone(), sh);
        c.fork = Some(self.fork.as_ref().or(self.session.as_ref())?.clone());
        c.cut = Some(f.upto.clone());
        c.items = self.items[..=i].to_vec();
        c.title = tf!("{}（分支）", self.title.trim_end_matches(tr("（分支）")));
        (c.mode, c.model, c.effort, c.persona) = (self.mode.clone(), self.model.clone(), self.effort.clone(), self.persona.clone());
        c.more_dirs = self.more_dirs.clone();
        c.added = self.added.iter().filter(|a| a.0 <= i).cloned().collect();
        Some(c)
    }

    /// Asks before later messages are taken back too.
    pub fn back_view(&mut self, ui: &Ui, sh: &mut Shared) {
        let Some((i, files, later)) = self.ask_back else { return };
        let l = look(ui);
        let mut yes = false;
        let r = egui::Modal::new("back".into()).frame(egui::Frame::popup(ui.style()).inner_margin(22).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(tr("撤回到这句话？")).font(bold(17.0)));
            let t = if files { tf!("它后面的 {} 句和回答也会一起撤掉，从这句起改过的文件会还原成当时的样子。运行命令造成的改动还原不了。", later) } else { tf!("它后面的 {} 句和回答也会一起撤掉。改过的文件不变。", later) };
            ui.add(egui::Label::new(RichText::new(t).size(14.0).color(l.dim).line_height(Some(21.0))).wrap());
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                yes = button(ui, None, tr("撤回"), true, None, 36.0).clicked();
                if yes || button(ui, None, tr("取消"), false, None, 36.0).clicked() { ui.close() }
            });
        });
        if yes || r.should_close() { self.ask_back = None }
        if yes { self.take_back(sh, i, files, false) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_ids() {
        assert_eq!([0, 820, 12_340, 999_960, 2_510_000].map(count), ["0", "820", "12.3K", "1.0M", "2.5M"]);
        let id = new_id();
        assert!(id.len() == 36 && id != new_id() && id.as_bytes()[14] == b'4' && matches!(id.as_bytes()[19], b'8'..=b'b'), "{id}");
        let (y, m, d, h, min) = local(1_798_009_622);
        assert!(y == 2026 && m == 12 && (22..=24).contains(&d) && h < 24 && min < 60, "{y} {m} {d} {h} {min}");
        assert_eq!(plain("## Step\n\n- **a** `b`\n---\nc"), "Step a b c");
    }
}
