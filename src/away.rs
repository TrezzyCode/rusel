//! What Rusel does while nobody looks at it: the icon in the tray, notifications that can be answered, and the
//! keys that bring it up. Windows' side of it is in `tray`.
use crate::chat::{Chat, Item};
use crate::i18n::tr;
use crate::settings::{line, pills};
use crate::store::{self, Past};
use crate::theme::*;
use crate::tray::{self, Dot, Hit, Note, State};
use crate::{engine, shell, tf, App};
use egui::{RichText, Ui};
use serde_json::json;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Default)]
pub struct Away {
    /// Asking whether closing the window ends the program.
    pub ask: bool,
    /// Something was finished since the user last looked.
    done: bool,
    /// Other programs have the chosen keys.
    taken: bool,
    /// The conversations in the menu, and when they were listed.
    talks: Vec<(PathBuf, Past, String)>,
    pub at: Option<Instant>,
}

/// The longest command that is shown whole in a notification. Only what can be read there can be allowed there.
const WHOLE: usize = 140;

/// Text without the marks of Markdown, on one line.
fn plain(t: &str) -> String {
    let t: String = t.lines().filter(|l| !l.trim_start().starts_with("```")).map(|l| l.trim().trim_start_matches(['#', '>', '-', ' '])).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    engine::clip(&t.replace(['*', '`'], ""), 200)
}

/// What the notification of this conversation says.
fn note(c: &Chat) -> Note {
    let Some(a) = c.asks.last() else {
        let last = c.items.iter().rev().find_map(|i| if let Item::Reply(t) = i { Some(plain(t)) } else { None });
        let t = if c.title.is_empty() { tr("新对话").to_string() } else { c.title.clone() };
        return Note { talk: c.no, title: tf!("做完了：{}", t), body: last.unwrap_or_default(), ask: None };
    };
    let whole = engine::tool_body(&a.input);
    let (title, body, ask) = match a.tool.as_str() {
        "AskUserQuestion" => (tr("Claude 有问题要问你").to_string(), a.input["questions"][0]["question"].as_str().unwrap_or("").to_string(), false),
        "ExitPlanMode" => (tr("计划好了，要开始吗？").into(), c.title.clone(), false),
        t => {
            let short = whole.chars().count() <= WHOLE && whole.lines().count() <= 3;
            // Of a change to a file only the name fits, and it can be taken back; anything else has to be read in full first.
            let edit = ["Edit", "MultiEdit", "Write", "NotebookEdit"].contains(&t);
            let what = if edit { engine::tool_detail(&a.input) } else { whole.lines().collect::<Vec<_>>().join("  ") };
            (c.asking(a), if edit || short { what } else { tf!("{}…（太长了，点开看完整内容）", what.chars().take(WHOLE).collect::<String>()) }, edit || short)
        }
    };
    Note { talk: c.no, title, body, ask: (ask && c.asks.len() == 1).then(|| a.id.clone()) }
}

impl Chat {
    /// Answers what was allowed or declined in a notification. False when it was answered already.
    pub fn answered(&mut self, id: &str, yes: bool) -> bool {
        let Some(i) = self.asks.iter().position(|a| a.id == id && !["AskUserQuestion", "ExitPlanMode"].contains(&a.tool.as_str())) else { return false };
        let a = self.asks.remove(i);
        self.reply(id, if yes { json!({"behavior": "allow", "updatedInput": a.input, "updatedPermissions": []}) } else { json!({"behavior": "deny", "message": "The user declined this action."}) });
        true
    }
}

impl App {
    /// What happened outside the window, and what is to be seen there now. `notes` are the conversations that
    /// have news while the user looks elsewhere.
    pub fn away(&mut self, notes: Vec<u64>, focused: bool, asks: &mut Vec<shell::Ask>) {
        for h in tray::take() {
            if !matches!(h, Hit::Answer(..) | Hit::Quit | Hit::Leave) {
                asks.push(if h == Hit::Toggle { shell::Ask::Toggle } else { shell::Ask::Show });
            }
            match h {
                Hit::Toggle | Hit::Show => {}
                Hit::Quit | Hit::Leave => asks.push(shell::Ask::Quit),
                Hit::New => {
                    let d = if self.sh.saved.code_view { self.chat().map(|c| c.dir.clone()) } else { None };
                    let d = d.filter(|d| *d != store::talk_dir()).unwrap_or_else(store::talk_dir);
                    self.show(d != store::talk_dir(), false);
                    self.new_chat(d);
                }
                Hit::Talk(i) => if let Some((d, p, t)) = self.away.talks.get(i).cloned() {
                    self.show(d != store::talk_dir(), false);
                    self.open_past(d, &p, t);
                },
                Hit::Link(t) => self.open_link(&t),
                Hit::Open(no) => self.bring_up(no),
                Hit::Answer(no, id, yes) => {
                    let ok = self.chats.iter_mut().find(|c| c.no == no).is_some_and(|c| c.answered(&id, yes));
                    if !ok {
                        asks.push(shell::Ask::Show);
                        self.bring_up(no);
                    }
                }
            }
        }
        if !tray::HERE { return }
        if focused {
            if std::mem::take(&mut self.away.done) || !notes.is_empty() { tray::seen() }
        } else {
            for c in self.chats.iter().filter(|c| notes.contains(&c.no)) {
                self.away.done |= !c.busy;
                if !self.sh.saved.quiet { tray::notify(note(c)) }
            }
        }
        tray::icon(true);
        if self.away.at.is_none_or(|t| t.elapsed().as_secs() >= 2) {
            self.away.at = Some(Instant::now());
            self.away.talks = self.latest();
        }
        let waiting = self.chats.iter().filter(|c| !c.asks.is_empty()).count();
        let busy = self.chats.iter().filter(|c| c.busy).count();
        let (dot, tip) = if waiting > 0 { (Dot::Waiting, tf!("Rusel · {} 个对话在等你确认", waiting)) } else if busy > 0 { (Dot::Working, tf!("Rusel · 正在处理 {} 个对话", busy)) } else if self.away.done { (Dot::Done, tr("Rusel · 做完了").into()) } else { (Dot::None, "Rusel".into()) };
        tray::state(State { dot, tip, talks: self.away.talks.iter().map(|t| engine::clip(&t.2, 40)).collect() });
    }

