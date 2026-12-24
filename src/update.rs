//! New versions of Rusel itself. Asks GitHub for the newest release, fetches the package, checks it
//! against the SHA-256 GitHub publishes and tries it out. A running program cannot replace itself on
//! Windows, but its files can be renamed: the new ones move in beside them and the next start uses them.
use crate::about::HOME;
use crate::i18n::tr;
use crate::settings::pills;
use crate::theme::*;
use crate::{engine, install, net, shell, store, tf, App};
use egui::{pos2, vec2, Align2, OpenUrl, Rect, Sense, Stroke, Ui, UiBuilder};
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// How a new version is asked whether it runs on this computer.
pub const TRY: &str = "--try-update";
const EVERY: Duration = Duration::from_secs(12 * 3600);
/// Put away for this long with nothing to do, Rusel changes to the new version by itself.
const UNSEEN: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    Newest,
    Getting(String, u64, u64),
    /// Unpacked in this folder and tried out.
    Ready(String, PathBuf),
    /// There is one, but it has to be fetched by hand.
    ByHand(String),
    /// In place; the next start uses it.
    Placed(String),
    Failed(String),
}

#[derive(Default)]
pub struct Update {
    pub phase: Arc<Mutex<Phase>>,
    asked: Option<Instant>,
    /// Start the new version when this one closes.
    pub again: bool,
    /// Since when the window is put away in the tray.
    pub unseen: Option<Instant>,
}

pub fn parts(v: &str) -> Option<[u32; 3]> {
    let mut p = v.trim_start_matches('v').split('.').map(|n| n.parse().ok());
    let v = [p.next()??, p.next()??, p.next()??];
    p.next().is_none().then_some(v)
}

struct Release {
    version: String,
    /// Address, size and SHA-256 of the package for this system.
    package: Option<(String, u64, String)>,
}

/// The checks bring a server of their own.
fn base() -> (String, bool) {
    std::env::var("RUSEL_UPDATES").map_or_else(|_| (HOME.replace("https://github.com", "https://api.github.com/repos"), true), |u| (u, false))
}

fn read(v: &Value, real: bool) -> Option<Release> {
    let version = v["tag_name"].as_str()?.trim_start_matches('v').to_string();
    parts(&version)?;
    let system = if cfg!(all(windows, target_arch = "x86_64")) { "windows" } else if real { "none" } else { "test" };
    let name = format!("rusel-v{version}-{system}.zip");
    let package = v["assets"].as_array().into_iter().flatten().find(|a| a["name"] == name.as_str()).and_then(|a| {
        let url = a["browser_download_url"].as_str().filter(|u| !real || u.starts_with(&format!("{HOME}/releases/download/")))?;
        let sum = a["digest"].as_str()?.strip_prefix("sha256:")?;
        Some((url.to_string(), a["size"].as_u64()?, sum.to_string()))
    });
    Some(Release { version, package })
}

fn newest() -> Result<Option<Release>, String> {
    let (base, real) = base();
    let a = net::ask(&format!("{base}/releases/latest"), &[("Accept", "application/vnd.github+json"), ("User-Agent", "Rusel")], None)?;
    match a.status {
        200 => {}
        404 => return Ok(None), // nothing released yet
        n => return Err(tf!("GitHub 没有回答（{}），稍后再试。", n)),
    }
    let r = serde_json::from_slice(&a.body).ok().and_then(|v| read(&v, real)).ok_or(tr("看不懂 GitHub 给的版本信息。"))?;
    Ok(Some(r).filter(|r| parts(&r.version) > parts(VERSION)))
}

fn folder() -> Option<PathBuf> {
    store::talk_dir().parent().map(|d| d.join("update"))
}

fn me() -> Option<(PathBuf, String)> {
    // The checks must not replace the program that runs them.
    let exe = if cfg!(test) { PathBuf::from(std::env::var_os("RUSEL_SELF")?) } else { std::env::current_exe().ok()? };
    Some((exe.parent()?.to_path_buf(), exe.file_name()?.to_str()?.to_string()))
}

pub const EXE: &str = if cfg!(windows) { "rusel.exe" } else { "rusel" };

