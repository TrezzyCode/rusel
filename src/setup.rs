//! Puts Rusel on the computer like any other program: a folder of its own, shortcuts, an entry under
//! "Programs and Features" with version, author and links, and a way to remove all of it again.
//! Everything is for this user only, so Windows never asks for an administrator.
//!
//! The entry starts `rusel.exe --uninstall`. A program can't delete itself while it runs, so that one
//! copies itself to the temporary folder and goes on from there. Only files that Rusel put somewhere
//! are deleted, never a folder with something else in it.
use crate::about::{AUTHOR, HOME};
use crate::i18n::tr;
use crate::theme::*;
use crate::update::{parts, EXE, VERSION};
use crate::{shell, store, tf, App};
use egui::{pos2, vec2, RichText, Ui, UiBuilder};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Remove Rusel; asked for by Windows.
pub const REMOVE: &str = "--uninstall";
/// The same from the copy in the temporary folder, followed by the folder to remove.
const REMOVE_FROM: &str = "--uninstall-from";
/// Start as a button in the taskbar, for a start with the computer.
pub const SMALL: &str = "--minimized";

const NAME: &str = if cfg!(test) { "Rusel test" } else { "Rusel" };
const ENTRY: &str = if cfg!(test) { r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Rusel test" } else { r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Rusel" };
/// Tells Windows the name and picture of who sends the notifications.
const SENDER: &str = if cfg!(test) { r"Software\Classes\AppUserModelId\TrezzyCode.Rusel.Test" } else { r"Software\Classes\AppUserModelId\TrezzyCode.Rusel" };
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows notes that the user switched a program off in Task Manager.
const ALLOWED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// What a package holds besides the program.
const PARTS: [&str; 7] = ["WebView2Loader.dll", "LICENSE.txt", "NOTICE.txt", "THIRD-PARTY-NOTICES.txt", "Guide.md", "使用说明.md", "先看这里.txt"];

/// Whether this system has any of this.
pub const HERE: bool = cfg!(any(windows, test));

/// The program that runs, and its folder. Checks name one of their own.
pub fn me() -> Option<PathBuf> {
    if cfg!(test) { std::env::var_os("RUSEL_SELF").map(PathBuf::from) } else { std::env::current_exe().ok() }
}

