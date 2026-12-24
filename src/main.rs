#![cfg_attr(not(test), windows_subsystem = "windows")]
mod about;
mod accounts;
mod away;
mod bridge;
mod canvas;
mod chat;
mod desktop;
mod engine;
mod foot;
mod gauge;
mod guide;
mod history;
mod i18n;
mod import;
mod install;
mod keep;
mod ledger;
mod line_models;
mod link;
mod lines;
mod markdown;
mod memory;
mod models;
mod motion;
mod net;
mod own;
mod persona;
mod place;
mod personas;
mod settings;
mod setup;
mod spots;
mod shell;
mod inspector;
mod skills;
mod source;
mod store;
mod theme;
mod update;
mod thinking;
mod tray;
#[cfg(test)]
mod ui_check;
mod web;

use chat::{Chat, Connect, Shared};
use egui::{pos2, vec2, Align2, FontId, Key, Modifiers, Rect, RichText, Sense, Stroke, Ui, UiBuilder};
use i18n::tr;
use engine::{Login, SignIn, Way};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime};
use store::{Change, Past, Saved};
use theme::*;

/// Streamed text is drawn about 30 times a second: egui takes the length of a frame at 60 Hz off this.
const FRAME: Duration = Duration::from_millis(50);
/// The same for what is being written where nobody looks: only its mark in the list may change.
const UNSEEN: Duration = Duration::from_millis(300);
const BAR: f32 = 44.0;
/// Over the chat page: only as tall as the window buttons.
const CHAT_BAR: f32 = 36.0;
const SIDE: f32 = 264.0;
/// The line between the bar and the chat page.
const NOTE: f32 = 32.0;

/// Results of work done off the window's thread.
enum Done {
    /// A new account by its folder, and an account's limits.
    Added(String, Login),
    Quota(String, accounts::Left),
    Login(Login),
    Past(PathBuf, Vec<Past>),
    Changes(PathBuf, Option<Vec<Change>>, Option<String>),
    /// Chats read from a claude.ai export, for the conversation numbered here.
    Keep(keep::Said),
    Import(import::Got),
    Kept(import::Kept),
    /// What one conversation has used: read, written and calls.
    Spent(String, (u64, u64, usize)),
    Version(Option<String>),
    /// A line, with the outcome of its test.
    Line(lines::Line),
    /// The models of a line, by its id and address.
    Models(String, String, Result<lines::Line, String>),
    Ledger(ledger::Ledger),
    Exported(Result<usize, String>),
    /// The installed plugins and the user's own skills.
    Skills(skills::Mine),
    /// What can be installed.
    Offers(Result<Vec<skills::Offer>, String>),
    /// A repository somebody wants to install from, and the files of what was picked in it.
    Opened(u64, Result<(Vec<source::Entry>, std::sync::Arc<source::Temp>), String>),
    Got(u64, Result<std::sync::Arc<source::Got>, String>),
    /// What another computer answered, a repository copied to here, and Claude Code put on another computer.
    Seen(u64, Result<place::View, place::Trouble>),
    Cloned(PathBuf, Result<(), String>),
    There(u64, Result<(), String>),
    /// A plugin or skill was changed, or not.
    Changed(Result<String, String>),
}

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Changes,
    Tasks,
    Tools,
    Usage,
}