/// Unpacks the folder that holds the program. Only plain files directly in it.
fn unpack(zip: &Path, to: &Path) -> Result<(), String> {
    let bad = |e: &dyn std::fmt::Display| tf!("更新包解不开：{}", e);
    let mut z = zip::ZipArchive::new(std::fs::File::open(zip).map_err(|e| bad(&e))?).map_err(|e| bad(&e))?;
    let names: Vec<String> = z.file_names().filter_map(|n| Some(n.ok()?.into_owned())).collect();
    let at = names.iter().find(|n| n.rsplit('/').next() == Some(EXE)).ok_or_else(|| bad(&EXE))?.trim_end_matches(EXE).to_string();
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).map_err(|e| bad(&e))?;
    for n in &names {
        let Some(name) = n.strip_prefix(&at).filter(|s| !s.is_empty() && !s.contains(['/', '\\', ':'])) else { continue };
        let mut b = vec![];
        z.by_name(n).map_err(|e| bad(&e))?.take(200 << 20).read_to_end(&mut b).map_err(|e| bad(&e))?;
        std::fs::write(to.join(name), b).map_err(|e| bad(&e))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(to.join(EXE), std::fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

/// Whether this program may write where it lies. In a protected folder the user has to do it.
fn writable(d: &Path) -> bool {
    let p = d.join(".rusel-write-test");
    let ok = std::fs::write(&p, b"").is_ok();
    let _ = std::fs::remove_file(p);
    ok
}

fn look(phase: &Mutex<Phase>, wake: &dyn Fn()) -> Result<Phase, String> {
    let Some(r) = newest()? else { return Ok(Phase::Newest) };
    let (Some((url, size, sum)), Some(all), Some((dir, _))) = (r.package, folder(), me()) else { return Ok(Phase::ByHand(r.version)) };
    if !writable(&dir) {
        return Ok(Phase::ByHand(r.version));
    }
    let _ = std::fs::remove_dir_all(&all);
    std::fs::create_dir_all(&all).map_err(|e| tf!("写不进硬盘：{}", e))?;
    let zip = all.join("package.zip");
    let shown = std::cell::Cell::new(0);
    install::download(&url, &zip, size, &sum, &|got| {
        *phase.lock().unwrap() = Phase::Getting(r.version.clone(), got, size);
        if got - shown.replace(got.max(shown.get())) > 0 { wake() }
    }, &AtomicBool::new(false))?;
    let new = all.join(&r.version);
    unpack(&zip, &new)?;
    let _ = std::fs::remove_file(zip);
    // One that cannot start here, or is not what it says it is, never takes this one's place.
    let ok = engine::quiet(Command::new(new.join(EXE)).args([TRY, &r.version])).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    if ok { Ok(Phase::Ready(r.version, new)) } else { Err(tr("新版在这台电脑上打不开，没有更新。").into()) }
}

/// Moves the new files in and keeps the old ones as `….old`, whose paths it returns. If one fails,
/// everything goes back. The guide and licence only follow where the whole package lies together, so
/// that nothing of the user's is taken for them.
pub fn place(new: &Path, dir: &Path, exe: &str) -> std::io::Result<Vec<PathBuf>> {
    let mut done: Vec<(PathBuf, PathBuf, bool)> = vec![];
    let all: Vec<_> = std::fs::read_dir(new)?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let whole = all.iter().all(|n| n == EXE || dir.join(n).exists());
    let r = all.iter().filter(|n| whole || *n == EXE || n.ends_with(".dll")).try_for_each(|n| {
        // The user may have given the program another name.
        let to = dir.join(if n == EXE { exe } else { n });
        let old = dir.join(format!("{}.old", to.file_name().unwrap_or_default().to_string_lossy()));
        let _ = std::fs::remove_file(&old);
        let had = to.exists();
        if had { std::fs::rename(&to, &old)? }
        done.push((to.clone(), old, had));
        std::fs::copy(new.join(n), &to).map(|_| ())
    });
    if r.is_err() {
        for (to, old, had) in done.into_iter().rev() {
            let _ = std::fs::remove_file(&to);
            if had { let _ = std::fs::rename(old, to); }
        }
        return r.map(|_| vec![]);
    }
    Ok(done.into_iter().filter(|d| d.2).map(|d| d.1).collect())
}

/// The replaced files, one path a line.
fn list() -> Option<PathBuf> {
    folder().map(|d| d.join("replaced.txt"))
}

/// After a start that worked: the previous version and what was unpacked are no longer needed.
pub fn tidy() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(8));
        let Some(l) = list() else { return };
        for p in std::fs::read_to_string(&l).unwrap_or_default().lines().filter(|p| p.ends_with(".old")) {
            let _ = std::fs::remove_file(p);
        }
        let _ = std::fs::remove_file(l);
    });
}

