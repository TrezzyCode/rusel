//! How long conversations stay. Claude Code itself deletes old ones, after 30 days unless its settings say otherwise.
//! Someone who opens the list of chats a year later expects them to be there, so Rusel keeps them until told differently.
use crate::store::{self, claude_dir};
use crate::{App, Done, theme::*, tr, tf};
use egui::{self, FontId, RichText, Ui, vec2};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// For ever, as Claude Code can be told it.
pub const EVER: u32 = 36_500;
/// From here on a number is meant as for ever. Claude Code's own advice for that is 3650.
const LONG: u32 = 3650;
const DAY: Duration = Duration::from_secs(86_400);

fn settings() -> Option<PathBuf> {
    Some(claude_dir()?.join("settings.json"))
}

/// What the user's settings say; none while nobody has chosen.
fn chosen() -> Option<u32> {
    let v: Value = serde_json::from_slice(&std::fs::read(settings()?).ok()?).ok()?;
    Some(v["cleanupPeriodDays"].as_u64()?.clamp(1, EVER as u64) as u32)
}

/// The days Claude Code is told at every start. Without it the settings of a project could shorten them for all projects.
pub fn days() -> u32 {
    chosen().unwrap_or(EVER)
}

/// The settings with this number in them, everything else as the user wrote it.
fn edited(text: &str, days: u32) -> Option<String> {
    const KEY: &str = "\"cleanupPeriodDays\"";
    let text = if text.trim().is_empty() { "{}" } else { text };
    let mut want: Value = serde_json::from_str(text).ok()?;
    want.as_object_mut()?.insert("cleanupPeriodDays".into(), days.into());
    let fits = |t: &String| serde_json::from_str::<Value>(t).is_ok_and(|v| v == want);
    let swapped = || {
        let at = text.find(KEY)? + KEY.len();
        let from = at + text[at..].find(|c: char| c.is_ascii_digit())?;
        let to = from + text[from..].find(|c: char| !c.is_ascii_digit())?;
        Some(format!("{}{days}{}", &text[..from], &text[to..]))
    };
    let added = || {
        let at = text.find('{')? + 1;
        let end = if text[at..].trim_start().starts_with('}') { "\n" } else { "," };
        Some(format!("{}\n  {KEY}: {days}{end}{}", &text[..at], &text[at..]))
    };
    swapped().filter(fits).or_else(|| added().filter(fits)).or_else(|| serde_json::to_string_pretty(&want).ok())
}

fn save(days: u32) -> Result<(), String> {
    let p = settings().ok_or_else(|| tr("找不到用户文件夹").to_string())?;
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(tf!("没有保存：{}", e)),
    };
    let new = edited(text.trim_start_matches('\u{feff}'), days).ok_or_else(|| tf!("没有保存：{} 的格式有错，请先改好它", p.display()))?;
    // Beside it first: half a file would take away all of the user's settings.
    let real = p.canonicalize().unwrap_or(p);
    let part = real.with_extension("json.rusel");
    std::fs::create_dir_all(real.parent().unwrap_or(&real)).and_then(|_| std::fs::write(&part, new)).and_then(|_| std::fs::rename(&part, &real)).map_err(|e| tf!("没有保存：{}", e))
}

/// Every conversation on this computer, and whether only Rusel shows it.
fn all() -> Vec<(PathBuf, bool)> {
    let own = [store::talk_dir(), store::free_dir()].map(|d| store::history_dir(&d));
    let dirs = claude_dir().and_then(|d| std::fs::read_dir(d.join("projects")).ok()).into_iter().flatten().flatten().map(|e| e.path());
    dirs.flat_map(|d| {
        let ours = own.iter().flatten().any(|o| *o == d);
        std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")).map(move |p| (p, ours))
    }).collect()
}

fn changed(p: &Path) -> Option<SystemTime> {
    p.metadata().ok()?.modified().ok()
}

fn set_changed(p: &Path, to: SystemTime) {
    let _ = std::fs::OpenOptions::new().append(true).open(p).and_then(|f| f.set_modified(to));
}

fn age(t: SystemTime) -> Duration {
    SystemTime::now().duration_since(t).unwrap_or_default()
}

/// When it was last used, or brought here. The file's own time is later once `keep` has been at it.
fn used(p: &Path, ours: bool) -> Option<SystemTime> {
    let file = changed(p)?;
    if !ours { return Some(file) }
    let Ok(made) = p.metadata().ok()?.created() else { return Some(file) };
    let Some(said) = store::ends(p).and_then(|e| e.1) else { return Some(file) };
    Some(file.min(made.max(SystemTime::UNIX_EPOCH + Duration::from_secs(said))))
}

fn is_pinned(p: &Path, pinned: &[String]) -> bool {
    p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| pinned.iter().any(|x| x == s))
}

