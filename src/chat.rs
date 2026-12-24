//! One conversation: its Claude Code process, what it has said, and the box to answer in.
use crate::tf;
use crate::i18n::tr;
use crate::engine::{self, Ask, Engine, Event, Launch, Model, Slash, Tokens};
use crate::foot::{self, Foot, Undoing};
use crate::lines::{self, Via};
use crate::persona::{self, Persona};
use crate::settings::Page;
use crate::store::{self, Row, Said, Saved};
use crate::motion;
use crate::theme::*;
use crate::place;
use crate::thinking::Thought;
use crate::{bridge, markdown, models, FRAME, UNSEEN};
use egui::{pos2, vec2, Align2, FontId, Key, Modifiers, Rect, RichText, Sense, Stroke, Ui};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub enum Item {
    User(String, usize),
    Reply(String),
    Think(Thought),
    Tool { id: String, name: String, detail: String, body: String, out: String, ok: Option<bool>, open: bool },
    Note(String, bool),
    /// A turn is over.
    End(Foot),
}

pub struct Picture {
    pub name: String,
    pub kind: String,
    pub data: String,
}

impl Picture {
    const FILE: &str = "file";
    const FOLDER: &str = "folder";

    /// A file or folder by its place; `data` is the path.
    pub fn path(path: &str, folder: bool) -> Self {
        Self { name: store::file_name(path).into(), kind: if folder { Self::FOLDER } else { Self::FILE }.into(), data: path.into() }
    }

    /// Back from a saved message, which doesn't keep the name.
    pub fn saved((kind, data): (String, String)) -> Self {
        Self { name: if kind == "application/pdf" { "PDF" } else { tr("图片") }.into(), kind, data }
    }

    pub fn is_path(&self) -> bool {
        [Self::FILE, Self::FOLDER].contains(&self.kind.as_str())
    }
}

/// Height of a file's card.
const CARD: f32 = 28.0;

/// A file as a small card. Says whether its "×" was clicked, if it has one.
fn card_of(ui: &mut Ui, folder: bool, name: &str, path: &str, close: bool) -> bool {
    let l = look(ui);
    let g = cut(ui, name, FontId::proportional(13.0), l.ink, 240.0);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + if close { 57.0 } else { 39.0 }, CARD), Sense::hover());
    ui.painter().rect_filled(r, 8, l.soft);
    icon(ui.painter(), pos2(r.left() + 16.0, r.center().y), 14.0, if folder { Icon::Folder } else { Icon::File }, l.dim);
    ui.painter().galley(pos2(r.left() + 29.0, r.center().y - g.size().y / 2.0), g, l.ink);
    if !path.is_empty() { resp.on_hover_text(path); }
    let x = Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(22.0, 22.0));
    close && ui.scope_builder(egui::UiBuilder::new().max_rect(x), |ui| icon_button(ui, Icon::Close, 22.0, tr("移除")).clicked()).inner
}

/// The files of a sent message, in rows that end at the right edge like the message itself.
fn cards(ui: &mut Ui, files: &[&str]) {
    let font = FontId::proportional(13.0);
    let wide = |ui: &Ui, f: &&str| cut(ui, store::file_name(f), font.clone(), egui::Color32::WHITE, 240.0).size().x + 39.0 + 6.0;
    let mut rest = files;
    while !rest.is_empty() {
        let (mut n, mut w) = (0, 0.0);
        while let Some(f) = rest.get(n) {
            let more = wide(ui, f);
            if n > 0 && w + more > ui.available_width() { break }
            (n, w) = (n + 1, w + more);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_space((ui.available_width() - w + 6.0).max(0.0));
            for f in &rest[..n] { card_of(ui, false, store::file_name(f), f, false); }
        });
        ui.add_space(6.0);
        rest = &rest[n..];
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Connect {
    Line,
    Key,
    Account,
}

/// Settings and lists every conversation shares.
pub struct Shared {
    pub ctx: egui::Context,
    pub saved: Saved,
    pub key: Option<String>,
    /// Keys of the lines, by id.
    pub keys: BTreeMap<String, String>,
    /// A settings page asked for from inside a conversation.
    pub go: Option<Page>,
    /// The models of the line in use were asked for from a menu.
    pub manage: bool,
    /// Nothing answers yet: no account, API key or line.
    pub out: bool,
    /// How the user wants to change that.
    pub connect: Option<Connect>,
    /// A folder, computer or window asked for from the menus under the message box.
    pub want: Option<crate::spots::Want>,
    pub around: std::sync::Arc<std::sync::Mutex<crate::spots::Around>>,
    pub slash: Vec<Slash>,
    pub idle: Duration,
    /// The conversation on screen, 0 when none is.
    pub shown: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl Shared {
    /// The line in use, when it has a key.
    pub fn via(&self) -> Option<Via<'_>> {
        let line = self.saved.lines.iter().find(|l| l.id == self.saved.line)?;
        Some(Via { line, key: self.keys.get(&line.id)?, quick: self.saved.auto_line })
    }

    /// The model a line without Claude uses unless told otherwise.
    pub fn own_model(&self) -> Option<String> {
        self.via().filter(|v| v.line.foreign()).map(|v| v.line.main())
    }

    /// What a choice is called now. On a line without Claude, a Claude model means the line's own.
    pub fn model_name(&self, m: &str) -> String {
        match self.via().filter(|v| v.line.foreign() && (v.line.mapped() || v.line.usual(m))).map(|v| v.line.label(&v.line.pick(m))) {
            Some(own) => if own.is_empty() { tr("默认模型").into() } else { own },
            None => models::name(m, &self.models()),
        }
    }

    /// Claude's own versions that the user switched off on the line in use.
    pub fn hidden(&self) -> Vec<String> {
        self.via().map_or(vec![], |v| v.line.hidden())
    }

    pub fn efforts(&self, m: &str) -> Vec<String> {
        let from = self.models();
        match self.via().filter(|v| v.line.foreign()).map(|v| v.line.pick(m)) {
            Some(own) => from.iter().find(|x| x.value == own).or(from.first()).map_or(vec![], |x| x.efforts.clone()),
            None => models::efforts(m, &from),
        }
    }

    /// Models Claude Code reported, and what else the line in use offers.
    pub fn models(&self) -> Cow<'_, [Model]> {
        let mut v = Cow::Borrowed(self.saved.models.as_slice());
        if let Some(x) = self.via() {
            if x.line.foreign() {
                return x.line.extras().collect();
            }
            let more: Vec<_> = x.line.extras().filter(|m| !v.iter().any(|h| h.value == m.value)).collect();
            if !more.is_empty() { v.to_mut().extend(more) }
        }
        v
    }
}

/// A message the line in use gave no answer to.
pub struct Down {
    pub status: u16,
    pub line: String,
    error: String,
    /// What to send again. None when part of an answer came, so sending again could do things twice.
    again: Option<Sent>,
}

struct Sent {
    text: String,
    pictures: Vec<(String, String)>,
    /// It began the conversation.
    first: bool,
}

pub const MODES: [(&str, &str, &str); 5] = [
    ("default", "逐步确认", "改文件、运行命令前都先问你"),
    ("acceptEdits", "自动接受修改", "直接改文件，运行命令前问你"),
    ("plan", "先做计划", "只看不改，计划经你同意后再动手"),
    ("auto", "自动", "由 Claude Code 判断风险，有疑问才问你"),
    ("bypassPermissions", "跳过所有确认", "什么都不问，只在不怕弄坏的环境里用"),
];

