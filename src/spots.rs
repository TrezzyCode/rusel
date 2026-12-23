//! Where a coding conversation works: which folder, and on which computer. The two menus under the
//! message box, and the windows for a new project, a copy of a repository and another computer.
use crate::chat::{Chat, Shared};
use crate::i18n::tr;
use crate::place::{self, Far, Machine, Trouble, View};
use crate::settings::note;
use crate::theme::*;
use crate::{engine, source, tf, App, Done};
use egui::{pos2, vec2, Align2, FontId, Key, OpenUrl, Rect, RichText, Sense, Stroke, Ui};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

const CLOUD: &str = "https://claude.ai/code";
/// Longer addresses are cut off by some browsers; the text then goes over the clipboard.
const LONGEST: usize = 6000;

/// Something the menus ask the window for.
pub enum Want {
    Folder(PathBuf),
    Browse,
    Fresh,
    Clone,
    Ssh,
    Machine(Machine),
}

/// What the menus found out about this computer. Read off the window's thread.
#[derive(Default)]
pub struct Around {
    /// Linux systems under WSL, None until asked.
    pub systems: Option<Vec<String>>,
    /// Repositories on GitHub that the known folders belong to.
    pub repos: Vec<(PathBuf, String)>,
    pub asking: bool,
}

pub enum Dialog {
    Fresh { name: String, into: PathBuf, bad: String },
    Clone { from: String, into: PathBuf, bad: String, run: Option<Arc<Mutex<Option<Child>>>> },
    Reach(Reach),
}

/// Another computer, on the way to a folder there.
#[derive(Default)]
pub struct Reach {
    pub typed: String,
    pub machine: Option<Machine>,
    pub busy: Option<&'static str>,
    pub key: Option<String>,
    pub bad: String,
    pub view: Option<View>,
    /// Tells a late answer from the one that is waited for.
    pub turn: u64,
}

/// `owner/name` of a folder's repository on GitHub.
fn repo_of(d: &Path) -> Option<String> {
    let mut c = Command::new("git");
    c.current_dir(d).args(["remote", "get-url", "origin"]).stdin(Stdio::null());
    let o = engine::quiet(&mut c).output().ok()?;
    on_github(String::from_utf8_lossy(&o.stdout).trim())
}

fn on_github(url: &str) -> Option<String> {
    let rest = url.split_once("github.com").filter(|(a, _)| a.is_empty() || a.ends_with(['@', '/', '.']))?.1.trim_start_matches([':', '/']);
    let mut p = rest.trim_end_matches('/').trim_end_matches(".git").split('/');
    let (o, n) = (p.next()?, p.next()?);
    let fine = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    (fine(o) && fine(n) && p.next().is_none()).then(|| format!("{o}/{n}"))
}

/// The page that starts a task in the cloud, with the task and the repository filled in.
pub fn cloud_page(task: &str, repo: Option<&str>) -> String {
    let code = |t: &str| t.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    let all: Vec<_> = [(!task.is_empty()).then(|| format!("prompt={}", code(task))), repo.map(|r| format!("repositories={}", code(r)))].into_iter().flatten().collect();
    if all.is_empty() { CLOUD.into() } else { format!("{CLOUD}?{}", all.join("&")) }
}

impl Shared {
    /// Asks once per start for what the menus need.
    fn look_around(&self) {
        let mut a = self.around.lock().unwrap();
        if std::mem::replace(&mut a.asking, true) {
            return;
        }
        let (all, ctx, dirs) = (self.around.clone(), self.ctx.clone(), self.saved.folders.clone());
        std::thread::spawn(move || {
            let systems = place::systems();
            all.lock().unwrap().systems.get_or_insert(systems);
            let mut repos: Vec<(PathBuf, String)> = vec![];
            for d in dirs.into_iter().filter(|d| !place::is_far(d)).take(30) {
                if let Some(r) = repo_of(&d).filter(|r| !repos.iter().any(|x| x.1 == *r)) { repos.push((d, r)) }
            }
            all.lock().unwrap().repos = repos;
            ctx.request_repaint();
        });
    }