impl App {
    /// Looks for a new version, now or when it is time again.
    pub fn check_update(&mut self, now: bool) {
        let due = self.update.asked.is_none_or(|t| t.elapsed() > EVERY);
        let quiet = self.sh.saved.no_updates || cfg!(test) && std::env::var_os("RUSEL_UPDATES").is_none();
        // In the tray no picture is drawn for days, so the next look has to be asked for.
        if let Some(t) = self.update.asked.filter(|_| !quiet && !due) { self.sh.ctx.request_repaint_after(EVERY.saturating_sub(t.elapsed()) + Duration::from_secs(1)) }
        if !now && (quiet || !due) {
            return;
        }
        let mut p = self.update.phase.lock().unwrap();
        if matches!(*p, Phase::Checking | Phase::Getting(..) | Phase::Ready(..) | Phase::Placed(_)) {
            return;
        }
        *p = Phase::Checking;
        self.update.asked = Some(Instant::now());
        let (phase, ctx) = (self.update.phase.clone(), self.sh.ctx.clone());
        std::thread::spawn(move || {
            let r = look(&phase, &|| ctx.request_repaint_after(Duration::from_millis(200)));
            *phase.lock().unwrap() = r.unwrap_or_else(Phase::Failed);
            ctx.request_repaint();
        });
    }

    /// Puts a fetched version in place. Returns whether the next start is a new one.
    pub fn take_update(&mut self) -> bool {
        let mut p = self.update.phase.lock().unwrap();
        if let (Phase::Ready(v, new), Some((dir, exe))) = (p.clone(), me()) {
            *p = match place(&new, &dir, &exe) {
                Ok(old) => {
                    if let Some(l) = list() { let _ = std::fs::write(l, old.iter().map(|p| p.to_string_lossy() + "\n").collect::<String>()); }
                    Phase::Placed(v)
                }
                Err(_) => Phase::ByHand(v),
            };
        }
        matches!(*p, Phase::Placed(_))
    }

    /// Someone who keeps Rusel in the tray never closes it, so the new version would never come. It takes over while
    /// nobody looks and nothing runs, in the tray again.
    pub fn update_unseen(&mut self, asks: &mut Vec<shell::Ask>) {
        let Some(t) = self.update.unseen.filter(|_| !self.update.again && matches!(*self.update.phase.lock().unwrap(), Phase::Ready(..))) else { return };
        if t.elapsed() < UNSEEN {
            self.sh.ctx.request_repaint_after(UNSEEN.saturating_sub(t.elapsed()) + Duration::from_secs(1));
        } else if self.chats.iter().all(|c| c.at_rest()) && self.sign.is_none() && self.install.is_none() && self.take_update() {
            self.restart(asks);
        }
    }

    /// Closes this version and opens the new one, with the same conversations.
    fn restart(&mut self, asks: &mut Vec<shell::Ask>) {
        self.update.again = true;
        let open = [self.parked, self.now].into_iter().flatten().filter_map(|n| self.chats.iter().find(|c| c.no == n));
        self.sh.saved.reopen = open.map(|c| (c.dir.clone(), c.session.clone().unwrap_or_default(), c.input.clone())).collect();
        self.sh.saved.save();
        asks.push(shell::Ask::Quit);
    }

    pub fn reopen(&mut self, all: Vec<(PathBuf, String, String)>) {
        for (dir, id, text) in all {
            // One that was deleted or lies elsewhere is not in the list; what was typed still comes back.
            match store::sessions(&dir).into_iter().find(|p| p.id == id) {
                Some(p) => {
                    let t = self.sh.saved.titles.get(&id).unwrap_or(&p.title).clone();
                    self.open_past(dir, &p, t);
                }
                None => self.new_chat(dir),
            }
            if let Some(c) = self.chat() { c.input = text }
        }
    }