pub struct Chat {
    pub no: u64,
    pub dir: PathBuf,
    /// Belongs to no project: a plain chat.
    pub talk: bool,
    pub session: Option<String>,
    pub title: String,
    pub items: Vec<Item>,
    tall: Vec<f32>,
    /// How many items were on the screen in which frame, and since when those after them are there.
    drawn: (usize, u64),
    born: Vec<(usize, f64)>,
    /// When the last one came.
    came: f64,
    /// Where the list began, until when something new pushes it up, and how far it still has to go.
    push: (f32, f64, f32),
    /// The turn that runs: the item with its message, and that message's place.
    pub turn: Option<(usize, Said)>,
    /// The newest message, and what the running turn has used.
    pub leaf: Option<String>,
    spent: Tokens,
    /// The next message goes on from here instead of from the end.
    pub cut: Option<String>,
    /// The conversation this one branches off from; it gets a file of its own with the next message.
    pub fork: Option<String>,
    /// The user wants a branch from this item.
    pub branch: Option<usize>,
    pub undoing: Option<Undoing>,
    /// Taking back asks first: the item, whether with files, and how many later messages go too.
    pub ask_back: Option<(usize, bool, usize)>,
    /// Where the list should scroll to.
    jump: Option<f32>,
    /// Messages that joined a turn while it ran, by their place in the list.
    pub added: Vec<(usize, Said)>,
    /// What the last message taken back put into the box: its text, and how many pictures.
    pub undone: (String, usize),
    /// The width and the amount of detail the heights in `tall` are for.
    wide: (f32, (u8, bool)),
    pub input: String,
    pub focus: bool,
    pub engine: Option<Engine>,
    run: u64,
    tx: Sender<(u64, Event)>,
    rx: Receiver<(u64, Event)>,
    pub busy: bool,
    since: Instant,
    open_text: bool,
    last_active: Instant,
    pub mode: String,
    pub model: String,
    pub effort: String,
    /// How Claude talks and works here; empty is Claude Code's default.
    pub persona: String,
    /// The list under the persona menu, read when it opens.
    personas: Vec<Persona>,
    /// Settings read at start have changed: start again once this turn is over.
    stale: bool,
    /// The line this conversation's process uses, the last message sent through it, and those that failed.
    line: String,
    /// The process asks for thinking in the older form.
    older: bool,
    sent: Option<Sent>,
    pub down: Option<Down>,
    pub tried: Vec<String>,
    pub asks: Vec<Ask>,
    picks: BTreeMap<String, Vec<String>>,
    other: BTreeMap<String, String>,
    pub pictures: Vec<Picture>,
    suggest: String,
    pub context: Option<Value>,
    pub usage: Option<Value>,
    /// The ring in the message box, whether its window is open, and whether that just happened.
    pub gauge: Option<Rect>,
    pub undo: Option<Rect>,
    pub gauge_open: bool,
    pub gauge_new: bool,
    pub mcp: Option<Value>,
    pub cost: f64,
    pub todos: Vec<(String, u8)>,
    background: i32,
    pub unread: bool,
    pub worktree: bool,
    pub more_dirs: Vec<PathBuf>,
    files: Option<Vec<String>>,
    /// Files of a folder on another computer, on their way.
    coming: Option<Receiver<Vec<String>>>,
    pick: usize,
    /// The marked row should be on screen: it moved, or other rows came.
    follow: bool,
    typed: String,
    /// The search in the folder menu.
    pub find: String,
    /// The message goes to a cloud session on claude.ai, for this repository if one was picked.
    pub cloud: bool,
    pub repo: Option<String>,
    pub sent_off: bool,
    closed_menu: String,
    ask_bypass: bool,
    /// A message waits in the box until something can answer it.
    ask_connect: bool,
    /// Something happened the user should notice when looking elsewhere.
    pub notice: bool,
    /// Files may have changed; the change list should be read again.
    pub touched: bool,
}

impl Chat {
    pub fn new(no: u64, dir: PathBuf, sh: &Shared) -> Self {
        let (tx, rx) = channel();
        let s = &sh.saved;
        let talk = dir == store::talk_dir();
        Self {
            no, dir, talk, session: None, title: String::new(), items: vec![], tall: vec![], drawn: (0, 0), born: vec![], came: 0.0, push: (0.0, 0.0, 0.0), wide: (0.0, (0, false)), turn: None, leaf: None, spent: Tokens::default(), cut: None, fork: None, branch: None, undoing: None, ask_back: None, jump: None, undone: Default::default(), added: vec![], input: String::new(), focus: true,
            engine: None, run: 0, tx, rx, busy: false, since: Instant::now(), open_text: false, last_active: Instant::now(),
            mode: if talk { "default".into() } else { s.mode.clone() }, model: s.model.clone(), effort: s.effort.clone(), persona: s.persona.clone(), personas: vec![], stale: false,
            line: String::new(), older: false, sent: None, down: None, tried: vec![], asks: vec![], picks: BTreeMap::new(), other: BTreeMap::new(),
            pictures: vec![], suggest: String::new(), context: None, usage: None, gauge: None, undo: None, gauge_open: false, gauge_new: false, mcp: None, cost: 0.0, todos: vec![], background: 0,
            unread: false, worktree: false, more_dirs: vec![], files: None, coming: None, pick: 0, follow: false, typed: String::new(), find: String::new(), cloud: false, repo: None, sent_off: false, closed_menu: String::new(), ask_bypass: false, ask_connect: false, notice: false, touched: true,
        }
    }

    pub fn resume(no: u64, dir: PathBuf, past: &store::Past, title: String, sh: &Shared) -> Self {
        let mut c = Self::new(no, dir, sh);
        for r in store::read_session(&c.dir, &past.id) {
            match r {
                Row::User(t, s) => {
                    c.items.push(Item::User(t, s.files));
                    c.turn = Some((c.items.len() - 1, s));
                }
                Row::Added(t, s) => {
                    c.added.push((c.items.len(), s.clone()));
                    c.items.push(Item::User(t, s.files));
                }
                Row::End(upto, used, at) => c.end_turn(upto, used, at),
                Row::Event(e) => c.apply(e),
            }
        }
        c.leaf = c.items.iter().rev().find_map(|i| match i { Item::End(f) => Some(f.upto.clone()), _ => None });
        c.title = title;
        c.session = Some(past.id.clone());
        c.persona = sh.saved.personas.get(&past.id).cloned().unwrap_or_default();
        c.notice = false;
        c
    }

    /// Model, effort and permission as the settings say now.
    pub fn take_defaults(&mut self, sh: &Shared) {
        self.release();
        self.model = sh.saved.model.clone();
        self.effort = sh.saved.effort.clone();
        self.persona = sh.saved.persona.clone();
        if !self.talk {
            self.mode = sh.saved.mode.clone();
        }
    }

    /// Starts Claude Code again before the next message, without cutting off a running turn.
    pub fn renew(&mut self) {
        if self.busy { self.stale = true } else { self.release() }
    }

    pub fn set_persona(&mut self, sh: &mut Shared, v: &str) {
        if self.persona == v {
            return;
        }
        self.persona = v.into();
        self.keep_persona(sh);
        self.renew();
        if !self.items.is_empty() {
            self.note(tf!("人格换成了“{}”，从下一条消息起生效。", persona::name(v)), false);
        }
    }

    /// Remembers it for when this conversation is opened again.
    fn keep_persona(&self, sh: &mut Shared) {
        let Some(id) = &self.session else { return };
        if sh.saved.personas.get(id).map_or("", |v| v) == self.persona {
            return;
        }
        if self.persona.is_empty() { sh.saved.personas.remove(id); } else { sh.saved.personas.insert(id.clone(), self.persona.clone()); }
        sh.saved.save();
    }

    /// Goes on over another line: says so, and sends the message again if nothing had come back.
    pub fn go_on(&mut self, sh: &Shared, d: Down, why: String) {
        self.release();
        let Some(s) = d.again else { return self.note(tf!("{}。上面的回答不完整，发送“继续”可以接着来。", why), true) };
        if s.first {
            self.session = None;
        }
        self.input_kept(|c| {
            c.pictures = s.pictures.into_iter().map(Picture::saved).collect();
            c.put_back(&s.text);
            c.post(sh);
        });
        self.note(tf!("{}，重新发送了。", why), false);
    }

    /// Puts the message and its error on screen after all.
    pub fn give_up(&mut self, d: Down, why: String) {
        if let Some(s) = d.again {
            self.items.push(Item::User(s.text, s.pictures.len()));
            self.items.push(Item::Reply(d.error));
        }
        self.note(why, true);
        self.notice = true;
    }

    /// A sent message back into the box, its files as cards again.
    pub fn put_back(&mut self, t: &str) {
        let (text, files) = store::split_files(t);
        self.input = text.into();
        self.pictures.extend(files.iter().map(|f| Picture::path(f, Path::new(f).is_dir())));
    }

    /// Runs `f` and gives back what the user has typed since.
    fn input_kept(&mut self, f: impl FnOnce(&mut Self)) {
        let mine = (std::mem::take(&mut self.input), std::mem::take(&mut self.pictures));
        f(self);
        (self.input, self.pictures) = mine;
    }

    /// A line in the conversation from Rusel itself, not from Claude.
    pub fn tell(&mut self, t: impl Into<String>, bad: bool) {
        self.note(t, bad);
    }

    fn note(&mut self, t: impl Into<String>, bad: bool) {
        self.items.push(Item::Note(t.into(), bad));
    }

    /// Nothing runs, waits or would be lost if the program ended now.
    pub fn at_rest(&self) -> bool {
        !self.busy && self.asks.is_empty() && self.background == 0 && self.pictures.is_empty()
    }

    /// Closes the background process. The conversation stays and resumes on the next message.
    pub fn release(&mut self) {
        self.run += 1;
        self.stale = false;
        if let Some(e) = self.engine.take() {
            if self.busy { e.stop() } else { e.close() }
        }
        self.busy = false;
        self.open_text = false;
        self.background = 0;
        self.asks.clear();
    }