/// How many conversations would go with this number.
fn going(days: u32, pinned: &[String]) -> usize {
    all().iter().filter(|(p, ours)| !is_pinned(p, pinned) && used(p, *ours).is_some_and(|t| age(t) > DAY * days)).count()
}

/// Makes files look used where Claude Code would otherwise delete them: pinned ones, and while nobody has chosen,
/// those only Rusel shows, as a Claude Code in a terminal isn't told what Rusel's own one is.
pub fn keep(pinned: &[String]) {
    let chosen = chosen();
    if chosen.is_some_and(|d| d >= LONG || pinned.is_empty()) { return }
    let after = DAY * chosen.unwrap_or(30).min(14) / 4;
    for (p, ours) in all() {
        if (is_pinned(&p, pinned) || ours && chosen.is_none()) && changed(&p).is_some_and(|t| age(t) > after) { set_changed(&p, SystemTime::now()) }
    }
}

/// Takes the number over. Files `keep` has been at get their own time back, or they would stay that much longer.
fn take(days: u32, pinned: &[String]) -> Result<(), String> {
    save(days)?;
    if days < LONG {
        for (p, _) in all().into_iter().filter(|(p, ours)| *ours && !is_pinned(p, pinned)) {
            if let (Some(is), Some(was)) = (changed(&p), used(&p, true)) {
                if was + DAY < is { set_changed(&p, was) }
            }
        }
        keep(pinned);
    }
    Ok(())
}

#[derive(Default)]
pub struct State {
    /// The number being typed.
    draft: Option<String>,
    /// Asked before anything can go: the days, and how many conversations are older.
    pub ask: Option<(u32, usize)>,
    now: Option<u32>,
    /// Nobody has chosen, so a Claude Code in a terminal still goes by its 30 days.
    open: bool,
}

pub enum Said {
    Going(u32, usize),
    Taken(Result<u32, String>),
}

impl App {
    /// Read again whenever the page opens: the file can be changed by hand.
    pub fn keep_fresh(&mut self) {
        self.keep = State { now: Some(days()), open: chosen().is_none(), ..Default::default() };
    }

    /// At the start, when one is pinned, and now and then while Rusel stays open for days.
    pub fn keep_pinned(&mut self, now: bool) {
        if !now && self.kept_at.is_some_and(|t| t.elapsed() < DAY / 6) { return }
        self.kept_at = Some(std::time::Instant::now());
        let pinned = self.sh.saved.pinned.clone();
        std::thread::spawn(move || keep(&pinned));
    }

    fn take_days(&mut self, d: u32) {
        let pinned = self.sh.saved.pinned.clone();
        self.off(move || Done::Keep(Said::Taken(take(d, &pinned).map(|_| d))));
    }

    pub fn keep_said(&mut self, s: Said) {
        match s {
            Said::Going(d, 0) => self.take_days(d),
            Said::Going(d, n) => self.keep.ask = Some((d, n)),
            Said::Taken(Ok(d)) => {
                self.keep = State { now: Some(d), ..Default::default() };
                self.own.said = Some((if d >= LONG { tr("已改为永久保留。").into() } else { tf!("已保存：超过 {} 天没动过的对话会被删除。", d) }, false));
            }
            Said::Taken(Err(e)) => self.own.said = Some((e, true)),
        }
    }