    fn systems(&self) -> Vec<Machine> {
        self.around.lock().unwrap().systems.iter().flatten().map(|n| Machine { name: n.clone(), wsl: true, args: vec![] }).collect()
    }
}

fn head(ui: &mut Ui, t: &str) {
    let l = look(ui);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, t, FontId::proportional(12.0), l.dim);
}

fn nothing(ui: &mut Ui, t: &str) {
    let l = look(ui);
    egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| ui.add(egui::Label::new(small(t, l.dim)).wrap()));
}

/// A name that fits on a button.
fn fit(t: &str, most: usize) -> String {
    if t.chars().count() > most { t.chars().take(most - 1).chain(['…']).collect() } else { t.into() }
}

impl Chat {
    /// Whether the place can still be chosen.
    pub fn fresh(&self) -> bool {
        !self.talk && self.session.is_none() && self.items.is_empty()
    }

    /// Under the message box of a new conversation: the folder, and where it runs.
    pub fn spots(&mut self, ui: &mut Ui, sh: &mut Shared) {
        let l = look(ui);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(4.0);
            let far = place::far(&self.dir);
            let free = self.dir == crate::store::free_dir();
            let name = match &self.repo { Some(r) if self.cloud => r.clone(), _ if free => place::title(&self.dir), _ => self.dir.file_name().unwrap_or(self.dir.as_os_str()).to_string_lossy().into_owned() };
            let b = picker(ui, Some(if free { Icon::Terminal } else { Icon::Folder }), &fit(&name, 28), false).on_hover_text(tr("选文件夹"));
            if b.clicked() { sh.look_around() }
            let was = self.find.clone();
            let open = egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.folder_menu(ui, sh, b.clicked()));
            if open.is_none() && !was.is_empty() { self.find.clear() }
            let (i, t) = match &far { _ if self.cloud => (Icon::Cloud, tr("云端")), Some(f) => (Icon::Machine, f.machine.name.as_str()), None => (Icon::Laptop, tr("本地")) };
            let b = picker(ui, Some(i), &fit(t, 28), false).on_hover_text(tr("选运行位置"));
            if b.clicked() { sh.look_around() }
            egui::Popup::menu(&b).show(|ui| self.where_menu(ui, sh, far.as_ref()));
            if self.cloud {
                let t = if self.sent_off { tr("已在浏览器里打开，在那里点发送才会开始") } else { tr("发送后在浏览器里继续，要有 Claude 订阅") };
                let g = cut(ui, t, FontId::proportional(12.5), l.dim, ui.available_width() - 8.0);
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 8.0, 28.0), Sense::hover());
                ui.painter().galley(pos2(r.left() + 6.0, r.center().y - g.size().y / 2.0), g, l.dim);
                resp.on_hover_text(tr("任务在 Anthropic 的服务器上运行，用的是 claude.ai 的账户和额度，和 Rusel 里的线路、API Key 无关。它从 GitHub 取代码，没有推送的改动不在里面。"));
            }
        });
    }

    fn folder_menu(&mut self, ui: &mut Ui, sh: &mut Shared, just: bool) {
        let l = look(ui);
        ui.set_width(300.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        let r = ui.add(egui::TextEdit::singleline(&mut self.find).hint_text(RichText::new(tr("搜索文件夹、仓库、环境")).color(l.dim)).desired_width(f32::INFINITY).frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 7))));
        if just { r.request_focus() }
        ui.painter().hline(ui.max_rect().x_range(), r.rect.bottom() + 2.0, Stroke::new(1.0_f32, l.line));
        ui.add_space(6.0);
        let q = self.find.trim().to_lowercase();
        let folders = sh.saved.folders.clone();
        let repos = sh.around.lock().unwrap().repos.clone();
        if !q.is_empty() {
            let hit = |t: &str| t.to_lowercase().contains(&q);
            let places: Vec<_> = folders.iter().filter(|d| hit(&d.to_string_lossy())).take(6).collect();
            let repos: Vec<_> = repos.iter().filter(|r| hit(&r.1)).take(4).collect();
            let machines: Vec<_> = sh.saved.machines.iter().cloned().chain(sh.systems()).filter(|m| hit(&m.name)).take(4).collect();
            if places.is_empty() && repos.is_empty() && machines.is_empty() { nothing(ui, tr("没有找到。")) }
            for d in places { self.folder_row(ui, sh, d) }
            for (_, r) in repos { self.repo_row(ui, r) }
            for m in machines {
                if choice_with(ui, Some(Icon::Machine), false, &m.name, "") { sh.want = Some(Want::Machine(m)) }
            }
            return;
        }
        let free = crate::store::free_dir();
        let on = self.dir == free && !(self.cloud && self.repo.is_some());
        if choice_with(ui, Some(Icon::Terminal), on, tr("不用文件夹"), tr("文件放在“文档”的 Rusel 里")) {
            self.repo = None;
            if self.dir != free { sh.want = Some(Want::Folder(free.clone())) }
        }
        head(ui, tr("最近使用"));
        if choice_with(ui, Some(Icon::Plus), false, tr("从头开始"), "") { sh.want = Some(Want::Fresh) }
        for d in folders.iter().filter(|d| **d != free).take(5) { self.folder_row(ui, sh, d) }
        ui.separator();
        submenu(ui, Icon::Folder, tr("文件夹"), |ui| {
            egui::ScrollArea::vertical().max_height(320.0).min_scrolled_height((folders.len() as f32 * 30.0).min(320.0)).show(ui, |ui| {
                for d in folders.iter().filter(|d| **d != free) { self.folder_row(ui, sh, d) }
            });
        });
        submenu(ui, Icon::Link, tr("仓库"), |ui| {
            if choice_with(ui, Some(Icon::Import), false, tr("把仓库克隆到这台电脑…"), tr("粘贴 GitHub 或其他 Git 地址")) { sh.want = Some(Want::Clone) }
            if repos.is_empty() { return }
            head(ui, tr("在云端处理"));
            for (_, r) in repos.iter().take(8) { self.repo_row(ui, r) }
        });
        submenu(ui, Icon::Machine, tr("环境"), |ui| {
            let far: Vec<_> = folders.iter().filter(|d| place::is_far(d)).take(8).collect();
            if far.is_empty() { nothing(ui, tr("在其他电脑上打开过的文件夹会列在这里。")) }
            for d in far { self.folder_row(ui, sh, d) }
            ui.separator();
            if choice_with(ui, Some(Icon::Plus), false, tr("添加 SSH 连接…"), "") { sh.want = Some(Want::Ssh) }
            if choice_with(ui, Some(Icon::Cloud), false, tr("管理云端环境"), tr("在浏览器里打开 claude.ai/code")) { ui.ctx().open_url(OpenUrl::new_tab(CLOUD)) }
        });
        if choice_with(ui, Some(Icon::Folder), false, tr("打开文件夹…"), "") { sh.want = Some(Want::Browse) }
    }

    fn folder_row(&mut self, ui: &mut Ui, sh: &mut Shared, d: &Path) {
        let on = d == self.dir && !(self.cloud && self.repo.is_some());
        if choice_with(ui, Some(if place::is_far(d) { Icon::Machine } else if *d == crate::store::free_dir() { Icon::Terminal } else { Icon::Folder }), on, &place::title(d), "") {
            self.repo = None;
            if d != self.dir { sh.want = Some(Want::Folder(d.into())) }
        }
    }

    /// A repository is worked on in the cloud; its folder here has a row of its own.
    fn repo_row(&mut self, ui: &mut Ui, r: &str) {
        if choice_with(ui, Some(Icon::Cloud), self.cloud && self.repo.as_deref() == Some(r), r, "") {
            (self.cloud, self.sent_off, self.repo) = (true, false, Some(r.into()));
        }
    }

    fn where_menu(&mut self, ui: &mut Ui, sh: &mut Shared, far: Option<&Far>) {
        ui.set_width(270.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        head(ui, tr("运行位置"));
        if choice_with(ui, Some(Icon::Laptop), !self.cloud && far.is_none(), tr("本地"), "") {
            (self.cloud, self.repo) = (false, None);
            if far.is_some() {
                sh.want = Some(sh.saved.folders.iter().find(|d| !place::is_far(d)).map_or_else(|| Want::Folder(crate::store::free_dir()), |d| Want::Folder(d.clone())));
            }
        }
        if choice_with(ui, Some(Icon::Cloud), self.cloud, tr("云端"), "") {
            (self.cloud, self.sent_off) = (true, false);
        }
        if choice_with(ui, Some(Icon::Plus), false, tr("添加 SSH 连接…"), "") { sh.want = Some(Want::Ssh) }
        submenu(ui, Icon::Machine, tr("其他机器"), |ui| {
            let systems = sh.systems();
            if sh.saved.machines.is_empty() && systems.is_empty() { nothing(ui, tr("还没有。用“添加 SSH 连接”加一台。")) }
            for (t, all) in [("SSH", sh.saved.machines.clone()), ("WSL", systems)] {
                if !all.is_empty() { head(ui, t) }
                for m in all {
                    let on = far.is_some_and(|f| f.machine.name == m.name && f.machine.wsl == m.wsl);
                    if choice_with(ui, Some(Icon::Machine), on, &m.name, "") { sh.want = Some(Want::Machine(m)) }
                }
            }
        });
    }

    /// Hands the task to claude.ai. Nothing is sent from here: the page opens with it filled in.
    pub fn send_off(&mut self, ctx: &egui::Context, sh: &Shared) {
        let task = self.input.trim().to_string();
        let repo = self.repo.clone().or_else(|| sh.around.lock().unwrap().repos.iter().find(|r| r.0 == self.dir).map(|r| r.1.clone())).or_else(|| (!place::is_far(&self.dir)).then(|| repo_of(&self.dir)).flatten());
        let mut url = cloud_page(&task, repo.as_deref());
        if url.len() > LONGEST {
            ctx.copy_text(task);
            url = cloud_page(tr("（内容太长，请在这里粘贴）"), repo.as_deref());
        }
        ctx.open_url(OpenUrl::new_tab(url));
        self.sent_off = true;
        self.input.clear();
        self.pictures.clear();
    }
}

