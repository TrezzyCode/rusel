//! Skills and plugins. Claude Code finds, installs and runs them; this page only makes that possible
//! without a terminal. In a message box, / calls them.
use crate::i18n::tr;
use crate::settings::{line, note};
use crate::theme::*;
use crate::inspector::{self, Now, Report, Scan};
use crate::source::{self, Entry, Got, How, Temp};
use crate::{engine, persona, reveal, store, tf, App, Done};
use egui::{pos2, vec2, Color32, FontId, OpenUrl, RichText, Sense, Stroke, Ui};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

const GIT: &str = "https://git-scm.com/downloads/win";
/// How an address looks, shown where one is wanted.
const EXAMPLE: &str = "https://github.com/example/example-plugin";
/// How many plugins the search shows at once.
const SHOWN: usize = 40;
/// An imported skill holds instructions and small helpers. More than this is something else.
const BIG: u64 = 64 << 20;

pub struct Plugin {
    pub id: String,
    pub version: String,
    pub on: bool,
}

pub struct Skill {
    pub name: String,
    pub about: String,
    pub dir: PathBuf,
}

#[derive(Default)]
pub struct Mine {
    pub plugins: Vec<Plugin>,
    pub skills: Vec<Skill>,
    /// Without it Claude Code can't fetch plugins.
    pub git: bool,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct Offer {
    pub id: String,
    pub about: String,
    pub from: String,
}

#[derive(Default)]
pub struct State {
    pub mine: Option<Mine>,
    pub offers: Option<Result<Vec<Offer>, String>>,
    find: String,
    /// What `find` leaves, as places in `offers`, and for which words and how many offers that was.
    hits: Vec<usize>,
    hits_for: Option<(String, usize)>,
    pub address: String,
    /// About to be installed, after a look at where it comes from and what is in it.
    pub pick: Option<Pick>,
    looks: u64,
    getting_git: bool,
    /// The plugin or skill being changed right now.
    busy: Option<String>,
    sure: Option<String>,
    said: Option<(String, bool)>,
}

/// The way from "install this" to an installed plugin or skill.
#[derive(Default)]
pub struct Pick {
    /// Answers of an earlier look are thrown away.
    no: u64,
    from: String,
    /// What a repository holds, None while it is fetched.
    all: Option<Vec<Entry>>,
    repo: Option<Arc<Temp>>,
    pub entry: Option<Entry>,
    pub got: Option<Arc<Got>>,
    error: Option<String>,
    /// The security check and its window.
    pub scan: Option<Scan>,
    pub checking: bool,
    /// The user wants a plugin with known risks: the disclaimer, and whether it is accepted.
    pub anyway: bool,
    pub agreed: bool,
}

impl Pick {
    fn report(&self) -> Option<Report> {
        match self.scan.as_ref()?.now() { Now::Done(Ok(r)) => Some(r), _ => None }
    }