    /// The last thing the closing program does.
    pub fn leave(&mut self) {
        // The next one must not find this one and leave again.
        crate::tray::gone();
        let new = self.take_update() && self.update.again;
        // The one that was just installed takes over, else the updated one.
        if let Some(p) = self.setup.go.take().or_else(|| me().filter(|_| new).map(|(d, e)| d.join(e))) {
            let _ = Command::new(p).args(self.update.unseen.map(|_| crate::setup::SMALL)).spawn();
        }
    }

    /// Above the account, while a new version waits. Returns its height.
    pub fn update_room(&self) -> f32 {
        if matches!(*self.update.phase.lock().unwrap(), Phase::Ready(..) | Phase::ByHand(_) | Phase::Placed(_)) { 52.0 } else { 0.0 }
    }

    pub fn update_card(&mut self, ui: &mut Ui, r: Rect, asks: &mut Vec<shell::Ask>) {
        let l = crate::theme::look(ui);
        let (v, by_hand) = match &*self.update.phase.lock().unwrap() { Phase::Ready(v, _) | Phase::Placed(v) => (v.clone(), false), Phase::ByHand(v) => (v.clone(), true), _ => return };
        ui.painter().rect(r, 10, l.soft, Stroke::new(1.0_f32, l.accent.gamma_multiply(0.5)), egui::StrokeKind::Inside);
        ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, tf!("新版 {}", v), bold(13.0), l.ink);
        let busy = self.chats.iter().any(|c| c.busy);
        // Not in the flow of the sidebar: it stands at the bottom, below the list.
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(r.shrink(6.0)).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let b = ui.add_enabled_ui(by_hand || !busy, |ui| button(ui, None, if by_hand { tr("去下载") } else { tr("重启更新") }, true, None, 30.0)).inner;
        let b = if by_hand { b.on_hover_text(tr("这个位置不能自动更新，请下载后替换")) } else { b.on_hover_text(tr("关闭并打开新版。不点也行，下次打开就是新版")).on_disabled_hover_text(tr("等 Claude 做完这一轮再重启")) };
        if b.clicked() {
            if by_hand {
                ui.ctx().open_url(OpenUrl::new_tab(format!("{HOME}/releases/latest")));
            } else if self.take_update() {
                self.restart(asks);
            }
        }
    }

    /// In Settings > About.
    pub fn update_line(&mut self, ui: &mut Ui) {
        let mb = |b: u64| (b + 524_288) / 1_048_576;
        let p = self.update.phase.lock().unwrap().clone();
        let t = match &p {
            Phase::Idle => tr("新版从 GitHub 下载，核对校验码后才会换上").to_string(),
            Phase::Checking => tr("正在检查…").into(),
            Phase::Newest => tf!("{} 已经是最新的", VERSION),
            Phase::Getting(v, got, all) => tf!("正在下载 {}：{} / {} MB", v, mb(*got), mb(*all)),
            Phase::Ready(v, _) | Phase::Placed(v) => tf!("{} 已经准备好，重启后换上", v),
            Phase::ByHand(v) => tf!("有新版 {}，请在下面的地址下载", v),
            Phase::Failed(e) => e.clone(),
        };
        crate::settings::line(ui, tr("自动更新"), &t, 270.0, |ui| {
            if let Some(v) = pills(ui, self.sh.saved.no_updates, &[(true, tr("关")), (false, tr("开"))]) {
                self.sh.saved.no_updates = v;
                self.sh.saved.save();
            }
            let still = !matches!(p, Phase::Checking | Phase::Getting(..));
            if ui.add_enabled_ui(still, |ui| button(ui, None, tr("检查更新"), false, None, 32.0)).inner.clicked() { self.check_update(true) }
        });
    }
}

// ---- what is new, shown once after an update ----