struct App {
    sh: Shared,
    system_dark: bool,
    chats: Vec<Chat>,
    now: Option<u64>,
    /// The open conversation of the view (chat or code) that is not on screen.
    parked: Option<u64>,
    count: u64,
    /// The tray, notifications and the keys that call Rusel up.
    away: away::Away,
    desktop: desktop::State,
    past: BTreeMap<PathBuf, Vec<Past>>,
    more: Option<PathBuf>,
    find: String,
    ask_trust: Option<PathBuf>,
    rename: Option<(String, String)>,
    /// The conversation someone wants to delete: folder, id and title.
    remove: Option<(PathBuf, String, String)>,
    /// Archived conversations are listed too.
    stored: bool,
    skills: skills::State,
    spot: Option<spots::Dialog>,
    update: update::Update,
    accounts: accounts::State,
    setup: setup::Ask,
    /// What changed since the version used before, until it was read.
    news: Vec<(&'static str, &'static [&'static str])>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    panel: Option<Panel>,
    changes: Option<Vec<Change>>,
    changes_for: Option<PathBuf>,
    open_change: Option<String>,
    branch: Option<String>,
    keys: bool,
    login: Login,
    sign: Option<SignIn>,
    window: Option<Child>,
    /// Sign-in to start as soon as Claude Code is installed.
    next: Option<Option<Way>>,
    /// Claude Code is being downloaded.
    install: Option<install::Install>,
    /// The official script runs in a terminal window instead.
    installing: bool,
    /// Someone who went in without signing in asked for the sign-in screen.
    signing: bool,
    email: Option<String>,
    key_box: Option<String>,
    problem: String,
    mem: (u64, u64),
    mem_at: Instant,
    web_alive: bool,
    web_error: Option<String>,
    web_retry: bool,
    web_goto: Option<String>,
    /// Exported chats to pick from, and which coding conversation gets the pick.
    imports: Option<import::Import>,
    /// The list of an export's parts that was picked in place of the chats.
    parts: Option<import::List>,
    spent: Option<(String, (u64, u64, usize))>,
    /// The list gives its place to the panel, as the window is small.
    tight: bool,
    keep: keep::State,
    kept_at: Option<Instant>,
    importing: bool,
    /// The settings screen, when it is open, and its page.
    set: Option<settings::Open>,
    page: settings::Page,
    bring: Option<settings::Bring>,
    persona_box: Option<persona::Dialog>,
    lines: lines::State,
    own: own::Own,
}

impl App {
    fn new(ctx: &egui::Context, system_dark: bool) -> Self {
        let (tx, rx) = channel();
        let secs = std::env::var("RUSEL_IDLE_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(180);
        let saved = Saved::load();
        i18n::choose(&saved.lang);
        setup(ctx);
        let keys = saved.lines.iter().filter_map(|l| Some((l.id.clone(), store::key::load(&l.id)?))).collect();
        let sh = Shared { ctx: ctx.clone(), saved, key: store::key::load(""), keys, go: None, manage: false, out: true, connect: None, want: None, around: Default::default(), shown: Default::default(), slash: vec![], idle: Duration::from_secs(secs) };
        let mut a = Self {
            sh, system_dark, chats: vec![], now: None, parked: None, count: 0, past: BTreeMap::new(), more: None, find: String::new(), ask_trust: None, rename: None, remove: None, stored: false, skills: Default::default(), spot: None, update: Default::default(), accounts: Default::default(), setup: Default::default(), news: vec![], away: Default::default(), desktop: Default::default(),
            tx, rx, panel: None, changes: None, changes_for: None, open_change: None, branch: None, keys: false,
            login: Login::Checking, sign: None, window: None, next: None, install: None, installing: false, signing: false, email: None, key_box: None, problem: String::new(),
            mem: (0, 0), mem_at: Instant::now(), web_alive: false, web_error: None, web_retry: false, web_goto: None, imports: None, parts: None, spent: None, tight: false, keep: Default::default(), kept_at: None, importing: false,
            set: None, page: settings::Page::General, bring: None, persona_box: None, lines: Default::default(), own: Default::default(),
        };
        a.follow_desktop();
        // Without its key a line cannot be used; the account takes over again.
        if a.sh.via().is_none() {
            a.sh.saved.line.clear();
        }
        install::settle();
        tray::start(ctx);
        a.call_keys();
        a.news = update::news(&a.sh.saved.seen);
        a.offer_setup();
        a.check_update(false);
        a.check_login();
        let line = a.sh.saved.line.clone();
        a.fresh_models(&line);
        for d in a.sh.saved.folders.clone() {
            a.load_past(d);
        }
        a.keep_pinned(true);
        let open = std::mem::take(&mut a.sh.saved.reopen);
        let (talk, code): (Vec<_>, Vec<_>) = open.into_iter().partition(|o| o.0 == store::talk_dir());
        a.new_code_chat();
        a.reopen(code);
        a.parked = a.now.take();
        a.load_past(store::talk_dir());
        a.new_chat(store::talk_dir());
        a.reopen(talk);
        if a.sh.saved.code_view {
            std::mem::swap(&mut a.now, &mut a.parked);
        }
        a
    }

    fn off<F: FnOnce() -> Done + Send + 'static>(&self, f: F) {
        let (tx, ctx) = (self.tx.clone(), self.sh.ctx.clone());
        #[cfg(test)]
        let language = i18n::hand_on();
        std::thread::spawn(move || {
            #[cfg(test)]
            language();
            let _ = tx.send(f());
            ctx.request_repaint();
        });
    }

    fn check_login(&mut self) {
        self.login = Login::Checking;
        if let Some(v) = self.sh.via() {
            self.login = lines::login(v.line);
        } else if self.sh.key.is_some() {
            self.login = if engine::find_claude().is_some() { Login::LoggedIn("API Key".into()) } else { Login::Missing };
        } else {
            let home = self.home();
            self.off(move || Done::Login(engine::login_status(home.as_deref())));
        }
    }

    fn load_past(&self, d: PathBuf) {
        self.off(move || Done::Past(d.clone(), store::sessions(&d)));
    }

    fn load_changes(&mut self, d: PathBuf) {
        self.changes_for = Some(d.clone());
        self.off(move || {
            let (c, b) = match place::far(&d) { Some(f) => f.changes(), None => (store::changes(&d), store::branch(&d)) };
            Done::Changes(d, c, b)
        });
    }

    /// In the folder used last, or without one.
    pub fn new_code_chat(&mut self) {
        self.new_chat(self.sh.saved.folders.first().cloned().unwrap_or_else(store::free_dir));
    }

    fn new_chat(&mut self, d: PathBuf) {
        // An untouched new conversation in the same folder is reused.
        if let Some(c) = self.chats.iter_mut().find(|c| c.dir == d && c.session.is_none() && c.items.is_empty()) {
            c.focus = true;
            self.now = Some(c.no);
        } else {
            self.count += 1;
            self.chats.push(Chat::new(self.count, d.clone(), &self.sh));
            self.now = Some(self.count);
        }
        if d == store::talk_dir() {
            return;
        }
        self.sh.saved.folders.retain(|x| *x != d);
        self.sh.saved.folders.insert(0, d);
        self.sh.saved.save();
    }

    fn open_past(&mut self, d: PathBuf, p: &Past, title: String) {
        if let Some(c) = self.chats.iter_mut().find(|c| c.session.as_deref() == Some(&p.id)) {
            self.now = Some(c.no);
            c.focus = true;
            return;
        }
        self.count += 1;
        self.chats.push(Chat::resume(self.count, d, p, title, &self.sh));
        self.now = Some(self.count);
        self.let_go();
    }

    /// Finished conversations not in view are dropped; opening one reads it from disk again.
    fn let_go(&mut self) {
        let (now, parked) = (self.now, self.parked);
        while self.chats.len() > 6 {
            let Some(i) = self.chats.iter().position(|c| Some(c.no) != now && Some(c.no) != parked && c.at_disk()) else { break };
            self.chats.remove(i);
        }
    }

    fn pick_folder(&mut self) {
        if let Some(d) = rfd::FileDialog::new().pick_folder() {
            if self.sh.saved.folders.contains(&d) { self.move_to(d) } else { self.ask_trust = Some(d) }
        }
    }

    fn chat(&mut self) -> Option<&mut Chat> {
        let n = self.now?;
        self.chats.iter_mut().find(|c| c.no == n)
    }

    fn poll(&mut self, asks: &mut Vec<shell::Ask>, focused: bool) {
        while let Ok(d) = self.rx.try_recv() {
            match d {
                Done::Login(l) => {
                    if let (Login::LoggedOut, Some(Some(w))) = (&l, self.next) {
                        self.next = None;
                        self.login = l;
                        self.sign_in(w);
                        continue;
                    }
                    self.next = None;
                    self.login = l;
                    self.account_known();
                }
                Done::Added(id, who) => self.added(id, who),
                Done::Quota(id, t) => self.got_quota(id, t),
                Done::Line(l) => self.tested(l),
                Done::Models(id, url, l) => self.got_models(id, url, l),
                Done::Ledger(l) => self.own.ledger = Some(l),
                Done::Skills(m) => self.skills.mine = Some(m),
                Done::Offers(r) => self.skills.offers = Some(r),
                Done::Opened(n, r) => self.opened(n, r),
                Done::Got(n, r) => self.got_files(n, r),
                Done::Seen(n, r) => self.seen(n, r),
                Done::Cloned(to, r) => self.cloned(to, r),
                Done::There(n, r) => self.installed_there(n, r),
                Done::Changed(r) => self.skill_changed(r),
                Done::Exported(r) => self.own.said = Some(match r { Ok(n) => (tf!("已导出 {} 个对话。", n), false), Err(e) => (e, true) }),
                Done::Version(v) => {
                    if let Some(s) = &mut self.set { s.version = Some(v.unwrap_or_else(|| tr("读不到").into())) }
                }
                Done::Past(d, v) => { self.past.insert(d, v); }
                Done::Keep(s) => self.keep_said(s),
                Done::Import(r) => self.got_import(r),
                Done::Kept(k) => self.kept_imports(k),
                Done::Spent(id, sum) => self.spent = Some((id, sum)),
                Done::Changes(d, c, b) => {
                    if self.changes_for.as_ref() == Some(&d) {
                        self.changes = c;
                        self.branch = b;
                    }
                }
            }
        }
        let shown = if self.set.is_some() || self.sh.saved.web_view || self.update.unseen.is_some() { None } else { self.now };
        self.sh.shown.store(shown.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
        let (mut reload, mut notes) = (vec![], vec![]);
        let mut branch = None;
        for c in &mut self.chats {
            let was = c.busy;
            c.poll(&mut self.sh);
            if was && !c.busy {
                reload.push((c.dir.clone(), c.session.clone()));
            }
            if std::mem::take(&mut c.notice) && !focused {
                asks.push(shell::Ask::Notice);
                notes.push(c.no);
            }
            if let Some(i) = c.branch.take() { branch = Some((c.no, i)) }
            if Some(c.no) == self.now && !self.sh.saved.web_view {
                c.unread = false;
            }
        }
        self.let_go();
        self.failover();
        self.follow_desktop();
        self.check_update(false);
        self.keep_pinned(false);
        self.update_unseen(asks);
        self.away(notes, focused, asks);
        if let Some(c) = branch.and_then(|(no, i)| self.chats.iter().find(|c| c.no == no)?.branched(self.count + 1, i, &self.sh)) {
            self.count += 1;
            self.chats.push(c);
            self.now = Some(self.count);
        }
        for (d, id) in reload {
            match id.filter(|_| place::is_far(&d)) {
                Some(id) => self.off(move || {
                    std::thread::sleep(Duration::from_secs(1)); // its last lines are still being written
                    place::pull(&d, &id);
                    Done::Past(d.clone(), store::sessions(&d))
                }),
                None => self.load_past(d),
            }
        }
        // Another computer is only asked once it is in use, never just because its folder is on screen.
        let look = self.panel == Some(Panel::Changes);
        if let Some((d, touched)) = self.chat().filter(|c| !c.talk && (look || c.engine.is_some() || !place::is_far(&c.dir))).map(|c| (c.dir.clone(), std::mem::take(&mut c.touched))) {
            if touched || self.changes_for.as_ref() != Some(&d) {
                self.load_changes(d);
            }
        }
        self.poll_account();
        let ended = |c: &mut Child| matches!(c.try_wait(), Ok(Some(_)) | Err(_));
        if self.sign.as_mut().is_some_and(|s| ended(&mut s.child)) {
            self.sign = None;
            self.check_login();
        }
        if let Some(r) = self.install.as_ref().and_then(|i| i.now().done) {
            self.install = None;
            match r {
                Ok(()) => {
                    install::settle();
                    // `next` carries on with the sign-in that was asked for.
                    self.check_login();
                }
                Err(e) => self.problem = e,
            }
        }
        if self.window.as_mut().is_some_and(ended) {
            self.window = None;
            if std::mem::take(&mut self.installing) && engine::find_claude().is_none() {
                self.next = None;
                self.problem = tr("没有装上。请检查网络后重试。").into();
            }
            self.check_login();
        }
        if self.sign.is_some() || self.window.is_some() {
            self.sh.ctx.request_repaint_after(Duration::from_secs(1));
        }
        if self.mem.0 == 0 || self.mem_at.elapsed() > Duration::from_secs(2) {
            self.mem = (
                engine::memory(std::process::id()).unwrap_or(0),
                self.chats.iter().filter_map(|c| engine::memory_tree(c.engine.as_ref()?.pid())).sum(),
            );
            self.mem_at = Instant::now();
        }
    }

    // ---- sign-in ----

    fn sign_in(&mut self, w: Way) {
        self.problem.clear();
        if engine::find_claude().is_none() {
            return self.get_claude(Some(w));
        }
        let email = self.email.take().unwrap_or_default();
        match engine::start_login(w, email.trim(), self.home().as_deref()) {
            Ok(s) => self.sign = Some(s),
            Err(e) => self.problem = tf!("没有启动登录：{}", e),
        }
    }

    fn connected(&self) -> bool {
        matches!(self.login, Login::LoggedIn(_))
    }

    /// The sign-in screen is up instead of the program.
    fn at_door(&self) -> bool {
        let busy = self.sign.is_some() || self.window.is_some() || self.install.is_some() || self.next.is_some();
        !self.connected() && (!self.sh.saved.guest || self.signing || busy)
    }

    /// Into the program without an account. Sending a message then asks how to connect.
    fn go_in(&mut self) {
        if let Some(mut c) = self.sign.take().map(|s| s.child).or(self.window.take()) {
            engine::kill_tree(&mut c);
            self.login = Login::LoggedOut;
        }
        self.problem.clear();
        self.signing = false;
        self.sh.saved.guest = true;
        self.sh.saved.save();
        if let Some(c) = self.chat() { c.focus = true }
    }

    fn connect(&mut self, how: Connect) {
        self.problem.clear();
        match how {
            Connect::Line if self.usable_lines().is_empty() => self.lines.draft = Some(Default::default()),
            Connect::Line => self.open_settings(settings::Page::Lines),
            Connect::Key => (self.signing, self.key_box) = (true, Some(String::new())),
            Connect::Account => self.signing = true,
        }
    }

    /// Downloads Claude Code, then goes on with `next`: a sign-in, or None for an API key.
    fn get_claude(&mut self, next: Option<Way>) {
        self.problem.clear();
        self.next = Some(next);
        self.login = Login::Missing;
        let ctx = self.sh.ctx.clone();
        self.install = Some(install::Install::start(move || ctx.request_repaint()));
    }

    /// From a download that was stopped or failed.
    fn back_to_login(&mut self) {
        self.next = None;
        self.problem.clear();
        self.sh.key = None;
        store::key::clear("");
        self.login = Login::LoggedOut;
    }

    fn use_key(&mut self, k: &str) {
        self.problem.clear();
        if !k.starts_with("sk-ant-") || k.len() < 20 || !k.is_ascii() {
            self.problem = tr("这不像 Anthropic 的 API Key，它以 sk-ant- 开头。").into();
            return;
        }
        if !store::key::save("", k) {
            self.problem = tr("Windows 没有保存成功，这次仍可使用，下次要重新输入。").into();
        }
        self.sh.key = Some(k.into());
        self.key_box = None;
        self.check_login();
    }

    fn sign_out(&mut self) {
        // An account added here goes; the main one comes back.
        if let Some(a) = self.sh.saved.accounts.iter().find(|a| self.with_claude() && a.id == self.sh.saved.account).cloned() {
            return self.drop_account(&a);
        }
        for c in &mut self.chats {
            c.release();
        }
        self.signing = true;
        if self.sh.via().is_some() {
            self.use_line("");
        } else if self.sh.key.take().is_some() {
            store::key::clear("");
            self.check_login();
        } else {
            self.login = Login::Checking;
            self.off(|| {
                engine::logout(None);
                Done::Login(engine::login_status(None))
            });
        }
    }

    fn login_view(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let full = ui.max_rect();
        let id = ui.id().with("login height");
        let h = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(470.0);
        let r = Rect::from_center_size(full.center() - vec2(0.0, 10.0), vec2(400.0, h));
        glass(ui, r, 22, &l);
        let got = ui.scope_builder(UiBuilder::new().max_rect(r.shrink2(vec2(32.0, 30.0))).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            // The smallest window has no room for it.
            if full.height() > 560.0 {
                let (m, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
                mark(ui, m.center(), 48.0);
                ui.add_space(6.0);
            }
            let w = ui.available_width();
            let title = |ui: &mut Ui, t: &str, s: &str| {
                ui.label(RichText::new(t).font(bold(21.0)).color(l.ink));
                ui.label(RichText::new(s).size(14.0).color(l.dim).line_height(Some(21.0)));
                ui.add_space(8.0);
            };
            if self.login == Login::Checking {
                title(ui, tr("正在检查登录状态"), tr("很快就好"));
            } else if self.installing {
                title(ui, tr("正在安装 Claude Code"), tr("安装在新打开的窗口里进行，完成后这里会自动继续。"));
            } else if self.install.is_some() {
                self.install_view(ui, w);
            } else if self.login == Login::Missing && self.next.is_some() {
                title(ui, tr("没有准备好 Claude Code"), tr("Rusel 靠官方的 Claude Code 工作，这台电脑上还没有它。"));
                if button(ui, None, tr("重试"), true, Some(w), 42.0).clicked() {
                    let next = self.next.flatten();
                    self.get_claude(next);
                }
                if button(ui, Some(Icon::Terminal), tr("改用官方安装脚本（会打开终端）"), false, Some(w), 38.0).clicked() {
                    self.problem.clear();
                    match engine::install_in_terminal() {
                        Ok(c) => {
                            self.window = Some(c);
                            self.installing = true;
                        }
                        Err(e) => self.problem = tf!("没有启动安装：{}", e),
                    }
                }
                if button(ui, None, tr("返回"), false, Some(w), 38.0).clicked() {
                    self.back_to_login();
                }
            } else if self.sign.is_some() || self.window.is_some() {
                title(ui, tr("在浏览器里完成登录"), tr("登录页由 Anthropic 提供，可以选 Google、邮箱或 SSO。完成后这里会自动继续。"));
                let url = self.sign.as_ref().map(|s| s.url.lock().unwrap().clone()).unwrap_or_default();
                if !url.is_empty() {
                    if button(ui, Some(Icon::Globe), tr("再次打开登录页"), true, Some(w), 40.0).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
                    }
                    if button(ui, Some(Icon::Copy), tr("复制登录网址"), false, Some(w), 38.0).clicked() {
                        ui.ctx().copy_text(url);
                    }
                }
                if self.sign.is_some() && button(ui, Some(Icon::Terminal), tr("网页给了一串代码？在终端里登录"), false, Some(w), 38.0).clicked() {
                    if let Some(mut s) = self.sign.take() {
                        engine::kill_tree(&mut s.child);
                    }
                    match engine::login_in_terminal(self.home().as_deref()) {
                        Ok(c) => self.window = Some(c),
                        Err(e) => self.problem = tf!("没有打开终端：{}", e),
                    }
                }
                if button(ui, None, tr("取消"), false, Some(w), 38.0).clicked() {
                    if let Some(mut c) = self.sign.take().map(|s| s.child).or(self.window.take()) {
                        engine::kill_tree(&mut c);
                    }
                    self.check_login();
                }
                ui.add_space(4.0);
                ui.label(small(tr("网页让你选套餐，说明这个账号是免费的，不能用来登录 Claude Code。"), l.dim).line_height(Some(18.0)));
                if ui.link(small(tr("不登录，先进去，之后再接 API"), l.accent)).clicked() {
                    self.go_in();
                }
            } else if let Some(mut k) = self.key_box.take() {
                title(ui, tr("使用 API Key"), tr("在 Claude Console 创建。按用量付费，和订阅分开计算。"));
                let r = ui.add(egui::TextEdit::singleline(&mut k).password(true).hint_text(RichText::new("sk-ant-…").color(l.dim)).desired_width(w).margin(vec2(12.0, 10.0)));
                if k.is_empty() && !r.has_focus() {
                    r.request_focus();
                }
                let go = button(ui, None, tr("继续"), true, Some(w), 42.0).clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                let back = button(ui, None, tr("返回"), false, Some(w), 38.0).clicked();
                ui.label(small(if cfg!(windows) { tr("只保存在这台电脑的 Windows 凭据管理器里") } else { tr("只在这次运行期间保留") }, l.dim));
                ui.horizontal(|ui| {
                    if ui.link(small(tr("去 Console 创建"), l.accent)).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(guide::KEYS));
                    }
                    guide::hint(ui, guide::Guide::Key);
                });
                if back {
                    self.problem.clear();
                } else if go {
                    self.key_box = Some(k.clone());
                    self.use_key(k.trim());
                    if self.login == Login::Missing {
                        self.get_claude(None);
                    }
                } else {
                    self.key_box = Some(k);
                }
            } else {
                title(ui, if self.talk() { tr("登录后开始聊天") } else { tr("登录后开始写代码") }, tr("使用你的 Claude 账号，或 API Key"));
                if button(ui, Some(Icon::Globe), tr("使用 Google 继续"), true, Some(w), 42.0).clicked() {
                    self.sign_in(Way::Account);
                }
                if let Some(mut e) = self.email.take() {
                    let r = ui.add(egui::TextEdit::singleline(&mut e).hint_text(RichText::new(tr("你的邮箱")).color(l.dim)).desired_width(w).margin(vec2(12.0, 10.0)));
                    if e.is_empty() && !r.has_focus() {
                        r.request_focus();
                    }
                    let ok = e.contains('@') && !e.trim().starts_with('-');
                    let go = ui.add_enabled_ui(ok, |ui| button(ui, Some(Icon::Mail), tr("使用这个邮箱继续"), false, Some(w), 40.0)).inner.clicked();
                    let enter = ok && r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    self.email = Some(e);
                    if go || enter {
                        self.sign_in(Way::Account);
                    }
                } else if button(ui, Some(Icon::Mail), tr("使用邮箱继续"), false, Some(w), 40.0).clicked() {
                    self.email = Some(String::new());
                }
                if button(ui, Some(Icon::Shield), tr("使用公司 SSO"), false, Some(w), 40.0).clicked() {
                    self.sign_in(Way::Sso);
                }
                ui.add_space(4.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
                let st = Stroke::new(1.0_f32, l.line);
                ui.painter().hline(r.left()..=r.center().x - 18.0, r.center().y, st);
                ui.painter().hline(r.center().x + 18.0..=r.right(), r.center().y, st);
                ui.painter().text(r.center(), Align2::CENTER_CENTER, tr("或"), FontId::proportional(12.0), l.dim);
                ui.add_space(4.0);
                if button(ui, Some(Icon::Key), tr("使用 API Key"), false, Some(w), 40.0).clicked() {
                    self.problem.clear();
                    self.key_box = Some(String::new());
                }
                if button(ui, Some(Icon::Chart), tr("使用 Console 账号（按量付费）"), false, Some(w), 40.0).clicked() {
                    self.sign_in(Way::Console);
                }
                if button(ui, Some(Icon::Right), tr("不登录，先进去"), false, Some(w), 40.0).clicked() {
                    self.go_in();
                }
                ui.add_space(4.0);
                let t = if self.talk() { tr("用账号登录需要付费套餐。免费账号可以先进去，再接 API。聊天记录存在这台电脑上，和 claude.ai 不互通。") } else { tr("登录在浏览器的官方页面完成，Rusel 不会看到你的密码。用账号登录需要付费套餐，免费账号可以先进去，再接 API。") };
                ui.label(small(t, l.dim).line_height(Some(18.0)));
                if self.login == Login::Missing {
                    ui.label(small(tr("第一次登录会自动下载官方的 Claude Code，三百多 MB。"), l.dim));
                }
                self.other_line(ui);
                if self.talk() && ui.link(small(tr("免费账号？用官方网页聊天"), l.accent)).clicked() {
                    self.use_rust_chat(false);
                }
            }
            if !self.problem.is_empty() {
                ui.label(RichText::new(&self.problem).size(13.0).color(l.red));
            }
        });
        if full.bottom() - r.bottom() > 36.0 {
            let at = Rect::from_min_max(pos2(full.left(), full.bottom() - 30.0), full.max);
            ui.scope_builder(UiBuilder::new().max_rect(at).layout(egui::Layout::top_down(egui::Align::Center)), about::signature);
        }
        let new = got.response.rect.height() + 60.0;
        if (new - h).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, new));
            ui.ctx().request_repaint();
        }
    }

    /// Lines, below the sign-in choices.
    fn other_line(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let have = self.usable_lines();
        let link = ui.link(small(tr("用其他线路，比如 OpenAI、DeepSeek（实验）"), l.accent));
        if have.is_empty() {
            if link.clicked() {
                self.problem.clear();
                self.lines.draft = Some(Default::default());
            }
            return;
        }
        egui::Popup::menu(&link).show(|ui| {
            ui.set_width(240.0);
            for (id, name) in have {
                if choice(ui, false, &name, "") {
                    self.use_line(&id);
                }
            }
            ui.separator();
            if choice(ui, false, tr("添加线路…"), "") {
                self.lines.draft = Some(Default::default());
            }
        });
    }

    // ---- side ----

    fn side(&mut self, ui: &mut Ui, asks: &mut Vec<shell::Ask>) {
        let l = look(ui);
        ui.spacing_mut().item_spacing.y = 2.0;
        let bottom = Rect::from_min_max(pos2(ui.max_rect().left(), ui.max_rect().bottom() - 84.0), ui.max_rect().max);
        let talk = self.talk();
        let folder = if talk { Some(store::talk_dir()) } else { self.chat().map(|c| c.dir.clone()) };
        if row(ui, Some(Icon::Plus), tr("新对话"), false, 40.0).on_hover_text("Ctrl+N").clicked() {
            match folder {
                Some(d) => self.new_chat(d),
                None => self.new_code_chat(),
            }
        }
        if !talk && row(ui, Some(Icon::Folder), tr("打开文件夹…"), false, 0.0).on_hover_text("Ctrl+Shift+O").clicked() {
            self.pick_folder();
        }
        if talk && row(ui, Some(Icon::Globe), tr("换回官方网页"), false, 0.0).on_hover_text(tr("在 claude.ai 的官方页面里聊天")).clicked() {
            self.use_rust_chat(false);
        }
        let text = if self.importing { tr("正在读取聊天记录…") } else { tr("导入聊天记录…") };
        let r = row(ui, Some(Icon::Import), text, false, 30.0).on_hover_text(tr("把从 claude.ai 导出的聊天放进左边的列表"));
        let end = Rect::from_center_size(pos2(r.rect.right() - 18.0, r.rect.center().y), vec2(28.0, 28.0));
        ui.scope_builder(UiBuilder::new().max_rect(end), |ui| guide::hint(ui, guide::Guide::Chats));
        if r.clicked() && !self.importing {
            self.pick_import();
        }
        if row(ui, Some(Icon::Plug), tr("技能和插件"), false, 0.0).on_hover_text(tr("在输入框里打 / 就能用")).clicked() {
            self.open_settings(settings::Page::Skills);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(26.0, 28.0), Sense::hover());
            icon(ui.painter(), pos2(r.left() + 17.0, r.center().y), 14.0, Icon::Search, l.dim);
            ui.add(egui::TextEdit::singleline(&mut self.find).id(egui::Id::new("find")).hint_text(RichText::new(tr("搜索对话")).color(l.dim)).frame(egui::Frame::NONE).desired_width(f32::INFINITY).margin(vec2(2.0, 5.0)));
        });
        ui.add_space(4.0);
        let more = self.update_room();
        let list = Rect::from_min_max(ui.cursor().min, pos2(ui.max_rect().right(), bottom.top() - 6.0 - more));
        if more > 0.0 {
            self.update_card(ui, Rect::from_min_max(pos2(bottom.left() + 2.0, bottom.top() - more), pos2(bottom.right() - 2.0, bottom.top() - 8.0)), asks);
        }
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.history(ui));
        });
        ui.painter().hline(bottom.x_range(), bottom.top(), Stroke::new(1.0_f32, l.line));
        ui.scope_builder(UiBuilder::new().max_rect(bottom), |ui| {
            ui.add_space(8.0);
            let name = match &self.login { Login::LoggedIn(n) => n.clone(), _ => tr("未登录").into() };
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
            wash(ui, &resp, r, 9, l.soft, false);
            let c = pos2(r.left() + 20.0, r.center().y);
            ui.painter().circle_filled(c, 13.0, l.accent.gamma_multiply(0.22));
            let first = name.chars().next().unwrap_or('?').to_uppercase().to_string();
            ui.painter().text(c, Align2::CENTER_CENTER, first, bold(13.0), l.ink);
            let g = cut(ui, &name, FontId::proportional(14.0), l.ink, r.width() - 72.0);
            ui.painter().galley(pos2(r.left() + 42.0, r.center().y - g.size().y / 2.0), g, l.ink);
            icon(ui.painter(), pos2(r.right() - 16.0, r.center().y), 16.0, Icon::Gear, l.dim);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("账号和设置")));
            self.account_menu(&resp);
            let mb = |b: u64| (b + 524_288) / 1_048_576;
            let t = if self.mem.1 > 0 { tf!("界面 {} MB，Claude Code {} MB", mb(self.mem.0), mb(self.mem.1)) } else { tf!("界面 {} MB，Claude Code 已休眠", mb(self.mem.0)) };
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(small(t, l.dim)).on_hover_text(tr("Claude Code 的数字包含它正在运行的命令。空闲 3 分钟后它会休眠，下一条消息自动唤醒。"));
            });
        });
    }

    fn account_menu(&mut self, at: &egui::Response) {
        egui::Popup::menu(at).show(|ui| {
            ui.set_width(200.0);
            use settings::Page;
            self.account_entries(ui);
            let near = if self.with_claude() { (Page::Tools, tr("连接器")) } else { (Page::Account, tr("连接")) };
            for (p, t) in [(Page::General, tr("设置")), (Page::Persona, tr("人格")), (Page::Memory, tr("记忆")), (Page::Skills, tr("技能和插件")), near, (Page::Usage, tr("用量"))] {
                if choice(ui, false, t, "") {
                    self.open_settings(p);
                }
            }
            ui.separator();
            if choice(ui, false, tr("键盘快捷键"), "") {
                self.keys = true;
            }
            if choice(ui, false, if self.sh.via().is_some() { tr("停用线路，换回官方") } else if self.sh.key.is_some() { tr("移除 API Key") } else if self.sh.out { tr("登录或连接 API") } else { tr("退出登录") }, "") {
                if self.sh.out { self.signing = true } else { self.sign_out() }
            }
        });
    }

    fn set_think(&mut self, v: u8) {
        self.sh.saved.think = Some(v);
        self.sh.saved.save();
    }

    // ---- right panel ----

    fn panel_view(&mut self, ui: &mut Ui, p: Panel) {
        let l = look(ui);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let back = ui.painter().add(egui::Shape::Noop);
            for (v, t) in [(Panel::Changes, tr("改动")), (Panel::Tasks, tr("任务")), (Panel::Tools, tr("连接器")), (Panel::Usage, tr("用量"))] {
                if self.talk() && matches!(v, Panel::Changes | Panel::Tasks) {
                    continue;
                }
                let on = v == p;
                let g = ui.painter().layout_no_wrap(t.into(), if on { bold(13.0) } else { FontId::proportional(13.0) }, if on { l.ink } else { l.dim });
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 28.0), Sense::click());
                if on {
                    let b = motion::thumb(ui, egui::Id::new("panel tab"), ui.max_rect().left(), r);
                    ui.painter().set(back, egui::Shape::rect_filled(b, 8, l.soft));
                } else {
                    wash(ui, &resp, r, 8, l.soft, false);
                }
                ui.painter().galley(r.center() - g.size() / 2.0, g, l.ink);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t));
                if resp.clicked() {
                    self.open_panel(v);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, 28.0, tr("收起")).clicked() {
                    self.panel = None;
                }
            });
        });
        ui.add_space(8.0);
        let width = ui.available_width();
        let v = motion::page(ui.ctx(), "panel page", p as u8);
        fade_in(ui, v, vec2(0.0, 6.0), |ui| egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_width(width);
            match p {
                Panel::Changes => self.changes_view(ui),
                Panel::Tasks => {
                    let t = self.chat().map(|c| c.todos.clone()).unwrap_or_default();
                    if t.is_empty() {
                        ui.label(RichText::new(tr("Claude 把工作拆成步骤后，会列在这里。")).size(13.5).color(l.dim));
                    }
                    for (t, st) in t {
                        ui.horizontal_top(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
                            match st {
                                2 => icon(ui.painter(), r.center(), 14.0, Icon::Check, l.green),
                                1 => { ui.painter().circle_filled(r.center(), 4.0, l.accent); }
                                _ => { ui.painter().circle_stroke(r.center(), 4.0, Stroke::new(1.3_f32, l.dim)); }
                            }
                            ui.add(egui::Label::new(RichText::new(t).size(14.0).color(if st == 2 { l.dim } else { l.ink })).wrap());
                        });
                    }
                }
                Panel::Tools => self.tools_view(ui),
                Panel::Usage => self.usage_view(ui),
            }
        }));
    }

    fn open_panel(&mut self, p: Panel) {
        self.panel = Some(p);
        self.ask_panel(p);
    }

    /// Asks for what the panel shows.
    fn ask_panel(&mut self, p: Panel) {
        let ask = match p { Panel::Tools => "mcp_status", Panel::Usage => "get_usage", _ => "" };
        if p == Panel::Changes {
            if let Some(d) = self.chat().map(|c| c.dir.clone()) { self.load_changes(d) }
        } else if !ask.is_empty() {
            let n = self.now;
            if let Some(c) = self.chats.iter_mut().find(|c| Some(c.no) == n) {
                c.request(&self.sh, ask, json!({}));
                if p == Panel::Usage { c.request(&self.sh, "get_context_usage", json!({})) }
            }
        }
    }

    fn changes_view(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let quiet = |ui: &mut Ui, t: &str| { ui.label(RichText::new(t).size(13.5).color(l.dim)); };
        let Some(all) = &self.changes else {
            return quiet(ui, tr("这个文件夹没有用 Git，看不到整体改动。每次修改的内容可以在对话里点开。"));
        };
        if all.is_empty() {
            return quiet(ui, tr("没有未提交的改动。"));
        }
        let mut refer = None;
        for c in all {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
            let on = self.open_change.as_ref() == Some(&c.path);
            wash(ui, &resp, r, 8, l.soft, on);
            let v = follow(ui.ctx(), ui.id().with(("change", &c.path)), on);
            arrow(ui.painter(), pos2(r.left() + 12.0, r.center().y), 12.0, v, l.dim);
            let n = ui.painter().text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, format!("−{}", c.del), FontId::proportional(12.0), l.red);
            let n = ui.painter().text(pos2(n.left() - 6.0, r.center().y), Align2::RIGHT_CENTER, format!("+{}", c.add), FontId::proportional(12.0), l.green);
            let g = cut(ui, &c.path, FontId::proportional(13.5), l.ink, n.left() - r.left() - 34.0);
            ui.painter().galley(pos2(r.left() + 26.0, r.center().y - g.size().y / 2.0), g, l.ink);
            if resp.on_hover_text(&c.path).clicked() {
                self.open_change = (!on).then(|| c.path.clone());
            }
            if on {
                fade_in(ui, v, vec2(0.0, -6.0), |ui| code_box(ui, &c.path, 420.0, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let wide = ui.available_width().max(c.lines.iter().map(|x| x.2.chars().count()).max().unwrap_or(0).min(300) as f32 * 8.0 + 50.0);
                        for (k, n, t) in &c.lines {
                            let (r, resp) = ui.allocate_exact_size(vec2(wide, 18.0), Sense::click());
                            if !ui.is_rect_visible(r) {
                                continue;
                            }
                            if *k == '@' {
                                ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0_f32, l.line));
                                continue;
                            }
                            let bg = match k { '+' => l.add, '-' => l.del, _ => empty() };
                            ui.painter().rect_filled(r, 0, if resp.hovered() { l.soft } else { bg });
                            if *k != '-' {
                                ui.painter().text(pos2(r.left() + 28.0, r.center().y), Align2::RIGHT_CENTER, n, FontId::monospace(11.0), l.dim);
                            }
                            let text: String = t.replace('\t', "    ").chars().take(300).collect();
                            ui.painter().text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, text, FontId::monospace(12.0), l.ink);
                            if resp.on_hover_text(tr("点一下，对这一行提意见")).clicked() {
                                refer = Some(format!("{}:{n} ", c.path));
                            }
                        }
                    });
                }));
            }
        }
        if let (Some(t), Some(c)) = (refer, self.chat()) {
            if !c.input.is_empty() && !c.input.ends_with(char::is_whitespace) { c.input.push('\n') }
            c.input += &t;
            c.focus = true;
        }
    }

    fn tools_view(&mut self, ui: &mut Ui) {
        let l = look(ui);
        if self.chat().is_none() {
            ui.label(RichText::new(tr("先打开一个项目文件夹，或到“聊天”里看。")).size(13.5).color(l.dim));
            return;
        }
        let mine = self.with_claude();
        let list = self.chat().and_then(|c| c.mcp.clone()).and_then(|v| v["mcpServers"].as_array().cloned());
        match &list {
            None if self.sh.out => { ui.label(RichText::new(tr("登录或接上 API 以后，这里才有内容。")).size(13.5).color(l.dim)); }
            None => { ui.label(RichText::new(tr("正在读取…")).size(13.5).color(l.dim)); }
            Some(v) if v.is_empty() && !mine => { ui.label(RichText::new(tr("还没有连接器。这里显示这台电脑上配置的 MCP 服务。")).size(13.5).color(l.dim)); }
            Some(v) if v.is_empty() => { ui.label(RichText::new(tr("还没有连接器。在 claude.ai 里连上 GitHub、Slack 等应用后，新对话就能使用。")).size(13.5).color(l.dim)); }
            _ => {}
        }
        let mut ask = None;
        for s in list.into_iter().flatten() {
            let name = s["name"].as_str().unwrap_or("").to_string();
            let (t, c) = match s["status"].as_str().unwrap_or("") {
                "connected" => (tr("已连接"), l.green),
                "needs-auth" => (tr("需要登录"), l.accent),
                "pending" => (tr("正在连接"), l.dim),
                "disabled" => (tr("已关闭"), l.dim),
                _ => (tr("连接失败"), l.red),
            };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let g = cut(ui, &name, FontId::proportional(14.0), l.ink, 180.0);
                    ui.label(g);
                    ui.label(small(t, c));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let off = s["status"] == "disabled";
                    if button(ui, None, if off { tr("启用") } else { tr("停用") }, false, None, 28.0).clicked() {
                        ask = Some(("mcp_toggle", json!({"serverName": name, "enabled": off})));
                    }
                    if s["status"] == "failed" && button(ui, None, tr("重连"), false, None, 28.0).clicked() {
                        ask = Some(("mcp_reconnect", json!({"serverName": name})));
                    }
                });
            });
            ui.add_space(4.0);
        }
        ui.add_space(6.0);
        if !mine {
            settings::note(ui, tr("GitHub、Slack 等 claude.ai 的连接器要登录 Claude 账号才有。自己的 MCP 服务可以在终端里用 claude mcp add 添加，任何模型都能用。"));
        } else if button(ui, Some(Icon::Globe), tr("在浏览器里添加连接器"), false, None, 32.0).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab("https://claude.ai/customize/connectors"));
        }
        if let Some((k, v)) = ask {
            let n = self.now;
            if let Some(c) = self.chats.iter_mut().find(|c| Some(c.no) == n) {
                c.request(&self.sh, k, v);
                c.request(&self.sh, "mcp_status", json!({}));
            }
        }
    }

    // ---- frame ----

    fn bar(&mut self, ui: &mut Ui, r: Rect, title_from: f32, asks: &mut Vec<shell::Ask>) {
        let l = if self.sh.saved.web_view { page_look(shell::App::dark(self)) } else { look(ui) };
        let drag = ui.interact(r, ui.id().with("bar"), Sense::click_and_drag());
        if drag.drag_started_by(egui::PointerButton::Primary) {
            asks.push(shell::Ask::Drag);
        }
        if drag.double_clicked() {
            asks.push(shell::Ask::Max);
        }
        let ctl = Rect::from_min_max(pos2(r.right() - 126.0, r.top()), pos2(r.right(), r.top() + 36.0));
        for (i, (ic, tip, a)) in [(Icon::Min, tr("最小化"), shell::Ask::Min), (Icon::Max, tr("最大化"), shell::Ask::Max), (Icon::Close, tr("关闭"), shell::Ask::Close)].into_iter().enumerate() {
            let b = Rect::from_min_size(ctl.min + vec2(42.0 * i as f32, 0.0), vec2(42.0, 36.0));
            let resp = ui.interact(b, ui.id().with(tip), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
            let red = i == 2;
            let v = wash(ui, &resp, b, 0, if red { egui::Color32::from_rgb(196, 43, 28) } else { l.soft }, false);
            icon(ui.painter(), b.center(), 14.0, ic, if red { mix(l.dim, egui::Color32::WHITE, v) } else { l.dim });
            if resp.clicked() {
                asks.push(a);
            }
        }
        // The switch stands alone: the page shows its own logo, and so does the sign-in card.
        let y = if self.sh.saved.web_view { r.center().y } else { r.center().y + 8.0 };
        self.switch(ui, pos2(r.left() + 20.0, y), &l);
        if self.sh.saved.web_view {
            // Same size and colours as the window buttons next to it.
            let b = Rect::from_min_size(pos2(ctl.left() - 44.0, r.top()), vec2(42.0, 36.0));
            let resp = ui.interact(b, ui.id().with("export"), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("导出聊天记录")));
            wash(ui, &resp, b, 0, l.soft, false);
            icon(ui.painter(), b.center(), 15.0, Icon::Export, l.dim);
            let g = ui.painter().layout_no_wrap(tr("换成 Rust 界面").into(), FontId::proportional(13.0), l.dim);
            let w = g.size().x + 20.0;
            let b = Rect::from_min_size(pos2(b.left() - w - 4.0, r.top() + 5.0), vec2(w, 26.0));
            let to = ui.interact(b, ui.id().with("rust chat"), Sense::click());
            to.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("换成 Rust 界面")));
            wash(ui, &to, b, 7, l.soft, false);
            ui.painter().galley(b.center() - g.size() / 2.0, g, l.dim);
            if to.clicked() {
                self.use_rust_chat(true);
            }
            // What stays of the note once it was closed.
            if self.sh.saved.web_note_read {
                let from = r.left() + 150.0;
                let g = cut(ui, tr("网页账户，和 Rusel 的设置、API 不同步"), FontId::proportional(12.5), l.dim, b.left() - from - 14.0);
                ui.painter().galley(pos2(from, r.center().y - g.size().y / 2.0), g, l.dim);
            }
            // No tooltip: it would open under the page, which covers everything below the bar.
            if resp.clicked() {
                self.open_claude(ui.ctx(), import::EXPORT_PAGE);
            }
        }
        if self.sh.saved.web_view || self.at_door() {
            return;
        }
        if self.set.is_some() {
            return;
        }
        // At the end of the list, or next to the switch when the list is folded away.
        let folded = self.sh.saved.side_hidden || self.tight;
        let at = pos2(if folded { r.left() + 160.0 } else { r.left() + SIDE - 26.0 }, y);
        let b = Rect::from_center_size(at, vec2(30.0, 30.0));
        let tip = if folded { tr("展开左侧栏（Ctrl+Shift+B）") } else { tr("收起左侧栏（Ctrl+Shift+B）") };
        if icon_button(&mut ui.new_child(UiBuilder::new().id_salt("fold").max_rect(b)), Icon::Fold, 30.0, tip).clicked() {
            self.fold_side();
        }
        if folded {
            let b = b.translate(vec2(34.0, 0.0));
            if icon_button(&mut ui.new_child(UiBuilder::new().id_salt("new").max_rect(b)), Icon::Plus, 30.0, tr("新对话（Ctrl+N）")).clicked() {
                let d = if self.talk() { Some(store::talk_dir()) } else { self.chat().map(|c| c.dir.clone()) };
                match d { Some(d) => self.new_chat(d), None => self.new_code_chat() }
            }
        }
        let Some((title, dir)) = self.chat().map(|c| (if c.title.is_empty() { tr("新对话").into() } else { c.title.clone() }, c.dir.clone())) else { return };
        let tools = Rect::from_min_max(pos2(ctl.left() - 136.0, r.top()), pos2(ctl.left() - 8.0, r.top() + 36.0));
        let talk = self.talk();
        let branch = self.branch.clone().map(|b| format!("{}  {b}", place::title(&dir)));
        let mut sub = if talk { String::new() } else { branch.unwrap_or_else(|| place::title(&dir)) };
        // A folder with an account of its own says so.
        let id = self.sh.account_for(&dir);
        if self.with_claude() && id != self.sh.saved.account { sub += &format!("  ·  {}", self.sh.account_name(id)) }
        let g = cut(ui, &title, bold(14.0), l.ink, (tools.left() - title_from - 40.0) * 0.6);
        let x = title_from + g.size().x + 12.0;
        // Level with the switch when nothing separates them.
        let mid = if folded { y } else { r.top() + 19.0 };
        ui.painter().galley(pos2(title_from, mid - g.size().y / 2.0), g, l.ink);
        let g = cut(ui, &sub, FontId::proportional(12.5), l.dim, tools.left() - x - 12.0);
        ui.painter().galley(pos2(x, mid + 0.5 - g.size().y / 2.0), g, l.dim);
        ui.scope_builder(UiBuilder::new().max_rect(tools).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, Icon::Side, 30.0, if talk { tr("连接器和用量（Ctrl+B）") } else { tr("改动、任务、连接器和用量（Ctrl+B）") }).clicked() {
                self.toggle_panel();
            }
            if !talk && icon_button(ui, Icon::Terminal, 30.0, tr("在这个文件夹打开终端")).clicked() {
                match place::far(&dir) { Some(f) => _ = f.machine.terminal(false, &f.dir), None => open_terminal(&dir) }
            }
            if !talk && !place::is_far(&dir) && icon_button(ui, Icon::Folder, 30.0, tr("打开文件夹位置")).clicked() {
                reveal(&dir);
            }
        });
    }

    /// Shows another claude.ai page in the official chat page's place. Only for use from that page:
    /// Rusel's own screens open the browser, so they are never swapped for the page.
    fn open_claude(&mut self, ctx: &egui::Context, url: &str) {
        if cfg!(windows) {
            self.web_goto = Some(url.into());
            ctx.request_repaint();
        } else {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
    }

    /// Plain chat is on screen (or would be, behind the claude.ai page).
    fn talk(&self) -> bool {
        !self.sh.saved.code_view
    }

    /// Chat and code each keep their own open conversation.
    fn show(&mut self, code: bool, web: bool) {
        self.set = None;
        if !web && code != self.sh.saved.code_view {
            self.sh.saved.code_view = code;
            std::mem::swap(&mut self.now, &mut self.parked);
            self.find.clear();
            if !code && matches!(self.panel, Some(Panel::Changes | Panel::Tasks)) {
                self.panel = None;
            }
        }
        self.sh.saved.web_view = web;
        self.sh.saved.save();
        if !web {
            if let Some(p) = self.panel { self.open_panel(p) }
            if let Some(c) = self.chat() { c.focus = true }
        }
    }

    /// Which screen "chat" means: Rusel's own, or the claude.ai page.
    fn use_rust_chat(&mut self, on: bool) {
        self.sh.saved.rust_chat = on;
        self.show(false, !on);
    }

    /// Chat or code, at the left of the title bar. `at` is the switch's left middle.
    fn switch(&mut self, ui: &mut Ui, at: egui::Pos2, l: &Look) {
        let (w, h) = (56.0, 26.0);
        let all = Rect::from_min_size(at - vec2(0.0, h / 2.0), vec2(w * 2.0 + 4.0, h));
        ui.painter().rect(all, 9, l.soft, Stroke::new(1.0_f32, l.line), egui::StrokeKind::Inside);
        let now = (self.sh.saved.code_view && !self.sh.saved.web_view) as usize;
        let b = motion::thumb(ui, ui.id().with("switch"), all.left(), Rect::from_min_size(all.min + vec2(2.0 + w * now as f32, 2.0), vec2(w, h - 4.0)));
        ui.painter().rect(b, 7, l.menu, Stroke::new(1.0_f32, l.line), egui::StrokeKind::Inside);
        for (i, t) in [tr("聊天"), tr("代码")].into_iter().enumerate() {
            let b = Rect::from_min_size(all.min + vec2(2.0 + w * i as f32, 2.0), vec2(w, h - 4.0));
            let on = i == now;
            let resp = ui.interact(b, ui.id().with(("switch", i)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, t));
            if !on { wash(ui, &resp, b, 7, l.soft, false); }
            let font = if on { bold(13.0) } else { FontId::proportional(13.0) };
            ui.painter().text(b.center(), Align2::CENTER_CENTER, t, font, if on { l.ink } else { l.dim });
            if resp.clicked() && (!on || self.set.is_some()) {
                self.show(i == 1, i == 0 && !self.sh.saved.rust_chat);
            }
        }
    }

    /// Under the chat page: shown while it loads, or when it could not open.
    fn chat_view(&mut self, ui: &mut Ui, r: Rect) {
        let l = page_look(shell::App::dark(self));
        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_center_size(r.center(), vec2(440.0_f32.min(r.width() - 40.0), 260.0))).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
            let (m, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
            mark(ui, m.center(), 44.0);
            ui.add_space(8.0);
            match self.web_error.clone() {
                None => {
                    ui.label(RichText::new(tr("正在打开 Claude")).font(bold(20.0)));
                    ui.label(RichText::new(tr("这是官方的 claude.ai 页面，在里面登录即可。")).size(14.0).color(l.dim));
                }
                Some(e) => {
                    ui.label(RichText::new(tr("聊天页面没能打开")).font(bold(20.0)));
                    ui.label(RichText::new(e).size(13.5).color(l.dim).line_height(Some(20.0)));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let width = if cfg!(windows) { 96.0 + 8.0 + 160.0 } else { 160.0 };
                        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
                        if cfg!(windows) && button(ui, None, tr("重试"), true, Some(96.0), 36.0).clicked() {
                            self.web_retry = true;
                        }
                        if button(ui, Some(Icon::Globe), tr("在浏览器里打开"), false, Some(160.0), 36.0).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(web::HOME));
                        }
                    });
                }
            }
        });
    }

    /// Says that the page has an account and settings of its own. It cannot lie on the page, which covers everything.
    fn web_note(&mut self, ui: &mut Ui, r: Rect, l: &Look) {
        let (frame, divider) = frame_colors(shell::App::dark(self));
        ui.painter().rect_filled(r, 0, frame);
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0_f32, divider));
        icon(ui.painter(), pos2(r.left() + 26.0, r.center().y), 14.0, Icon::Info, l.dim);
        let g = cut(ui, tr("这里是官方 claude.ai 网页：账户、订阅、设置、聊天记录和 API 都与 Rusel 分开，不会同步。"), FontId::proportional(12.5), l.ink, r.width() - 90.0);
        ui.painter().galley(pos2(r.left() + 40.0, r.center().y - g.size().y / 2.0), g, l.ink);
        let b = Rect::from_center_size(pos2(r.right() - 24.0, r.center().y), vec2(28.0, 28.0));
        let resp = ui.interact(b, ui.id().with("note read"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("知道了")));
        wash(ui, &resp, b, 7, l.soft, false);
        icon(ui.painter(), b.center(), 13.0, Icon::Close, l.dim);
        if resp.clicked() {
            self.sh.saved.web_note_read = true;
            self.sh.saved.save();
        }
    }

    fn fold_side(&mut self) {
        // Hidden only to make room for the panel: the list comes back in its place.
        if std::mem::take(&mut self.tight) {
            self.panel = None;
            if !self.sh.saved.side_hidden { return }
        }
        self.sh.saved.side_hidden = !self.sh.saved.side_hidden;
        self.sh.saved.save();
    }

    fn toggle_panel(&mut self) {
        if self.panel.is_some() { self.panel = None } else { self.open_panel(if self.talk() { Panel::Usage } else { Panel::Changes }) }
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        let hit = |m: Modifiers, k: Key| ui.input_mut(|i| i.consume_key(m, k));
        let talk = self.talk();
        if !talk && hit(Modifiers::CTRL | Modifiers::SHIFT, Key::O) { self.pick_folder() }
        if hit(Modifiers::CTRL, Key::N) {
            if let Some(d) = self.chat().map(|c| c.dir.clone()) { self.new_chat(d) }
        }
        if hit(Modifiers::CTRL, Key::O) { self.set_think((self.sh.saved.thinking() + 1) % 3) }
        // First, because the shorter one would take it too.
        if hit(Modifiers::CTRL | Modifiers::SHIFT, Key::B) { self.fold_side() }
        if hit(Modifiers::CTRL, Key::B) { self.toggle_panel() }
        if hit(Modifiers::CTRL, Key::Slash) { self.keys = !self.keys }
        if hit(Modifiers::CTRL, Key::K) {
            if self.sh.saved.side_hidden || self.tight { self.fold_side() }
            ui.memory_mut(|m| m.request_focus(egui::Id::new("find")));
        }
        if !talk && hit(Modifiers::SHIFT, Key::Tab) {
            let n = self.now;
            if let Some(c) = self.chats.iter_mut().find(|c| Some(c.no) == n) {
                let next = match c.mode.as_str() { "acceptEdits" => "plan", "plan" => "default", _ => "acceptEdits" };
                c.set_mode(&mut self.sh, next);
            }
        }
    }

    fn keys_view(&mut self, ui: &Ui) {
        let l = look(ui);
        let r = egui::Modal::new("keys".into()).frame(egui::Frame::popup(ui.style()).inner_margin(22).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.label(RichText::new(tr("键盘快捷键")).font(bold(16.0)));
            ui.add_space(6.0);
            for (k, t) in [("Enter", tr("发送")), ("Shift+Enter", tr("换行")), ("Esc", tr("停止这一轮")), ("Shift+Tab", tr("切换权限模式")), ("Tab", tr("采用建议的下一句")), ("Ctrl+N", tr("新对话")), ("Ctrl+Shift+O", tr("打开文件夹")), ("Ctrl+K", tr("搜索对话")), ("Ctrl+B", tr("右侧面板")), ("Ctrl+Shift+B", tr("左侧栏")), ("/", tr("命令和技能")), ("Ctrl+O", tr("切换思考过程的显示")), ("Ctrl+/", tr("这个列表"))] {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t).size(14.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(k).size(13.0).color(l.dim)));
                });
            }
        });
        if r.should_close() {
            self.keys = false;
        }
    }
}