impl App {
    /// Goes to another folder with what was already written.
    pub fn move_to(&mut self, d: PathBuf) {
        let n = self.now;
        let old = self.chats.iter_mut().find(|c| Some(c.no) == n && c.fresh());
        let (text, pics) = old.map_or_else(Default::default, |c| (std::mem::take(&mut c.input), std::mem::take(&mut c.pictures)));
        self.load_past(d.clone());
        self.new_chat(d);
        if let Some(c) = self.chat() {
            (c.cloud, c.repo) = (false, None);
            if c.input.is_empty() { (c.input, c.pictures) = (text, pics) }
        }
    }

    fn projects(&self) -> PathBuf {
        let home = || Some(PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?));
        self.sh.saved.projects.clone().filter(|d| d.is_dir()).or_else(|| home().map(|h| Some(h.join("Documents")).filter(|d| d.is_dir()).unwrap_or(h))).unwrap_or_default()
    }

    pub fn wanted(&mut self, w: Want) {
        let into = self.projects();
        match w {
            Want::Folder(d) => self.move_to(d),
            Want::Browse => self.pick_folder(),
            Want::Fresh => self.spot = Some(Dialog::Fresh { name: String::new(), into, bad: String::new() }),
            Want::Clone => self.spot = Some(Dialog::Clone { from: String::new(), into, bad: String::new(), run: None }),
            Want::Ssh => self.spot = Some(Dialog::Reach(Reach::default())),
            Want::Machine(m) => {
                self.spot = Some(Dialog::Reach(Reach { machine: Some(m), ..Default::default() }));
                self.reach(None, false);
            }
        }
    }

    /// Asks the computer in the window for a folder, the home folder when None.
    fn reach(&mut self, dir: Option<String>, trust: bool) {
        self.count += 1;
        let n = self.count;
        let Some(Dialog::Reach(r)) = &mut self.spot else { return };
        let Some(m) = r.machine.clone() else { return };
        let whole = r.view.is_none();
        (r.turn, r.busy, r.key) = (n, Some(tr("正在连接…")), None);
        r.bad.clear();
        self.off(move || Done::Seen(n, m.look(dir.as_deref(), whole, trust)));
    }

    pub fn seen(&mut self, n: u64, got: Result<View, Trouble>) {
        let Some(Dialog::Reach(r)) = self.spot.as_mut().filter(|d| matches!(d, Dialog::Reach(r) if r.turn == n)) else { return };
        r.busy = None;
        match got {
            Ok(v) if v.gone => r.bad = tr("没有这个文件夹。").into(),
            Ok(mut v) => {
                if let Some(old) = r.view.take() { (v.version, v.signed_in) = (old.version, old.signed_in) }
                r.view = Some(v);
                // It works, so it is worth keeping.
                if let Some(m) = r.machine.clone().filter(|m| !m.wsl) {
                    let s = &mut self.sh.saved;
                    s.machines.retain(|x| x.name != m.name);
                    s.machines.insert(0, m);
                    place::know(&s.machines);
                    s.save();
                }
            }
            Err(Trouble::NewKey(k)) => r.key = Some(k),
            Err(Trouble::Other(e)) => r.bad = e,
        }
    }

    pub fn installed_there(&mut self, n: u64, got: Result<(), String>) {
        let Some(Dialog::Reach(r)) = self.spot.as_mut().filter(|d| matches!(d, Dialog::Reach(r) if r.turn == n)) else { return };
        r.busy = None;
        match got {
            Ok(()) => {
                let dir = r.view.take().map(|v| v.dir);
                self.reach(dir, false);
            }
            Err(e) => r.bad = e,
        }
    }

    pub fn cloned(&mut self, to: PathBuf, got: Result<(), String>) {
        let Some(Dialog::Clone { bad, run, .. }) = &mut self.spot else { return };
        *run = None;
        match got {
            Ok(()) => {
                self.spot = None;
                self.ask_trust = Some(to); // somebody else's files
            }
            Err(e) => *bad = e,
        }
    }

    pub fn spot_view(&mut self, ui: &Ui) {
        let Some(mut d) = self.spot.take() else { return };
        let l = look(ui);
        let mut keep = true;
        let (mut then, mut into_dir): (Option<Step>, Option<PathBuf>) = (None, None);
        let shell = egui::Modal::new("spot".into()).frame(egui::Frame::popup(ui.style()).inner_margin(24).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(440.0);
            match &mut d {
                Dialog::Fresh { name, into, bad } => {
                    ui.label(RichText::new(tr("从头开始")).font(bold(17.0)));
                    note(ui, tr("新建一个空文件夹，在里面开始。"));
                    ui.add_space(8.0);
                    let r = field(ui, "fresh", name, tr("项目名称"), "my-project");
                    place_line(ui, into, &mut into_dir);
                    wrong(ui, bad, l.red);
                    let go = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if (ends(ui, tr("新建并打开"), !name.trim().is_empty(), &mut keep) || go) && !name.trim().is_empty() {
                        let to = into.join(name.trim());
                        let plain = !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) && !name.trim().starts_with('.') && !name.trim().ends_with('.');
                        *bad = if !plain { tr("名称里有不能用的符号。").into() } else if to.exists() { tr("这个文件夹已经有了，换个名称。").into() } else {
                            match std::fs::create_dir(&to) { Ok(()) => { then = Some(Step::Open(to)); String::new() } Err(e) => tf!("没有建成：{}", e) }
                        };
                    }
                }
                Dialog::Clone { from, into, bad, run } => {
                    ui.label(RichText::new(tr("克隆仓库")).font(bold(17.0)));
                    note(ui, tr("把仓库下载到这台电脑，再在里面开始。私有仓库用你电脑上 Git 已有的登录。"));
                    ui.add_space(8.0);
                    let r = ui.add_enabled_ui(run.is_none(), |ui| {
                        let r = field(ui, "clone", from, tr("仓库地址"), "https://github.com/example/example-project");
                        place_line(ui, into, &mut into_dir);
                        r
                    }).inner;
                    wrong(ui, bad, l.red);
                    if run.is_some() {
                        ui.label(small(tr("正在下载，大的仓库要等一会儿…"), l.dim));
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                    }
                    let ready = run.is_none() && !from.trim().is_empty();
                    let go = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if (ends(ui, tr("克隆"), ready, &mut keep) || go) && ready {
                        match source::clone_url(from) {
                            Some((url, name)) if !into.join(&name).exists() => { bad.clear(); then = Some(Step::Clone(url, into.join(name))) }
                            Some((_, name)) => *bad = tf!("那里已经有“{}”这个文件夹了。换个位置，或直接打开它。", name),
                            None => *bad = tr("这不像仓库地址。例如：https://github.com/作者/仓库").into(),
                        }
                    }
                }
                Dialog::Reach(r) => reach_view(ui, r, &mut keep, &mut then),
            }
        });
        if shell.should_close() { keep = false }
        if let Some(d2) = into_dir {
            self.sh.saved.projects = Some(d2.clone());
            self.sh.saved.save();
            if let Dialog::Fresh { into, .. } | Dialog::Clone { into, .. } = &mut d { *into = d2 }
        }
        if !keep {
            if let Dialog::Clone { run: Some(c), .. } = &d {
                if let Some(c) = c.lock().unwrap().as_mut() { engine::kill_tree(c) }
            }
            return;
        }
        self.spot = Some(d);
        match then {
            None => {}
            Some(Step::Open(to)) => {
                self.spot = None;
                self.move_to(to);
            }
            Some(Step::Look(dir, trust)) => self.reach(dir, trust),
            Some(Step::Install) => {
                self.count += 1;
                let n = self.count;
                if let Some(Dialog::Reach(r)) = &mut self.spot {
                    (r.turn, r.busy) = (n, Some(tr("正在那台电脑上安装，约一两分钟…")));
                    r.bad.clear();
                    if let Some(m) = r.machine.clone() { self.off(move || Done::There(n, m.install())) }
                }
            }
            Some(Step::Forget(m)) => {
                self.spot = None;
                let gone = |d: &Path| place::far(d).is_some_and(|f| f.machine == m);
                for c in self.chats.iter_mut().filter(|c| gone(&c.dir)) { c.release() }
                self.chats.retain(|c| !gone(&c.dir));
                self.sh.saved.folders.retain(|d| !gone(d));
                self.sh.saved.machines.retain(|x| *x != m);
                place::know(&self.sh.saved.machines);
                self.sh.saved.save();
                if self.chat().is_none() {
                    self.now = None;
                    self.new_code_chat();
                }
            }
            Some(Step::Clone(url, to)) => {
                let hold: Arc<Mutex<Option<Child>>> = Default::default();
                if let Some(Dialog::Clone { run, .. }) = &mut self.spot { *run = Some(hold.clone()) }
                self.off(move || Done::Cloned(to.clone(), source::clone_to(&url, &to, &hold)));
            }
        }
    }
}