/// Where programs of this user live.
fn base() -> Option<PathBuf> {
    if cfg!(test) { std::env::var_os("RUSEL_APPS").map(PathBuf::from) } else if cfg!(windows) { Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs")) } else { None }
}

fn place() -> Option<PathBuf> {
    base().map(|b| b.join("Rusel"))
}

/// The folder Rusel is installed in, if this is the installed one.
pub fn installed() -> Option<PathBuf> {
    let (dir, entry) = (me()?.parent()?.to_path_buf(), reg::text(ENTRY, "InstallLocation")?);
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
    (real(&dir) == real(Path::new(&entry))).then_some(dir)
}

/// The version installed, if it is older than this one.
fn older() -> Option<String> {
    reg::text(ENTRY, "DisplayVersion").filter(|v| parts(v).is_some() && parts(v) < parts(VERSION))
}

/// For the checks: as if this version were installed somewhere, or none.
#[cfg(test)]
pub fn pretend(v: Option<&str>) {
    match v { Some(v) => reg::set(ENTRY, "DisplayVersion", v).unwrap(), None => reg::drop_all(ENTRY) }
}

/// Copies the package next to the running program into `to`. Files in use there are moved aside first.
fn copy(from: &Path, exe: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    let all = std::iter::once((exe.to_path_buf(), to.join(EXE))).chain(PARTS.iter().map(|n| (from.join(n), to.join(n)))).filter(|(f, _)| f.is_file());
    for (f, t) in all {
        let old = t.with_file_name(format!("{}.old", t.file_name().unwrap_or_default().to_string_lossy()));
        let _ = std::fs::remove_file(&old);
        let had = t.exists();
        if had { std::fs::rename(&t, &old)? }
        if let Err(e) = std::fs::copy(&f, &t) {
            let _ = std::fs::remove_file(&t);
            if had { let _ = std::fs::rename(&old, &t); }
            return Err(e);
        }
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

/// Installs the running program and returns the new one.
pub fn install(desktop: bool) -> Result<PathBuf, String> {
    let (exe, to) = me().zip(place()).ok_or(tr("找不到放程序的文件夹。"))?;
    let bad = |e: &dyn std::fmt::Display| tf!("没有装上：{}", e);
    copy(exe.parent().ok_or(tr("找不到放程序的文件夹。"))?, &exe, &to).map_err(|e| bad(&e))?;
    let new = to.join(EXE);
    links::make(links::Place::Menu, &new).map_err(|e| bad(&e))?;
    // One made in Settings by the unpacked program has to open the installed one from now on.
    if desktop || links::there(links::Place::Desktop) {
        // Without it the program still works.
        let _ = links::make(links::Place::Desktop, &new);
    }
    register(&to).map_err(|e| bad(&e))?;
    if let Some(s) = start() { set_start(Some(s), &new) }
    if crate::link::opened_by(&exe) { crate::link::take(&new) }
    Ok(new)
}

/// The entry under "Programs and Features".
fn register(dir: &Path) -> std::io::Result<()> {
    let exe = dir.join(EXE).to_string_lossy().into_owned();
    let size: u64 = std::iter::once(EXE).chain(PARTS).filter_map(|n| std::fs::metadata(dir.join(n)).ok()).map(|m| m.len()).sum();
    for (n, t) in [
        ("DisplayName", format!("{NAME} {VERSION}")),
        ("DisplayVersion", VERSION.into()),
        ("Publisher", AUTHOR.into()),
        ("DisplayIcon", format!("{exe},0")),
        ("InstallLocation", dir.to_string_lossy().into_owned()),
        ("UninstallString", format!("\"{exe}\" {REMOVE}")),
        ("URLInfoAbout", HOME.into()),
        ("HelpLink", format!("{HOME}/issues")),
        ("URLUpdateInfo", format!("{HOME}/releases")),
    ] {
        reg::set(ENTRY, n, &t)?;
    }
    if reg::text(ENTRY, "InstallDate").is_none() {
        let (y, m, d) = date(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86400) as i64);
        reg::set(ENTRY, "InstallDate", &format!("{y:04}{m:02}{d:02}"))?;
    }
    for (n, v) in [("EstimatedSize", (size / 1024) as u32), ("NoModify", 1), ("NoRepair", 1)] {
        reg::number(ENTRY, n, v)?;
    }
    Ok(())
}

/// Year, month and day of a day counted from 1970.
pub fn date(day: i64) -> (i64, i64, i64) {
    let z = day + 719_468;
    let e = z.rem_euclid(146_097);
    let y = (e - e / 1460 + e / 36_524 - e / 146_096) / 365;
    let n = e - (365 * y + y / 4 - y / 100);
    let m = (5 * n + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    (y + z.div_euclid(146_097) * 400 + (month <= 2) as i64, month, n - (153 * m + 2) / 5 + 1)
}

/// At every start: after an update the entry has to show the new version.
pub fn refresh() {
    if let Some(d) = installed().filter(|_| reg::text(ENTRY, "DisplayVersion").as_deref() != Some(VERSION)) {
        let _ = register(&d);
    }
}

// ---- starting with the computer ----

/// How Rusel starts with the computer; None is not at all.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Start { Open, Small }

pub fn start() -> Option<Start> {
    let t = reg::text(RUN, NAME)?;
    // Windows keeps an odd number there for programs switched off in Task Manager.
    if reg::first_byte(ALLOWED, NAME).is_some_and(|b| b & 1 == 1) { return None }
    Some(if t.ends_with(SMALL) { Start::Small } else { Start::Open })
}

fn set_start(s: Option<Start>, exe: &Path) {
    reg::drop(ALLOWED, NAME);
    match s {
        None => reg::drop(RUN, NAME),
        Some(s) => { let _ = reg::set(RUN, NAME, &format!("\"{}\"{}", exe.display(), if s == Start::Small { format!(" {SMALL}") } else { String::new() })); }
    }
}

// ---- removing it ----

/// Notes who sends the notifications. Windows shows none from a program it doesn't know.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn sender() {
    let _ = reg::set(SENDER, "DisplayName", NAME);
    let Some(p) = store::state_file().map(|f| f.with_file_name("icon.png")) else { return };
    if p.exists() || std::fs::write(&p, include_bytes!("../assets/icon64.png")).is_ok() {
        let _ = reg::set(SENDER, "IconUri", &p.display().to_string());
    }
}

/// Whether `dir` still has a running Rusel in it: Windows lets nobody write to a program that runs.
fn running(dir: &Path) -> bool {
    let exe = dir.join(EXE);
    exe.exists() && std::fs::OpenOptions::new().write(true).open(exe).is_err()
}

/// Deletes the program and everything `install` made. What else lies in the folder stays.
fn remove(dir: &Path) -> Result<(), String> {
    if running(dir) {
        // It may sit in the tray, where nobody sees it.
        crate::tray::ask_to_leave(&dir.join(EXE));
        for _ in 0..40 {
            if !running(dir) { break }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    if running(dir) {
        return Err(tr("Rusel 还开着。先关掉它，再点一次“卸载”。").into());
    }
    std::fs::remove_file(dir.join(EXE)).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| tf!("没有删掉：{}", e))?;
    for n in std::iter::once(EXE).chain(PARTS) {
        let _ = std::fs::remove_file(dir.join(n));
        let _ = std::fs::remove_file(dir.join(format!("{n}.old")));
    }
    let _ = std::fs::remove_dir(dir);
    for p in [links::Place::Menu, links::Place::Desktop] {
        let _ = links::drop(p);
    }
    reg::drop(RUN, NAME);
    reg::drop(ALLOWED, NAME);
    reg::drop_all(ENTRY);
    reg::drop_all(SENDER);
    if crate::link::opened_by(&dir.join(EXE)) { crate::link::give_back(&store::Saved::load().link_before) }
    Ok(())
}

/// What the program was started for, if it is not to open its usual window.
pub fn asked(args: &[String]) -> bool {
    if args.first().is_some_and(|a| a == REMOVE || a == REMOVE_FROM) { crate::i18n::choose(&store::Saved::load().lang) }
    match args.first().map(String::as_str) {
        Some(REMOVE) => {
            let from = me().and_then(|e| Some((e.parent()?.to_path_buf(), e)));
            let to = std::env::temp_dir().join(format!("rusel-uninstall-{}", std::process::id()));
            if let Some((dir, exe)) = from {
                let ok = copy(&dir, &exe, &to).is_ok() && Command::new(to.join(EXE)).arg(REMOVE_FROM).arg(&dir).current_dir(&to).spawn().is_ok();
                if !ok { rfd::MessageDialog::new().set_title("Rusel").set_description(tr("卸载没能开始。请先关掉 Rusel，再试一次。")).show(); }
            }
            true
        }
        Some(REMOVE_FROM) => {
            let Some(dir) = args.get(1).map(PathBuf::from) else { return true };
            let icon = egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 };
            let view = egui::ViewportBuilder::default().with_title(tr("卸载 Rusel")).with_icon(icon).with_inner_size([480.0, 320.0]).with_resizable(false).with_maximize_button(false);
            let _ = shell::run(view, false, |ctx, dark| Leave::new(ctx, dark, dir));
            clean_up();
            true
        }
        _ => false,
    }
}

/// The copy in the temporary folder goes a moment after it closed.
fn clean_up() {
    #[cfg(windows)]
    if let Some(d) = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())) {
        use std::os::windows::process::CommandExt;
        // Only the folder made above, never the one of an installed or unpacked Rusel.
        if d.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rusel-uninstall-")) {
            let _ = Command::new("cmd").raw_arg(format!("/d /c ping -n 4 127.0.0.1 >nul & rmdir /s /q \"{}\"", d.display())).current_dir(std::env::temp_dir()).creation_flags(0x0800_0000).spawn();
        }
    }
}