    fn ensure(&mut self, sh: &Shared) -> bool {
        if self.engine.is_some() {
            return true;
        }
        // Another computer may have an account of its own.
        let away = place::is_far(&self.dir);
        if sh.out && !away {
            return false;
        }
        self.run += 1;
        if let Some(e) = persona::ready(&self.persona).err().filter(|_| !away) {
            self.note(tf!("人格没有准备好，这次用默认的：{}", e), true);
        }
        (self.line, self.older) = sh.via().map_or_else(Default::default, |v| (v.line.id.clone(), v.line.older));
        let (ctx, shown, no) = (sh.ctx.clone(), sh.shown.clone(), self.no);
        let id = if away || sh.key.is_some() || !self.line.is_empty() { "" } else { sh.account_for(&self.dir) };
        let home = match (!id.is_empty()).then(|| crate::accounts::prepare(id)).transpose() {
            Ok(h) => h,
            Err(e) => {
                self.note(tf!("Claude Code 没有启动：{}", e), true);
                return false;
            }
        };
        let effort = if sh.efforts(&self.model).contains(&self.effort) { self.effort.as_str() } else { "" };
        let o = Launch {
            dir: self.dir.clone(), mode: &self.mode, model: &self.model, effort,
            resume: self.fork.as_deref().or(self.session.as_deref()), cut: self.cut.as_deref(), fork: self.fork.is_some(),
            worktree: self.worktree, more_dirs: &self.more_dirs, key: sh.key.as_deref(), via: sh.via(), tools: if sh.saved.desktop_tools && !away { crate::desktop::tools().map(|t| t.0) } else { None }, persona: if away { "" } else { &self.persona }, talk: self.talk, home,
        };
        match Engine::start(&o, self.tx.clone(), self.run, move || {
            ctx.request_repaint_after(if shown.load(std::sync::atomic::Ordering::Relaxed) == no { FRAME } else { UNSEEN });
        }) {
            Ok(e) => {
                self.engine = Some(e);
                self.last_active = Instant::now();
                true
            }
            Err(e) => {
                self.note(tf!("Claude Code 没有启动：{}", e), true);
                false
            }
        }
    }

    pub fn request(&mut self, sh: &Shared, kind: &str, args: Value) {
        if self.ensure(sh) {
            let _ = self.engine.as_mut().unwrap().request(kind, args);
        }
    }

    /// Sends the box. While Claude works, the message joins the running turn.
    pub fn send(&mut self, sh: &Shared) {
        self.tried.clear();
        self.post(sh);
    }

    fn post(&mut self, sh: &Shared) {
        let text = self.input.trim().to_string();
        if text.is_empty() && self.pictures.is_empty() {
            return;
        }
        if let Some(p) = self.pictures.iter().find(|p| p.is_path() && !Path::new(&p.data).exists()) {
            let name = p.name.clone();
            return self.note(tf!("没有发出去：找不到“{}”，它可能被移走或删掉了。移除它再发送。", name), true);
        }
        self.ask_connect = sh.out && !place::is_far(&self.dir);
        if !self.ensure(sh) {
            return;
        }
        let id = foot::new_id();
        let files: Vec<_> = self.pictures.iter().filter(|p| p.is_path()).map(|p| p.data.as_str()).collect();
        let text = store::with_files(&text, &files);
        let pics: Vec<_> = self.pictures.iter().filter(|p| !p.is_path()).map(|p| (p.kind.clone(), p.data.clone())).collect();
        if let Err(e) = self.engine.as_mut().unwrap().send(&id, &text, &pics) {
            self.release();
            return self.note(tf!("没有发出去：{}。内容还在输入框里，可以重发。", e), true);
        }
        self.sent = (!self.line.is_empty() && !self.busy).then(|| Sent { text: text.clone(), pictures: pics.clone(), first: self.session.is_none() && self.fork.is_none() });
        if self.items.is_empty() {
            self.title = store_title(&text);
        }
        // While Claude works, the message joins the turn that runs.
        if !self.busy {
            self.turn = Some((self.items.len(), Said { id, before: self.cut.clone().or(self.leaf.clone()), files: pics.len() }));
            self.spent = Tokens::default();
        } else {
            self.added.push((self.items.len(), Said { id, before: None, files: pics.len() }));
        }
        self.items.push(Item::User(text, pics.len()));
        self.input.clear();
        self.pictures.clear();
        self.suggest.clear();
        if !self.busy {
            self.since = Instant::now();
        }
        self.busy = true;
        self.open_text = false;
        self.last_active = Instant::now();
    }

    pub fn asking(&self, a: &Ask) -> String {
        asking(a, &self.dir)
    }

    pub fn interrupt(&mut self) {
        for a in std::mem::take(&mut self.asks) {
            self.reply(&a.id, json!({"behavior": "deny", "message": "The user stopped this turn.", "interrupt": true}));
        }
        if let Some(e) = &mut self.engine {
            if e.request("interrupt", json!({})).is_err() {
                self.release();
            }
        }
    }

    pub fn reply(&mut self, id: &str, v: Value) {
        if let Some(e) = &mut self.engine {
            let _ = e.answer(id, v);
        }
        self.last_active = Instant::now();
    }

    pub fn set_mode(&mut self, sh: &mut Shared, m: &str) {
        if self.mode == m {
            return;
        }
        let bypass = [m, &self.mode].contains(&"bypassPermissions");
        self.mode = m.into();
        if bypass {
            if self.busy { return self.note(tr("“跳过所有确认”在下一次启动时生效。"), false) }
            self.release(); // only allowed when chosen at start
        } else {
            sh.saved.mode = m.into();
            sh.saved.save();
            if let Some(e) = &mut self.engine {
                let _ = e.request("set_permission_mode", json!({"mode": m}));
            }
        }
    }

    pub fn set_model(&mut self, sh: &mut Shared, m: &str) {
        self.model = m.into();
        sh.saved.model = m.into();
        sh.saved.save();
        if sh.own_model().is_some() {
            self.renew(); // how much the model can read is set at the start
        } else if let Some(e) = &mut self.engine {
            let _ = e.request("set_model", json!({"model": if m.is_empty() { "default" } else { m }}));
        }
        // An effort the new model does not have would be refused.
        if !self.effort.is_empty() && !sh.efforts(m).contains(&self.effort) {
            self.set_effort(sh, "");
        }
    }

    fn set_effort(&mut self, sh: &mut Shared, v: &str) {
        self.effort = v.into();
        sh.saved.effort = v.into();
        sh.saved.save();
        if let Some(e) = &mut self.engine {
            let _ = e.request("apply_flag_settings", json!({"settings": {"effortLevel": if v.is_empty() { Value::Null } else { v.into() }}}));
        }
    }

