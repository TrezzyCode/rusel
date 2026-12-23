//! Several Claude accounts. Each one signs in through Claude Code itself, in a folder of its own that Claude Code
//! is pointed to with CLAUDE_CONFIG_DIR. Conversations, skills and settings are shared with the main folder, so a
//! conversation can go on with another account. Rusel never reads or copies a sign-in, and never changes accounts by itself.
use crate::chat::Shared;
use crate::engine::{self, Login, SignIn, Way};
use crate::i18n::tr;
use crate::settings::{line, note};
use crate::store;
use crate::theme::*;
use crate::{tf, App, Done};
use egui::{RichText, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    /// The name of its folder; the account Claude Code has without Rusel has none.
    pub id: String,
    pub email: String,
}

/// What of Claude Code's own folder every account uses.
const SHARED: [&str; 9] = ["projects", "skills", "plugins", "commands", "agents", "output-styles", "rules", "file-history", "plans"];
/// Files are copied before each start: a link to a file is lost when a program saves it anew.
const COPIED: [&str; 2] = ["CLAUDE.md", "settings.json"];

/// Percent left of the five hours and of the week.
pub type Left = [Option<u32>; 2];

pub enum Quota {
    Asking,
    Got(Instant, Left),
}

#[derive(Default)]
pub struct State {
    quota: BTreeMap<String, Quota>,
    pub adding: Option<(String, SignIn)>,
    said: Option<(String, bool)>,
    /// To be removed once the user says yes.
    pub drop: Option<Account>,
}

/// The folder of an account that isn't the main one.
pub fn home(id: &str) -> PathBuf {
    store::talk_dir().with_file_name("accounts").join(id)
}

fn is_link(p: &Path) -> bool {
    p.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink())
}

/// Lets `at` lead to the folder `to`. On Windows a junction, which needs no special rights.
fn link(to: &Path, at: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let o = engine::quiet(std::process::Command::new("cmd.exe").raw_arg(format!("/d /c mklink /J \"{}\" \"{}\"", at.display(), to.display()))).output()?;
        if at.join(".").is_dir() { Ok(()) } else { Err(std::io::Error::other(String::from_utf8_lossy(&o.stderr).trim().to_string())) }
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at)
}

/// Makes the folder of an account ready: shared folders linked, shared files as they are now.
pub fn prepare(id: &str) -> std::io::Result<PathBuf> {
    let main = store::claude_dir().ok_or_else(|| std::io::Error::other("no home folder"))?;
    let h = home(id);
    ready(&main, &store::claude_file().unwrap_or_default(), &h)?;
    Ok(h)
}

fn ready(main: &Path, main_file: &Path, h: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(h)?;
    for n in SHARED {
        let (to, at) = (main.join(n), h.join(n));
        std::fs::create_dir_all(&to)?;
        // One that is no link was put there by something else; its contents are not ours to move.
        if at.symlink_metadata().is_err() { link(&to, &at)? }
    }
    for n in COPIED {
        if let Ok(b) = std::fs::read(main.join(n)) {
            if std::fs::read(h.join(n)).ok().as_ref() != Some(&b) { std::fs::write(h.join(n), b)? }
        }
    }
    // Connectors stand in the file that also holds who is signed in, so only they are taken over.
    let read = |p: &Path| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    if let Some(servers) = read(main_file).map(|v| v["mcpServers"].clone()).filter(Value::is_object) {
        let own = h.join(".claude.json");
        // A file that is there but can't be read is being written: leave it alone.
        let v = if own.exists() { read(&own) } else { Some(json!({})) };
        if let Some(mut v) = v.filter(|v| v["mcpServers"] != servers) {
            v["mcpServers"] = servers;
            let new = h.join(".claude.json.new");
            std::fs::write(&new, serde_json::to_vec_pretty(&v)?)?;
            std::fs::rename(new, own)?;
        }
    }
    Ok(())
}

/// Removes an account's folder. The links go first, so nothing that is shared can go with it.
fn erase(h: &Path) -> std::io::Result<()> {
    for n in SHARED {
        let at = h.join(n);
        if is_link(&at) {
            if cfg!(windows) { std::fs::remove_dir(&at)? } else { std::fs::remove_file(&at)? }
        } else if at.is_dir() {
            // Real conversations may lie in there: `remove_dir` only takes an empty folder.
            std::fs::remove_dir(&at)?;
        }
    }
    std::fs::remove_dir_all(h)
}