/// The window that asks before it removes Rusel.
pub struct Leave {
    dir: PathBuf,
    dark: bool,
    data: bool,
    bad: String,
    done: bool,
}

impl Leave {
    pub fn new(ctx: &egui::Context, dark: bool, dir: PathBuf) -> Self {
        let s = store::Saved::load();
        crate::i18n::choose(&s.lang);
        crate::setup(ctx);
        Self { dir, dark: s.dark.unwrap_or(dark), data: false, bad: String::new(), done: false }
    }
}

impl shell::App for Leave {
    fn update(&mut self, ui: &mut Ui) -> Vec<shell::Ask> {
        crate::motion::begin(ui.ctx(), None);
        ui.ctx().set_theme(if self.dark { egui::Theme::Dark } else { egui::Theme::Light });
        ui.style_mut().visuals = ui.ctx().style_of(ui.ctx().theme()).visuals.clone();
        let mut asks = vec![];
        let l = look(ui);
        let r = ui.max_rect().shrink2(vec2(28.0, 24.0));
        ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), egui::Sense::hover());
                mark(ui, r.center(), 44.0);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.add_space(3.0);
                    ui.label(RichText::new(if self.done { tr("已经卸载").to_string() } else { tf!("卸载 Rusel {}？", VERSION) }).font(bold(18.0)));
                    ui.label(small(tf!("作者 @{}", AUTHOR), l.dim));
                });
            });
            ui.add_space(14.0);
            if self.done {
                ui.label(RichText::new(if self.data { tr("程序和它的数据都删掉了。") } else { tr("程序已经删掉，设置和聊天记录还在。再装一次就能接着用。") }).size(14.0));
            } else {
                ui.label(RichText::new(tr("会删掉程序、快捷方式和开机自启动。")).size(14.0));
                ui.add_space(10.0);
                tick(ui, &mut self.data, tr("同时删除设置、聊天记录和保存的密钥"), tr("删了找不回来。代码对话和 Claude Code 会留着"));
                if !self.bad.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(&self.bad).size(13.0).color(l.red));
                }
            }
            let b = egui::Rect::from_min_max(pos2(r.left(), r.bottom() - 38.0), r.max);
            ui.scope_builder(UiBuilder::new().max_rect(b).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                if self.done {
                    if button(ui, None, tr("关闭"), true, Some(110.0), 38.0).clicked() { asks.push(shell::Ask::Close) }
                    return;
                }
                if button(ui, None, tr("卸载"), true, Some(110.0), 38.0).clicked() {
                    match remove(&self.dir) {
                        Ok(()) => {
                            if self.data { store::forget_everything() }
                            self.done = true;
                        }
                        Err(e) => self.bad = e,
                    }
                    ui.ctx().request_repaint();
                }
                if button(ui, None, tr("取消"), false, Some(90.0), 38.0).clicked() { asks.push(shell::Ask::Close) }
            });
        });
        crate::motion::end(ui.ctx());
        asks
    }
    fn on_paste(&mut self) {}
    fn on_exit(&mut self) {}
    fn dark(&self) -> bool { self.dark }
}

