//! The list of conversations: pinned ones, the rest by folder, archived ones, and what can be done with each.
use crate::i18n::tr;
use crate::store::{self, Past};
use crate::theme::*;
use crate::{ago, ledger, reveal, state, tf, App};
use egui::{pos2, vec2, Align2, FontId, Key, Modifiers, Popup, Rect, RichText, Sense, Stroke, Ui, UiBuilder};
use std::path::PathBuf;

/// One line of the list.
struct Talk {
    dir: PathBuf,
    /// Its number while it is open.
    no: Option<u64>,
    past: Option<Past>,
    title: String,
    state: u8,
}

#[derive(Clone, Copy, PartialEq)]
enum Do {
    Open,
    Pin,
    Up,
    Down,
    Unread,
    Rename,
    Export,
    Archive,
    Delete,
}

/// What the menu needs to know about its conversation.
#[derive(Clone, Copy)]
struct Now {
    unread: bool,
    archived: bool,
    /// Its place among the pinned ones, and how many there are.
    pinned: Option<(usize, usize)>,
}

/// A menu entry with the key that does the same while the menu is open.
fn entry(ui: &mut Ui, title: &str, key: Key, shown: &str, red: bool) -> bool {
    let l = look(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    wash(ui, &resp, r, 7, l.soft, resp.has_focus());
    let c = if red { l.red } else { l.ink };
    ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, title, FontId::proportional(14.0), c);
    ui.painter().text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, shown, FontId::proportional(12.0), if red { c } else { l.dim });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    let typed = ui.input_mut(|i| {
        let hit = i.consume_key(Modifiers::NONE, key);
        // The letter would also land in the message box.
        if hit { i.events.retain(|e| !matches!(e, egui::Event::Text(_))) }
        hit
    });
    let hit = resp.clicked() || typed;
    if hit { ui.close() }
    hit
}

fn menu(ui: &mut Ui, n: Now) -> Option<Do> {
    ui.set_width(190.0);
    ui.spacing_mut().item_spacing.y = 1.0;
    let mut hit = None;
    let mut add = |ui: &mut Ui, what, title, key, shown, red| if entry(ui, title, key, shown, red) { hit = Some(what) };
    if !n.archived {
        add(ui, Do::Pin, if n.pinned.is_some() { tr("取消置顶") } else { tr("置顶") }, Key::P, "P", false);
        if let Some((i, all)) = n.pinned {
            if i > 0 { add(ui, Do::Up, tr("上移"), Key::ArrowUp, "↑", false) }
            if i + 1 < all { add(ui, Do::Down, tr("下移"), Key::ArrowDown, "↓", false) }
        }
        add(ui, Do::Unread, if n.unread { tr("标记为已读") } else { tr("标记为未读") }, Key::U, "U", false);
    }
    add(ui, Do::Rename, tr("重命名"), Key::R, "R", false);
    add(ui, Do::Export, tr("导出为 Markdown…"), Key::E, "E", false);
    ui.separator();
    add(ui, Do::Archive, if n.archived { tr("取消归档") } else { tr("归档") }, Key::A, "A", false);
    add(ui, Do::Delete, tr("删除"), Key::Backspace, "Backspace", true);
    hit
}

fn head(ui: &mut Ui, t: &str) {
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, t, FontId::proportional(12.5), look(ui).dim);
}

impl App {
    fn talks(&self, d: &PathBuf) -> Vec<Talk> {
        let open: Vec<_> = self.chats.iter().filter(|c| c.dir == *d && !c.items.is_empty()).collect();
        let past = self.past.get(d).map_or(&[][..], |v| v);
        let mut all: Vec<Talk> = open.iter().filter(|c| !past.iter().any(|p| Some(&p.id) == c.session.as_ref())).map(|c| {
            Talk { dir: d.clone(), no: Some(c.no), past: None, title: c.title.clone(), state: state(c.busy, !c.asks.is_empty(), c.unread) }
        }).collect();
        for p in past {
            let c = open.iter().find(|c| c.session.as_deref() == Some(&p.id));
            let marked = self.sh.saved.unread.contains(&p.id);
            all.push(Talk {
                dir: d.clone(),
                no: c.map(|c| c.no),
                title: self.sh.saved.titles.get(&p.id).unwrap_or(&p.title).clone(),
                state: c.map_or(state(false, false, marked), |c| state(c.busy, !c.asks.is_empty(), c.unread || marked)),
                past: Some(p.clone()),
            });
        }
        all
    }