    fn risky(&self) -> bool {
        self.report().is_some_and(|r| !r.safe)
    }
}

/// The part of "name@marketplace" that people read.
fn short(id: &str) -> &str {
    id.split('@').next().unwrap_or(id)
}

/// Runs `claude plugin …` and reads the answer meant for programs.
fn plugin(args: &[&str]) -> Result<Value, String> {
    plugin_in(None, args)
}

/// The same with another settings folder than the user's.
pub fn plugin_in(at: Option<&Path>, args: &[&str]) -> Result<Value, String> {
    let exe = engine::find_claude().ok_or_else(|| tr("没有找到 Claude Code").to_string())?;
    let mut c = Command::new(exe);
    c.current_dir(store::talk_dir()).arg("plugin").args(args);
    if let Some(d) = at { c.env("CLAUDE_CONFIG_DIR", d); }
    let o = engine::quiet(&mut c).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    let out = String::from_utf8_lossy(&o.stdout);
    match serde_json::from_str::<Value>(out.trim()) {
        Ok(v) if v["outcome"].is_null() || v["outcome"] == "ok" => Ok(v),
        Ok(v) if v["failureCode"] == "git_missing" => Err(tr("装插件要用 Git，这台电脑上还没有。").into()),
        Ok(v) => Err(v["message"].as_str().unwrap_or("").trim().trim_end_matches(':').to_string()),
        Err(_) => Err(String::from_utf8_lossy(&o.stderr).trim().chars().take(300).collect()),
    }
}

fn has_git() -> bool {
    engine::quiet(Command::new("git").arg("--version")).stdin(Stdio::null()).output().is_ok_and(|o| o.status.success())
}

/// Windows' own package manager fetches the official installer, checks it and runs it.
fn get_git() -> Result<String, String> {
    let o = engine::quiet(Command::new("winget").args(["install", "--id", "Git.Git", "--exact", "--source", "winget", "--silent", "--disable-interactivity", "--accept-source-agreements", "--accept-package-agreements"])).stdin(Stdio::null()).output();
    if has_git() { return Ok(tr("Git 装好了，现在可以安装插件。").into()) }
    Err(match o {
        Err(_) => tr("这台电脑没有 winget，请用旁边的链接下载 Git。").into(),
        Ok(_) => tr("Git 没有装上，可能是网络不通，或者没有同意 Windows 的提示。可以再试一次，或者用旁边的链接下载。").into(),
    })
}

pub fn folder() -> Option<PathBuf> {
    Some(store::claude_dir()?.join("skills"))
}

fn own_skills() -> Vec<Skill> {
    let mut v: Vec<_> = folder().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().filter_map(|e| {
        let dir = e.path();
        let p = persona::parse(&dir, &std::fs::read_to_string(dir.join("SKILL.md")).ok()?);
        Some(Skill { name: e.file_name().to_string_lossy().into_owned(), about: p.about, dir })
    }).collect();
    v.sort_by_key(|s| s.name.to_lowercase());
    v
}

fn mine() -> Mine {
    let mut m = Mine { skills: own_skills(), git: has_git(), ..Default::default() };
    match plugin(&["list", "--json"]) {
        Ok(v) => m.plugins = v.as_array().into_iter().flatten().filter_map(|p| Some(Plugin { id: p["id"].as_str()?.into(), version: p["version"].as_str().unwrap_or("").into(), on: p["enabled"] == true })).collect(),
        Err(e) => m.error = Some(e),
    }
    m
}

fn offers(v: &Value) -> Vec<Offer> {
    v["available"].as_array().into_iter().flatten().filter_map(|p| {
        let from = if p["source"].is_string() { p["marketplaceName"].as_str() } else { p["source"]["url"].as_str().or(p["source"]["repo"].as_str()) };
        let about: String = p["description"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(240).collect();
        Some(Offer { id: p["pluginId"].as_str()?.into(), about, from: from.unwrap_or("").trim_end_matches(".git").into() })
    }).collect()
}

/// Puts a skill into Claude Code's folder: a ZIP (or .skill) with a SKILL.md inside, or the SKILL.md alone.
pub fn import(from: &Path, to: &Path) -> Result<String, String> {
    let bad = |e: std::io::Error| tf!("没有导入：{}", e);
    let base = from.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut files: Vec<(String, Vec<u8>)> = vec![];
    if from.extension().is_some_and(|x| x.eq_ignore_ascii_case("md")) {
        files.push(("SKILL.md".into(), std::fs::read(from).map_err(bad)?));
    } else {
        let mut z = zip::ZipArchive::new(std::fs::File::open(from).map_err(bad)?).map_err(|e| tf!("这个压缩包打不开：{}", e))?;
        let mut room = BIG;
        for i in 0..z.len() {
            let e = z.by_index(i).map_err(|e| tf!("这个压缩包打不开：{}", e))?;
            // Names that would lead out of the folder are left out.
            let Some(name) = e.enclosed_name().map(|n| n.to_string_lossy().replace('\\', "/")).filter(|_| e.is_file() && !e.is_symlink()) else { continue };
            let mut b = vec![];
            e.take(room + 1).read_to_end(&mut b).map_err(bad)?;
            room = room.checked_sub(b.len() as u64).ok_or_else(|| tr("这个压缩包太大，不像技能。").to_string())?;
            files.push((name, b));
        }
    }
    let main = files.iter().map(|f| f.0.clone()).filter(|n| n == "SKILL.md" || n.ends_with("/SKILL.md")).min_by_key(|n| n.matches('/').count());
    let main = main.ok_or_else(|| tr("里面没有 SKILL.md，不是技能。").to_string())?;
    let root = main.trim_end_matches("SKILL.md").to_string();
    let text = files.iter().find(|f| f.0 == main).map(|f| String::from_utf8_lossy(&f.1).into_owned()).unwrap_or_default();
    // The name it gives itself, else its folder's or file's.
    let inside = root.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
    let name = [named(&text).unwrap_or_default(), inside, base].into_iter().map(|n| slug(&n)).find(|n| !n.is_empty()).unwrap_or_else(|| "skill".into());
    let dir = to.join(&name);
    if dir.exists() {
        return Err(tf!("已经有一个叫“{}”的技能，要先删掉它。", name));
    }
    let write = || -> std::io::Result<()> {
        for (n, b) in files.iter().filter_map(|f| Some((f.0.strip_prefix(&root)?, &f.1))) {
            let p = dir.join(n);
            std::fs::create_dir_all(p.parent().unwrap_or(&dir))?;
            std::fs::write(p, b)?;
        }
        Ok(())
    };
    write().map_err(|e| {
        let _ = std::fs::remove_dir_all(&dir); // half a skill would only confuse
        bad(e)
    })?;
    Ok(name)
}

/// The name a SKILL.md gives itself, fit for a folder.
pub fn named(text: &str) -> Option<String> {
    text.lines().skip(1).take_while(|l| l.trim() != "---").find_map(|l| l.strip_prefix("name:")).map(|n| slug(n.trim().trim_matches(['"', '\'']))).filter(|n| !n.is_empty())
}

/// Lower case letters, digits and hyphens, as skill names are written. Other scripts stay.
pub fn slug(n: &str) -> String {
    let t: String = n.trim().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).take(64).collect();
    t.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}

/// Deletes a skill's folder. One that is only a link loses the link, not what it points to.
fn delete(dir: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(dir)?.is_symlink() {
        return std::fs::remove_file(dir).or_else(|_| std::fs::remove_dir(dir));
    }
    std::fs::remove_dir_all(dir)
}

impl App {
    pub fn look_skills(&mut self) {
        self.skills = State { find: std::mem::take(&mut self.skills.find), busy: self.skills.busy.take(), ..Default::default() };
        self.off(|| Done::Skills(mine()));
        self.off(|| Done::Offers(plugin(&["list", "--json", "--available"]).map(|v| offers(&v))));
    }