// ---- in the app ----

/// What the switch for the desktop icon does, and which icons it can't see.
fn icon_facts(ui: &mut Ui) {
    ui.set_width(330.0);
    ui.spacing_mut().item_spacing.y = 8.0;
    ui.label(RichText::new(tr("关于桌面图标")).font(bold(14.5)));
    for t in ["点“不放”只会删掉桌面上的快捷方式。Rusel、开始菜单、设置和聊天记录都不变，随时能放回来。", "改过名字的图标，这个开关认不出来，要自己删。", "你在桌面上删掉图标后，这里会自动变成“不放”。"] {
        ui.add(egui::Label::new(RichText::new(tr(t)).size(13.5).line_height(Some(20.0))).wrap());
    }
}

/// The question whether to install, and what came of it.
#[derive(Default)]
pub struct Ask {
    pub open: bool,
    no_desktop: bool,
    bad: String,
    /// Why the icon on the desktop could not be changed.
    icon_bad: String,
    /// The window that removes Rusel was opened, so this one closes.
    pub leave: bool,
    /// The installed program, to start when this one has closed.
    pub go: Option<PathBuf>,
}

impl App {
    /// Offers it once to someone who started Rusel from an unpacked folder, and again when that one is
    /// newer than the one installed.
    pub fn offer_setup(&mut self) {
        self.setup.open = HERE && base().is_some() && me().is_some() && installed().is_none() && (!self.sh.saved.asked_setup || older().is_some());
    }