    pub fn poll(&mut self, sh: &mut Shared) {
        while let Ok((run, ev)) = self.rx.try_recv() {
            if run != self.run {
                continue; // from a process that was already closed
            }
            self.last_active = Instant::now();
            match ev {
                Event::Ready { slash, models, .. } => {
                    sh.slash = slash;
                    if !models.is_empty() && sh.own_model().is_none() && sh.saved.models != models {
                        sh.saved.models = models;
                        sh.saved.save();
                    }
                }
                Event::Session(ref id) => {
                    if !place::is_far(&self.dir) {
                        let l = sh.saved.lines.iter().find(|l| l.id == self.line);
                        crate::ledger::asked(id, l.map_or("", |l| &l.name), &l.map_or_else(String::new, |l| l.wants(&self.model)));
                    }
                    if self.fork.is_some() {
                        sh.saved.titles.insert(id.clone(), self.title.clone());
                        sh.saved.save();
                    }
                    self.apply(ev);
                    self.keep_persona(sh);
                }
                Event::TurnDone { error: Some(e), down: Some(status @ (400 | 422)), cost } if !self.line.is_empty() && !self.older && bridge::wants_older_thinking(&e) => {
                    if let Some(l) = sh.saved.lines.iter_mut().find(|l| l.id == self.line) { l.older = true }
                    sh.saved.save();
                    let d = self.unanswered(status, e, cost);
                    self.go_on(sh, d, tr("这条线路不认识新的思考参数，已经换成旧的写法").into());
                }
                Event::TurnDone { error: Some(e), down: Some(status), cost } if sh.saved.auto_line && !self.line.is_empty() && lines::worth_switching(status) => {
                    let d = self.unanswered(status, e, cost);
                    self.tried.push(self.line.clone());
                    self.down = Some(d);
                }
                Event::TurnDone { .. } => {
                    self.sent = None;
                    self.apply(ev);
                    self.request(sh, "get_context_usage", json!({}));
                }
                Event::Reply(kind, v) if kind == "rewind_files" => self.files_back(sh, Ok(v)),
                Event::Failed(kind, e) if kind == "rewind_files" => self.files_back(sh, Err(e)),
                Event::Failed(kind, e) if kind == "set_permission_mode" => {
                    self.note(tf!("没有切换权限：{}", e), true);
                    self.mode = "default".into();
                }
                Event::Failed(kind, e) if kind == "set_model" => self.note(tf!("没有切换模型：{}", e), true),
                ev => self.apply(ev),
            }
        }
        if self.stale && !self.busy {
            self.release();
        }
        if self.engine.is_some() && !self.busy && self.asks.is_empty() && self.background == 0 {
            let idle = self.last_active.elapsed();
            if idle >= sh.idle {
                self.release();
            } else {
                sh.ctx.request_repaint_after(sh.idle - idle);
            }
        }
        if self.busy {
            sh.ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// Nothing is lost when this conversation is dropped: all of it is in its file, and nobody has to look at it.
    pub fn at_disk(&self) -> bool {
        self.engine.is_none() && !self.busy && self.session.is_some() && !self.unread && self.input.is_empty() && self.pictures.is_empty() && self.asks.is_empty() && self.down.is_none() && self.fork.is_none() && self.cut.is_none()
    }

    /// Ends a turn the line refused. A message without any answer is taken off the screen, to be sent again.
    fn unanswered(&mut self, status: u16, e: String, cost: f64) -> Down {
        let bare = matches!(self.items.as_slice(), [.., Item::User(..), Item::Reply(t)] | [.., Item::User(..), Item::Note(..), Item::Reply(t)] if *t == e);
        let again = self.sent.take().filter(|_| bare);
        if again.is_some() {
            let at = self.items.iter().rposition(|i| matches!(i, Item::User(..))).unwrap();
            self.cut_at(at);
            self.turn = None;
            self.busy = false;
            self.open_text = false;
        } else {
            self.apply(Event::TurnDone { error: Some(e.clone()), cost, down: None });
        }
        Down { status, line: self.line.clone(), error: e, again }
    }

    fn apply(&mut self, ev: Event) {
        match ev {
            Event::Session(id) => self.session = Some(id),
            Event::Mode(m) if !m.is_empty() => self.mode = m,
            Event::Text(t) => {
                match self.items.last_mut() {
                    Some(Item::Reply(s)) if self.open_text => s.push_str(&t),
                    _ => self.items.push(Item::Reply(t)),
                }
                self.open_text = true;
            }
            Event::TextDone(t) => {
                match self.items.last_mut() {
                    Some(Item::Reply(s)) if self.open_text => *s = t,
                    _ => self.items.push(Item::Reply(t)),
                }
                self.open_text = false;
            }
            Event::Think(t) => match self.items.last_mut() {
                Some(Item::Think(s)) => s.text.push_str(&t),
                // Only a pause between two thoughts, or a service that says it thought but not what.
                _ if t.trim().is_empty() => {}
                _ => self.items.push(Item::Think(Thought::new(t))),
            },
            Event::Tool { id, name, detail, body } => {
                self.open_text = false;
                self.items.push(Item::Tool { id, name, detail, body, out: String::new(), ok: None, open: false });
            }
            Event::ToolDone { id, failed, out: text } => {
                for i in self.items.iter_mut().rev() {
                    if let Item::Tool { id: x, ok, out, name, .. } = i {
                        if *x == id {
                            *ok = Some(!failed);
                            *out = text;
                            self.touched |= ["Edit", "Write", "MultiEdit", "NotebookEdit", "Bash", "PowerShell"].contains(&name.as_str());
                            break;
                        }
                    }
                }
            }
            Event::Ask(a) => {
                self.notice = true;
                self.asks.push(a);
            }
            Event::AskGone(id) => self.asks.retain(|a| a.id != id),
            Event::Todos(t) => self.todos = t,
            Event::Suggest(t) => self.suggest = t,
            Event::Leaf(id) => {
                self.leaf = Some(id);
                (self.cut, self.fork) = (None, None);
            }
            Event::Spent(t) => self.spent = t,
            Event::Background(n) => self.background = (self.background + n).max(0),
            Event::Reply(kind, v) => match kind.as_str() {
                "get_context_usage" => self.context = Some(json!({"used": v["totalTokens"], "max": v["maxTokens"], "categories": v["categories"]})),
                "get_usage" => self.usage = Some(v),
                "mcp_status" => self.mcp = Some(v),
                _ => {}
            },
            Event::TurnDone { error, cost, .. } => {
                self.busy = false;
                self.open_text = false;
                self.unread = true;
                self.notice = true;
                self.cost = cost;
                if let Some(e) = error {
                    let shown = matches!(self.items.last(), Some(Item::Reply(t)) if *t == e);
                    self.note(if shown { tr("这一轮没有正常结束。").into() } else { e }, true);
                }
                let used = std::mem::take(&mut self.spent);
                self.end_turn(self.leaf.clone().unwrap_or_default(), used, foot::now());
            }
            Event::Exited(err) => {
                let was_busy = self.busy;
                self.engine = None;
                self.busy = false;
                self.open_text = false;
                self.asks.clear();
                if was_busy || !err.is_empty() {
                    self.note(if err.is_empty() { tr("Claude Code 意外退出了，重新发送即可继续。").into() } else { err }, true);
                }
                if was_busy { self.end_turn(self.leaf.clone().unwrap_or_default(), Tokens::default(), foot::now()) }
            }
            _ => {}
        }
    }

    /// Pictures and PDFs go along as they are; of anything else Claude Code gets the path and reads it on this computer.
    pub fn attach(&mut self, p: &Path) {
        let kind = match p.extension().and_then(|e| e.to_str()).filter(|_| !p.is_dir()).unwrap_or("").to_lowercase().as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "pdf" => "application/pdf",
            _ if place::is_far(&self.dir) => return self.note(tr("这个项目在另一台电脑上，那里读不到这个文件。图片和 PDF 可以直接发。"), true),
            _ => {
                let path = p.to_string_lossy().replace('\\', "/");
                if !self.pictures.iter().any(|x| x.is_path() && x.data == path) { self.pictures.push(Picture::path(&path, p.is_dir())) }
                self.focus = true;
                return;
            }
        };
        self.focus = true;
        match std::fs::read(p) {
            Ok(b) if b.len() > 20 << 20 => self.note(tr("文件超过 20 MB，没有添加。"), true),
            Ok(b) => {
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                self.pictures.push(Picture { name, kind: kind.into(), data: store::base64(&b) });
            }
            Err(e) => self.note(tf!("没有读到文件：{}", e), true),
        }
    }

    pub fn paste_picture(&mut self) {
        let Ok(mut board) = arboard::Clipboard::new() else { return };
        // Copied in the file manager.
        if let Some(files) = board.get().file_list().ok().filter(|f| !f.is_empty()) {
            return files.iter().for_each(|p| self.attach(p));
        }
        let Ok(img) = board.get_image() else { return };
        let mut out = vec![];
        let mut e = png::Encoder::new(&mut out, img.width as u32, img.height as u32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let ok = e.write_header().and_then(|mut w| w.write_image_data(&img.bytes)).is_ok();
        if ok {
            self.pictures.push(Picture { name: tr("剪贴板图片").into(), kind: "image/png".into(), data: store::base64(&out) });
        }
    }

    // ---- drawing ----

    pub fn view(&mut self, ui: &mut Ui, sh: &mut Shared) {
        let l = look(ui);
        let full = ui.max_rect();
        // Room for the marks at the right edge.
        let width = (full.width() - 72.0).min(780.0);
        let left = full.center().x - width / 2.0;
        let column = |top: f32, bottom: f32| Rect::from_min_max(pos2(left, top), pos2(left + width, bottom));

        // The lower part is laid out from last frame's height, so it can grow upwards.
        let id = ui.id().with(("low", self.no));
        let low = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(120.0).min(full.height() - 60.0);
        let top = full.bottom() - low - 14.0;
        let v = motion::page(ui.ctx(), "conversation", self.no);
        if self.items.is_empty() {
            fade_in(ui, v, vec2(0.0, 8.0), |ui| self.greeting(ui, column(full.top(), top)));
        } else {
            let r = Rect::from_min_max(full.min, pos2(full.right(), top - 8.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(r).id_salt(("list", self.no)), |ui| {
                if let Some((i, a)) = motion::lowered(ui, |ui| (fade_in(ui, v, vec2(0.0, 8.0), |ui| self.list(ui, left, width, (sh.saved.thinking(), sh.saved.steps))), self.push.2)) { self.foot_act(sh, i, a) }
            });
        }
        self.back_view(ui, sh);
        let r = ui.scope_builder(egui::UiBuilder::new().max_rect(column(top, full.bottom() - 14.0)).id_salt(("low", self.no)), |ui| {
            if self.ask_connect && sh.out {
                self.connect_card(ui, sh);
            } else if self.ask_bypass {
                self.bypass_card(ui, sh);
            } else if let Some(a) = self.asks.first().cloned() {
                self.ask_card(ui, &a, sh, full.height() * 0.5);
            }
            self.composer(ui, sh, &l);
            if self.fresh() { self.spots(ui, sh) }
        });
        let h = r.response.rect.height();
        if (h - low).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, h));
            ui.ctx().request_repaint();
        }
    }