    /// The newest conversations of chat and all folders.
    fn latest(&self) -> Vec<(PathBuf, Past, String)> {
        let s = &self.sh.saved;
        let mut all: Vec<_> = self.past.iter().filter(|(d, _)| **d == store::talk_dir() || s.folders.contains(d))
            .flat_map(|(d, v)| v.iter().map(move |p| (d, p))).filter(|(_, p)| !s.archived.contains(&p.id)).collect();
        all.sort_by_key(|(_, p)| std::cmp::Reverse(p.at));
        all.into_iter().take(6).map(|(d, p)| (d.clone(), p.clone(), s.titles.get(&p.id).unwrap_or(&p.title).clone())).collect()
    }

    /// Shows an open conversation.
    fn bring_up(&mut self, no: u64) {
        let Some(c) = self.chats.iter_mut().find(|c| c.no == no) else { return };
        c.focus = true;
        let code = c.dir != store::talk_dir();
        self.show(code, false);
        self.now = Some(no);
    }

    /// The user closes the window.
    pub fn on_close(&mut self) -> shell::Stay {
        match self.sh.saved.stay {
            _ if !tray::HERE => shell::Stay::No,
            Some(true) => shell::Stay::Hidden,
            Some(false) => shell::Stay::No,
            None => {
                self.away.ask = true;
                shell::Stay::Asking
            }
        }
    }

    /// Takes the keys that were chosen.
    pub fn call_keys(&mut self) {
        self.away.taken = !tray::keys(usize::try_from(self.sh.saved.call_keys).ok());
    }

    /// Asked once, at the first click on the cross.
    pub fn tray_view(&mut self, ui: &Ui, asks: &mut Vec<shell::Ask>) {
        if !self.away.ask { return }
        let l = look(ui);
        let mut stay = None;
        let r = egui::Modal::new("closing".into()).frame(egui::Frame::popup(ui.style()).inner_margin(24).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(tr("关闭窗口后，Rusel 要留在托盘吗？")).font(bold(17.0)));
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(tr("留在托盘时，Claude 会继续做手上的事，做完或要你确认时通知你。退出就全部停下。以后可以在“设置 > 通用”里改。")).size(14.0).color(l.dim).line_height(Some(22.0))).wrap());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if button(ui, None, tr("留在托盘"), true, None, 36.0).clicked() { stay = Some(true) }
                if button(ui, None, tr("退出"), false, None, 36.0).clicked() { stay = Some(false) }
            });
        });
        if stay.is_some() {
            self.sh.saved.stay = stay;
            self.sh.saved.save();
            asks.push(shell::Ask::Close);
        }
        if stay.is_some() || r.should_close() { self.away.ask = false }
    }

    /// In Settings > General.
    pub fn away_lines(&mut self, ui: &mut Ui) {
        if !tray::HERE { return }
        let s = &mut self.sh.saved;
        let was = (s.stay, s.quiet, s.call_keys);
        line(ui, tr("关闭窗口时"), tr("留在托盘时，Claude 会继续做手上的事"), 220.0, |ui| {
            if let Some(v) = pills(ui, s.stay, &[(Some(true), tr("留在托盘")), (Some(false), tr("退出"))]) { s.stay = Some(v == Some(true)) }
        });
        line(ui, tr("系统通知"), tr("做完了或要你确认时提醒，正在看窗口时不提醒"), 130.0, |ui| {
            if let Some(v) = pills(ui, s.quiet, &[(false, tr("开")), (true, tr("关"))]) { s.quiet = v }
        });
        let t = if self.away.taken { tr("这组键被别的程序占用了，换一组试试") } else { tr("在任何程序里按下，都能叫出或收起 Rusel") };
        line(ui, tr("全局快捷键"), t, 252.0, |ui| {
            if let Some(v) = pills(ui, s.call_keys, &[(0, tray::KEYS[0].0), (1, tray::KEYS[1].0), (-1, tr("关"))]) { s.call_keys = v }
        });
        if was != (s.stay, s.quiet, s.call_keys) {
            let keys = was.2 != s.call_keys;
            s.save();
            if keys { self.call_keys() }
        }
    }
}