enum Step {
    Open(PathBuf),
    Clone(String, PathBuf),
    Look(Option<String>, bool),
    Install,
    Forget(Machine),
}

fn field(ui: &mut Ui, id: &str, t: &mut String, name: &str, example: &str) -> egui::Response {
    let l = look(ui);
    ui.label(small(name, l.dim));
    let id = egui::Id::new(("spot", id));
    let r = ui.add(egui::TextEdit::singleline(t).id(id).hint_text(RichText::new(example).color(l.dim.gamma_multiply(0.75))).desired_width(f32::INFINITY).margin(vec2(10.0, 8.0)));
    if ui.memory(|m| m.focused().is_none()) && t.is_empty() { r.request_focus() }
    ui.add_space(6.0);
    r
}

/// The folder something new goes into.
fn place_line(ui: &mut Ui, into: &Path, new: &mut Option<PathBuf>) {
    let l = look(ui);
    ui.label(small(tr("放在"), l.dim));
    ui.horizontal(|ui| {
        let g = cut(ui, &into.to_string_lossy(), FontId::proportional(14.0), l.ink, ui.available_width() - 100.0);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 92.0, 32.0), Sense::hover());
        ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, l.ink);
        resp.on_hover_text(into.to_string_lossy());
        if button(ui, None, tr("更改…"), false, Some(84.0), 32.0).clicked() {
            *new = rfd::FileDialog::new().set_directory(into).pick_folder();
        }
    });
    ui.add_space(4.0);
}