fn empty() -> egui::Color32 {
    egui::Color32::TRANSPARENT
}

fn state(busy: bool, asks: bool, unread: bool) -> u8 {
    if asks { 2 } else if busy { 1 } else if unread { 3 } else { 0 }
}

fn ago(t: SystemTime) -> String {
    let m = t.elapsed().map_or(0, |d| d.as_secs() / 60);
    match m { 0 => tr("刚刚").into(), 1..=59 => tf!("{} 分钟", m), 60..=1439 => tf!("{} 小时", m / 60), _ => tf!("{} 天", m / 1440) }
}

fn reveal(d: &std::path::Path) {
    let _ = Command::new(if cfg!(windows) { "explorer.exe" } else { "xdg-open" }).arg(d).spawn();
}

/// Opens a text file in the program the system uses for it; Windows may have none for .md.
fn open_file(p: &std::path::Path) {
    let _ = Command::new(if cfg!(windows) { "notepad.exe" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(p).spawn();
}

fn open_terminal(d: &std::path::Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if Command::new("wt.exe").arg("-d").arg(d).spawn().is_err() {
            let _ = Command::new("powershell.exe").current_dir(d).creation_flags(0x0000_0010).spawn();
        }
    }
    #[cfg(not(windows))]
    let _ = Command::new("x-terminal-emulator").current_dir(d).spawn();
}

impl App {
    fn screen(&mut self, ui: &mut Ui) -> Vec<shell::Ask> {
        let mut asks = vec![];
        let ctx = ui.ctx().clone();
        ctx.set_theme(if shell::App::dark(self) { egui::Theme::Dark } else { egui::Theme::Light });
        let focused = ctx.input(|i| i.focused);
        self.poll(&mut asks, focused);
        let l = look_for(shell::App::dark(self));
        ui.style_mut().visuals = ctx.style_of(ctx.theme()).visuals.clone();
        let full = ctx.content_rect();
        let bar = Rect::from_min_size(full.min, vec2(full.width(), BAR));
        ui.painter().rect_stroke(full, 0, Stroke::new(1.0_f32, l.line), egui::StrokeKind::Inside);

        if self.sh.saved.web_view {
            let l = page_look(shell::App::dark(self));
            let (frame, divider) = frame_colors(shell::App::dark(self));
            let bar = bar.with_max_y(full.top() + CHAT_BAR);
            ui.painter().rect_filled(full, 0, page_color(shell::App::dark(self)));
            // The title bar and the resize band left of the page continue the page's sidebar.
            ui.painter().rect_filled(full.with_max_x(full.left() + 5.0), 0, frame);
            ui.painter().rect_filled(bar, 0, frame);
            ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0_f32, divider));
            ui.painter().rect_stroke(full, 0, Stroke::new(1.0_f32, l.line), egui::StrokeKind::Inside);
            self.bar(ui, bar, 0.0, &mut asks);
            let mut page = full.with_min_y(bar.bottom());
            if !self.sh.saved.web_note_read {
                self.web_note(ui, page.with_max_y(page.top() + NOTE), &l);
                page.min.y += NOTE;
            }
            self.chat_view(ui, page);
            self.news_view(ui);
            self.setup_view(ui, &mut asks);
            self.link_view(ui);
            self.desktop_view(ui);
            self.tray_view(ui, &mut asks);
            return asks;
        }
        self.sh.out = !self.connected();
        self.signing &= self.sh.out;
        if self.at_door() {
            self.bar(ui, bar, 0.0, &mut asks);
            let v = motion::page(&ctx, "door", (std::mem::discriminant(&self.login), self.installing, self.install.is_some(), self.signing, self.sign.is_some()));
            ui.scope_builder(UiBuilder::new().max_rect(full.with_min_y(full.top() + 36.0)), |ui| fade_in(ui, v, vec2(0.0, 8.0), |ui| self.login_view(ui)));
            self.line_dialog(ui);
            self.models_dialog(ui);
            guide::view(ui);
            self.link_view(ui);
            self.desktop_view(ui);
            self.tray_view(ui, &mut asks);
            return asks;
        }
        self.shortcuts(ui);
        // A small window has no room for the list, the conversation and the panel at once.
        let wide = full.width() > 1000.0;
        self.tight = self.panel.is_some() && !wide && self.set.is_none();
        let side = Rect::from_min_max(full.min + vec2(10.0, 10.0), pos2(full.left() + SIDE, full.bottom() - 10.0));
        // Settings keep their list of pages.
        let folded = (self.sh.saved.side_hidden || self.tight) && self.set.is_none();
        let side = if folded { side.with_max_x(full.left() + 2.0) } else { side };
        // The list comes from the left and the panel from the right; what is between them follows.
        let v = motion::page(&ctx, "side", folded);
        if !folded { fade_in(ui, v, vec2(-12.0, 0.0), |ui| glass(ui, side, 16, &l)) }
        let right = if self.panel.is_some() { if wide { 350.0 } else { 0.0 } } else { 0.0 };
        self.bar(ui, bar, motion::slide(&ctx, egui::Id::new("title"), if folded { 220.0 } else { SIDE + 22.0 }) + full.left(), &mut asks);
        if !folded {
            ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_max(side.min + vec2(8.0, 44.0), side.max - vec2(8.0, 4.0))).id_salt("side"), |ui| {
                let v = v * motion::page(&ctx, "side page", (self.set.is_some(), self.talk()));
                fade_in(ui, v, vec2(-12.0, 0.0), |ui| if self.set.is_some() { self.settings_side(ui) } else { self.side(ui, &mut asks) });
            });
        }
        if self.bring.is_none() && self.news.is_empty() && !self.setup.open && !self.sh.out && !self.sh.saved.asked_memory {
            self.bring = Some(settings::Bring::Ask(memory::here()));
        }

        if self.chat().is_none() {
            if self.talk() { self.new_chat(store::talk_dir()) } else { self.new_code_chat() }
        }

        let mid = Rect::from_min_max(pos2(side.right() + 4.0, full.top() + BAR), pos2(full.right() - right, full.bottom()));
        let panel = Rect::from_min_max(pos2(full.right() - 350.0, full.top() + BAR), full.max - vec2(10.0, 10.0));
        let covered = self.panel.is_some() && !wide;
        let kind = if self.set.is_some() { 1 } else if self.ask_trust.is_some() && !self.talk() { 2 } else { 3 + self.talk() as u8 };
        let page = motion::page(&ctx, "page", (kind, self.set.is_some().then_some(self.page as u8)));
        let aside = motion::aside(&ctx, "middle", (folded, right > 0.0), mid.center().x);
        if self.set.is_some() {
            // Esc closes what is on top first, and a menu is gone once the page has been drawn.
            let below = egui::Popup::is_any_open(&ctx) || self.keep.ask.is_some() || self.accounts.drop.is_some();
            motion::moved(ui, mid, aside, |ui| fade_in(ui, page, vec2(0.0, 8.0), |ui| self.settings_view(ui, mid)));
            if !below && !guide::shown(&ctx) && self.bring.is_none() && self.persona_box.is_none() && self.skills.pick.is_none() && self.lines.draft.is_none() && !self.keys && ctx.memory(|m| m.focused().is_none()) && !egui::Popup::is_any_open(&ctx) && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.set = None;
            }
        } else if let Some(d) = self.ask_trust.clone().filter(|_| !self.talk()) {
            motion::moved(ui, mid, aside, |ui| fade_in(ui, page, vec2(0.0, 8.0), |ui| self.trust_view(ui, mid, d)));
        } else {
            let n = self.now;
            let chat = self.chats.iter_mut().find(|c| Some(c.no) == n);
            if let Some(c) = chat {
                for f in ctx.input(|i| i.raw.dropped_files.clone()) {
                    if let Some(p) = f.path { c.attach(&p) }
                }
                let over = ctx.input(|i| !i.raw.hovered_files.is_empty());
                let mid = if covered { mid.with_max_x(panel.left() - 6.0) } else { mid };
                ui.scope_builder(UiBuilder::new().max_rect(mid).id_salt("mid"), |ui| motion::moved(ui, mid, aside, |ui| fade_in(ui, page, vec2(0.0, 8.0), |ui| c.view(ui, &mut self.sh))));
                if over { chat::drop_here(ui, mid) }
                if c.busy && !guide::shown(&ctx) && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                    c.interrupt();
                }
            }
        }
        let slid = motion::page(&ctx, "panel", self.panel.is_some());
        if let Some(p) = self.panel {
            fade_in(ui, slid, vec2(14.0, 0.0), |ui| {
                glass(ui, panel, 16, &l);
                ui.scope_builder(UiBuilder::new().max_rect(panel.shrink(12.0)).id_salt("panel"), |ui| self.panel_view(ui, p));
            });
        }
        if self.set.is_none() { self.gauge_view(ui) }
        if self.keys {
            self.keys_view(ui);
        }
        if self.imports.is_some() {
            self.import_view(ui);
        }
        self.parts_view(ui);
        if self.bring.is_some() {
            self.bring_view(ui);
        }
        self.persona_dialog(ui);
        self.line_dialog(ui);
        self.models_dialog(ui);
        self.remove_view(ui);
        self.keep_view(ui);
        self.drop_view(ui);
        self.skills_dialog(ui);
        if let Some(w) = self.sh.want.take() {
            self.wanted(w);
        }
        self.spot_view(ui);
        self.news_view(ui);
        self.setup_view(ui, &mut asks);
        if std::mem::take(&mut self.setup.leave) { asks.push(shell::Ask::Quit) }
        self.link_view(ui);
        self.desktop_view(ui);
        self.tray_view(ui, &mut asks);
        if self.set.is_none() {
            self.skills.offers = None; // thousands of entries, wanted only on that page
        }
        guide::view(ui);
        if std::mem::take(&mut self.sh.manage) {
            let id = self.sh.saved.line.clone();
            self.pick_models(&id);
        }
        if let Some(how) = self.sh.connect.take() {
            self.connect(how);
        }
        if let Some(p) = self.sh.go.take() {
            self.open_settings(p);
        }
        asks
    }

}