    /// `did` says what will have happened when it worked.
    fn change_plugin(&mut self, what: &'static str, id: &str, did: String) {
        self.skills.busy = Some(id.into());
        self.skills.said = None;
        let id = id.to_string();
        self.off(move || Done::Changed(plugin(&[what, &id, "--json"]).map(|_| did)));
    }

    pub fn skill_changed(&mut self, r: Result<String, String>) {
        self.skills.busy = None;
        self.skills.sure = None;
        self.skills.getting_git = false;
        let ok = r.is_ok();
        self.skills.said = Some(match r { Ok(t) => (t, false), Err(e) => (tf!("没有成功：{}", e), true) });
        if ok {
            // Claude Code reads them when it starts.
            self.sh.slash.clear();
            self.reload_engines();
        }
        self.off(|| Done::Skills(mine()));
    }

    pub fn skills_page(&mut self, ui: &mut Ui) {
        let l = look(ui);
        note(ui, tr("技能教 Claude 做一类事，插件把技能、命令和连接器打包在一起。装好后，在聊天或代码的输入框里打 / 就能调用，Claude 也会在合适的时候自己用。"));
        ui.add_space(8.0);
        if let Some((t, bad)) = &self.skills.said {
            ui.add(egui::Label::new(RichText::new(t).size(13.5).color(if *bad { l.red } else { l.green })).wrap());
            ui.add_space(6.0);
        }
        self.desktop_tools_line(ui);
        let Some(m) = &self.skills.mine else { return note(ui, tr("正在读取…")) };
        let busy = self.skills.busy.clone();
        let (mut change, mut gone, mut install, mut sure, mut address) = (None, None, None, None, false);

        ui.label(RichText::new(tr("已安装的插件")).font(bold(15.0)));
        if let Some(e) = &m.error {
            ui.add(egui::Label::new(RichText::new(e).size(13.5).color(l.red)).wrap());
        } else if m.plugins.is_empty() {
            ui.add_space(2.0);
            note(ui, tr("还没有。可以在下面找一个装上。"));
        }
        for p in &m.plugins {
            let about = if p.on { p.version.clone() } else { tf!("{}，已停用", p.version) };
            line(ui, short(&p.id), &about, 230.0, |ui| {
                if busy.as_deref() == Some(&p.id) {
                    ui.label(small(tr("请稍等…"), l.dim));
                    return;
                }
                let really = self.skills.sure.as_deref() == Some(&p.id);
                if button(ui, None, if really { tr("确认移除") } else { tr("移除") }, really, None, 32.0).clicked() {
                    if really { change = Some(("uninstall", p.id.clone(), tf!("已移除“{}”。", short(&p.id)))) } else { sure = Some(p.id.clone()) }
                }
                if button(ui, None, if p.on { tr("停用") } else { tr("启用") }, false, None, 32.0).clicked() {
                    change = Some(if p.on { ("disable", p.id.clone(), tf!("已停用“{}”。", short(&p.id))) } else { ("enable", p.id.clone(), tf!("已启用“{}”，下一条消息起能用。", short(&p.id))) });
                }
            });
        }

        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("我的技能")).font(bold(15.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, Some(Icon::Import), tr("导入技能…"), false, None, 32.0).clicked() {
                    install = Some(None);
                }
                if button(ui, Some(Icon::Folder), tr("打开文件夹"), false, None, 32.0).clicked() {
                    if let Some(d) = folder().filter(|d| std::fs::create_dir_all(d).is_ok()) { reveal(&d) }
                }
            });
        });
        if m.skills.is_empty() {
            note(ui, tr("可以导入 .zip、.skill 或 SKILL.md。claude.ai 里自己做的技能，下载后也能导入。"));
        }
        for s in &m.skills {
            let key = s.dir.to_string_lossy();
            line(ui, &format!("/{}", s.name), &s.about, 110.0, |ui| {
                let really = self.skills.sure.as_deref() == Some(&*key);
                if button(ui, None, if really { tr("确认删除") } else { tr("删除") }, really, None, 32.0).clicked() {
                    if really { gone = Some((s.name.clone(), s.dir.clone())) } else { sure = Some(key.to_string()) }
                }
            });
        }

        ui.add_space(18.0);
        ui.label(RichText::new(tr("找插件")).font(bold(15.0)));
        ui.add_space(4.0);
        let mut git = false;
        if !m.git && m.error.is_none() {
            ui.scope(|ui| {
                ui.spacing_mut().interact_size.y = 32.0; // so the text stands level with the button
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tr("装插件要用 Git，这台电脑上还没有。")).size(13.5).color(l.accent));
                    if self.skills.getting_git {
                        ui.label(small(tr("正在安装 Git，Windows 可能会问你是否允许…"), l.dim));
                    } else {
                        if cfg!(any(windows, test)) && button(ui, Some(Icon::Import), tr("一键安装 Git"), true, None, 32.0).clicked() { git = true }
                        if ui.link(small(tr("下载 Git"), l.accent)).clicked() { ui.ctx().open_url(OpenUrl::new_tab(GIT)) }
                    }
                });
            });
            ui.add_space(4.0);
        }
        ui.horizontal(|ui| {
            let word = tr("查看并安装");
            let room = ui.painter().layout_no_wrap(word.into(), FontId::proportional(14.0), l.ink).size().x + 40.0;
            // Fainter than other hints, because it looks like something already typed.
            let faint = if ui.visuals().dark_mode { 0.67 } else { 0.84 };
            ui.visuals_mut().weak_text_color = Some(l.dim.gamma_multiply(faint));
            let e = ui.add(egui::TextEdit::singleline(&mut self.skills.address).hint_text(EXAMPLE).desired_width(ui.available_width() - room - ui.spacing().item_spacing.x).margin(vec2(10.0, 8.0)));
            let go = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (button(ui, None, word, false, Some(room), 34.0).clicked() || go) && busy.is_none() { address = !self.skills.address.trim().is_empty() }
        });
        note(ui, tr("粘贴 GitHub 地址，先看里面有什么，再决定装不装。"));
        ui.add_space(8.0);
        let have: BTreeSet<&str> = m.plugins.iter().map(|p| p.id.as_str()).collect();
        match &self.skills.offers {
            None => note(ui, tr("正在读取插件目录…")),
            Some(Err(e)) => note(ui, &tf!("没有读到插件目录：{}", e)),
            Some(Ok(all)) => {
                ui.add(egui::TextEdit::singleline(&mut self.skills.find).hint_text(RichText::new(tf!("在 {} 个插件里搜索，多数用英文", all.len())).color(l.dim)).desired_width(f32::INFINITY).margin(vec2(10.0, 8.0)));
                ui.add_space(4.0);
                let want = Some((self.skills.find.trim().to_lowercase(), all.len()));
                if self.skills.hits_for != want {
                    let f = &want.as_ref().unwrap().0;
                    let named: Vec<_> = (0..all.len()).filter(|i| short(&all[*i].id).to_lowercase().contains(f.as_str())).take(SHOWN).collect();
                    let told: Vec<_> = (0..all.len()).filter(|i| !named.contains(i) && all[*i].about.to_lowercase().contains(f.as_str())).take(SHOWN - named.len()).collect();
                    self.skills.hits = [named, told].concat();
                    self.skills.hits_for = want;
                }
                if self.skills.hits.is_empty() {
                    note(ui, tr("没有找到"));
                }
                for o in self.skills.hits.iter().filter_map(|i| all.get(*i)) {
                    ui.push_id(&o.id, |ui| line(ui, short(&o.id), &o.about, 110.0, |ui| {
                        if busy.as_deref() == Some(&o.id) {
                            ui.label(small(tr("正在安装…"), l.dim));
                        } else if have.contains(o.id.as_str()) {
                            ui.label(small(tr("已安装"), l.dim));
                        } else if button(ui, None, tr("安装"), false, None, 32.0).clicked() && busy.is_none() {
                            install = Some(Some(o.clone()));
                        }
                    }));
                }
            }
        }

        if sure.is_some() { self.skills.sure = sure }
        if let Some((what, id, did)) = change.filter(|_| busy.is_none()) { self.change_plugin(what, &id, did) }
        if let Some((name, dir)) = gone {
            self.skill_changed(delete(&dir).map(|_| tf!("已删除“{}”。", name)).map_err(|e| e.to_string()));
        }
        if git {
            self.skills.getting_git = true;
            self.skills.said = None;
            self.off(|| Done::Changed(get_git()));
        }
        if address { self.look_at_address() }
        match install {
            Some(Some(o)) => self.look_at_offer(&o),
            Some(None) => if let Some(p) = rfd::FileDialog::new().set_title(tr("选择技能文件")).add_filter(tr("技能"), &["zip", "skill", "md"]).pick_file() { self.import_skill(&p) },
            None => {}
        }
    }

    /// Takes a skill file apart in a folder of its own and shows it like anything else before it is installed.
    pub fn import_skill(&mut self, p: &Path) {
        let from = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let r = Temp::new().and_then(|t| {
            let name = import(p, &t.0)?;
            let dir = t.0.join(&name);
            let about = persona::parse(&dir, &std::fs::read_to_string(dir.join("SKILL.md")).unwrap_or_default()).about;
            Ok((Entry { name, about, from: from.clone(), how: How::Copy(dir) }, Arc::new(t)))
        });
        match r {
            Ok((e, t)) => { self.look_at(e, Some(t)); }
            Err(e) => self.skill_changed(Err(e)),
        }
    }

    pub fn look_at_offer(&mut self, o: &Offer) {
        self.look_at(Entry { name: short(&o.id).into(), about: o.about.clone(), from: o.from.clone(), how: How::Plugin { id: o.id.clone(), market: None } }, None);
    }

    fn look_at_address(&mut self) {
        self.skills.looks += 1;
        let (no, typed) = (self.skills.looks, self.skills.address.trim().to_string());
        self.skills.said = None;
        self.skills.pick = Some(Pick { no, from: typed.clone(), ..Default::default() });
        self.off(move || Done::Opened(no, source::open(&typed)));
    }

    pub fn opened(&mut self, no: u64, r: Result<(Vec<Entry>, Arc<Temp>), String>) {
        let Some(p) = self.skills.pick.as_mut().filter(|p| p.no == no) else { return };
        match r {
            Ok((mut all, t)) if all.len() == 1 => self.look_at(all.remove(0), Some(t)),
            Ok((all, t)) => (p.all, p.repo) = (Some(all), Some(t)),
            Err(e) => p.error = Some(e),
        }
    }

    /// Fetches the files of one plugin or skill and shows them.
    fn look_at(&mut self, e: Entry, repo: Option<Arc<Temp>>) {
        self.skills.looks += 1;
        let no = self.skills.looks;
        self.skills.said = None;
        self.skills.pick = Some(Pick { no, from: e.from.clone(), entry: Some(e.clone()), repo: repo.clone(), ..Default::default() });
        self.off(move || Done::Got(no, source::fetch(&e, repo).map(Arc::new)));
    }

    pub fn got_files(&mut self, no: u64, r: Result<Arc<Got>, String>) {
        let Some(p) = self.skills.pick.as_mut().filter(|p| p.no == no) else { return };
        match r { Ok(g) => p.got = Some(g), Err(e) => p.error = Some(e) }
    }

    fn install_pick(&mut self) {
        let Some(Pick { entry: Some(e), got: Some(g), .. }) = self.skills.pick.take() else { return };
        self.skills.busy = Some(match &e.how { How::Plugin { id, market: None } => id.clone(), _ => e.name.clone() });
        self.skills.said = None;
        self.off(move || Done::Changed(source::install(&e, &g).map(|_| tf!("已安装“{}”，下一条消息起能用。", e.name))));
    }

    /// Shows where a plugin comes from and what is in it before it is installed.
    pub fn skills_dialog(&mut self, ui: &Ui) {
        let Some(p) = &mut self.skills.pick else { return };
        let l = look(ui);
        let (mut yes, mut choose, mut check, mut anyway) = (false, None, false, false);
        let r = egui::Modal::new("plugin".into()).frame(egui::Frame::popup(ui.style()).inner_margin(22).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(460.0);
            let title = match (&p.entry, &p.all) { (Some(e), _) => tf!("安装“{}”？", e.name), (_, Some(a)) => tf!("这个仓库里有 {} 个，选一个", a.len()), _ => tr("查看仓库").into() };
            ui.add(egui::Label::new(RichText::new(title).font(bold(17.0))).truncate());
            if let Some(e) = p.entry.as_ref().filter(|e| !e.about.is_empty()) { note(ui, &e.about) }
            ui.add_space(6.0);
            origin(ui, &p.from);
            ui.add_space(8.0);
            if let Some(e) = &p.error {
                ui.add(egui::Label::new(RichText::new(e).size(13.5).color(l.red)).wrap());
            } else if let (None, Some(all)) = (&p.entry, &p.all) {
                egui::ScrollArea::vertical().max_height(300.0).min_scrolled_height(300.0).show(ui, |ui| for (i, e) in all.iter().enumerate() {
                    ui.push_id(i, |ui| line(ui, &e.name, &e.about, 90.0, |ui| if button(ui, None, tr("查看"), false, None, 32.0).clicked() { choose = Some(i) }));
                });
            } else if let Some(g) = &p.got {
                contents(ui, &g.parts);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if button(ui, Some(Icon::Shield), tr("SkillSpector 安全检查"), false, None, 36.0).clicked() { check = true }
                    if let Some(r) = p.report() {
                        let (t, c) = if r.safe { (tr("没有发现已知风险").to_string(), l.green) } else if r.issues.is_empty() { (tr("没能全部查完").into(), l.accent) } else { (tf!("发现 {} 处风险", r.issues.len()), l.red) };
                        ui.label(RichText::new(t).size(13.5).color(c));
                    }
                });
                ui.add_space(8.0);
                note(ui, tr("内容由上面的作者提供，可能在这台电脑上运行程序。只装你信得过的。"));
            } else {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    turning(ui, r.center(), 8.0, 2.0);
                    ui.label(RichText::new(tr("正在取内容，还没有安装…")).size(13.5).color(l.dim));
                });
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if p.got.is_some() {
                    if p.risky() { anyway = button(ui, None, still(p.report().as_ref()), false, None, 36.0).clicked() } else { yes = button(ui, None, tr("安装"), true, None, 36.0).clicked() }
                }
                if button(ui, None, if p.error.is_some() { tr("关闭") } else { tr("取消") }, false, None, 36.0).clicked() { ui.close() }
            });
        });
        if check || anyway {
            (p.checking, p.anyway, p.agreed) = (true, anyway, false);
            let failed = p.scan.as_ref().is_some_and(|s| matches!(s.now(), Now::Done(Err(_))));
            if let Some(g) = p.got.as_ref().filter(|_| p.scan.is_none() || failed) {
                let ctx = ui.ctx().clone();
                p.scan = Some(Scan::new(&g.dir, move || ctx.request_repaint()));
            }
        }
        let mut shut = r.should_close() && !p.checking;
        if p.checking {
            match check_window(ui, p) { Some(true) => yes = true, Some(false) => shut = true, None => {} }
        }
        if let Some(i) = choose {
            let (e, repo) = (p.all.as_ref().map(|a| a[i].clone()), p.repo.clone());
            if let Some(e) = e { self.look_at(e, repo) }
        } else if yes {
            self.install_pick();
        } else if shut {
            self.skills.pick = None;
        }
    }
}