    pub fn keep_line(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let now = self.keep.now.unwrap_or(EVER);
        let by_days = self.keep.draft.is_some() || now < LONG;
        let about = if now >= LONG { tr("现在：一直留着，除非你自己删除").to_string() } else { tf!("现在：{} 天没动过就删除", now) };
        crate::settings::line(ui, tr("对话保留多久"), &about, 330.0, |ui| {
            if let Some(v) = crate::settings::pills(ui, by_days, &[(false, tr("永久保留")), (true, tr("按天数"))]) {
                if v { self.keep.draft = Some("90".into()) } else {
                    self.keep.draft = None;
                    if now < LONG { self.take_days(EVER) }
                }
            }
            ui.add_space(6.0);
            let b = icon_button(ui, Icon::Info, 28.0, tr("记录保存在哪里"));
            egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .frame(egui::Frame::popup(ui.style()).inner_margin(16).corner_radius(14)).show(where_view);
        });
        if !by_days {
            if self.keep.open {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.set_min_height(28.0);
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.label(small(tr("在终端里用 Claude Code 时，它仍会删掉 30 天没动过的代码对话。"), l.dim));
                    if button(ui, None, tr("也让它保留"), false, None, 28.0).clicked() { self.take_days(EVER) }
                });
                ui.add_space(6.0);
            }
            return;
        }
        let mut text = self.keep.draft.clone().unwrap_or_else(|| now.to_string());
        let days = text.trim().parse::<u32>().ok().filter(|d| (1..LONG).contains(d));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(tr("超过")).size(14.0));
            let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(52.0).margin(vec2(8.0, 6.0)).char_limit(4).horizontal_align(egui::Align::Center));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, tr("保留天数")));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if r.changed() { self.keep.draft = Some(text.clone()) }
            ui.label(RichText::new(tr("天没动过，就自动删除")).size(14.0));
            if days.is_none() { ui.label(small(tf!("请填 1 到 {}", LONG - 1), l.red)); }
            else if days != Some(now) && (button(ui, None, tr("应用"), true, None, 32.0).clicked() || enter) {
                let (d, pinned) = (days.unwrap(), self.sh.saved.pinned.clone());
                self.off(move || Done::Keep(Said::Going(d, going(d, &pinned))));
            }
        });
        ui.add_space(4.0);
        crate::settings::note(ui, tr("聊天和代码对话都算，终端里的 Claude Code 也照此清理。置顶的会留下，导入的从导入那天算起。"));
        ui.add_space(6.0);
    }

    /// Asks before old conversations go.
    pub fn keep_view(&mut self, ui: &Ui) {
        let Some((d, n)) = self.keep.ask else { return };
        let l = look(ui);
        let mut yes = false;
        let r = egui::Modal::new("keep".into()).frame(egui::Frame::popup(ui.style()).inner_margin(22).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(tf!("只保留 {} 天？", d)).font(bold(17.0)));
            ui.add(egui::Label::new(RichText::new(tf!("现在有 {} 个对话超过 {} 天没动过，Claude Code 下次清理时会把它们永久删除，找不回来。想留底的话，先取消，用下面的“导出全部对话”。", n, d)).size(14.0).color(l.dim).line_height(Some(21.0))).wrap());
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                yes = button(ui, None, tr("确定，允许删除"), true, None, 36.0).clicked();
                if yes || button(ui, None, tr("取消"), false, None, 36.0).clicked() { ui.close() }
            });
        });
        if yes { self.take_days(d) }
        if yes || r.should_close() { self.keep.ask = None }
    }
}

/// Where a record lies, behind the "!".
fn where_view(ui: &mut Ui) {
    let l = look(ui);
    ui.set_width(380.0);
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.add_space(4.0);
    ui.label(RichText::new(tr("记录保存在哪里")).font(bold(15.0)));
    let text = |ui: &mut Ui, t: &str| { ui.add(egui::Label::new(RichText::new(t).size(13.0).color(l.dim).line_height(Some(19.0))).wrap()); };
    text(ui, tr("都在这台电脑上，每个对话一个文件，导入的聊天也一样。"));
    let place = |ui: &mut Ui, name: &str, d: Option<PathBuf>| {
        let Some(d) = d else { return };
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).size(13.5));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| if button(ui, Some(Icon::Folder), tr("打开"), false, None, 28.0).clicked() {
                // Nothing was said there yet.
                crate::reveal(d.ancestors().find(|p| p.is_dir()).unwrap_or(&d));
            });
        });
        ui.add(egui::Label::new(RichText::new(d.to_string_lossy()).font(FontId::monospace(12.0)).color(l.dim)).wrap().selectable(true));
    };
    place(ui, tr("聊天"), store::history_dir(&store::talk_dir()));
    place(ui, tr("代码对话，每个项目一个文件夹"), claude_dir().map(|d| d.join("projects")));
    ui.add_space(4.0);
    text(ui, tr("claude.ai 网页里的聊天在你的 Claude 账号里，SSH 和 WSL 里的对话在那一边，都不受这个设置影响。"));
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_other_settings_as_written() {
        assert_eq!(edited("", 90).unwrap(), "{\n  \"cleanupPeriodDays\": 90\n}");
        assert_eq!(edited("{\n  \"b\": 1,\n  \"a\": [2]\n}\n", 90).unwrap(), "{\n  \"cleanupPeriodDays\": 90,\n  \"b\": 1,\n  \"a\": [2]\n}\n");
        assert_eq!(edited("{\"b\":1, \"cleanupPeriodDays\" : 30,\"a\":2}", EVER).unwrap(), "{\"b\":1, \"cleanupPeriodDays\" : 36500,\"a\":2}");
        // The same name elsewhere isn't the setting.
        let v: Value = serde_json::from_str(&edited("{\"env\":{\"cleanupPeriodDays\": 5},\"x\":7}", 90).unwrap()).unwrap();
        assert!(v["env"]["cleanupPeriodDays"] == 5 && v["cleanupPeriodDays"] == 90 && v["x"] == 7);
        assert!(edited("{ // note\n}", 90).is_none() && edited("[]", 90).is_none());
    }
}