fn wrong(ui: &mut Ui, t: &str, c: egui::Color32) {
    if !t.is_empty() {
        ui.add(egui::Label::new(RichText::new(t).size(13.5).color(c).line_height(Some(20.0))).wrap());
        ui.add_space(4.0);
    }
}

/// The last row of a window: go on, or cancel.
fn ends(ui: &mut Ui, t: &str, ready: bool, keep: &mut bool) -> bool {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let go = ui.add_enabled_ui(ready, |ui| button(ui, None, t, true, None, 36.0).clicked()).inner;
        if button(ui, None, tr("取消"), false, None, 36.0).clicked() { *keep = false }
        go
    }).inner
}

fn reach_view(ui: &mut Ui, r: &mut Reach, keep: &mut bool, then: &mut Option<Step>) {
    let l = look(ui);
    let name = r.machine.as_ref().map(|m| m.name.clone());
    ui.label(RichText::new(name.as_deref().unwrap_or(tr("添加 SSH 连接"))).font(bold(17.0)));
    if let Some(k) = r.key.clone() {
        note(ui, tr("第一次连接这台电脑。它的指纹是："));
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(k).font(FontId::monospace(12.5)).color(l.ink)).wrap());
        ui.add_space(4.0);
        note(ui, tr("和那台电脑的管理员给你的，或在它上面运行 ssh-keygen -lf 看到的一样，才点信任。"));
        if ends(ui, tr("信任并连接"), true, keep) { *then = Some(Step::Look(None, true)) }
        return;
    }
    let Some(v) = r.view.clone() else {
        if r.machine.as_ref().is_none_or(|m| !m.wsl) && r.busy.is_none() {
            note(ui, tr("Claude Code 会在那台电脑上读写文件、运行命令，对话显示在这里。用的是这台电脑上已有的 SSH 密钥。"));
            ui.add_space(8.0);
            if let (true, Some(m)) = (r.typed.is_empty(), r.machine.take()) { r.typed = m.args.join(" ") }
            let f = field(ui, "ssh", &mut r.typed, tr("地址"), "user@example.com");
            ui.label(small(tr("也可以填 ~/.ssh/config 里的名字，或 ssh -p 2222 -i 密钥文件 user@host"), l.dim));
            wrong(ui, &r.bad, l.red);
            let ready = !r.typed.trim().is_empty();
            let go = f.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if (ends(ui, tr("连接"), ready, keep) || go) && ready {
                match place::machine(&r.typed) {
                    Some(m) => { r.machine = Some(m); *then = Some(Step::Look(None, false)) }
                    None => r.bad = tr("看不懂这个地址。只支持 -p、-i、-l、-J 这几个选项，其他的请写进 ~/.ssh/config。").into(),
                }
            }
            return;
        }
        ui.add_space(6.0);
        if let Some(b) = r.busy { ui.label(RichText::new(b).size(14.0).color(l.dim)); }
        wrong(ui, &r.bad, l.red);
        if ends(ui, tr("重试"), r.busy.is_none(), keep) { *then = Some(Step::Look(None, false)) }
        return;
    };
    let m = r.machine.clone().unwrap_or_default();
    match (&v.version, v.signed_in) {
        (Some(n), on) => ui.horizontal(|ui| {
            icon_at(ui, Icon::Check, l.green);
            ui.label(small(if on { tf!("已有 Claude Code {}，已登录", n) } else { tf!("已有 Claude Code {}，还没有登录账号", n) }, l.dim));
            if on { return }
            if text_button(ui, tr("去登录")).on_hover_text(tr("会打开一个终端窗口。用线路或 API Key 的话不用登录。")).clicked() {
                if let Err(e) = m.terminal(true, "") { r.bad = e.to_string() }
            }
        }).inner,
        (None, _) => {
            ui.horizontal(|ui| {
                icon_at(ui, Icon::Close, l.red);
                ui.label(small(tr("那台电脑上还没有 Claude Code"), l.dim));
                if r.busy.is_none() && text_button(ui, tr("帮我装上")).on_hover_text(tr("在那台电脑上运行官方的安装脚本")).clicked() { *then = Some(Step::Install) }
            });
        }
    }
    ui.add_space(6.0);
    ui.label(small(tr("选一个文件夹"), l.dim));
    let g = cut(ui, &v.dir, FontId::monospace(13.0), l.ink, ui.available_width() - 4.0);
    ui.label(g);
    ui.add_space(4.0);
    let up = Path::new(&v.dir).parent().map(|p| p.to_string_lossy().replace('\\', "/")).filter(|p| !p.is_empty());
    let mut to = None;
    // So that the window also fits into the smallest main window.
    let high = (ui.ctx().content_rect().height() - 400.0).clamp(120.0, 210.0);
    egui::Frame::new().fill(l.soft.gamma_multiply(0.5)).corner_radius(10).inner_margin(6).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_enabled_ui(r.busy.is_none(), |ui| {
            egui::ScrollArea::vertical().max_height(high).min_scrolled_height(high).auto_shrink(false).id_salt(&v.dir).show(ui, |ui| {
                if let Some(up) = up.filter(|_| v.dir != "/") {
                    if entry(ui, Some(Icon::Left), false, tr("上一级"), "") { to = Some(up) }
                }
                for d in &v.subs {
                    if entry(ui, Some(Icon::Folder), false, d, "") { to = Some(format!("{}/{d}", v.dir.trim_end_matches('/'))) }
                }
                if v.subs.is_empty() { nothing(ui, tr("里面没有文件夹。")) }
            });
        });
    });
    if let Some(d) = to { *then = Some(Step::Look(Some(d), false)) }
    ui.add_space(4.0);
    if let Some(b) = r.busy.filter(|_| r.bad.is_empty()) { ui.label(small(b, l.dim)); }
    wrong(ui, &r.bad, l.red);
    note(ui, tr("Claude Code 会读取里面的文件，也可能运行项目自带的设置和钩子。用线路或 API Key 时，密钥会在运行期间交给那台电脑，不会存在上面。只连你信任的电脑。"));
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let ready = v.version.is_some() && r.busy.is_none();
        if ui.add_enabled_ui(ready, |ui| button(ui, None, tr("信任并打开"), true, None, 36.0).clicked()).inner { *then = Some(Step::Open(Far::path(&m, &v.dir))) }
        if button(ui, None, tr("取消"), false, None, 36.0).clicked() { *keep = false }
        if !m.wsl {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if text_button(ui, tr("移除这台电脑")).on_hover_text(tr("只从列表里移除，那台电脑上的文件和对话都还在")).clicked() { *then = Some(Step::Forget(m.clone())) }
            });
        }
    });
}

fn icon_at(ui: &mut Ui, i: Icon, c: egui::Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(16.0, 24.0), Sense::hover());
    icon(ui.painter(), Rect::from_center_size(r.center(), vec2(14.0, 14.0)).center(), 14.0, i, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_repository_on_github() {
        for (t, want) in [("https://github.com/acme/web.git", Some("acme/web")), ("git@github.com:acme/web.git", Some("acme/web")), ("ssh://git@github.com/acme/web", Some("acme/web")),
            ("https://token@github.com/acme/web/", Some("acme/web")), ("https://gitlab.com/acme/web", None), ("https://notgithub.com/acme/web", None), ("", None)] {
            assert_eq!(on_github(t).as_deref(), want, "{t}");
        }
        assert_eq!(cloud_page("修好 login & more", Some("acme/web")), "https://claude.ai/code?prompt=%E4%BF%AE%E5%A5%BD%20login%20%26%20more&repositories=acme/web");
        assert_eq!(cloud_page("", None), "https://claude.ai/code");
    }
}