    pub fn history(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let find = self.find.trim().to_lowercase();
        let talk = self.talk();
        let (mut fresh, mut forget, mut act) = (None, None, None);
        let folders = if talk { vec![store::talk_dir()] } else { self.sh.saved.folders.clone() };
        let (mut top, mut stored, mut rest) = (vec![], vec![], vec![]);
        for d in &folders {
            let mut mine = vec![];
            for t in self.talks(d).into_iter().filter(|t| find.is_empty() || t.title.to_lowercase().contains(&find)) {
                let id = t.past.as_ref().map(|p| &p.id);
                if id.is_some_and(|i| self.sh.saved.archived.contains(i)) {
                    stored.push(t);
                } else if let Some(at) = id.and_then(|i| self.sh.saved.pinned.iter().position(|x| x == i)) {
                    top.push((at, t));
                } else {
                    mine.push(t);
                }
            }
            rest.push((d, mine));
        }
        top.sort_by_key(|t| t.0);
        if !top.is_empty() {
            head(ui, tr("已置顶"));
            let n = top.len();
            for (i, (_, t)) in top.iter().enumerate() {
                self.talk_row(ui, t, Some((i, n)), &mut act);
            }
            if talk { head(ui, tr("最近")) }
        }
        for (d, rows) in rest {
            if !find.is_empty() && rows.is_empty() {
                continue;
            }
            if !talk {
                let name = crate::place::title(d);
                ui.add_space(8.0);
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                let g = cut(ui, &name, FontId::proportional(12.5), l.dim, r.width() - 44.0);
                ui.painter().galley(pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, l.dim);
                let resp = resp.on_hover_text(d.to_string_lossy());
                let plus = Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(24.0, 24.0));
                if icon_button(&mut ui.new_child(UiBuilder::new().max_rect(plus)), Icon::Plus, 24.0, tr("在这个文件夹里新建对话")).clicked() {
                    fresh = Some(d.clone());
                }
                Popup::context_menu(&resp).show(|ui| {
                    ui.set_width(200.0);
                    if d.is_dir() && choice(ui, false, tr("打开文件夹位置"), "") { reveal(d) }
                    if choice(ui, false, tr("从列表移除"), tr("不会删除文件和对话")) { forget = Some(d.clone()) }
                    self.folder_accounts(ui, d);
                });
            }
            let limit = if self.more.as_ref() == Some(d) || !find.is_empty() { usize::MAX } else if talk { 30 } else { 6 };
            for t in rows.iter().take(limit) {
                // Thousands may be imported: those out of sight only take their room.
                let next = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 32.0));
                if !ui.is_rect_visible(next) && self.rename.is_none() {
                    ui.allocate_exact_size(next.size(), Sense::hover());
                    continue;
                }
                self.talk_row(ui, t, None, &mut act);
            }
            if rows.len() > limit && ui.add(egui::Label::new(small(tf!("   显示全部 {} 个", rows.len()), l.dim)).sense(Sense::click())).clicked() {
                self.more = Some(d.clone());
            }
        }
        if !stored.is_empty() {
            ui.add_space(8.0);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
            let t = tf!("已归档 {} 个", stored.len());
            let c = mix(l.dim, l.ink, touch(&resp).0);
            let open = self.stored || !find.is_empty();
            let v = follow(ui.ctx(), egui::Id::new("stored"), open);
            arrow(ui.painter(), pos2(r.left() + 16.0, r.center().y), 12.0, v, c);
            ui.painter().text(pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, &t, FontId::proportional(12.5), c);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &t));
            if resp.clicked() { self.stored = !self.stored }
            fade_in(ui, if open { v } else { 1.0 }, vec2(0.0, -6.0), |ui| for t in stored.iter().filter(|_| open) {
                self.talk_row(ui, t, None, &mut act);
            });
        }
        if let Some((t, what)) = act { self.act(t, what) }
        if let Some(d) = fresh { self.new_chat(d) }
        if let Some(d) = forget {
            for c in self.chats.iter_mut().filter(|c| c.dir == d) { c.release() }
            self.chats.retain(|c| c.dir != d);
            self.sh.saved.folders.retain(|x| *x != d);
            self.sh.saved.save();
        }
        if self.now.is_some() && self.chat().is_none() {
            self.now = self.chats.iter().rev().find(|c| c.talk == talk).map(|c| c.no);
            if self.now.is_none() && talk {
                self.new_chat(store::talk_dir());
            }
        }
    }

    fn talk_row(&mut self, ui: &mut Ui, t: &Talk, pinned: Option<(usize, usize)>, act: &mut Option<(Talk, Do)>) {
        let l = look(ui);
        let id = t.past.as_ref().map(|p| p.id.clone());
        if let (Some((of, text)), Some(id)) = (&mut self.rename, &id) {
            if of == id {
                let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY).margin(vec2(10.0, 7.0)));
                if r.lost_focus() {
                    let new = text.trim().to_string();
                    if !new.is_empty() && !ui.input(|i| i.key_pressed(Key::Escape)) {
                        self.sh.saved.titles.insert(id.clone(), new.clone());
                        self.sh.saved.save();
                        if let Some(c) = self.chats.iter_mut().find(|c| c.session.as_ref() == Some(id)) {
                            c.title = new;
                        }
                    }
                    self.rename = None;
                } else {
                    r.request_focus();
                }
                return;
            }
        }
        let on = t.no.is_some() && t.no == self.now;
        let resp = row(ui, None, &t.title, on, 28.0);
        let end = pos2(resp.rect.right() - 16.0, resp.rect.center().y);
        // The menu's button lies on the row, so it is asked after the row and wins the click.
        let dots = id.as_ref().map(|id| ui.interact(Rect::from_center_size(end, vec2(26.0, 26.0)), ui.id().with(("more", id)), Sense::click()));
        let open = dots.as_ref().is_some_and(|d| Popup::is_id_open(ui.ctx(), Popup::default_response_id(d)));
        let over = resp.contains_pointer() || open || dots.as_ref().is_some_and(|d| d.has_focus());
        if let Some(d) = dots.as_ref().filter(|_| over || on && t.state == 0) {
            let v = if open || d.has_focus() { 1.0 } else { touch(d).0 };
            if v > 0.0 {
                ui.painter().rect(d.rect, 7, l.menu.gamma_multiply(v), Stroke::new(1.0_f32, l.line.gamma_multiply(v)), egui::StrokeKind::Inside);
            }
            icon(ui.painter(), end, 15.0, Icon::More, mix(l.dim, l.ink, v));
        } else {
            match (t.state, &t.past) {
                (1, _) => { ui.painter().circle_filled(end, 3.5, l.accent.gamma_multiply(0.6)); }
                (2, _) => { ui.painter().circle_filled(end, 4.5, l.accent); }
                (3, _) => { ui.painter().circle_filled(end, 3.5, l.green); }
                (_, Some(p)) => { ui.painter().text(end + vec2(8.0, 0.0), Align2::RIGHT_CENTER, ago(p.at), FontId::proportional(11.0), l.dim); }
                _ => {}
            }
        }
        let resp = match t.state { 1 => resp.on_hover_text(tr("正在工作")), 2 => resp.on_hover_text(tr("等你确认")), 3 => resp.on_hover_text(tr("有新结果")), _ => resp };
        let mut hit = resp.clicked().then_some(Do::Open);
        if let (Some(id), Some(dots)) = (&id, dots) {
            dots.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tf!("“{}”的菜单", t.title)));
            let n = Now { unread: t.state == 3, archived: self.sh.saved.archived.contains(id), pinned };
            for p in [Popup::menu(&dots), Popup::context_menu(&resp)] {
                hit = hit.or(p.show(|ui| menu(ui, n)).and_then(|r| r.inner));
            }
        }
        if let Some(what) = hit {
            *act = Some((Talk { dir: t.dir.clone(), no: t.no, past: t.past.clone(), title: t.title.clone(), state: t.state }, what));
        }
    }

    fn act(&mut self, t: Talk, what: Do) {
        let id = t.past.as_ref().map(|p| p.id.clone()).unwrap_or_default();
        let s = &mut self.sh.saved;
        let at = s.pinned.iter().position(|x| *x == id);
        match what {
            Do::Open => {
                s.unread.remove(&id);
                match (t.no, &t.past) {
                    (Some(n), _) => {
                        self.now = Some(n);
                        if let Some(c) = self.chat() { c.focus = true }
                    }
                    (None, Some(p)) => self.open_past(t.dir, p, t.title),
                    _ => {}
                }
            }
            Do::Pin => match at {
                Some(i) => { s.pinned.remove(i); }
                None => s.pinned.insert(0, id),
            },
            Do::Up | Do::Down => {
                // Neighbours on screen: the ones between may belong to the other view or be gone.
                let shown: Vec<_> = self.past.iter().filter(|p| (*p.0 == store::talk_dir()) == !s.code_view).flat_map(|p| p.1).map(|p| &p.id).collect();
                let near = |i: &usize| shown.contains(&&s.pinned[*i]) && !s.archived.contains(&s.pinned[*i]);
                let to = at.and_then(|i| if what == Do::Up { (0..i).rev().find(near) } else { (i + 1..s.pinned.len()).find(near) });
                if let (Some(a), Some(b)) = (at, to) {
                    let x = s.pinned.remove(a);
                    s.pinned.insert(b, x);
                }
            }
            Do::Unread => {
                if t.state == 3 { s.unread.remove(&id); } else { s.unread.insert(id.clone()); }
                if let Some(c) = self.chats.iter_mut().find(|c| c.session.as_deref() == Some(&id)) { c.unread = false }
            }
            Do::Rename => self.rename = Some((id, t.title)),
            Do::Export => {
                let name = ledger::file_name(&t.title, &id);
                if let Some(to) = rfd::FileDialog::new().set_title(tr("导出这个对话")).set_file_name(name).add_filter("Markdown", &["md"]).save_file() {
                    match ledger::export_one(&t.dir, &id, &t.title, &to) {
                        Ok(()) => if let Some(d) = to.parent() { reveal(d) },
                        Err(e) => { rfd::MessageDialog::new().set_title(tr("没有导出")).set_description(e.to_string()).show(); }
                    }
                }
            }
            Do::Archive => {
                if !s.archived.remove(&id) {
                    s.archived.insert(id.clone());
                    s.pinned.retain(|x| *x != id);
                    if let Some(i) = self.chats.iter().position(|c| c.session.as_deref() == Some(&id)) {
                        let mut c = self.chats.remove(i);
                        c.release();
                    }
                }
            }
            Do::Delete => self.remove = Some((t.dir, id, t.title)),
        }
        if what == Do::Pin { self.keep_pinned(true) }
        self.sh.saved.save();
    }

    /// Asks before a conversation is deleted, because it can't be brought back.
    pub fn remove_view(&mut self, ui: &Ui) {
        let Some((dir, id, title)) = self.remove.clone() else { return };
        let l = look(ui);
        let mut yes = false;
        let r = egui::Modal::new("remove".into()).frame(egui::Frame::popup(ui.style()).inner_margin(22).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(tr("删除这个对话？")).font(bold(17.0)));
            ui.add(egui::Label::new(RichText::new(tf!("“{}”会从这台电脑上删除，找不回来。只想收起来的话，用“归档”。", title)).size(14.0).color(l.dim).line_height(Some(21.0))).wrap());
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                yes = button(ui, None, tr("删除"), true, None, 36.0).clicked();
                if yes || button(ui, None, tr("取消"), false, None, 36.0).clicked() { ui.close() }
            });
        });
        if yes { self.delete_talk(dir, &id) }
        if yes || r.should_close() { self.remove = None }
    }

    pub fn delete_talk(&mut self, dir: PathBuf, id: &str) {
        if let Some(i) = self.chats.iter().position(|c| c.session.as_deref() == Some(id)) {
            // Stopped at once: one that ends by itself writes a last line and brings the file back.
            if let Some(e) = self.chats.remove(i).engine.take() { e.stop() }
        }
        if let Err(e) = ledger::delete_one(&dir, id) {
            rfd::MessageDialog::new().set_title(tr("没有删掉")).set_description(tf!("可能正被别的程序使用：{}", e)).show();
        } else {
            let s = &mut self.sh.saved;
            s.titles.remove(id);
            s.personas.remove(id);
            s.archived.remove(id);
            s.unread.remove(id);
            s.pinned.retain(|x| x != id);
            s.save();
            if let Some(v) = self.past.get_mut(&dir) { v.retain(|p| p.id != id) }
        }
        self.load_past(dir);
    }
}