    fn greeting(&self, ui: &mut Ui, r: Rect) {
        let l = look(ui);
        let c = pos2(r.center().x, r.top() + r.height() * 0.46);
        let free = self.dir == store::free_dir();
        mark(ui, c - vec2(0.0, 58.0), 44.0);
        ui.painter().text(c, Align2::CENTER_CENTER, if self.talk { tr("今天想聊什么？") } else if free { tr("今天想做什么？") } else { tr("今天想改什么？") }, bold(26.0), l.ink);
        if self.talk {
            ui.painter().text(c + vec2(0.0, 34.0), Align2::CENTER_CENTER, tr("记录存在这台电脑上，和 claude.ai 不互通"), FontId::proportional(14.0), l.dim);
            return;
        }
        let name = if free { tf!("做出来的文件放在 {}", self.dir.display()) } else { place::title(&self.dir) };
        let g = cut(ui, &name, FontId::proportional(14.0), l.dim, r.width() - 60.0);
        let at = c + vec2(-g.size().x / 2.0, 26.0);
        icon(ui.painter(), at + vec2(-12.0, g.size().y / 2.0), 14.0, Icon::Folder, l.dim);
        ui.painter().galley(at, g, l.dim);
    }

    /// Notes which items came while someone was looking. A conversation that was opened or loaded is simply there.
    fn newcomers(&mut self, ctx: &egui::Context) {
        let (now, frame, n) = (motion::now(ctx), ctx.cumulative_frame_nr(), self.items.len());
        let (had, seen) = std::mem::replace(&mut self.drawn, (n, frame));
        self.born.retain(|b| b.0 < n && motion::since(ctx, b.1) < 1.0);
        if n <= had { return }
        // One after another they would keep the whole list moving: only what comes after a pause does.
        let calm = now - std::mem::replace(&mut self.came, now) > 0.8 || self.items[had..].iter().any(|i| matches!(i, Item::User(..)));
        if seen + 1 >= frame && n <= had + 4 && calm {
            self.born.extend((had..n).map(|i| (i, now)));
            self.push.1 = now + 0.2;
        }
    }