/// By version, the newest first. Each line is a text of the interface.
pub const NEWS: &[(&str, &[&str])] = &[
    ("0.11.12", &[
        "很长的消息不再让对话变成空白",
        "发送按钮旁边可以撤回：回退上一步，或回退上一整轮",
        "拖进来或粘贴的文件和文件夹显示成附件，不再是一段路径",
        "第一条消息很长时，对话不再从左边的列表里消失",
    ]),
    ("0.11.11", &[
        "设置 > 通用里可以把 Rusel 的图标放到桌面，也可以拿掉",
    ]),
    ("0.11.10", &[
        "设置 > 关于里有了反馈和联系的邮箱",
    ]),
    ("0.11.9", &[
        "能导入 claude.ai 的新版导出：选下载清单，Rusel 会帮你打开聊天记录的下载链接",
        "导入时只带来改过以后的提问和最后一次回答，不再混在一起",
        "第一次打开“聊天”先显示 Rusel 自己的界面，你原来的选择不变",
    ]),
    ("0.11.8", &[
        "按钮、菜单、切换和新消息有了轻微的动效，设置 > 通用里可以关掉",
        "Claude 回答时只重画变化的部分，更省 CPU",
    ]),
    ("0.11.7", &[
        "代码页不选文件夹也能直接开始",
        "用量里列出每个模型最近用在哪些项目和对话，点开看每次调用",
        "点输入框里的小圆环，能看这个对话用了多少和套餐还剩多少",
        "从 claude.ai 导出的聊天可以一次全部导入，显示在左边，点开能接着聊",
        "对话默认永久保留，不再 30 天没动就被 Claude Code 删掉。也可以自己设天数",
        "一直留在托盘时，没有任务在跑就会自己换上新版",
        "可以安装到电脑，在“程序和功能”里看到版本和链接，也能卸载",
        "可以开机自启动，打开窗口或最小化",
        "可以选官方网页离开多久后关闭，释放内存",
        "可以添加多个 Claude 账号，随时切换",
        "可以留在托盘，做完或要你确认时发通知，按 Ctrl+Alt+R 叫出来",
        "回答下面有用量、时间、复制、分支和撤回，右边可以快速跳转",
        "中转站的线路点一下就能导入",
        "别的软件给 Claude Desktop 接好的模型和工具，这里也能用",
    ]),
    ("0.11.6", &[
        "代码页可以选文件夹和运行位置：本地、云端、SSH 和 WSL",
        "可以从头新建项目，或粘贴地址克隆仓库",
        "软件会自己更新，重启后换上新版",
        "打 / 出来的列表可以正常往下滑了",
        "官方网页上写明了：它的账户和设置与 Rusel 里的分开",
    ]),
];