    pub fn setup_view(&mut self, ui: &Ui, asks: &mut Vec<shell::Ask>) {
        if !self.setup.open || !self.news.is_empty() {
            return;
        }
        let l = look(ui);
        let r = egui::Modal::new("setup".into()).frame(egui::Frame::popup(ui.style()).inner_margin(26).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(430.0);
            let old = older();
            ui.label(RichText::new(if old.is_some() { tr("更新安装好的 Rusel？") } else { tr("把 Rusel 安装到这台电脑？") }).font(bold(18.0)));
            ui.add_space(6.0);
            ui.label(RichText::new(if let Some(v) = &old { tf!("电脑上安装的是 {}，现在打开的是 {}。更新后，快捷方式打开的就是新版，设置和聊天记录都不变。", v, VERSION) } else { tr("装好后会出现在开始菜单和“程序和功能”里，以后可以正常更新和卸载。不需要管理员权限，设置和聊天记录都不变。").into() }).size(14.0).line_height(Some(21.0)));
            ui.add_space(12.0);
            let mut on = !self.setup.no_desktop;
            if old.is_none() { tick(ui, &mut on, tr("在桌面放一个快捷方式"), "") } else { on = false }
            if old.is_none() { self.setup.no_desktop = !on }
            if !self.setup.bad.is_empty() {
                ui.add_space(8.0);
                ui.label(RichText::new(&self.setup.bad).size(13.0).color(l.red));
            }
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if button(ui, None, if old.is_some() { tr("更新") } else { tr("安装") }, true, Some(110.0), 38.0).clicked() {
                    match install(on) {
                        Ok(p) => {
                            self.setup.go = Some(p);
                            asks.push(shell::Ask::Quit);
                            ui.close();
                        }
                        Err(e) => self.setup.bad = e,
                    }
                }
                if button(ui, None, tr("先不安装"), false, None, 38.0).clicked() { ui.close() }
            });
        });
        if r.should_close() {
            self.setup.open = false;
            self.setup.bad.clear();
            self.sh.saved.asked_setup = true;
            self.sh.saved.save();
        }
    }

    /// In Settings > General.
    pub fn start_line(&mut self, ui: &mut Ui) {
        if !HERE { return }
        let Some(exe) = me() else { return };
        crate::settings::line(ui, tr("开机自启动"), tr("最小化时只待在托盘或任务栏"), 280.0, |ui| {
            if let Some(v) = crate::settings::pills(ui, start(), &[(Some(Start::Small), tr("最小化")), (Some(Start::Open), tr("打开窗口")), (None, tr("关"))]) { set_start(v, &exe) }
        });
    }

    /// In Settings > General.
    pub fn icon_line(&mut self, ui: &mut Ui) {
        if !HERE { return }
        let Some(exe) = me() else { return };
        let there = links::there(links::Place::Desktop);
        let about = if self.setup.icon_bad.is_empty() { tr("双击就能打开 Rusel").to_string() } else { self.setup.icon_bad.clone() };
        crate::settings::line(ui, tr("桌面图标"), &about, 270.0, |ui| {
            let hit = crate::settings::pills(ui, there, &[(true, tr("放在桌面")), (false, tr("不放"))]);
            ui.add_space(6.0);
            let b = icon_button(ui, Icon::Info, 28.0, tr("关于桌面图标"));
            egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .frame(egui::Frame::popup(ui.style()).inner_margin(16).corner_radius(14)).show(icon_facts);
            let Some(on) = hit else { return };
            let done = if on { links::make(links::Place::Desktop, &exe) } else { links::drop(links::Place::Desktop) };
            self.setup.icon_bad = done.err().map(|e| tf!("桌面图标没有改成：{}", e)).unwrap_or_default();
        });
    }

    /// In Settings > About.
    pub fn setup_line(&mut self, ui: &mut Ui) {
        if !HERE || base().is_none() || me().is_none() { return }
        let at = installed();
        let t = at.as_ref().map_or_else(|| tr("现在是从解压的文件夹运行的").to_string(), |d| d.display().to_string());
        crate::settings::line(ui, if at.is_some() { tr("已经安装") } else { tr("还没有安装") }, &t, 170.0, |ui| match at {
            Some(d) => if button(ui, None, tr("卸载…"), false, None, 32.0).clicked() {
                // The same as from Windows' settings. It says so if Rusel is still open.
                let _ = Command::new(d.join(EXE)).arg(REMOVE).spawn();
                self.setup.leave = true;
            },
            None => if button(ui, Some(Icon::Import), tr("安装到这台电脑"), false, None, 32.0).clicked() { self.setup.open = true },
        });
    }
}