    fn list(&mut self, ui: &mut Ui, left: f32, width: f32, much: (u8, bool)) -> Option<(usize, foot::Act)> {
        let l = look(ui);
        if self.wide != (width, much) {
            self.wide = (width, much);
            self.tall.clear();
        }
        let mut act = None;
        let mut tops = vec![];
        self.newcomers(ui.ctx());
        let mut area = egui::ScrollArea::vertical().auto_shrink(false).stick_to_bottom(self.jump.is_none()).id_salt(self.no);
        if let Some(y) = self.jump.take() { area = area.vertical_scroll_offset(y) }
        let out = area.show(ui, |ui| {
            let start = ui.cursor().top();
            // Something new pushes the others up instead of making them jump.
            let went = if motion::now(ui.ctx()) < self.push.1 { (self.push.0 - start).clamp(0.0, 300.0) } else { 0.0 };
            self.push = (start, self.push.1, motion::settle(ui.ctx(), self.push.2 + went));
            let r = Rect::from_min_size(pos2(left, ui.cursor().top()), vec2(width, f32::INFINITY));
            ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(12.0);
                let view = ui.clip_rect().expand(300.0);
                let count = self.items.len();
                let mut after_tool = false;
                let last = self.items.iter().rposition(|i| matches!(i, Item::End(_)));
                let mut turn_top = start;
                let mut fresh = true;
                for (i, item) in self.items.iter_mut().enumerate() {
                    let top = ui.cursor().top();
                    let is_tool = matches!(item, Item::Tool { .. });
                    let user = matches!(item, Item::User(..));
                    if user { tops.push((i, top - start)) }
                    if user || std::mem::take(&mut fresh) { turn_top = top }
                    if matches!(item, Item::End(_)) { fresh = true }
                    if let Some(h) = self.tall.get(i).filter(|_| i + 1 < count) {
                        if top + h < view.top() || top > view.bottom() {
                            ui.add_space(*h);
                            after_tool = is_tool;
                            continue;
                        }
                    }
                    let new = self.born.iter().find(|b| b.0 == i).map_or(1.0, |b| motion::since(ui.ctx(), b.1));
                    if let Item::End(f) = item {
                        ui.add_space(4.0);
                        let part = Rect::from_min_max(pos2(left - 14.0, turn_top), pos2(left + width + 14.0, ui.cursor().top() + foot::HEIGHT));
                        let lit = motion::glow(ui.ctx(), ui.id().with(("foot", i)), ui.rect_contains_pointer(part));
                        let lit = if Some(i) == last { new } else { lit };
                        let busy = self.busy;
                        if let Some(a) = ui.push_id(i, |ui| fade_in(ui, lit, vec2(0.0, 0.0), |ui| foot::show(ui, f, lit > 0.0, busy))).inner { act = Some((i, a)) }
                    } else {
                        if i > 0 && !(is_tool && after_tool) && !matches!(item, Item::Think(t) if t.unseen(much.0)) {
                            ui.add_space(14.0);
                        }
                        ui.push_id(i, |ui| fade_in(ui, new, vec2(0.0, 8.0), |ui| draw(ui, item, much, &self.dir)));
                    }
                    after_tool = is_tool;
                    let h = ui.cursor().top() - top;
                    match self.tall.get_mut(i) {
                        Some(x) => *x = h,
                        None => self.tall.push(h),
                    }
                }
                if self.busy {
                    ui.add_space(14.0);
                    let s = self.since.elapsed().as_secs();
                    let t = if self.asks.is_empty() { if matches!(self.items.last(), Some(Item::Think(_))) { tr("正在思考") } else if self.talk { tr("正在回答") } else { tr("正在工作") } } else { tr("等你确认") };
                    // Breathes, but only while someone may be looking.
                    let soft = motion::on(ui.ctx()) && ui.input(|i| i.focused);
                    if soft { ui.ctx().request_repaint_after(Duration::from_millis(100)) }
                    let a = if soft { 0.7 + 0.3 * (ui.input(|i| i.time) * std::f64::consts::PI).cos() as f32 } else { [0.35, 0.7, 1.0][(s % 3) as usize] };
                    let v = motion::arrive(ui.ctx(), ui.id().with("busy"));
                    fade_in(ui, v, vec2(0.0, 8.0), |ui| ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, l.accent.gamma_multiply(a));
                        ui.label(small(format!("{t}  {}:{:02}", s / 60, s % 60), l.dim));
                    }));
                }
                ui.add_space(18.0);
            });
        });
        if let Some(y) = foot::rail(ui, out.inner_rect, &tops, out.state.offset.y, out.content_size.y, &self.items) {
            self.jump = Some(y);
            ui.ctx().request_repaint();
        }
        act
    }

    /// Drops this item and all after it.
    pub fn cut_at(&mut self, i: usize) {
        self.items.truncate(i);
        self.tall.truncate(i);
        self.added.retain(|a| a.0 < i);
        self.todos.clear();
        self.suggest.clear();
        self.turn = None;
        self.leaf = self.items.iter().rev().find_map(|i| match i { Item::End(f) => Some(f.upto.clone()), _ => None });
        self.focus = true;
    }

    /// `what` it is about: another one arrives anew.
    fn card(ui: &mut Ui, what: &str, add: impl FnOnce(&mut Ui)) {
        let l = look(ui);
        let v = motion::card(ui.ctx(), ui.id().with("card"), what);
        fade_in(ui, v, vec2(0.0, 8.0), |ui| egui::Frame::new().fill(l.menu).stroke(Stroke::new(1.0_f32, l.accent.gamma_multiply(0.6))).corner_radius(14).inner_margin(14).show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        }));
        ui.add_space(4.0);
    }

    fn connect_card(&mut self, ui: &mut Ui, sh: &mut Shared) {
        let l = look(ui);
        Self::card(ui, "connect", |ui| {
            ui.label(RichText::new(tr("先选由谁来回答")).font(bold(15.0)));
            ui.label(RichText::new(tr("你写的内容还在输入框里，连接以后再发送就行。免费的 Claude 账号用不了 Claude Code，可以接第三方 API，或用 Anthropic 的 API Key。")).color(l.dim));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for (t, main, to) in [(tr("接第三方 API"), true, Connect::Line), (tr("使用 API Key"), false, Connect::Key), (tr("登录付费账号"), false, Connect::Account)] {
                    if button(ui, None, t, main, None, 34.0).clicked() {
                        sh.connect = Some(to);
                    }
                }
                if button(ui, None, tr("取消"), false, None, 34.0).clicked() {
                    self.ask_connect = false;
                }
            });
        });
    }

    fn bypass_card(&mut self, ui: &mut Ui, sh: &mut Shared) {
        let l = look(ui);
        Self::card(ui, "bypass", |ui| {
            ui.label(RichText::new(tr("跳过所有确认？")).font(bold(15.0)));
            ui.label(RichText::new(tr("Claude 会直接运行任何命令、修改和删除任何文件，不再问你。只在可以随时重来的环境里使用。")).color(l.dim));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if button(ui, None, tr("仍要跳过"), false, None, 34.0).clicked() {
                    self.ask_bypass = false;
                    self.set_mode(sh, "bypassPermissions");
                }
                if button(ui, None, tr("取消"), true, None, 34.0).clicked() {
                    self.ask_bypass = false;
                }
            });
        });
    }

    fn ask_card(&mut self, ui: &mut Ui, a: &Ask, sh: &mut Shared, max: f32) {
        let l = look(ui);
        let mut done: Option<Value> = None;
        let allow = |input: &Value, rules: Value| json!({"behavior": "allow", "updatedInput": input, "updatedPermissions": rules});
        Self::card(ui, &a.id, |ui| match a.tool.as_str() {
            "AskUserQuestion" => {
                let all = a.input["questions"].as_array().cloned().unwrap_or_default();
                egui::ScrollArea::vertical().max_height(max).show(ui, |ui| {
                    for q in &all {
                        let text = q["question"].as_str().unwrap_or("").to_string();
                        let many = q["multiSelect"] == true;
                        ui.label(RichText::new(&text).font(bold(15.0)));
                        let got = self.picks.entry(text.clone()).or_default();
                        for o in q["options"].as_array().into_iter().flatten() {
                            let label = o["label"].as_str().unwrap_or("").to_string();
                            let on = got.contains(&label);
                            if choice(ui, on, &label, o["description"].as_str().unwrap_or("")) {
                                if many && on { got.retain(|x| *x != label) } else if many { got.push(label) } else { *got = vec![label] }
                            }
                        }
                        let other = self.other.entry(text).or_default();
                        ui.add(egui::TextEdit::singleline(other).hint_text(RichText::new(tr("其他，直接写")).color(l.dim)).desired_width(f32::INFINITY).margin(vec2(10.0, 7.0)));
                        ui.add_space(8.0);
                    }
                });
                let answer = |c: &Self, q: &Value| {
                    let k = q["question"].as_str().unwrap_or("");
                    let mut v = c.picks.get(k).cloned().unwrap_or_default();
                    v.extend(c.other.get(k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
                    v.join(", ")
                };
                let ready = all.iter().all(|q| !answer(self, q).is_empty());
                ui.horizontal(|ui| {
                    if ui.add_enabled_ui(ready, |ui| button(ui, None, tr("回答"), true, None, 34.0)).inner.clicked() {
                        let mut input = a.input.clone();
                        input["answers"] = all.iter().map(|q| (q["question"].as_str().unwrap_or("").to_string(), Value::from(answer(self, q)))).collect::<serde_json::Map<_, _>>().into();
                        done = Some(allow(&input, json!([])));
                    }
                    if button(ui, None, tr("不回答"), false, None, 34.0).clicked() {
                        done = Some(json!({"behavior": "deny", "message": "The user chose not to answer."}));
                    }
                });
            }
            "ExitPlanMode" => {
                ui.label(RichText::new(tr("计划好了，要开始吗？")).font(bold(15.0)));
                egui::ScrollArea::vertical().max_height(max).show(ui, |ui| markdown::show(ui, a.input["plan"].as_str().unwrap_or(tr("计划写在上面的对话里。"))));
                ui.add_space(4.0);
                let mode = |m: &str| json!([{"type": "setMode", "mode": m, "destination": "session"}]);
                ui.horizontal_wrapped(|ui| {
                    if button(ui, None, tr("开始，自动接受修改"), true, None, 34.0).clicked() {
                        done = Some(allow(&a.input, mode("acceptEdits")));
                    }
                    if button(ui, None, tr("开始，逐步确认"), false, None, 34.0).clicked() {
                        done = Some(allow(&a.input, mode("default")));
                    }
                    if button(ui, None, tr("继续改计划"), false, None, 34.0).clicked() {
                        done = Some(json!({"behavior": "deny", "message": "The user wants to keep planning. Ask what to change."}));
                    }
                });
            }
            _ => {
                let t = asking(a, &self.dir);
                ui.label(RichText::new(t).font(bold(15.0)));
                if let (Some(d), true) = (a.input["description"].as_str(), a.input["command"].is_string()) {
                    ui.label(small(d, l.dim));
                }
                let body = engine::tool_body(&a.input);
                if !body.is_empty() {
                    code_box(ui, &a.id, (max - 120.0).clamp(80.0, 320.0), |ui| diff_text(ui, &body));
                }
                if self.asks.len() > 1 {
                    ui.label(small(tf!("后面还有 {} 个等你确认", self.asks.len() - 1), l.dim));
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if button(ui, None, tr("允许一次"), true, None, 34.0).clicked() {
                        done = Some(allow(&a.input, json!([])));
                    }
                    if let Some(t) = rule_text(&a.rules) {
                        if button(ui, None, &t, false, None, 34.0).clicked() {
                            done = Some(allow(&a.input, a.rules.clone()));
                        }
                    }
                    if button(ui, None, tr("拒绝"), false, None, 34.0).clicked() {
                        done = Some(json!({"behavior": "deny", "message": "The user declined this action."}));
                    }
                });
            }
        });
        if let Some(v) = done {
            self.reply(&a.id, v);
            self.asks.retain(|x| x.id != a.id);
            self.focus = true; // the click took the keyboard away from the message box
            self.picks.clear();
            self.other.clear();
            sh.ctx.request_repaint();
        }
    }

    /// What the / or @ menu offers for the word being typed at the end of the box.
    /// Each has its name, what it is, and whether it is a skill or plugin.
    fn offers(&mut self, sh: &Shared) -> (char, String, Vec<(String, String, bool)>) {
        let none = (' ', String::new(), vec![]);
        if self.closed_menu == self.input && !self.input.is_empty() {
            return none;
        }
        if let Some(q) = self.input.strip_prefix('/').filter(|q| !q.contains(char::is_whitespace)) {
            let q = q.to_lowercase();
            if sh.slash.is_empty() {
                self.ensure(sh);
            }
            // Claude Code's own commands are about code and the terminal, except for this one.
            let fits = |c: &&Slash| !c.name.starts_with("__") && (!self.talk || !c.builtin || c.name == "compact");
            let mut v: Vec<_> = sh.slash.iter().filter(fits).filter(|c| c.name.to_lowercase().contains(&q)).collect();
            // A plugin's skill is called "plugin:skill"; people type either part.
            let starts = |c: &Slash| c.name.to_lowercase().split(':').any(|p| p.starts_with(&q));
            v.sort_by_key(|c| (!starts(c), c.builtin));
            let v = v.into_iter().map(|c| (c.name.clone(), if c.hint.is_empty() { c.about.clone() } else { format!("{}  {}", c.hint, c.about) }, !c.builtin)).collect();
            return ('/', q, v);
        }
        let word = self.input.rsplit(char::is_whitespace).next().unwrap_or("");
        if let Some(q) = word.strip_prefix('@').filter(|_| !self.talk) {
            let q = q.to_lowercase();
            if self.files.is_none() && place::is_far(&self.dir) {
                let got = self.coming.get_or_insert_with(|| {
                    let ((tx, rx), d, ctx) = (channel(), self.dir.clone(), sh.ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(store::files(&d));
                        ctx.request_repaint();
                    });
                    rx
                }).try_recv();
                let Ok(v) = got else { return none };
                (self.files, self.coming) = (Some(v), None);
            }
            let all = self.files.get_or_insert_with(|| store::files(&self.dir));
            let mut v: Vec<&String> = all.iter().filter(|f| f.to_lowercase().contains(&q)).collect();
            v.sort_by_key(|f| (!f.rsplit('/').next().unwrap_or("").to_lowercase().starts_with(&q), f.len(), *f));
            return ('@', q, v.into_iter().take(60).map(|f| (f.clone(), String::new(), false)).collect());
        }
        self.files = None;
        none
    }

    fn composer(&mut self, ui: &mut Ui, sh: &mut Shared, l: &Look) {
        let (kind, typed, offers) = self.offers(sh);
        if self.typed != typed {
            // Other rows: the best match is the first again.
            (self.pick, self.follow) = (0, true);
            self.typed.clone_from(&typed);
        }
        self.pick = self.pick.min(offers.len().saturating_sub(1));
        let mut take = None;
        if !offers.is_empty() {
            let hit = |k: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
            if hit(Key::ArrowDown) { (self.pick, self.follow) = ((self.pick + 1) % offers.len(), true) }
            if hit(Key::ArrowUp) { (self.pick, self.follow) = ((self.pick + offers.len() - 1) % offers.len(), true) }
            if hit(Key::Escape) { self.closed_menu = self.input.clone() }
            if hit(Key::Tab) || hit(Key::Enter) { take = Some(self.pick) }
        } else if self.input.is_empty() && !self.suggest.is_empty() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
            self.input = std::mem::take(&mut self.suggest);
            self.focus = true;
        }

        let shape = ui.painter().add(egui::Shape::Noop);
        let frame = egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 10, top: 10, bottom: 8 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !self.pictures.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    let mut gone = None;
                    for (i, p) in self.pictures.iter().enumerate() {
                        if ui.push_id(i, |ui| card_of(ui, p.kind == Picture::FOLDER, &p.name, if p.is_path() { &p.data } else { "" }, true)).inner { gone = Some(i) }
                    }
                    if let Some(i) = gone {
                        self.pictures.remove(i);
                    }
                });
            }
            let hint = if self.busy { tr("可以继续补充，Claude 会接着看").into() } else if self.suggest.is_empty() { if self.talk { tr("想问什么都可以，/ 用技能，文件能直接拖进来") } else { tr("描述要做的事，/ 选命令，@ 选文件") }.to_string() } else { tf!("{}    Tab 采用", self.suggest) };
            let composing = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Ime(_))));
            let send = !composing && take.is_none() && ui.memory(|m| m.has_focus(egui::Id::new(("box", self.no)))) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            let r = egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut self.input)
                    .id(egui::Id::new(("box", self.no)))
                    .hint_text(RichText::new(hint).color(l.dim))
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .margin(vec2(4.0, 2.0))
                    .frame(egui::Frame::NONE))
            }).inner;
            if self.focus {
                self.focus = false;
                r.request_focus();
            }
            let enter = send;
            ui.add_space(2.0);
            let undo = self.last_turn();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                // In the cloud, claude.ai asks for these.
                if !self.cloud {
                    // Beside the ring and the button; what doesn't fit goes to a line of its own.
                    let room = (ui.available_width() - if undo.is_some() { 118.0 } else { 80.0 }).max(120.0);
                    ui.allocate_ui_with_layout(vec2(room, 30.0), egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                        ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                        self.add_menu(ui);
                        if !self.talk {
                            self.mode_menu(ui, sh);
                        }
                        self.model_menu(ui, sh);
                        // Personas are files on this computer.
                        if !place::is_far(&self.dir) { self.persona_menu(ui, sh) }
                    });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let some = !self.input.trim().is_empty() || !self.pictures.is_empty();
                    if self.busy && !some {
                        if round_button(ui, Icon::Stop, true, tr("停止（Esc）")).clicked() {
                            self.interrupt();
                        }
                    } else if round_button(ui, Icon::Send, some, tr("发送（Enter）")).clicked() || (enter && some) {
                        if self.cloud { self.send_off(ui.ctx(), sh) } else { self.send(sh) }
                        self.focus = true;
                    }
                    if let Some(i) = undo { self.undo_menu(ui, sh, i) }
                    let (part, tip) = match &self.context {
                        Some(c) => {
                            let (u, m) = (c["used"].as_f64().unwrap_or(0.0), c["max"].as_f64().unwrap_or(1.0).max(1.0));
                            ((u / m) as f32, tf!("上下文已用 {:.0}%（{:.0}k / {:.0}k）。快满时可以用 /compact 压缩。", u / m * 100.0, u / 1000.0, m / 1000.0))
                        }
                        None => (0.0, tr("用量").to_string()),
                    };
                    let r = meter(ui, part, &tip, self.gauge_open);
                    self.gauge = Some(r.rect);
                    if r.clicked() {
                        self.gauge_open = !self.gauge_open;
                        self.gauge_new = self.gauge_open;
                    }
                });
            });
        });
        let r = frame.response.rect;
        let lit = ui.memory(|m| m.has_focus(egui::Id::new(("box", self.no))));
        let p = ui.painter();
        let mut all = shadow(r, 18, l);
        all.push(egui::epaint::RectShape::new(r, 18, l.glass, Stroke::new(1.0_f32, if lit { l.accent.gamma_multiply(0.45) } else { l.edge }), egui::StrokeKind::Inside).into());
        p.set(shape, egui::Shape::Vec(all));

        if !offers.is_empty() || kind == '/' && typed.is_empty() {
            // Under headings while nothing is typed; after that the best match comes first.
            let heads = kind == '/' && typed.is_empty() && offers.iter().any(|o| o.2);
            let h = (offers.len() as f32 * if kind == '/' { 46.0 } else { 30.0 } + if heads { 52.0 } else { 0.0 }).min(300.0);
            egui::Area::new(ui.id().with("offers")).order(egui::Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(r.left_top() - vec2(0.0, 6.0)).show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(r.width() - 14.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if offers.is_empty() {
                        let t = if sh.out { tr("登录或接上 API 以后，这里才有内容。") } else if sh.slash.is_empty() { tr("正在读取…") } else { tr("还没有技能。") };
                        ui.add_space(6.0);
                        ui.horizontal(|ui| { ui.add_space(10.0); ui.label(small(t, l.dim)); });
                        ui.add_space(6.0);
                    }
                    egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).show(ui, |ui| {
                        for (i, (name, about, skill)) in offers.iter().enumerate() {
                            if heads && (i == 0 || offers[i - 1].2 != *skill) {
                                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                                ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, if *skill { tr("技能和插件") } else { tr("命令") }, FontId::proportional(12.0), l.dim);
                            }
                            let top = ui.cursor().min;
                            let full = if kind == '/' { format!("/{name}") } else { name.clone() };
                            if i == self.pick {
                                let r = Rect::from_min_size(top, vec2(ui.available_width(), if about.is_empty() { 30.0 } else { 46.0 }));
                                ui.painter().rect_filled(r, 7, l.soft);
                                // Only then: in every frame it would pull the list back while someone scrolls.
                                if std::mem::take(&mut self.follow) && !ui.clip_rect().contains_rect(r) {
                                    ui.scroll_to_rect(r, None);
                                }
                            }
                            if choice(ui, false, &full, about) {
                                take = Some(i);
                            }
                        }
                    });
                    if kind == '/' {
                        ui.separator();
                        if choice(ui, false, tr("添加或管理技能和插件…"), "") {
                            self.input.clear();
                            sh.go = Some(Page::Skills);
                        }
                    }
                });
            });
        }
        if let Some((name, ..)) = take.and_then(|i| offers.get(i)) {
            if kind == '/' {
                self.input = format!("/{name} ");
            } else {
                let cut = self.input.rfind('@').unwrap_or(0);
                self.input.truncate(cut);
                self.input += &if name.contains(' ') { format!("@\"{name}\" ") } else { format!("@{name} ") };
            }
            self.pick = 0;
            self.focus = true;
            let id = egui::Id::new(("box", self.no));
            let end = egui::text::CCursor::new(self.input.chars().count());
            if let Some(mut s) = egui::TextEdit::load_state(ui.ctx(), id) {
                s.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                s.store(ui.ctx(), id);
            }
        }
    }

    fn add_menu(&mut self, ui: &mut Ui) {
        let b = icon_button(ui, Icon::Plus, 30.0, tr("添加"));
        egui::Popup::menu(&b).show(|ui| {
            ui.set_width(250.0);
            if choice(ui, false, tr("图片、PDF 或文件…"), tr("也可以直接拖进来，或 Ctrl+V 粘贴截图")) {
                for p in rfd::FileDialog::new().set_directory(&self.dir).pick_files().unwrap_or_default() {
                    self.attach(&p);
                }
            }
            if !self.talk && choice(ui, false, tr("提到项目里的文件"), tr("等于输入 @")) {
                self.input += if self.input.is_empty() || self.input.ends_with(' ') { "@" } else { " @" };
                self.focus = true;
            }
            if choice(ui, false, tr("命令和技能"), tr("等于输入 /")) && self.input.is_empty() {
                self.input = "/".into();
                self.focus = true;
            }
            if self.talk {
                return;
            }
            if !place::is_far(&self.dir) && choice(ui, false, tr("再加一个文件夹…"), tr("让这个对话也能读写它")) {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    self.note(tf!("已加入 {}，下一条消息起生效。", d.display()), false);
                    self.more_dirs.push(d);
                    if !self.busy { self.release() }
                }
            }
            if self.session.is_none() && choice(ui, self.worktree, tr("在独立副本里工作"), tr("用 git worktree，不影响当前文件")) {
                self.worktree = !self.worktree;
            }
        });
    }

    fn mode_menu(&mut self, ui: &mut Ui, sh: &mut Shared) {
        let now = MODES.iter().find(|m| m.0 == self.mode || (m.0 == "default" && self.mode == "manual")).unwrap_or(&MODES[0]);
        let b = picker(ui, Some(Icon::Shield), tr(now.1), now.0 == "bypassPermissions");
        egui::Popup::menu(&b).show(|ui| {
            ui.set_width(290.0);
            for (id, name, about) in MODES {
                if choice(ui, id == now.0, tr(name), tr(about)) {
                    if id == "bypassPermissions" && now.0 != id { self.ask_bypass = true } else { self.set_mode(sh, id) }
                }
            }
        });
    }

    fn model_menu(&mut self, ui: &mut Ui, sh: &mut Shared) {
        let from = &sh.models().into_owned();
        let (own, hidden, line) = (sh.own_model(), sh.hidden(), sh.via().is_some());
        let b = picker(ui, None, &sh.model_name(&self.model), false);
        let new = egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| models::menu(ui, &self.model, from, own.as_deref(), &hidden, line));
        match new.and_then(|r| r.inner) {
            Some(models::Hit::Model(v)) => self.set_model(sh, &v),
            Some(models::Hit::Manage) => sh.manage = true,
            None => {}
        }
        let can = sh.efforts(&self.model);
        if !can.is_empty() {
            let b = picker(ui, None, &models::effort_name(&self.effort), false);
            if let Some(v) = egui::Popup::menu(&b).show(|ui| models::effort_menu(ui, &self.effort, &can)).and_then(|r| r.inner) {
                self.set_effort(sh, v);
            }
        }
    }

    fn persona_menu(&mut self, ui: &mut Ui, sh: &mut Shared) {
        let name = persona::name(&self.persona);
        // About how wide it is: a Chinese character takes the room of two Latin letters.
        let room = |t: &str| t.chars().map(|c| if c > '\u{2e80}' { 2 } else { 1 }).sum::<usize>();
        let mut short = if self.persona.is_empty() { tr("人格").to_string() } else { name.to_string() };
        if room(&short) > 18 {
            while room(&short) > 15 { short.pop(); }
            short = short.trim_end().to_string() + "…";
        }
        let b = picker(ui, Some(Icon::Face), &short, false);
        if b.clicked() {
            self.personas = persona::all();
        }
        let got = egui::Popup::menu(&b).show(|ui| persona::menu(ui, &self.persona, &self.personas)).and_then(|r| r.inner);
        match got {
            Some(Ok(v)) => self.set_persona(sh, &v),
            Some(Err(())) => sh.go = Some(Page::Persona),
            None => {}
        }
    }
}