/// What came after the version somebody used before.
pub fn news(seen: &str) -> Vec<(&'static str, &'static [&'static str])> {
    match parts(seen) {
        Some(_) => NEWS.iter().filter(|n| parts(n.0) > parts(seen)).copied().take(5).collect(),
        None => NEWS.iter().filter(|n| n.0 == VERSION).copied().collect(),
    }
}

impl App {
    pub fn news_view(&mut self, ui: &Ui) {
        if self.news.is_empty() {
            return;
        }
        let l = crate::theme::look(ui);
        let r = egui::Modal::new("news".into()).frame(egui::Frame::popup(ui.style()).inner_margin(26).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(430.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                mark(ui, r.center(), 40.0);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.add_space(1.0);
                    ui.label(egui::RichText::new(tf!("已更新到 Rusel {}", VERSION)).font(bold(18.0)));
                    ui.label(small(tr("这次有什么不一样"), l.dim));
                });
            });
            ui.add_space(10.0);
            let many = self.news.len() > 1;
            let rows: usize = self.news.iter().map(|n| n.1.len()).sum();
            egui::ScrollArea::vertical().max_height(340.0).min_scrolled_height((rows as f32 * 46.0).min(340.0)).show(ui, |ui| {
                for (v, all) in &self.news {
                    if many { ui.label(egui::RichText::new(*v).font(bold(14.0))); }
                    for t in *all {
                        ui.horizontal_top(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(18.0, 22.0), Sense::hover());
                            icon(ui.painter(), r.center(), 13.0, Icon::Check, l.accent);
                            ui.add(egui::Label::new(egui::RichText::new(tr(t)).size(14.5).line_height(Some(22.0))).wrap());
                        });
                        ui.add_space(4.0);
                    }
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if button(ui, None, tr("知道了"), true, Some(110.0), 38.0).clicked() { ui.close() }
                if button(ui, Some(Icon::Globe), tr("在 GitHub 上看全部"), false, None, 38.0).clicked() { ui.ctx().open_url(OpenUrl::new_tab(format!("{HOME}/releases"))) }
            });
        });
        if r.should_close() {
            self.news.clear();
            self.sh.saved.seen = VERSION.into();
            self.sh.saved.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_newer_version() {
        assert!(parts("0.12.0") > parts("v0.11.10") && parts("0.11.10") > parts("0.11.9") && parts("1.0.0") > parts("0.99.99"));
        assert!(parts("0.12").is_none() && parts("0.12.0-beta").is_none() && parts("").is_none());
        assert_eq!(NEWS[0].0, VERSION, "这个版本还没有写更新内容");
        assert!(news(VERSION).is_empty() && news("").len() == 1 && news(NEWS[1].0).len() == 1);
    }

    #[test]
    fn takes_packages_only_from_the_project() {
        let r = |url: &str, sum: &str| read(&serde_json::json!({"tag_name": "v9.0.0", "assets": [{"name": format!("rusel-v9.0.0-{}.zip", if cfg!(windows) { "windows" } else { "none" }), "size": 5, "digest": sum, "browser_download_url": url}]}), true).unwrap().package.is_some();
        let good = format!("{HOME}/releases/download/v9.0.0/rusel.zip");
        assert!(r(&good, "sha256:ab") && !r(&good, "md5:ab") && !r("https://github.com/someone/rusel/releases/download/v9.0.0/rusel.zip", "sha256:ab"));
    }

    /// The program gets its new files under its own name, or keeps every old one.
    #[test]
    fn moves_in_or_leaves_everything() {
        let t = crate::source::Temp::new().unwrap();
        let (new, dir) = (t.0.join("new"), t.0.join("dir"));
        std::fs::create_dir_all(&new).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let put = |d: &Path, n: &str, t: &str| std::fs::write(d.join(n), t).unwrap();
        let has = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap_or_default();
        put(&new, EXE, "new");
        put(&new, "a.dll", "new");
        put(&new, "guide.md", "new");
        put(&dir, "my-rusel", "old");
        place(&new, &dir, "my-rusel").unwrap();
        // The guide was not there, so the program lies among other files.
        assert_eq!((has("my-rusel"), has("my-rusel.old"), has("a.dll"), has("guide.md")), ("new".into(), "old".into(), "new".into(), "".into()));
        // A folder can't be copied like a file, so this one fails half-way.
        std::fs::create_dir(new.join("zz")).unwrap();
        std::fs::create_dir(dir.join("zz")).unwrap();
        put(&dir, "guide.md", "mine");
        assert!(place(&new, &dir, "my-rusel").is_err());
        assert_eq!((has("my-rusel"), has("guide.md")), ("new".into(), "mine".into()));
    }

    /// With a real package on a server of our own (RUSEL_UPDATES) and a real program (RUSEL_SELF),
    /// which is running all the time. Run by hand before a release, mostly on Windows.
    #[test]
    fn replaces_a_running_program() {
        if std::env::var_os("RUSEL_SWAP").is_none() { return }
        let (dir, exe) = me().unwrap();
        let mut old = Command::new(dir.join(&exe)).spawn().unwrap();
        std::thread::sleep(Duration::from_secs(4));
        let phase = Mutex::new(Phase::Checking);
        let r = look(&phase, &|| {}).unwrap();
        let Phase::Ready(v, new) = r else { panic!("{r:?}") };
        assert!(old.try_wait().unwrap().is_none(), "旧版自己关掉了");
        let kept = place(&new, &dir, &exe).unwrap();
        assert!(old.try_wait().unwrap().is_none() && kept.iter().any(|p| p.ends_with(format!("{exe}.old"))), "{kept:?}");
        assert!(Command::new(dir.join(&exe)).args([TRY, &v]).status().unwrap().success(), "换上的不是新版");
        old.kill().unwrap();
        old.wait().unwrap();
        for p in kept { std::fs::remove_file(p).unwrap() }
    }
}