/// What is left of an account's limits, asked from Claude Code itself. Sends no message, so it costs nothing.
fn left(h: Option<PathBuf>) -> Left {
    let (tx, rx) = std::sync::mpsc::channel();
    let o = engine::Launch { dir: store::talk_dir(), mode: "default", home: h, talk: true, ..Default::default() };
    let Ok(mut e) = engine::Engine::start(&o, tx, 0, || {}) else { return Left::default() };
    let _ = e.request("get_usage", json!({}));
    let end = Instant::now() + Duration::from_secs(25);
    let mut t = Left::default();
    while let Ok((_, ev)) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        match ev {
            engine::Event::Reply(k, v) if k == "get_usage" => {
                t = parts(&v);
                break;
            }
            engine::Event::Failed(k, _) if k == "get_usage" => break,
            engine::Event::Exited(_) => break,
            _ => {}
        }
    }
    e.stop();
    t
}

fn parts(v: &Value) -> Left {
    ["five_hour", "seven_day"].map(|k| v["rate_limits"][k]["utilization"].as_f64().map(|p| (100.0 - p).clamp(0.0, 100.0).round() as u32))
}

fn said(l: &Left) -> String {
    match l {
        [Some(a), Some(b)] => tf!("5 小时额度剩 {}%，本周剩 {}%", a, b),
        [Some(a), None] => tf!("5 小时额度剩 {}%", a),
        _ => String::new(),
    }
}

impl Shared {
    /// The account for a folder: its own one, or the one in use. Empty is the main one.
    pub fn account_for(&self, dir: &Path) -> &str {
        let s = &self.saved;
        s.folder_account.get(dir).filter(|id| id.is_empty() || s.accounts.iter().any(|a| a.id == **id)).unwrap_or(&s.account)
    }

    pub fn account_name(&self, id: &str) -> String {
        let s = &self.saved;
        let t = if id.is_empty() { &s.main_email } else { s.accounts.iter().find(|a| a.id == id).map_or(&s.main_email, |a| &a.email) };
        if t.is_empty() { tr("Claude 账号").into() } else { t.clone() }
    }
}

impl App {
    /// The folder of the account in use, None for the main one.
    pub fn home(&self) -> Option<PathBuf> {
        let id = &self.sh.saved.account;
        (!id.is_empty()).then(|| home(id))
    }

    /// The main account and those added here. The main one is missing when it is signed out.
    fn all_accounts(&self) -> Vec<Account> {
        let s = &self.sh.saved;
        let main = (s.account.is_empty() || !s.main_email.is_empty()).then(|| Account { id: String::new(), email: self.sh.account_name("") });
        main.into_iter().chain(s.accounts.iter().cloned()).collect()
    }

    pub fn use_account(&mut self, id: &str) {
        if self.sh.saved.account == id {
            return;
        }
        self.sh.saved.account = id.into();
        self.sh.saved.save();
        // A turn that runs ends with the account it began with.
        for c in &mut self.chats { c.renew() }
        self.check_login();
    }

    /// The name of the account in use has arrived.
    pub fn account_known(&mut self) {
        let Login::LoggedIn(n) = &self.login else { return };
        // (`with_claude` still has the answer from before the sign-in was checked.)
        if self.sh.via().is_none() && self.sh.key.is_none() && self.sh.saved.account.is_empty() && self.sh.saved.main_email != *n {
            self.sh.saved.main_email = n.clone();
            self.sh.saved.save();
        }
    }

    fn add_account(&mut self) {
        self.accounts.said = None;
        let id = crate::foot::new_id()[..8].to_string();
        let r = prepare(&id).and_then(|h| engine::start_login(Way::Account, "", Some(&h)));
        match r {
            Ok(s) => self.accounts.adding = Some((id, s)),
            Err(e) => {
                let _ = erase(&home(&id));
                self.accounts.said = Some((tf!("没有启动登录：{}", e), true));
            }
        }
    }

    /// The sign-in of a new account, looked at with every frame.
    pub fn poll_account(&mut self) {
        let Some((id, s)) = &mut self.accounts.adding else { return };
        if !matches!(s.child.try_wait(), Ok(Some(_)) | Err(_)) {
            return;
        }
        let id = id.clone();
        self.accounts.adding = None;
        self.off(move || {
            let who = engine::login_status(Some(&home(&id)));
            Done::Added(id, who)
        });
    }

    pub fn added(&mut self, id: String, who: Login) {
        let email = match who { Login::LoggedIn(n) => n, _ => String::new() };
        let known = !email.is_empty() && self.all_accounts().iter().any(|a| a.email == email);
        if email.is_empty() || known {
            let _ = erase(&home(&id));
            self.accounts.said = Some(if known { (tf!("{} 已经在列表里了。请先在浏览器的 claude.ai 里换成另一个账号，再添加。", email), true) } else { (tr("没有完成登录。").into(), true) });
            return;
        }
        self.accounts.said = Some((tf!("已添加 {}。点“使用”就换过去。", email), false));
        self.sh.saved.accounts.push(Account { id, email });
        self.sh.saved.save();
        self.ask_quota(false);
    }