// ---- Windows' registry, for this user ----

#[cfg(windows)]
pub mod reg {
    use windows_sys::Win32::System::Registry::*;

    fn wide(t: &str) -> Vec<u16> {
        t.encode_utf16().chain([0]).collect()
    }

    fn put(key: &str, name: &str, kind: u32, data: *const u8, len: usize) -> std::io::Result<()> {
        match unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr(), kind, data as _, len as u32) } {
            0 => Ok(()),
            e => Err(std::io::Error::from_raw_os_error(e as i32)),
        }
    }

    pub fn set(key: &str, name: &str, text: &str) -> std::io::Result<()> {
        let t = wide(text);
        put(key, name, REG_SZ, t.as_ptr() as _, t.len() * 2)
    }

    pub fn number(key: &str, name: &str, v: u32) -> std::io::Result<()> {
        put(key, name, REG_DWORD, v.to_le_bytes().as_ptr(), 4)
    }

    fn words(b: &[u8]) -> String {
        let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        String::from_utf16_lossy(&w)
    }

    fn get(key: &str, name: &str, kind: u32) -> Option<Vec<u8>> {
        get_at(HKEY_CURRENT_USER, key, name, kind)
    }

    fn get_at(root: HKEY, key: &str, name: &str, kind: u32) -> Option<Vec<u8>> {
        let (k, n, mut len) = (wide(key), wide(name), 0u32);
        unsafe {
            if RegGetValueW(root, k.as_ptr(), n.as_ptr(), kind, std::ptr::null_mut(), std::ptr::null_mut(), &mut len) != 0 { return None }
            let mut b = vec![0u8; len as usize];
            (RegGetValueW(root, k.as_ptr(), n.as_ptr(), kind, std::ptr::null_mut(), b.as_mut_ptr() as _, &mut len) == 0).then(|| { b.truncate(len as usize); b })
        }
    }

    pub fn text(key: &str, name: &str) -> Option<String> {
        Some(words(&get(key, name, RRF_RT_REG_SZ)?))
    }

    /// What an administrator set for a program, as the texts it consists of; the machine's before the user's.
    pub fn policy(key: &str, names: &[&str]) -> Option<serde_json::Value> {
        [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER].into_iter().find_map(|root| {
            let all: serde_json::Map<_, _> = names.iter().filter_map(|n| Some((n.to_string(), words(&get_at(root, key, n, RRF_RT_REG_SZ)?).into()))).collect();
            (!all.is_empty()).then_some(all.into())
        })
    }

    pub fn first_byte(key: &str, name: &str) -> Option<u8> {
        get(key, name, RRF_RT_REG_BINARY)?.first().copied()
    }

    pub fn drop(key: &str, name: &str) {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr()) };
    }

    pub fn drop_all(key: &str) {
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr()) };
    }
}

/// Elsewhere there is none; the checks get one in memory.
#[cfg(not(windows))]
pub mod reg {
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    static ALL: Mutex<BTreeMap<(String, String), String>> = Mutex::new(BTreeMap::new());

    pub fn set(key: &str, name: &str, text: &str) -> std::io::Result<()> {
        ALL.lock().unwrap().insert((key.into(), name.into()), text.into());
        Ok(())
    }
    pub fn number(key: &str, name: &str, v: u32) -> std::io::Result<()> { set(key, name, &v.to_string()) }
    pub fn text(key: &str, name: &str) -> Option<String> { ALL.lock().unwrap().get(&(key.into(), name.into())).cloned() }
    pub fn first_byte(key: &str, name: &str) -> Option<u8> { text(key, name)?.parse().ok() }
    pub fn drop(key: &str, name: &str) { ALL.lock().unwrap().remove(&(key.into(), name.into())); }
    pub fn drop_all(key: &str) { ALL.lock().unwrap().retain(|k, _| k.0 != key && !k.0.starts_with(&format!("{key}\\"))) }
}

// ---- shortcuts ----