/// Where something comes from. A web address opens in the browser.
fn origin(ui: &mut Ui, from: &str) {
    let l = look(ui);
    let web = from.starts_with("https://");
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), if web { Sense::click() } else { Sense::hover() });
    ui.painter().rect(r, 9, if web { mix(l.code, l.soft, touch(&resp).0) } else { l.code }, Stroke::new(1.0_f32, l.line), egui::StrokeKind::Inside);
    icon(ui.painter(), pos2(r.left() + 17.0, r.center().y), 14.0, if web { Icon::Globe } else { Icon::Import }, l.dim);
    let g = cut(ui, from.trim_start_matches("https://"), FontId::proportional(13.0), l.ink, r.width() - 44.0);
    ui.painter().galley(pos2(r.left() + 32.0, r.center().y - g.size().y / 2.0), g, l.ink);
    if web && resp.on_hover_text(from).clicked() {
        ui.ctx().open_url(OpenUrl::new_tab(from));
    }
}

/// What is in it. Parts that run by themselves stand out.
fn contents(ui: &mut Ui, p: &source::Parts) {
    let l = look(ui);
    let names: Vec<&str> = p.skills.iter().map(String::as_str).filter(|n| !n.is_empty()).take(6).collect();
    let more = if p.skills.len() > names.len() && !names.is_empty() { "…" } else { "" };
    let mut rows: Vec<(&str, String, bool)> = vec![];
    if !p.skills.is_empty() { rows.push((tr("技能"), if names.is_empty() { p.skills.len().to_string() } else { format!("{}  {}{more}", p.skills.len(), names.join(", ")) }, false)) }
    if p.commands > 0 { rows.push((tr("命令"), p.commands.to_string(), false)) }
    if p.agents > 0 { rows.push((tr("子智能体"), p.agents.to_string(), false)) }
    if p.servers { rows.push((tr("连接器"), tr("有，会连接或启动别的服务").into(), true)) }
    if p.hooks { rows.push((tr("钩子"), tr("有，会在对话中自动运行").into(), true)) }
    if p.programs > 0 { rows.push((tr("程序文件"), tf!("{} 个，可能被运行", p.programs), true)) }
    rows.push((tr("文件总数"), p.files.to_string(), false));
    egui::Frame::new().fill(l.code).stroke(Stroke::new(1.0_f32, l.line)).corner_radius(9).inner_margin(12).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 5.0;
        for (k, v, warn) in rows {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::hover());
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, k, FontId::proportional(13.0), l.dim);
            let g = cut(ui, &v, FontId::proportional(13.0), if warn { l.accent } else { l.ink }, r.width() - 112.0);
            ui.painter().galley(pos2(r.left() + 112.0, r.center().y - g.size().y / 2.0), g, l.ink);
        }
    });
}