    fn stop_adding(&mut self) {
        if let Some((id, mut s)) = self.accounts.adding.take() {
            engine::kill_tree(&mut s.child);
            let _ = s.child.wait();
            let _ = erase(&home(&id));
        }
    }

    pub fn drop_account(&mut self, a: &Account) {
        if self.sh.saved.account == a.id { self.use_account("") }
        for c in &mut self.chats { if self.sh.account_for(&c.dir) == a.id { c.release() } }
        let s = &mut self.sh.saved;
        s.accounts.retain(|x| x.id != a.id);
        s.folder_account.retain(|_, id| *id != a.id);
        s.save();
        let h = home(&a.id);
        std::thread::spawn(move || {
            engine::logout(Some(&h));
            // The program that just ended may still hold its files.
            for _ in 0..10 {
                if erase(&h).is_ok() { break }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    }

    /// Asks what is left of every account's limits, at most every five minutes unless told to.
    fn ask_quota(&mut self, now: bool) {
        let ids: Vec<String> = self.all_accounts().into_iter().map(|a| a.id).filter(|id| match self.accounts.quota.get(id) {
            Some(Quota::Asking) => false,
            Some(Quota::Got(at, _)) => now || at.elapsed() > Duration::from_secs(300),
            None => true,
        }).collect();
        if ids.is_empty() {
            return;
        }
        for id in &ids { self.accounts.quota.insert(id.clone(), Quota::Asking); }
        let (tx, ctx) = (self.tx.clone(), self.sh.ctx.clone());
        // One after the other: each needs a Claude Code of its own for a moment.
        std::thread::spawn(move || for id in ids {
            let t = left((!id.is_empty()).then(|| home(&id)));
            let _ = tx.send(Done::Quota(id, t));
            ctx.request_repaint();
        });
    }

    pub fn got_quota(&mut self, id: String, t: Left) {
        self.accounts.quota.insert(id, Quota::Got(Instant::now(), t));
    }

    /// The accounts on the settings page.
    pub fn accounts_view(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let all = self.all_accounts();
        self.ask_quota(false);
        let now = self.sh.saved.account.clone();
        let (mut pick, mut drop, mut out) = (None, None, false);
        for a in &all {
            let on = a.id == now;
            let about = match self.accounts.quota.get(&a.id) {
                Some(Quota::Asking) => tr("正在读取…").to_string(),
                Some(Quota::Got(_, t)) if t[0].is_some() => said(t),
                _ => tr("通过 Claude Code 官方登录").into(),
            };
            line(ui, &a.email, &about, 200.0, |ui| {
                if a.id.is_empty() {
                    if on && button(ui, None, tr("退出登录"), false, None, 32.0).clicked() { out = true }
                } else if icon_button(ui, Icon::Close, 30.0, tr("移除这个账号")).clicked() {
                    drop = Some(a.clone());
                }
                if on && all.len() > 1 {
                    ui.label(RichText::new(tr("使用中")).size(13.0).color(l.green));
                } else if !on && button(ui, None, tr("使用"), true, None, 32.0).clicked() {
                    pick = Some(a.id.clone());
                }
            });
        }
        if let Some((_, s)) = &self.accounts.adding {
            let url = s.url.lock().unwrap().clone();
            let mut stop = false;
            line(ui, tr("在浏览器里登录另一个账号"), tr("浏览器里还是原来的账号时，先到 claude.ai 换过去"), 270.0, |ui| {
                stop = button(ui, None, tr("取消"), false, None, 32.0).clicked();
                if !url.is_empty() && button(ui, Some(Icon::Globe), tr("再次打开登录页"), false, None, 32.0).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
                }
            });
            if stop { self.stop_adding() }
            ui.ctx().request_repaint_after(Duration::from_millis(400));
        } else {
            line(ui, tr("添加另一个 Claude 账号"), tr("对话、技能和设置共用，只有登录和额度分开"), 200.0, |ui| {
                if button(ui, Some(Icon::Plus), tr("添加"), false, None, 32.0).clicked() { self.add_account() }
                if all.len() > 1 && button(ui, None, tr("刷新额度"), false, None, 32.0).clicked() { self.ask_quota(true) }
            });
        }
        if let Some((t, bad)) = &self.accounts.said {
            ui.label(RichText::new(t).size(13.5).color(if *bad { l.red } else { l.green }));
        }
        if all.len() > 1 {
            ui.add_space(8.0);
            note(ui, tr("只由你手动切换，Rusel 不会为了绕过额度自动换账号。右键项目文件夹，可以让它固定用某个账号。连接器的登录要在每个账号里各做一次。"));
        }
        if out {
            self.set = None;
            self.sh.saved.main_email.clear();
            self.sign_out();
        }
        if let Some(id) = pick { self.use_account(&id) }
        if drop.is_some() { self.accounts.drop = drop }
    }

    pub fn drop_view(&mut self, ui: &Ui) {
        let Some(a) = self.accounts.drop.clone() else { return };
        let l = look(ui);
        let mut yes = false;
        let r = egui::Modal::new("drop-account".into()).frame(egui::Frame::popup(ui.style()).inner_margin(22).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(tr("移除这个账号？")).font(bold(17.0)));
            ui.add(egui::Label::new(RichText::new(tf!("{} 会在这台电脑上退出登录。对话、技能和设置都留着。", a.email)).size(14.0).color(l.dim).line_height(Some(21.0))).wrap());
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                yes = button(ui, None, tr("移除"), true, None, 36.0).clicked();
                if yes || button(ui, None, tr("取消"), false, None, 36.0).clicked() { ui.close() }
            });
        });
        if yes { self.drop_account(&a) }
        if yes || r.should_close() { self.accounts.drop = None }
    }

    /// The accounts as entries of the menu at the bottom left.
    pub fn account_entries(&mut self, ui: &mut Ui) {
        if !self.with_claude() || self.sh.saved.accounts.is_empty() {
            return;
        }
        for a in self.all_accounts() {
            if choice(ui, a.id == self.sh.saved.account, &a.email, "") { self.use_account(&a.id) }
        }
        ui.separator();
    }

    /// Which account a folder uses, as entries of its menu.
    pub fn folder_accounts(&mut self, ui: &mut Ui, d: &Path) {
        if !self.with_claude() || self.sh.saved.accounts.is_empty() || crate::place::is_far(d) {
            return;
        }
        ui.separator();
        ui.label(small(tr("这个项目用哪个账号"), look(ui).dim));
        let own = self.sh.saved.folder_account.get(d).cloned();
        let mut pick = choice(ui, own.is_none(), tr("跟着当前账号"), "").then_some(None);
        for a in self.all_accounts() {
            if choice(ui, own.as_ref() == Some(&a.id), &a.email, "") { pick = Some(Some(a.id)) }
        }
        let Some(p) = pick.filter(|p| *p != own) else { return };
        match p { Some(id) => self.sh.saved.folder_account.insert(d.into(), id), None => self.sh.saved.folder_account.remove(d) };
        self.sh.saved.save();
        for c in self.chats.iter_mut().filter(|c| c.dir == d) { c.renew() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_folders_and_leaves_them_when_removed() {
        // Wine 9 can't make junctions.
        if cfg!(windows) && std::env::var_os("WINEPREFIX").is_some() {
            return;
        }
        let root = std::env::temp_dir().join(format!("rusel-acc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (main, h) = (root.join("ma in"), root.join("acc ounts").join("two"));
        std::fs::create_dir_all(main.join("projects")).unwrap();
        std::fs::write(main.join("projects/a.jsonl"), "talk").unwrap();
        std::fs::write(main.join("settings.json"), "{}").unwrap();
        let file = root.join("main.json");
        std::fs::write(&file, r#"{"oauthAccount":{"emailAddress":"a@example.com"},"mcpServers":{"x":{"url":"u"}}}"#).unwrap();
        ready(&main, &file, &h).unwrap();
        ready(&main, &file, &h).unwrap();
        assert_eq!(std::fs::read_to_string(h.join("projects/a.jsonl")).unwrap(), "talk");
        std::fs::write(h.join("projects/b.jsonl"), "new").unwrap();
        assert!(main.join("projects/b.jsonl").exists() && is_link(&h.join("projects")) && h.join("settings.json").is_file());
        let own = std::fs::read_to_string(h.join(".claude.json")).unwrap();
        assert!(own.contains("mcpServers") && !own.contains("oauthAccount"), "{own}");
        erase(&h).unwrap();
        assert!(!h.exists() && main.join("projects/a.jsonl").exists() && main.join("projects/b.jsonl").exists());
        // Conversations that lie in the account's own folder are never removed.
        std::fs::create_dir_all(h.join("projects")).unwrap();
        std::fs::write(h.join("projects/c.jsonl"), "mine").unwrap();
        assert!(erase(&h).is_err() && h.join("projects/c.jsonl").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn says_what_is_left() {
        crate::i18n::choose("zh");
        assert_eq!(said(&parts(&json!({"rate_limits": {"five_hour": {"utilization": 34.4}, "seven_day": {"utilization": 101}}}))), "5 小时额度剩 66%，本周剩 0%");
        assert_eq!(said(&parts(&json!({}))), "");
    }
}