impl shell::App for App {
    fn update(&mut self, ui: &mut Ui) -> Vec<shell::Ask> {
        motion::begin(ui.ctx(), self.sh.saved.motion);
        let asks = self.screen(ui);
        motion::end(ui.ctx());
        asks
    }

    fn away(&mut self, hidden: bool) {
        if hidden { self.update.unseen.get_or_insert_with(Instant::now); } else { self.update.unseen = None }
    }

    fn on_paste(&mut self) {
        if let Some(c) = self.chat() {
            c.paste_picture();
        }
        self.sh.ctx.request_repaint();
    }

    fn on_exit(&mut self) {
        for c in &mut self.chats {
            if let Some(e) = c.engine.take() {
                e.stop();
            }
        }
        if let Some(mut s) = self.sign.take() {
            engine::kill_tree(&mut s.child);
        }
        self.leave();
    }

    fn stay(&mut self) -> shell::Stay {
        self.on_close()
    }

    fn dark(&self) -> bool {
        self.sh.saved.dark.unwrap_or(self.system_dark)
    }

    fn backdrop(&self) -> Option<[u8; 3]> {
        let c = page_color(shell::App::dark(self));
        self.sh.saved.web_view.then_some([c.r(), c.g(), c.b()])
    }

    fn web(&self) -> Option<f32> {
        // The page covers everything below the bar, so it waits until the windows of a new start were read.
        (self.sh.saved.web_view && self.news.is_empty() && !self.setup.open && !self.away.ask && self.lines.link.is_none() && !self.desktop.ask).then_some(CHAT_BAR + if self.sh.saved.web_note_read { 0.0 } else { NOTE })
    }