mod links {
    use std::path::{Path, PathBuf};

    #[derive(Clone, Copy)]
    pub enum Place { Menu, Desktop }

    #[cfg(windows)]
    fn folder(p: Place) -> Option<PathBuf> {
        use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};
        // Asked from Windows, because OneDrive may have moved the desktop.
        unsafe {
            let id = match p { Place::Menu => &FOLDERID_Programs, Place::Desktop => &FOLDERID_Desktop };
            let t = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let s = t.to_string().ok();
            CoTaskMemFree(Some(t.0 as _));
            s.map(PathBuf::from)
        }
    }
    #[cfg(not(windows))]
    fn folder(p: Place) -> Option<PathBuf> {
        super::base().map(|b| b.join(match p { Place::Menu => "menu", Place::Desktop => "desktop" }))
    }

    fn file(p: Place) -> Option<PathBuf> {
        folder(p).map(|d| d.join(format!("{}.lnk", super::NAME)))
    }

    pub fn there(p: Place) -> bool {
        file(p).is_some_and(|f| f.is_file())
    }

    pub fn drop(p: Place) -> std::io::Result<()> {
        std::fs::remove_file(file(p).ok_or(std::io::ErrorKind::NotFound)?)
    }

    pub fn make(p: Place, exe: &Path) -> std::io::Result<()> {
        let f = file(p).ok_or(std::io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(f.parent().unwrap())?;
        write(&f, exe)
    }

    #[cfg(windows)]
    fn write(f: &Path, exe: &Path) -> std::io::Result<()> {
        use windows::core::{Interface, HSTRING};
        use windows::Win32::{System::Com::*, UI::Shell::{IShellLinkW, ShellLink}};
        unsafe {
            // The window's toolkit has usually done this already, which is fine.
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.SetPath(&HSTRING::from(exe))?;
            l.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap_or(exe)))?;
            l.SetIconLocation(&HSTRING::from(exe), 0)?;
            l.cast::<IPersistFile>()?.Save(&HSTRING::from(f), true)?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    fn write(f: &Path, exe: &Path) -> std::io::Result<()> {
        std::fs::write(f, exe.to_string_lossy().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_days() {
        assert_eq!([date(0), date(59), date(11_016), date(20_810)], [(1970, 1, 1), (1970, 3, 1), (2000, 2, 29), (2026, 12, 23)]);
    }

    /// Installed over an older one, shown to Windows, and gone again without touching anything else.
    #[test]
    fn comes_and_goes() {
        let t = crate::source::Temp::new().unwrap();
        let (from, to) = (t.0.join("unpacked"), t.0.join("apps").join("Rusel"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        let put = |p: PathBuf, x: &str| std::fs::write(p, x).unwrap();
        put(from.join("my-rusel.exe"), "new");
        put(from.join(PARTS[0]), "dll");
        put(from.join("holiday.jpg"), "mine");
        put(to.join(EXE), "old");
        put(to.join("notes.txt"), "mine too");
        copy(&from, &from.join("my-rusel.exe"), &to).unwrap();
        assert_eq!(std::fs::read_to_string(to.join(EXE)).unwrap(), "new");
        assert!(to.join(PARTS[0]).is_file() && !to.join("holiday.jpg").exists() && !to.join(format!("{EXE}.old")).exists());
        reg::set(ENTRY, "DisplayVersion", "0.11.1").unwrap();
        assert_eq!(older().as_deref(), Some("0.11.1"));
        register(&to).unwrap();
        assert!(older().is_none());
        assert_eq!(reg::text(ENTRY, "DisplayVersion").as_deref(), Some(VERSION));
        assert!(reg::text(ENTRY, "UninstallString").unwrap().ends_with("\" --uninstall"));
        for s in [Some(Start::Small), Some(Start::Open), None] {
            set_start(s, &to.join(EXE));
            assert_eq!(start(), s);
        }
        set_start(Some(Start::Open), &to.join(EXE));
        remove(&to).unwrap();
        assert!(!to.join(EXE).exists() && !to.join(PARTS[0]).exists() && start().is_none() && reg::text(ENTRY, "DisplayName").is_none());
        assert_eq!(std::fs::read_to_string(to.join("notes.txt")).unwrap(), "mine too");
    }
}