/// A ring with a gap that goes round.
fn turning(ui: &Ui, c: egui::Pos2, radius: f32, thick: f32) {
    let l = look(ui);
    ui.painter().circle_stroke(c, radius, Stroke::new(thick, l.line));
    let from = ui.input(|i| i.time) as f32 * 4.0;
    let arc = (0..=20).map(|n| { let a = from + n as f32 * 0.08; c + vec2(a.cos(), a.sin()) * radius }).collect();
    ui.painter().add(egui::Shape::line(arc, Stroke::new(thick, l.accent)));
    ui.ctx().request_repaint_after(Duration::from_millis(60));
}

fn still(r: Option<&Report>) -> &'static str {
    if r.is_some_and(|r| r.issues.is_empty()) { tr("没查完也要安装…") } else { tr("无视风险安装…") }
}

/// The security check from the first question to its result. Says when the user installs from here, or
/// gives the installation up.
fn check_window(ui: &Ui, p: &mut Pick) -> Option<bool> {
    let s = p.scan.as_ref()?;
    let (l, now) = (look(ui), s.now());
    let found = matches!(&now, Now::Done(Ok(r)) if !r.issues.is_empty());
    let name = p.entry.as_ref().map_or("", |e| e.name.as_str());
    let (mut yes, mut go, mut leave, mut anyway) = (false, false, false, None);
    let r = egui::Modal::new("check".into()).frame(egui::Frame::popup(ui.style()).inner_margin(24).corner_radius(16)).show(ui.ctx(), |ui| {
        ui.set_width(400.0);
        if p.anyway {
            ui.label(RichText::new(tr("免责声明")).font(bold(17.0)));
            ui.add_space(4.0);
            note(ui, &if found { tf!("SkillSpector 在“{}”里发现了风险。", name) } else { tf!("SkillSpector 没能把“{}”全部查完。", name) });
            ui.add_space(6.0);
            note(ui, tr("装上以后，它可能读取、修改、删除或外传这台电脑上的文件和账号信息，也可能自己运行程序。"));
            ui.add_space(6.0);
            note(ui, tr("它由第三方提供。Rusel 没有编写或审核它，也不为它担保。检查结果只供参考。"));
            ui.add_space(6.0);
            note(ui, tr("如果你仍要安装，由此造成的数据丢失、信息泄露、费用或其他损失由你自己承担。在法律允许的范围内，Rusel 和它的作者不承担责任。"));
            ui.add_space(8.0);
            tick(ui, &mut p.agreed, tr("我已看过检查结果和上面的声明"), tr("我了解风险，并自己承担后果"));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(p.agreed, |ui| yes = button(ui, None, tr("仍然安装"), true, None, 36.0).clicked() && p.agreed);
                if button(ui, None, tr("返回"), false, None, 36.0).clicked() { anyway = Some(false) }
            });
            return;
        }
        let middle = |ui: &mut Ui, t: &str, size: f32, c: Color32| { ui.vertical_centered(|ui| ui.add(egui::Label::new(RichText::new(t).size(size).color(c).line_height(Some(size * 1.5))).wrap())); };
        ui.vertical_centered(|ui| if ui.link(small("NVIDIA SkillSpector", l.dim)).clicked() { ui.ctx().open_url(OpenUrl::new_tab(inspector::HOME)) });
        ui.add_space(10.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 84.0), Sense::hover());
        let sign = |c: Color32, i: Icon| {
            ui.painter().circle_filled(r.center(), 40.0, c.gamma_multiply(0.18));
            ui.painter().circle_filled(r.center(), 31.0, c);
            icon(ui.painter(), r.center(), 38.0, i, if ui.visuals().dark_mode { Color32::from_gray(24) } else { Color32::WHITE });
        };
        let head = |ui: &mut Ui, t: &str| { ui.add_space(10.0); ui.vertical_centered(|ui| ui.label(RichText::new(t).font(bold(18.0)).color(l.ink))); ui.add_space(4.0); };
        match &now {
            Now::Ask => {
                icon(ui.painter(), r.center(), 60.0, Icon::Shield, l.accent);
                head(ui, tr("第一次用，要先下载"));
                middle(ui, tr("SkillSpector 是 NVIDIA 公开源代码的检查工具。大约下载 100 MB，装好占 270 MB，放在单独的文件夹里，只在检查时运行。"), 13.5, l.dim);
            }
            Now::Getting(n) => {
                turning(ui, r.center(), 34.0, 4.0);
                head(ui, tr("正在下载 SkillSpector"));
                middle(ui, &match n { Some((a, b)) if *b > 1 => tf!("第 1 步，共 2 步：{} / {} MB", a / 1_000_000, b / 1_000_000), Some(_) => tr("正在连接下载服务器…").into(), None => tr("第 2 步，共 2 步：正在安装组件，约一两分钟").into() }, 13.5, l.dim);
            }
            Now::Checking(from) => {
                turning(ui, r.center(), 34.0, 4.0);
                icon(ui.painter(), r.center(), 30.0, Icon::Shield, l.dim);
                head(ui, tr("正在检查…"));
                middle(ui, &tf!("正在读“{}”的每个文件，不会运行它们。已用 {} 秒", name, from.elapsed().as_secs()), 13.5, l.dim);
                if from.elapsed().as_secs() >= 15 { middle(ui, tr("文件多的插件要几分钟。"), 13.5, l.dim) }
            }
            Now::Done(Ok(r)) if r.safe => {
                sign(l.green, Icon::Check);
                head(ui, tr("没有发现已知风险"));
                middle(ui, &tf!("查了 {} 个文件，风险分 {}（满分 100，越低越好）", r.files, r.score), 13.5, l.dim);
                if !r.issues.is_empty() { findings(ui, r) }
                ui.add_space(4.0);
                middle(ui, tr("自动检查不能保证绝对安全，还是只装你信得过的作者。"), 12.5, l.dim);
            }
            Now::Done(Ok(r)) if r.issues.is_empty() => {
                sign(l.accent, Icon::Info);
                head(ui, tr("没能全部查完"));
                middle(ui, &tf!("{} 个文件里有一些读不懂，已读的部分没有发现风险。不能当作通过。", r.files), 13.5, l.dim);
            }
            Now::Done(Ok(r)) => {
                sign(l.red, Icon::Close);
                head(ui, if r.score > 50 { tr("发现风险，不建议安装") } else { tr("发现可疑内容") });
                middle(ui, &tf!("查了 {} 个文件，发现 {} 处，风险分 {}（满分 100，越低越好）", r.files, r.issues.len(), r.score), 13.5, l.dim);
                findings(ui, r);
                ui.add_space(4.0);
                middle(ui, tr("自动检查也会误报，正规插件也可能出现在这里。看不懂就先别装。"), 12.5, l.dim);
            }
            Now::Done(Err(e)) => {
                sign(l.accent, Icon::Info);
                head(ui, tr("没有检查成"));
                middle(ui, if e.is_empty() { tr("检查已经停下。") } else { e }, 13.5, l.dim);
            }
        }
        ui.add_space(16.0);
        let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
        ui.horizontal(|ui| {
            let two = |ui: &mut Ui, a: &str, a_main: bool, b: &str| (button(ui, None, a, a_main, Some(half), 38.0).clicked(), button(ui, None, b, !a_main, Some(half), 38.0).clicked());
            let (a, b) = match &now {
                Now::Ask => two(ui, tr("下载并检查"), true, tr("取消")),
                Now::Getting(_) | Now::Checking(_) => (false, button(ui, None, tr("取消"), false, Some(half * 2.0 + ui.spacing().item_spacing.x), 38.0).clicked()),
                Now::Done(Ok(r)) if r.safe => two(ui, tr("安装"), true, tr("关闭")),
                // The safe way out is the filled button here.
                Now::Done(Ok(r)) => two(ui, still(Some(r)), false, tr("取消安装")),
                Now::Done(Err(_)) => two(ui, tr("再试一次"), true, tr("关闭")),
            };
            match &now {
                Now::Ask | Now::Done(Err(_)) => go = a,
                Now::Done(Ok(r)) if r.safe => yes = a,
                Now::Done(Ok(_)) => if a { anyway = Some(true) },
                _ => {}
            }
            if b { ui.close() }
            leave = b && matches!(&now, Now::Done(Ok(r)) if !r.safe);
        });
    });
    if leave { return Some(false) }
    if go {
        let ctx = ui.ctx().clone();
        s.go(move || ctx.request_repaint());
    }
    let done = matches!(now, Now::Done(Ok(_)));
    if let Some(a) = anyway { (p.anyway, p.agreed) = (a, false) } else if r.should_close() {
        if p.anyway { p.anyway = false } else { p.checking = false }
        // Stops what is running. A result stays, so that a found risk can't be stepped around.
        if !done { p.scan = None }
    }
    yes.then_some(true)
}