fn store_title(t: &str) -> String {
    let line = store::brief(t);
    if line.is_empty() { tr("图片").into() } else { line.chars().take(60).collect() }
}

/// Shown while files are held over the window.
pub fn drop_here(ui: &Ui, r: Rect) {
    let (l, r) = (look(ui), r.shrink(10.0));
    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, "drop".into()));
    p.rect(r, 16, l.menu.gamma_multiply(0.92), Stroke::new(1.5_f32, l.accent), egui::StrokeKind::Inside);
    icon(&p, r.center() - vec2(0.0, 22.0), 26.0, Icon::File, l.accent);
    p.text(r.center() + vec2(0.0, 16.0), Align2::CENTER_CENTER, tr("松开鼠标，添加到对话"), bold(16.0), l.ink);
}

/// The ring that shows how full the conversation is; a click tells more.
fn meter(ui: &mut Ui, part: f32, tip: &str, open: bool) -> egui::Response {
    let l = look(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let c = r.center();
    wash(ui, &resp, r, 8, l.soft, resp.has_focus() || open);
    ui.painter().circle_stroke(c, 7.0, Stroke::new(2.0_f32, if part > 0.0 { l.line } else { l.dim }));
    let part = motion::slide(ui.ctx(), resp.id.with("part"), part);
    let n = (part.clamp(0.0, 1.0) * 28.0).ceil() as usize;
    let pts: Vec<_> = (0..=n).map(|i| {
        let a = i as f32 / 28.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        c + vec2(a.cos(), a.sin()) * 7.0
    }).collect();
    if part > 0.0 { ui.painter().add(egui::Shape::line(pts, Stroke::new(2.0_f32, if part > 0.85 { l.red } else { l.accent }))); }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("用量")));
    if open { resp } else { resp.on_hover_text(tip) }
}

