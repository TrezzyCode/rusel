//! Conversations exported from claude.ai (Settings → Privacy → Export data). They go into the list of chats, written
//! down the way Claude Code writes its own, so they can be read and gone on with; or one is attached to a conversation
//! as a file.
//!
//! Since August 2026 the email leads to a list (`manifest-….json`) with a link for each part of the export. The chats
//! are `conversations.json` in `conversations-000.zip`, large ones go on in `-001` and so on. Before that it was one
//! ZIP. All of these work, and the JSON file on its own does too.
//!
//! Only the fields used here are read, any of them may be missing or null, and unknown ones are ignored, because the
//! export format is not documented and may change.
use crate::guide::{self, Guide};
use crate::i18n::tr;
use crate::store::{self, Past};
use crate::theme::*;
use crate::{tf, App, Done};
use egui::{pos2, vec2, Align2, FontId, RichText, Sense, Ui};
use serde::{de::IgnoredAny, Deserialize, Deserializer};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The official page where the export starts.
pub const EXPORT_PAGE: &str = "https://claude.ai/settings/data-privacy-controls";

/// The links to an export's parts work this long.
const DAY: u64 = 86_400;

/// Null counts as missing.
fn soft<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

/// One that can't be read must not keep the others out.
#[derive(Deserialize)]
#[serde(untagged)]
enum Maybe {
    Good(RawConv),
    Bad(IgnoredAny),
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawConv {
    #[serde(deserialize_with = "soft")]
    uuid: String,
    #[serde(deserialize_with = "soft")]
    name: String,
    #[serde(deserialize_with = "soft")]
    created_at: String,
    #[serde(deserialize_with = "soft")]
    updated_at: String,
    /// Without it, it is something else.
    chat_messages: Option<Vec<RawMsg>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawMsg {
    #[serde(deserialize_with = "soft")]
    uuid: String,
    #[serde(deserialize_with = "soft")]
    parent_message_uuid: String,
    #[serde(deserialize_with = "soft")]
    created_at: String,
    #[serde(deserialize_with = "soft")]
    sender: String,
    #[serde(deserialize_with = "soft")]
    text: String,
    #[serde(deserialize_with = "soft")]
    content: Vec<RawPart>,
    #[serde(deserialize_with = "soft")]
    attachments: Vec<RawFile>,
    #[serde(deserialize_with = "soft")]
    files: Vec<RawFile>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawPart {
    #[serde(rename = "type", deserialize_with = "soft")]
    kind: String,
    #[serde(deserialize_with = "soft")]
    text: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawFile {
    #[serde(deserialize_with = "soft")]
    file_name: String,
    #[serde(deserialize_with = "soft")]
    extracted_content: String,
}

/// The export holds every message, also those an edit or a new answer replaced. This keeps what claude.ai shows:
/// the way from the newest message back to the first.
fn shown(all: Vec<RawMsg>) -> Vec<RawMsg> {
    let at: HashMap<&str, usize> = all.iter().enumerate().map(|(i, m)| (m.uuid.as_str(), i)).collect();
    let up = |i: usize| at.get(all[i].parent_message_uuid.as_str()).copied();
    // Without links, or with names that aren't unique, the order in the file is all there is.
    if at.len() < all.len() || (0..all.len()).all(|i| up(i).is_none()) { return all }
    let parents: HashSet<&str> = all.iter().map(|m| m.parent_message_uuid.as_str()).collect();
    let ends = (0..all.len()).filter(|&i| !parents.contains(all[i].uuid.as_str()));
    let Some(end) = ends.max_by_key(|&i| (&all[i].created_at, i)) else { return all };
    let way: Vec<usize> = std::iter::successors(Some(end), |&i| up(i)).collect();
    // The first message hangs on nothing. A link that leads out of the file must not cost what came before it.
    let first = &all[way[way.len() - 1]].parent_message_uuid;
    if !["", "00000000-0000-4000-8000-000000000000", "00000000-0000-0000-0000-000000000000"].contains(&first.as_str()) { return all }
    let mut all: Vec<_> = all.into_iter().map(Some).collect();
    way.into_iter().rev().filter_map(|i| all[i].take()).collect()
}

pub struct Msg {
    pub human: bool,
    pub text: String,
    pub files: Vec<String>,
    /// The text of attached documents, by name. Pictures and other files aren't in the export.
    pub inside: Vec<(String, String)>,
    /// Seconds since 1970.
    pub at: Option<u64>,
}

pub struct Conv {
    /// Its name on claude.ai, which it keeps, so the same one is never brought in twice.
    pub id: String,
    /// Already in the list.
    pub here: bool,
    pub name: String,
    /// Seconds since 1970 of the last change.
    pub at: Option<u64>,
    /// YYYY-MM-DD of the last change.
    pub day: String,
    pub msgs: Vec<Msg>,
}

impl Conv {
    fn from_raw(r: RawConv) -> Self {
        let msgs = shown(r.chat_messages.unwrap_or_default())
            .into_iter()
            .map(|m| {
                // Newer exports keep the text in `content`; older ones only in `text`.
                let parts: Vec<String> = m.content.into_iter().filter(|p| p.kind == "text" && !p.text.trim().is_empty()).map(|p| p.text).collect();
                let text = if parts.is_empty() { m.text } else { parts.join("\n\n") };
                let (mut files, mut inside) = (vec![], vec![]);
                for f in m.attachments.into_iter().chain(m.files) {
                    if !f.extracted_content.trim().is_empty() { inside.push((f.file_name.clone(), f.extracted_content)) }
                    if !f.file_name.is_empty() { files.push(f.file_name) }
                }
                Msg { human: m.sender == "human", text, files, inside, at: store::seconds(&m.created_at) }
            })
            .filter(|m| !m.text.trim().is_empty() || !m.files.is_empty())
            .collect();
        let when = if r.updated_at.is_empty() { r.created_at } else { r.updated_at };
        let name = if r.name.trim().is_empty() { tr("（没有标题）").into() } else { r.name.trim().to_string() };
        let at = store::seconds(&when);
        let mut c = Self { id: r.uuid, here: false, name, at, day: when.chars().take(10).collect(), msgs };
        if !proper(&c.id) { c.id = made_up(&c) }
        c
    }

    /// The conversation as Claude Code writes its own down.
    fn record(&self, dir: &Path) -> String {
        let row = |v: serde_json::Value| format!("{v}\n");
        let mut s = row(json!({"type": "custom-title", "customTitle": self.name, "sessionId": self.id}));
        let (mut last, mut at) = (None, self.msgs.iter().find_map(|m| m.at).or(self.at).unwrap_or(0));
        for (i, m) in self.msgs.iter().enumerate() {
            at = m.at.unwrap_or(at).max(at);
            let me = format!("{}{i:012x}", &self.id[..24]);
            let text = if m.text.trim().is_empty() { tf!("附件：{}", m.files.join(tr("、"))) } else { m.text.trim().to_string() };
            let message = if m.human {
                // The screen shows the first part, Claude reads all of them.
                let more = m.inside.iter().map(|(n, t)| json!({"type": "text", "text": format!("<attachment name={n:?}>\n{t}\n</attachment>")}));
                let lost: Vec<_> = m.files.iter().filter(|f| !m.inside.iter().any(|x| x.0 == **f)).map(String::as_str).collect();
                let text = if lost.is_empty() || m.text.trim().is_empty() { text } else { text + &tf!("\n\n附件（内容不在导出文件里）：{}", lost.join(tr("、"))) };
                json!({"role": "user", "content": std::iter::once(json!({"type": "text", "text": text})).chain(more).collect::<Vec<_>>()})
            } else {
                json!({"id": format!("msg_{me}"), "type": "message", "role": "assistant", "model": "claude.ai", "content": [{"type": "text", "text": text}], "stop_reason": "end_turn", "stop_sequence": null,
                    "usage": {"input_tokens": 0, "output_tokens": 0, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0}})
            };
            s += &row(json!({"parentUuid": last, "isSidechain": false, "userType": "external", "cwd": dir, "sessionId": self.id, "version": "2.1.0",
                "type": if m.human { "user" } else { "assistant" }, "message": message, "uuid": me, "timestamp": store::stamp(at)}));
            last = Some(me);
        }
        s
    }

    /// Puts it into the list of chats. False when it is there already; one that was gone on with is never overwritten.
    fn keep(&self) -> std::io::Result<bool> {
        let dir = store::talk_dir();
        let Some(h) = store::history_dir(&dir) else { return Err(std::io::Error::other(tr("找不到存对话的文件夹"))) };
        std::fs::create_dir_all(&h)?;
        let (p, new) = (h.join(format!("{}.jsonl", self.id)), h.join(format!("{}.new", self.id)));
        if p.exists() { return Ok(false) }
        // Never half a conversation, when the disk is full.
        if let Err(e) = std::fs::write(&new, self.record(&dir)).and_then(|_| std::fs::rename(&new, &p)) {
            let _ = std::fs::remove_file(&new);
            return Err(e);
        }
        Ok(true)
    }

    pub fn markdown(&self) -> String {
        let mut s = tf!("# {}\n\n从 claude.ai 导出的聊天记录，{}。\n", self.name, self.day);
        for m in &self.msgs {
            s += if m.human { tr("\n## 我\n\n") } else { "\n## Claude\n\n" };
            s += m.text.trim();
            s += "\n";
            if !m.files.is_empty() {
                s += &tf!("\n附件（内容不在导出文件里）：{}\n", m.files.join(tr("、")));
            }
        }
        s
    }

    /// Writes the conversation into `dir/.rusel-imports/`, where Claude Code may read it, and keeps
    /// that folder out of git. Returns the file.
    pub fn save(&self, dir: &Path) -> std::io::Result<PathBuf> {
        if crate::place::is_far(dir) {
            return Err(std::io::Error::other(tr("这个项目在另一台电脑上，聊天记录带不过去")));
        }
        let folder = dir.join(".rusel-imports");
        std::fs::create_dir_all(&folder)?;
        let _ = std::fs::write(folder.join(".gitignore"), "*\n");
        let mut stem: String = self.name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
        stem = stem.trim_matches('-').chars().take(40).collect();
        if stem.is_empty() {
            stem = "chat".into();
        }
        let mut path = folder.join(format!("{stem}.md"));
        let mut n = 2;
        while path.exists() {
            path = folder.join(format!("{stem}-{n}.md"));
            n += 1;
        }
        std::fs::write(&path, self.markdown())?;
        Ok(path)
    }
}

/// A name Claude Code gives a conversation: it becomes a file's name, so nothing else may pass.
fn proper(id: &str) -> bool {
    id.len() == 36 && id.char_indices().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// A name for a conversation without one, the same each time.
fn made_up(c: &Conv) -> String {
    let mut n = [0xcbf2_9ce4_8422_2325_u64, 0x9e37_79b9_7f4a_7c15];
    for b in [&c.name, &c.day].into_iter().chain(c.msgs.first().map(|m| &m.text)).flat_map(|t| t.bytes()) {
        for x in &mut n { *x = (*x ^ b as u64).wrapping_mul(0x0100_0000_01b3) }
        n[1] = n[1].rotate_left(7);
    }
    let h = format!("{:016x}{:016x}", n[0], n[1]);
    format!("{}-{}-4{}-8{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..])
}

/// What a picked file turned out to be.
pub enum Got {
    /// The chats, and how many more couldn't be read.
    Chats(Vec<Conv>, usize),
    List(List),
    Wrong(String),
}

/// The list of an export's parts that the email leads to.
pub struct List {
    /// The files with chats, and where each is downloaded.
    files: Vec<(String, String)>,
    /// Since when the links no longer work.
    old: bool,
    day: String,
    /// The browser was sent to the links.
    sent: bool,
}

/// `conversations.json`, `conversations-000.zip` and the like, also as a browser renames a second download.
fn holds_chats(path: &str, end: &str) -> bool {
    let low = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
    low.strip_prefix("conversations").and_then(|r| r.strip_suffix(end)).is_some_and(|r| r.chars().all(|c| c.is_ascii_digit() || "-_ ()".contains(c)))
}

fn not_chats() -> String {
    tr("这个文件里没有 claude.ai 的聊天记录。要选名字以 conversations 开头的压缩包，或者邮件里下载到的 manifest 清单。").into()
}

impl List {
    fn from_json(v: &Value, now: u64) -> Option<Result<Self, String>> {
        let all = v["data_files"].as_array()?;
        // The browser is only ever sent to claude.ai, whatever the file says.
        let files: Vec<_> = all.iter().filter(|f| f["category"] == "conversations").filter_map(|f| Some((f["filename"].as_str()?, f["export_url"].as_str()?))).filter(|f| holds_chats(f.0, ".zip") && !f.0.contains(['/', '\\']) && f.1.starts_with("https://claude.ai/")).map(|f| (f.0.to_string(), f.1.to_string())).collect();
        if files.is_empty() { return Some(Err(tr("这份下载清单里没有聊天记录。请在 claude.ai 重新导出一次。").into())) }
        let made = v["created_at"].as_str().unwrap_or("");
        Some(Ok(Self { files, old: store::seconds(made).is_some_and(|t| t + DAY < now), day: made.chars().take(10).collect(), sent: false }))
    }
}

/// The conversations in one JSON file, and how many of them couldn't be read.
fn parse(bytes: &[u8]) -> Result<(Vec<Conv>, usize), String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let bad = |e: serde_json::Error| if e.is_eof() { tr("这个文件不完整，请重新下载一次。").to_string() } else { not_chats() };
    let all: Vec<Maybe> = if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') { vec![serde_json::from_slice(bytes).map_err(bad)?] } else { serde_json::from_slice(bytes).map_err(bad)? };
    let (n, mut lost, mut v) = (all.len(), 0, vec![]);
    for c in all {
        match c {
            Maybe::Good(c) if c.chat_messages.is_some() => v.push(Conv::from_raw(c)),
            _ => lost += 1,
        }
    }
    if v.is_empty() && n > 0 { return Err(not_chats()) }
    v.retain(|c| !c.msgs.is_empty());
    Ok((v, lost))
}

fn read(path: &Path) -> Result<(Vec<Conv>, usize), String> {
    let file = std::fs::File::open(path).map_err(|e| tf!("打不开这个文件：{}", e))?;
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
        return parse(&std::fs::read(path).map_err(|e| tf!("读不了这个文件：{}", e))?);
    }
    let mut z = zip::ZipArchive::new(file).map_err(|e| tf!("这个压缩包打不开：{}", e))?;
    let names: Vec<String> = z.file_names().filter_map(Result::ok).filter(|n| holds_chats(n, ".json")).map(|n| n.to_string()).collect();
    if names.is_empty() {
        return Err(tr("这个压缩包里没有聊天记录。claude.ai 的导出分成几个压缩包，要选名字以 conversations 开头的那个。").into());
    }
    let (mut all, mut lost) = (vec![], 0);
    for n in names {
        let mut e = z.by_name(&n).map_err(|e| e.to_string())?;
        let mut b = Vec::with_capacity(e.size().min(1 << 30) as usize);
        e.read_to_end(&mut b).map_err(|e| tf!("解压失败：{}", e))?;
        let (v, l) = parse(&b)?;
        all.extend(v);
        lost += l;
    }
    Ok((all, lost))
}

/// Reads what was picked: one or more parts of an export, or the list of them.
pub fn open(paths: &[PathBuf]) -> Got {
    let mut paths = paths.to_vec();
    // The list is small. When its files lie next to it already, they are meant.
    if let [p] = &paths[..] {
        let small = std::fs::metadata(p).is_ok_and(|m| m.len() < 1 << 20) && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
        let v = small.then(|| std::fs::read(p).ok()).flatten().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        match v.and_then(|v| List::from_json(&v, crate::foot::now())) {
            Some(Err(e)) => return Got::Wrong(e),
            Some(Ok(l)) => {
                let near: Vec<_> = l.files.iter().map(|f| p.with_file_name(&f.0)).collect();
                if !near.iter().all(|p| p.is_file()) { return Got::List(l) }
                paths = near;
            }
            None => {}
        }
    }
    let (mut all, mut lost) = (vec![], 0);
    for p in &paths {
        match read(p) {
            Ok((v, l)) => {
                all.extend(v);
                lost += l;
            }
            Err(e) if paths.len() > 1 => return Got::Wrong(tf!("{}：{}", p.file_name().unwrap_or_default().to_string_lossy(), e)),
            Err(e) => return Got::Wrong(e),
        }
    }
    if all.is_empty() { return Got::Wrong(tr("这个文件里没有聊天记录。").into()) }
    all.sort_by_key(|c| std::cmp::Reverse(c.at));
    let (h, mut seen) = (store::history_dir(&store::talk_dir()), HashSet::new());
    all.retain(|c| seen.insert(c.id.clone()));
    for c in &mut all { c.here = h.as_ref().is_some_and(|h| h.join(format!("{}.jsonl", c.id)).is_file()) }
    Got::Chats(all, lost)
}

/// The window to choose from what the export holds.
pub struct Import {
    /// The conversation one can be attached to.
    to: Option<u64>,
    list: Vec<Conv>,
    on: Vec<bool>,
    find: String,
    pub busy: bool,
    said: String,
}

impl Import {
    pub fn new(to: Option<u64>, list: Vec<Conv>) -> Self {
        Self { to, on: list.iter().map(|c| !c.here).collect(), list, find: String::new(), busy: false, said: String::new() }
    }
}

/// What became of it: how many are new, the newest of them, the list as it is now, and what went wrong.
pub struct Kept {
    new: usize,
    first: Option<String>,
    past: Vec<Past>,
    wrong: Option<String>,
}

impl App {
    pub fn pick_import(&mut self) {
        let Some(p) = rfd::FileDialog::new().set_title(tr("选择从 claude.ai 导出的文件")).add_filter(tr("导出文件"), &["zip", "json"]).pick_files() else { return };
        self.importing = true;
        self.off(move || Done::Import(open(&p)));
    }

    pub fn got_import(&mut self, r: Got) {
        self.importing = false;
        self.parts = None;
        match r {
            Got::Chats(v, lost) => {
                let to = self.chat().filter(|c| !crate::place::is_far(&c.dir)).map(|c| c.no);
                let mut w = Import::new(to, v);
                if lost > 0 { w.said = tf!("还有 {} 段看不懂，没有列出来。", lost) }
                self.imports = Some(w);
            }
            Got::List(l) => self.parts = Some(l),
            Got::Wrong(e) => self.no_import(e),
        }
    }

    /// The email gave a list and not the chats: the browser can fetch them from here.
    pub fn parts_view(&mut self, ui: &Ui) {
        let Some(w) = &mut self.parts else { return };
        let l = look(ui);
        let mut pick = false;
        let r = egui::Modal::new("parts".into()).frame(egui::Frame::popup(ui.style()).inner_margin(22).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(440.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(if w.old { tr("这份下载清单已经过期") } else { tr("这是下载清单，聊天记录还要下载") }).font(bold(17.0)));
                guide::hint(ui, Guide::Chats);
            });
            ui.add_space(4.0);
            let names = w.files.iter().map(|f| f.0.as_str()).collect::<Vec<_>>().join(tr("、"));
            let t = if w.old {
                tf!("它是 {} 生成的，里面的链接只有 24 小时有效。请重新导出一次，收到邮件后选新的清单。\n如果已经下载过 {}，直接选它就行。", w.day, names)
            } else if w.sent {
                tf!("浏览器正在下载 {}。下载好以后点“选择压缩包…”，不用解压。\n没有开始下载的话，先在浏览器里登录 claude.ai。每个链接可能只能用一次，不行就重新导出。", names)
            } else {
                tf!("聊天记录在 {} 里。点下面的按钮，用登录了 claude.ai 的浏览器下载。", names)
            };
            ui.label(RichText::new(t).size(14.0).color(l.dim).line_height(Some(21.0)));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if w.old {
                    if button(ui, None, tr("重新导出"), true, None, 34.0).clicked() { ui.ctx().open_url(egui::OpenUrl::new_tab(EXPORT_PAGE)) }
                } else if button(ui, None, if w.sent { tr("再下载一次") } else { tr("下载聊天记录") }, !w.sent, None, 34.0).clicked() {
                    for f in &w.files { ui.ctx().open_url(egui::OpenUrl::new_tab(&f.1)) }
                    w.sent = true;
                }
                pick = button(ui, None, tr("选择压缩包…"), w.sent && !w.old, None, 34.0).clicked();
                if button(ui, None, tr("取消"), false, None, 34.0).clicked() { ui.close() }
            });
        });
        if pick { self.pick_import() } else if r.should_close() { self.parts = None }
    }

    fn no_import(&mut self, e: String) {
        match self.chat() { Some(c) => c.tell(e, true), None => self.problem = e }
    }

    /// Puts the chosen ones into the list of chats.
    fn keep_imports(&mut self) {
        let Some(w) = &mut self.imports else { return };
        let (list, on) = (std::mem::take(&mut w.list), std::mem::take(&mut w.on));
        w.busy = true;
        self.off(move || {
            let mut k = Kept { new: 0, first: None, past: vec![], wrong: None };
            for c in list.iter().zip(on).filter(|c| c.1).map(|c| c.0) {
                match c.keep() {
                    Ok(new) => {
                        k.new += new as usize;
                        k.first.get_or_insert_with(|| c.id.clone());
                    }
                    Err(e) => {
                        k.wrong = Some(tf!("没能保存聊天记录：{}", e));
                        break;
                    }
                }
            }
            k.past = store::sessions(&store::talk_dir());
            Done::Kept(k)
        });
    }

    pub fn kept_imports(&mut self, k: Kept) {
        self.imports = None;
        let d = store::talk_dir();
        let first = k.first.and_then(|id| k.past.iter().find(|p| p.id == id).cloned());
        self.past.insert(d.clone(), k.past);
        let Some(p) = first else {
            if let Some(e) = k.wrong { self.no_import(e) }
            return;
        };
        self.use_rust_chat(true);
        self.open_past(d, &p, self.sh.saved.titles.get(&p.id).unwrap_or(&p.title).clone());
        if let Some(c) = self.chat().filter(|_| k.new > 0) { c.tell(tf!("{} 段聊天已经放进左边的列表，可以直接接着聊。", k.new), false) }
        if let Some(e) = k.wrong { self.no_import(e) }
    }

    pub fn import_view(&mut self, ui: &Ui) {
        let Some(w) = &mut self.imports else { return };
        let l = look(ui);
        let (mut attach, mut go) = (None, false);
        let r = egui::Modal::new("import".into()).frame(egui::Frame::popup(ui.style()).inner_margin(22).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(500.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("导入聊天记录")).font(bold(17.0)));
                guide::hint(ui, Guide::Chats);
            });
            if w.busy {
                ui.add_space(4.0);
                ui.label(RichText::new(tr("正在放进列表…")).size(14.0).color(l.dim));
                return;
            }
            ui.label(RichText::new(tr("勾选的会放进左边的“聊天”列表，能看到过往内容，也能接着聊。\n只存在这台电脑上，不会和 claude.ai 同步。")).size(13.0).color(l.dim).line_height(Some(19.0)));
            ui.add_space(8.0);
            ui.add(egui::TextEdit::singleline(&mut w.find).hint_text(tr("搜索标题")).desired_width(f32::INFINITY).margin(vec2(8.0, 6.0)));
            ui.add_space(6.0);
            let find = w.find.trim().to_lowercase();
            let shown: Vec<usize> = w.list.iter().enumerate().filter(|(_, c)| find.is_empty() || c.name.to_lowercase().contains(&find)).map(|x| x.0).collect();
            let can: Vec<usize> = shown.iter().copied().filter(|&i| !w.list[i].here).collect();
            let mut all = !can.is_empty() && can.iter().all(|&i| w.on[i]);
            let was = all;
            if !can.is_empty() { tick(ui, &mut all, &tf!("全选（{} 段）", can.len()), "") }
            if all != was { for i in can { w.on[i] = all } }
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().max_height((ui.ctx().content_rect().height() - 290.0).clamp(140.0, 330.0)).auto_shrink([false, true]).show_rows(ui, 46.0, shown.len(), |ui, part| {
                for &i in &shown[part] {
                    let c = &w.list[i];
                    let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), if c.here { Sense::hover() } else { Sense::click() });
                    wash(ui, &resp, rr, 8, l.soft, false);
                    if !c.here { tick_box(ui, ui.id().with(i), pos2(rr.left() + 14.0, rr.center().y), w.on[i]) }
                    let g = cut(ui, &c.name, FontId::proportional(14.0), l.ink, rr.width() - 80.0);
                    ui.painter().galley(pos2(rr.left() + 32.0, rr.top() + 5.0), g, l.ink);
                    let mut about = tf!("{}  ·  {} 条消息", c.day, c.msgs.len());
                    if c.here { about += &format!("  ·  {}", tr("已在列表里")) }
                    ui.painter().text(pos2(rr.left() + 32.0, rr.bottom() - 6.0), Align2::LEFT_BOTTOM, about, FontId::proportional(12.0), l.dim);
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, !c.here, w.on[i], &c.name));
                    focus(ui, &resp, 8, &l);
                    if w.to.is_some() {
                        let b = egui::Rect::from_center_size(pos2(rr.right() - 22.0, rr.center().y), vec2(30.0, 30.0));
                        if icon_button(&mut ui.new_child(egui::UiBuilder::new().id_salt(("attach", i)).max_rect(b)), Icon::Link, 30.0, tr("只作为附件，附到当前对话")).clicked() { attach = Some(i) }
                    }
                    if resp.clicked() { w.on[i] = !w.on[i] }
                }
            });
            if shown.is_empty() { ui.label(RichText::new(tr("没有找到")).size(13.5).color(l.dim)); }
            if !w.said.is_empty() { ui.label(RichText::new(&w.said).size(13.0).color(l.red)); }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let n = w.on.iter().filter(|x| **x).count();
                ui.add_enabled_ui(n > 0, |ui| go = button(ui, None, &tf!("放进聊天列表（{}）", n), true, None, 34.0).clicked());
                if button(ui, None, tr("取消"), false, None, 34.0).clicked() { ui.close() }
            });
        });
        let close = r.should_close() && !w.busy;
        if let Some(i) = attach {
            let no = w.to;
            let Some(c) = self.chats.iter_mut().find(|c| Some(c.no) == no) else { return };
            match w.list[i].save(&c.dir) {
                Ok(p) => {
                    c.attach(&p);
                    c.focus = true;
                    c.tell(tf!("已附上聊天“{}”，在输入框里写下要 Claude 做什么再发送。", w.list[i].name), false);
                    self.imports = None;
                }
                Err(e) => w.said = tf!("没能保存聊天记录：{}", e),
            }
        } else if go {
            self.keep_imports();
        } else if close {
            self.imports = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[
      {"uuid":"a","name":"旧的","created_at":"2026-01-02T00:00:00Z","updated_at":"2026-01-03T00:00:00Z",
       "chat_messages":[{"sender":"human","text":"你好","content":[]},{"sender":"assistant","text":"","content":[{"type":"text","text":"你好！"},{"type":"tool_use","name":"x"}]}]},
      {"uuid":"b","name":"","created_at":"2026-05-01T00:00:00Z","updated_at":"2026-05-02T00:00:00Z",
       "chat_messages":[{"sender":"human","text":"看看这个","attachments":[{"file_name":"a.txt","extracted_content":"x"}],"files":[]}],"extra":1},
      {"uuid":"c","name":"空的","chat_messages":[]}
    ]"#;

    /// Newest first, as `open` puts them.
    fn sample() -> Vec<Conv> {
        let mut v = parse(SAMPLE.as_bytes()).unwrap().0;
        v.sort_by_key(|c| std::cmp::Reverse(c.at));
        v
    }

    /// The shape of an export of late 2026: nulls, kinds of content without text, and answers that were replaced.
    const NEW: &str = r#"[{"uuid":"11111111-2222-4333-8444-555555555555","name":"新的","summary":null,"account":{"uuid":"x"},"created_at":"2026-12-01T00:00:00.000000Z","updated_at":"2026-12-01T00:09:00.000000Z","chat_messages":[
      {"uuid":"m1","parent_message_uuid":"00000000-0000-4000-8000-000000000000","sender":"human","text":"问","created_at":"2026-12-01T00:00:00.000000Z","content":[{"type":"text","text":"问","citations":[]}],"attachments":[],"files":[{"file_uuid":"f","file_name":null}]},
      {"uuid":"m2","parent_message_uuid":"m1","sender":"assistant","text":"旧答","created_at":"2026-12-01T00:01:00.000000Z","content":[{"type":"text","text":"旧答"}],"attachments":null,"files":null},
      {"uuid":"m3","parent_message_uuid":"m1","sender":"assistant","text":"","created_at":"2026-12-01T00:02:00.000000Z","content":[{"type":"thinking","thinking":"嗯"},{"type":"tool_use","name":"x","input":{}},{"type":"tool_result","content":[]},{"type":"token_budget"},{"type":"text","text":"新答"},{"type":"text","text":null}]},
      {"uuid":"m4","parent_message_uuid":"m3","sender":"human","text":"再问","created_at":"2026-12-01T00:03:00.000000Z","content":[]}]},
      {"uuid":"y","name":null,"chat_messages":[{"sender":5}]},
      {"uuid":"z","name":null,"created_at":null,"chat_messages":[{"sender":"human","text":"好"}]}]"#;

    #[test]
    fn reads_the_newer_export() {
        let (v, lost) = parse(NEW.as_bytes()).unwrap();
        assert_eq!((v.len(), lost), (2, 1));
        assert_eq!(v[0].msgs.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["问", "新答", "再问"]);
        assert!(v[0].msgs[0].files.is_empty() && v[1].name == "（没有标题）");
    }

    #[test]
    fn follows_the_newest_answer_only_when_it_can() {
        let m = |id: &str, up: &str, at: &str| RawMsg { uuid: id.into(), parent_message_uuid: up.into(), created_at: at.into(), ..Default::default() };
        let ids = |v: Vec<RawMsg>| shown(v).iter().map(|m| m.uuid.clone()).collect::<String>();
        assert_eq!(ids(vec![m("a", "", "1"), m("b", "a", "2"), m("c", "a", "3"), m("d", "b", "4")]), "abd");
        // The same time: the later one in the file.
        assert_eq!(ids(vec![m("a", "", "1"), m("b", "a", "2"), m("c", "a", "2")]), "ac");
        // No links, a link to nowhere, and a ring: nothing gets lost and nothing hangs.
        for v in [vec![m("a", "", "1"), m("b", "", "2")], vec![m("a", "", "1"), m("b", "x", "2")], vec![m("a", "b", "1"), m("b", "a", "2")], vec![m("", "", "1"), m("", "", "2")]] {
            let n = v.len();
            assert_eq!(shown(v).len(), n);
        }
    }

    #[test]
    fn says_what_was_picked_by_mistake() {
        let list = |url: &str, kind: &str| json!({"version": "1.0", "created_at": "2026-12-22T14:55:24.588102+00:00", "data_files": [{"category": "projects", "export_url": "https://claude.ai/export/a/download/1", "filename": "projects-000.zip"}, {"category": kind, "export_url": url, "filename": "conversations-000.zip"}]});
        let good = list("https://claude.ai/export/a/download/2", "conversations");
        let made = store::seconds("2026-12-22T14:55:24").unwrap();
        let l = List::from_json(&good, made + 3600).unwrap().unwrap();
        assert!(!l.old && l.files == [("conversations-000.zip".to_string(), "https://claude.ai/export/a/download/2".to_string())]);
        assert!(List::from_json(&good, made + DAY + 1).unwrap().unwrap().old);
        for (url, kind) in [("https://claude.ai.example.com/x", "conversations"), ("file:///c:/x.exe", "conversations"), ("https://claude.ai/export/a", "memories")] {
            assert!(List::from_json(&list(url, kind), made).unwrap().is_err(), "{url}");
        }
        assert!(List::from_json(&json!([{"scope": "*.example.com"}]), made).is_none());
        for other in [r#"[{"scope":"*.example.com","scope_type":"web"}]"#, r#"{"a":1}"#, "[1,2]", "hello"] { assert_eq!(parse(other.as_bytes()).err(), Some(not_chats()), "{other}") }
        assert!(parse(&SAMPLE.as_bytes()[..200]).err().unwrap().contains("不完整") && parse(b"[]").unwrap().0.is_empty());
        for n in ["conversations.json", "a/conversations-001.json", "Conversations-000 (1).json"] { assert!(holds_chats(n, ".json"), "{n}") }
        for n in ["design_conversations.json", "conversations-x.json", "users.json"] { assert!(!holds_chats(n, ".json"), "{n}") }
    }

    #[test]
    fn reads_export() {
        let v = sample();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].day, "2026-05-02");
        assert_eq!(v[0].name, "（没有标题）");
        assert_eq!(v[0].msgs[0].files, vec!["a.txt"]);
        assert_eq!(v[1].msgs[1].text, "你好！");
        let md = v[1].markdown();
        assert!(md.contains("## 我\n\n你好") && md.contains("## Claude\n\n你好！"));
    }

    #[test]
    fn becomes_a_conversation_of_claude_code() {
        let v = sample();
        // "a" is no name for a file; the one made up is proper, and the same next time.
        assert!(proper(&v[0].id) && proper(&v[1].id) && v[0].id != v[1].id);
        assert_eq!(v[0].id, sample()[0].id);
        for bad in ["", "../../../../../../../../../../etc/x.y", "00000000-0000-4000-8000-00000000000/"] { assert!(!proper(bad), "{bad}") }
        let rows: Vec<serde_json::Value> = v[1].record(Path::new("/chats")).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!((rows.len(), &rows[0]["customTitle"]), (3, &json!("旧的")));
        assert!(rows[1]["parentUuid"].is_null() && rows[2]["parentUuid"] == rows[1]["uuid"] && proper(rows[2]["uuid"].as_str().unwrap()));
        assert_eq!((&rows[2]["type"], &rows[2]["message"]["content"][0]["text"], &rows[2]["timestamp"]), (&json!("assistant"), &json!("你好！"), &json!("2026-01-03T00:00:00.000Z")));
        // The text of a document comes along for Claude, as a part of its own.
        let doc: serde_json::Value = serde_json::from_str(v[0].record(Path::new("/chats")).lines().nth(1).unwrap()).unwrap();
        assert_eq!(doc["message"]["content"][0]["text"], "看看这个");
        assert!(doc["message"]["content"][1]["text"].as_str().unwrap().contains("a.txt"));
    }

    #[test]
    fn reads_zip_and_saves() {
        let dir = std::env::temp_dir().join(format!("rusel-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zp = dir.join("export.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
        w.start_file("data/conversations.json", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
        std::io::Write::write_all(&mut w, SAMPLE.as_bytes()).unwrap();
        w.finish().unwrap();
        let v = sample();
        assert!(matches!(open(std::slice::from_ref(&zp)), Got::Chats(v, 0) if v.len() == 2));
        // The list next to its file, and two parts with the same chats.
        let part = dir.join("conversations-000.zip");
        let list = dir.join("manifest.json");
        std::fs::write(&list, r#"{"data_files":[{"category":"conversations","filename":"conversations-000.zip","export_url":"https://claude.ai/export/a"}]}"#).unwrap();
        let _ = std::fs::remove_file(&part);
        assert!(matches!(open(std::slice::from_ref(&list)), Got::List(_)));
        std::fs::copy(&zp, &part).unwrap();
        assert!(matches!(open(std::slice::from_ref(&list)), Got::Chats(v, 0) if v.len() == 2));
        assert!(matches!(open(&[zp, part]), Got::Chats(v, 0) if v.len() == 2));
        let p1 = v[1].save(&dir).unwrap();
        let p2 = v[1].save(&dir).unwrap();
        assert_ne!(p1, p2);
        assert!(std::fs::read_to_string(dir.join(".rusel-imports/.gitignore")).unwrap().starts_with('*'));
        assert!(matches!(open(&[dir.join(".rusel-imports/.gitignore")]), Got::Wrong(_)));
    }
}