/// The findings by kind, worst first, each with one example.
fn findings(ui: &mut Ui, r: &Report) {
    let l = look(ui);
    let mut kinds: Vec<(&inspector::Issue, usize)> = vec![];
    for i in &r.issues {
        match kinds.iter_mut().find(|k| k.0.kind == i.kind) { Some(k) => k.1 += 1, None => kinds.push((i, 1)) }
    }
    ui.add_space(8.0);
    egui::Frame::new().fill(l.code).stroke(Stroke::new(1.0_f32, l.line)).corner_radius(9).inner_margin(12).show(ui, |ui| {
        let h = (ui.ctx().content_rect().height() - 440.0).clamp(80.0, 190.0);
        egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (i, n) in kinds {
                let (b, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                let (c, word) = match i.level.as_str() { "CRITICAL" | "HIGH" => (l.red, tr("高")), "MEDIUM" => (l.accent, tr("中")), _ => (l.dim, tr("低")) };
                let right = ui.painter().text(b.right_top() + vec2(-8.0, 3.0), egui::Align2::RIGHT_TOP, tf!("{}，{} 处", word, n), FontId::proportional(12.5), c);
                let g = cut(ui, inspector::kind(&i.kind), FontId::proportional(13.5), l.ink, right.left() - b.left() - 10.0);
                ui.painter().galley(b.left_top() + vec2(0.0, 2.0), g, l.ink);
                let g = cut(ui, &format!("{}  {}", i.place, i.what), FontId::monospace(11.5), l.dim, b.width() - 8.0);
                ui.painter().galley(b.left_top() + vec2(0.0, 22.0), g, l.dim);
                resp.on_hover_text(format!("{}\n{}", i.place, i.what));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn imports_skills() {
        let t = std::env::temp_dir().join(format!("rusel-skills-{}", std::process::id()));
        let to = t.join("skills");
        std::fs::create_dir_all(&to).unwrap();
        let pack = |name: &str, files: &[(&str, &str)]| {
            let p = t.join(name);
            let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
            for (n, b) in files {
                z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(b.as_bytes()).unwrap();
            }
            z.finish().unwrap();
            p
        };
        let md = "---\nname: Weekly Report\ndescription: Writes it\n---\nDo it.";
        let p = pack("a.skill", &[("x/weekly/SKILL.md", md), ("x/weekly/tools/run.py", "1"), ("other.txt", "2"), ("../../evil.txt", "3")]);
        assert_eq!(import(&p, &to), Ok("weekly-report".into()));
        assert!(to.join("weekly-report/SKILL.md").is_file() && to.join("weekly-report/tools/run.py").is_file());
        assert!(!to.join("weekly-report/other.txt").exists() && !t.join("evil.txt").exists() && !to.join("evil.txt").exists());
        assert!(import(&p, &to).is_err()); // never over one that is there
        assert!(import(&pack("b.zip", &[("readme.md", "x")]), &to).is_err());
        let one = t.join("我的 技能.md");
        std::fs::write(&one, "Just text.").unwrap();
        assert_eq!(import(&one, &to), Ok("我的-技能".into()));
        delete(&to.join("weekly-report")).unwrap();
        assert!(!to.join("weekly-report").exists());
        std::fs::remove_dir_all(t).unwrap();
    }

    /// With the real Claude Code and its directory, only when RUSEL_REAL_PLUGIN names a plugin.
    #[test]
    fn installs_a_real_plugin() {
        let Ok(id) = std::env::var("RUSEL_REAL_PLUGIN") else { return };
        let all = offers(&plugin(&["list", "--json", "--available"]).unwrap());
        assert!(all.len() > 100 && all.iter().any(|o| o.id == id && o.from.starts_with("https://")));
        let on = || mine().plugins.iter().find(|p| p.id == id).map(|p| p.on);
        for (what, then) in [("install", Some(true)), ("disable", Some(false)), ("enable", Some(true)), ("uninstall", None)] {
            plugin(&[what, &id, "--json"]).unwrap();
            assert_eq!(on(), then, "{what}");
        }
        assert!(plugin(&["install", "no-such-plugin-here", "--json"]).unwrap_err().contains("no-such-plugin-here"));
    }

    #[test]
    fn reads_the_directory() {
        let v = serde_json::json!({"available": [
            {"pluginId": "a@m", "description": "One\n two", "source": {"source": "url", "url": "https://github.com/x/a.git"}},
            {"pluginId": "b@m", "marketplaceName": "m", "source": "./b"}, {"name": "broken"}]});
        let o = offers(&v);
        assert_eq!(o.iter().map(|o| (short(&o.id), o.about.as_str(), o.from.as_str())).collect::<Vec<_>>(), [("a", "One two", "https://github.com/x/a"), ("b", "", "m")]);
    }
}