/// The question whether Claude may do something.
fn asking(a: &Ask, dir: &Path) -> String {
    match a.tool.as_str() {
        "Bash" | "PowerShell" => tr("要运行这条命令吗？").into(),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => tf!("要修改 {} 吗？", short(&engine::tool_detail(&a.input), dir)),
        "WebFetch" => tr("要打开这个网页吗？").into(),
        t => tf!("要使用 {} 吗？", tool_name(t)),
    }
}

/// Text for the "always allow" button, from what Claude Code proposes.
fn rule_text(rules: &Value) -> Option<String> {
    let all = rules.as_array()?;
    let mut names = vec![];
    for r in all {
        match r["type"].as_str()? {
            "setMode" if r["mode"] == "acceptEdits" => return Some(tr("这次对话都自动接受修改").into()),
            "addRules" if r["behavior"] == "allow" => names.extend(r["rules"].as_array()?.iter().map(|x| {
                x["ruleContent"].as_str().or(x["toolName"].as_str()).unwrap_or("").to_string()
            })),
            "addDirectories" => names.extend(r["directories"].as_array()?.iter().filter_map(|d| d.as_str()).map(str::to_string)),
            _ => return None, // a rule this button could not describe
        }
    }
    let t = names.join(tr("、"));
    (!t.is_empty() && t.chars().count() < 70).then(|| {
        let here = all.iter().all(|r| r["destination"] == "session");
        format!("{} {t}", if here { tr("这次对话都允许") } else { tr("在这个项目里总是允许") })
    })
}

pub fn tool_name(n: &str) -> &str {
    match n {
        "Bash" | "PowerShell" => tr("运行"),
        "Read" => tr("读取"),
        "Edit" | "MultiEdit" | "NotebookEdit" => tr("修改"),
        "Write" => tr("写入"),
        "Grep" => tr("搜索内容"),
        "Glob" => tr("查找文件"),
        "WebFetch" => tr("打开网页"),
        "WebSearch" => tr("搜索网页"),
        "Task" | "Agent" => tr("子任务"),
        "TodoWrite" | "TaskCreate" | "TaskUpdate" => tr("更新任务"),
        "Skill" => tr("技能"),
        "AskUserQuestion" => tr("提问"),
        "ExitPlanMode" => tr("提交计划"),
        n => n.rsplit("__").next().unwrap_or(n),
    }
}

/// A path inside the project, without the project's own path.
fn short(t: &str, dir: &Path) -> String {
    let d = dir.to_string_lossy();
    t.strip_prefix(d.as_ref()).and_then(|r| r.strip_prefix(['/', '\\'])).unwrap_or(t).to_string()
}

/// `much` is how much to show: of the thinking, and whether every step is open.
fn draw(ui: &mut Ui, item: &mut Item, much: (u8, bool), dir: &Path) {
    let l = look(ui);
    match item {
        Item::User(t, pics) => {
            let full = ui.available_width();
            let (t, files) = store::split_files(t);
            if !files.is_empty() {
                cards(ui, &files);
                if t.is_empty() && *pics == 0 { return }
            }
            let mut job = egui::text::LayoutJob::single_section(t.to_string(), egui::TextFormat { font_id: FontId::proportional(15.0), color: l.ink, line_height: Some(23.0), ..Default::default() });
            job.wrap.max_width = full * 0.86 - 28.0;
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let w = g.size().x.max(if *pics > 0 { 130.0 } else { 0.0 });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(full - w - 28.0);
                egui::Frame::new().fill(l.soft).corner_radius(14).inner_margin(egui::Margin::symmetric(14, 9)).show(ui, |ui| {
                    ui.vertical(|ui| {
                        if *pics > 0 {
                            ui.label(small(tf!("附带 {} 个图片或 PDF", pics), l.dim));
                        }
                        if !t.is_empty() {
                            ui.label(g);
                        }
                    });
                });
            });
        }
        Item::Reply(t) => markdown::show(ui, t),
        Item::End(_) => {}
        Item::Think(t) => t.show(ui, much.0),
        Item::Note(t, bad) => {
            ui.label(RichText::new(t.as_str()).size(14.0).color(if *bad { l.red } else { l.dim }));
        }
        Item::Tool { name, detail: d, body, out, ok, open, .. } => {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
            wash(ui, &resp, r.expand2(vec2(6.0, 0.0)), 7, l.soft.gamma_multiply(0.7), false);
            let y = r.center().y;
            match ok {
                None => { ui.painter().circle_filled(pos2(r.left() + 7.0, y), 3.5, l.accent); }
                Some(true) => icon(ui.painter(), pos2(r.left() + 7.0, y), 13.0, Icon::Check, l.green),
                Some(false) => icon(ui.painter(), pos2(r.left() + 7.0, y), 12.0, Icon::Close, l.red),
            }
            let g = cut(ui, tool_name(name), FontId::proportional(13.5), l.ink, 160.0);
            let x = r.left() + 24.0;
            let w = g.size().x;
            ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, l.ink);
            let d = short(d, dir);
            let g = cut(ui, &d, FontId::monospace(12.5), l.dim, r.right() - x - w - 34.0);
            ui.painter().galley(pos2(x + w + 10.0, y - g.size().y / 2.0), g, l.dim);
            let shown = *open != much.1;
            let v = follow(ui.ctx(), resp.id.with("open"), shown);
            arrow(ui.painter(), pos2(r.right() - 9.0, y), 12.0, v, l.dim);
            if resp.clicked() {
                *open = !*open;
            }
            if shown {
                ui.add_space(4.0);
                let id = ui.next_auto_id();
                fade_in(ui, v, vec2(0.0, -6.0), |ui| code_box(ui, id, 280.0, |ui| {
                    ui.vertical(|ui| {
                        diff_text(ui, body);
                        if !out.is_empty() {
                            ui.add_space(8.0);
                            code_text(ui, out, 12.5, if *ok == Some(false) { l.red } else { l.dim }, |_| egui::Color32::TRANSPARENT);
                        }
                    });
                }));
                ui.add_space(6.0);
            }
        }
    }
}