    fn web_keep(&self) -> u32 {
        self.sh.saved.web_keep.unwrap_or(web::KEEP)
    }

    fn web_state(&mut self, alive: bool, error: Option<&str>) {
        if self.web_alive != alive || self.web_error.as_deref() != error {
            self.web_alive = alive;
            self.web_error = error.map(str::to_owned);
            self.sh.ctx.request_repaint();
        }
    }

    fn web_goto(&mut self) -> Option<String> {
        self.web_goto.take()
    }

    fn web_retry(&mut self) -> bool {
        std::mem::take(&mut self.web_retry)
    }
}

impl App {
    fn trust_view(&mut self, ui: &mut Ui, mid: Rect, d: PathBuf) {
        let l = look(ui);
        let r = Rect::from_center_size(mid.center(), vec2(440.0_f32.min(mid.width() - 20.0), 230.0));
        glass(ui, r, 18, &l);
        ui.scope_builder(UiBuilder::new().max_rect(r.shrink(26.0)), |ui| {
            ui.label(RichText::new(tr("信任这个文件夹吗？")).font(bold(18.0)));
            ui.label(cut(ui, &d.to_string_lossy(), FontId::monospace(12.5), l.dim, r.width() - 52.0));
            ui.add_space(6.0);
            ui.label(RichText::new(tr("Claude Code 会读取里面的文件，也可能运行项目自带的设置和钩子。不认识来源的项目不要打开。")).size(14.0).color(l.dim).line_height(Some(21.0)));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if button(ui, None, tr("信任并打开"), true, None, 36.0).clicked() {
                    self.ask_trust = None;
                    self.move_to(d);
                }
                if button(ui, None, tr("取消"), false, None, 36.0).clicked() {
                    self.ask_trust = None;
                }
            });
        });
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(update::TRY) {
        // Asked by the version before this one, see `update`.
        std::process::exit((args.get(1).map(String::as_str) != Some(update::VERSION)) as i32);
    }
    if setup::asked(&args) {
        return;
    }
    setup::refresh();
    update::tidy();
    i18n::choose("");
    if let Ok(exe) = std::env::current_exe() {
        // A second start brings up the first: two would overwrite each other's settings.
        let link = args.iter().find(|a| a.starts_with(link::START));
        if link.is_some_and(|l| tray::hand(&exe, l)) { return }
        if let Some(l) = link { tray::hit(tray::Hit::Link(l.clone())) }
        if tray::already(&exe, !args.iter().any(|a| a == setup::SMALL)) { return }
    }
    let icon = egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 };
    let view = egui::ViewportBuilder::default().with_title("Rusel").with_decorations(false).with_icon(icon).with_inner_size([1160.0, 780.0]).with_min_inner_size([860.0, 560.0]);
    if let Err(e) = shell::run(view, args.iter().any(|a| a == setup::SMALL), App::new) {
        rfd::MessageDialog::new().set_title(tr("Rusel 没能打开")).set_description(e).show();
        std::process::exit(1);
    }
}
