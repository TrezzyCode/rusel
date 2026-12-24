//! What is kept between runs, and what is read from disk: saved sessions, project files, git.
use crate::engine::{self, Event, Model, Tokens};
use crate::place;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Folders the user has trusted, most recent first.
    pub folders: Vec<PathBuf>,
    /// None follows the system.
    pub dark: Option<bool>,
    /// Whether things move; None follows the system.
    pub motion: Option<bool>,
    /// The interface's language, a code of `i18n::LANGS`; empty follows the system.
    pub lang: String,
    pub mode: String,
    pub model: String,
    pub effort: String,
    /// Until v0.11.1: 0 normal, 1 with thinking, 2 everything.
    #[serde(skip_serializing)]
    detail: u8,
    /// How much of the thinking to show, one of `thinking::LEVELS`. None is the usual, the key sentences.
    pub think: Option<u8>,
    /// Every step of the work is open.
    pub steps: bool,
    /// The persona of new conversations, and of saved ones by id where it is not the default.
    pub persona: String,
    pub personas: BTreeMap<String, String>,
    pub titles: BTreeMap<String, String>,
    pub archived: BTreeSet<String>,
    /// Conversations kept on top, the first one highest.
    pub pinned: Vec<String>,
    /// Marked as unread by hand.
    pub unread: BTreeSet<String>,
    /// The list on the left is folded away.
    pub side_hidden: bool,
    pub models: Vec<Model>,
    /// Other services the user added, and the id of the one in use; empty is Anthropic.
    pub lines: Vec<crate::lines::Line>,
    pub line: String,
    /// Move to the next line when one gives no answer.
    pub auto_line: bool,
    /// Coding is on screen; otherwise chat. Chat is the default, as in the desktop app.
    pub code_view: bool,
    /// The claude.ai page is on screen instead of either.
    pub web_view: bool,
    /// Chat uses Rusel's own screen with Claude Code, not the claude.ai page. On for new users; free accounts can switch.
    pub rust_chat: bool,
    /// The offer to bring in memory was shown once.
    pub asked_memory: bool,
    /// Went in without signing in, to connect later.
    pub guest: bool,
    /// Other computers the user added, to work in their folders.
    pub machines: Vec<place::Machine>,
    /// Where the last new or cloned project went.
    pub projects: Option<PathBuf>,
    /// The version whose news were read, empty until v0.11.6.
    pub seen: String,
    /// New versions are not fetched by themselves.
    pub no_updates: bool,
    /// The line over the claude.ai page about its separate account was closed.
    pub web_note_read: bool,
    /// Seconds the hidden claude.ai page stays open. None is `web::KEEP`.
    pub web_keep: Option<u32>,
    /// Closing the window leaves Rusel in the tray. None until the user was asked.
    pub stay: Option<bool>,
    /// What opened relays' links before Rusel did, to give them back.
    pub link_before: String,
    /// What was open when Rusel started itself anew for an update: folder, conversation ("" for a new one) and the text in its box.
    pub reopen: Vec<(PathBuf, String, String)>,
    /// The address of Claude Desktop's service that the user was last asked about, and whether to use its tools.
    pub desktop_asked: String,
    pub desktop_tools: bool,
    /// No notifications.
    pub quiet: bool,
    /// The keys that bring Rusel up from anywhere, by their place in `tray::KEYS`; -1 for none.
    pub call_keys: i8,
    /// Claude accounts besides the main one, the one in use (empty is the main one), and folders with one of their own.
    pub accounts: Vec<crate::accounts::Account>,
    pub account: String,
    pub main_email: String,
    pub folder_account: BTreeMap<PathBuf, String>,
    /// The offer to install Rusel was answered.
    pub asked_setup: bool,
}

/// Until v0.6 the program was called Rlaude. The folder it left becomes the new one; while something
/// still has it open it stays in use as it is, and the next start tries again.
pub fn moved(old: PathBuf, new: PathBuf) -> PathBuf {
    if new.exists() || !old.exists() || std::fs::rename(&old, &new).is_ok() { new } else { old }
}

/// Claude Code files conversations under the path of their folder, so they have to follow it.
fn move_history(old: &Path, new: &Path) {
    let (Some(from), Some(to)) = (history_dir(old), history_dir(new)) else { return };
    let Ok(all) = std::fs::read_dir(&from) else { return };
    let _ = std::fs::create_dir_all(&to);
    for e in all.flatten() {
        let p = to.join(e.file_name());
        if !p.exists() {
            let _ = std::fs::rename(e.path(), p);
        }
    }
    // Goes only when nothing is left in it.
    let _ = std::fs::remove_dir(from);
}

pub fn state_file() -> Option<PathBuf> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let base = PathBuf::from(std::env::var_os(if cfg!(windows) { "APPDATA" } else { "HOME" })?);
        let (old, new) = if cfg!(windows) { ("Rlaude", "Rusel") } else { (".rlaude", ".rusel") };
        let (old, new) = (base.join(old), base.join(new));
        let d = moved(old.clone(), new.clone());
        if d == new {
            move_history(&old.join("chats"), &new.join("chats"));
        }
        Some(d)
    }).as_ref().map(|d| d.join("state.json"))
}

/// Where chats that belong to no project run. Claude Code files their history under this path.
pub fn talk_dir() -> PathBuf {
    let d = state_file().map_or_else(std::env::temp_dir, |p| p.with_file_name("chats"));
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Where a coding conversation without a project works. It lies in view, since the results stay there, and is only made when needed.
pub fn free_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| files_dir().map_or_else(|| talk_dir().with_file_name("code"), |d| d.join("Code"))).clone()
}

/// Where Claude leaves files that belong to no project.
pub fn files_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?);
    let d = ["Documents", "Downloads"].iter().map(|d| home.join(d)).find(|d| d.is_dir()).unwrap_or(home);
    Some(d.join("Rusel"))
}

impl Saved {
    pub fn load() -> Self {
        let mut s = Self::from_file(state_file().and_then(|p| std::fs::read(p).ok()).as_deref());
        place::know(&s.machines);
        s.folders.retain(|d| if place::is_far(d) { place::far(d).is_some() } else { d.is_dir() || *d == free_dir() });
        s.carry_over();
        // Earlier versions could close on a claude.ai page that was only opened from a menu.
        s.web_view = !s.code_view && !s.rust_chat;
        if s.mode.is_empty() || s.mode == "bypassPermissions" {
            s.mode = "default".into();
        }
        s
    }

    fn from_file(b: Option<&[u8]>) -> Self {
        b.and_then(|b| serde_json::from_slice(b).ok())
            // Nothing is new to someone who starts for the first time, and they meet Rusel's own screen.
            // A state from an earlier version keeps the choice it holds, also when it was never made.
            .unwrap_or_else(|| Self { seen: env!("CARGO_PKG_VERSION").into(), rust_chat: true, ..Default::default() })
    }

    fn carry_over(&mut self) {
        let old = std::mem::take(&mut self.detail);
        if old > 0 && self.think.is_none() {
            (self.think, self.steps) = (Some(crate::thinking::ALL), old == 2);
        }
    }

    pub fn thinking(&self) -> u8 {
        self.think.unwrap_or(crate::thinking::KEY)
    }

    pub fn save(&self) {
        let Some(p) = state_file() else { return };
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let _ = std::fs::write(p, serde_json::to_vec_pretty(self).unwrap());
    }
}

#[derive(Clone, Debug)]
pub struct Past {
    pub id: String,
    pub title: String,
    pub at: SystemTime,
}

/// Claude Code's own folder.
pub fn claude_dir() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| {
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(|h| Path::new(&h).join(".claude"))
    })
}

/// Claude Code's file with who is signed in and the user's connectors.
pub fn claude_file() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(|d| PathBuf::from(d).join(".claude.json")).or_else(|| Some(claude_dir()?.with_file_name(".claude.json")))
}

/// Where Claude Code keeps the conversations of a folder.
pub fn history_dir(dir: &Path) -> Option<PathBuf> {
    if place::is_far(dir) {
        // A copy of what lies on the other computer, see `place::pull`.
        return Some(state_file()?.with_file_name("far").join(place::file_name(dir)));
    }
    Some(claude_dir()?.join("projects").join(project_name(&dir.to_string_lossy())))
}

/// The name Claude Code gives a folder's conversations.
pub fn project_name(dir: &str) -> String {
    dir.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

pub fn sessions(dir: &Path) -> Vec<Past> {
    let Some(h) = history_dir(dir) else { return vec![] };
    let mut v: Vec<Past> = std::fs::read_dir(h).into_iter().flatten().flatten().filter_map(|e| {
        let p = e.path();
        if p.extension()? != "jsonl" {
            return None;
        }
        let (title, at) = ends(&p)?;
        // The time of the last message; the file's own changes when it is copied, or kept from being cleaned away.
        let at = match at { Some(s) => SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s), None => e.metadata().ok()?.modified().ok()? };
        Some(Past { title, id: p.file_stem()?.to_str()?.into(), at })
    }).collect();
    v.sort_by(|a, b| b.at.cmp(&a.at));
    v
}

pub fn title(p: &Path) -> Option<String> {
    Some(ends(p)?.0)
}

/// A name given to the session, else its first message; and when its last message was. Reads only the two ends of the
/// file, unless the first message is too long for that: a pasted text or picture.
pub fn ends(p: &Path) -> Option<(String, Option<u64>)> {
    const PART: u64 = 1 << 16;
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    let mut read = |at: u64| {
        let mut b = vec![];
        let _ = f.seek(SeekFrom::Start(at));
        let _ = (&f).take(PART).read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    };
    let (head, tail) = (read(0), if len > PART { read(len - PART) } else { String::new() });
    let rows = |t: &str| t.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect::<Vec<_>>();
    let all = rows(&head).into_iter().chain(rows(&tail)).collect::<Vec<_>>();
    let named = all.iter().rev().find_map(|v| ["customTitle", "aiTitle", "summary"].iter().find_map(|k| v[*k].as_str()));
    let first = |all: &[Value]| all.iter().filter(|v| v["type"] == "user" && v["isMeta"] != true && v["isSidechain"] != true).find_map(said);
    // The end of the file may hold a later message, which isn't what the conversation began with.
    let t = named.map(str::to_string).or_else(|| first(&rows(&head))).or_else(|| if len > PART { opening(p).or_else(|| first(&all)) } else { None })?;
    let line = brief(&t);
    // From the end of the file, or not at all.
    let end = if tail.is_empty() { &all } else { &rows(&tail) };
    let at = end.iter().filter(|v| v["type"] == "user" || v["type"] == "assistant").filter_map(|v| seconds(v["timestamp"].as_str()?)).max();
    Some((if line.chars().count() > 60 { line.chars().take(60).chain(['…']).collect() } else { line }, at))
}

/// The first message, however long its line is.
fn opening(p: &Path) -> Option<String> {
    // Claude takes no request over 32 MB. Whatever is longer isn't worth the wait.
    let f = std::io::BufReader::new(std::fs::File::open(p).ok()?.take(40 << 20));
    f.lines().map_while(Result::ok).take(200).filter_map(|l| serde_json::from_str::<Value>(&l).ok()).filter(|v| v["type"] == "user" && v["isMeta"] != true && v["isSidechain"] != true).find_map(|v| said(&v))
}

/// Puts files under a message in the way Claude Code reads them.
pub fn with_files(text: &str, files: &[&str]) -> String {
    let list = files.iter().map(|f| format!("@\"{f}\"")).collect::<Vec<_>>().join("\n");
    if text.is_empty() || files.is_empty() { format!("{text}{list}") } else { format!("{text}\n\n{list}") }
}

/// The other way round: what was typed, and the paths under it.
pub fn split_files(t: &str) -> (&str, Vec<&str>) {
    let (text, list) = match t.rsplit_once("\n\n") { Some((a, b)) => (a, b), None => ("", t) };
    let files: Option<Vec<_>> = list.lines().map(|l| l.strip_prefix("@\"")?.strip_suffix('"').filter(|p| !p.is_empty() && !p.contains('"'))).collect();
    files.filter(|f| !f.is_empty()).map_or((t, vec![]), |f| (text, f))
}

pub fn file_name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or(path)
}

/// A message in one line: what was typed, else the names of its files.
pub fn brief(t: &str) -> String {
    let (text, files) = split_files(t);
    let names = files.iter().map(|f| file_name(f)).collect::<Vec<_>>().join(", ");
    (if text.trim().is_empty() { &names } else { text }).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text the user typed, without what Claude Code adds around it.
fn said(v: &Value) -> Option<String> {
    let c = &v["message"]["content"];
    let t = c.as_str().map(str::to_string).or_else(|| {
        c.as_array()?.iter().filter(|b| b["type"] == "text").find_map(|b| b["text"].as_str()).map(str::to_string)
    })?;
    let t = t.trim();
    // A skill or command is kept as tags instead of what was typed.
    let tag = |k: &str| Some(t.split_once(&format!("<{k}>"))?.1.split_once(&format!("</{k}>"))?.0.trim());
    if let Some(name) = tag("command-name").filter(|_| t.starts_with("<command-")) {
        return Some(format!("{name} {}", tag("command-args").unwrap_or("")).trim_end().to_string());
    }
    // Claude Code's own remarks: <local-command-stdout>, <system-reminder>. Somebody may ask about <div>.
    let own = t.strip_prefix('<').and_then(|r| r.split(['>', ' ', '\n']).next()).is_some_and(|n| n.contains(['-', '_']));
    (!t.is_empty() && !own && !t.starts_with("[Request interrupted")).then(|| t.to_string())
}

/// Where a message of the user stands in a saved session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub id: String,
    /// The message before it, None for the first one.
    pub before: Option<String>,
    pub files: usize,
}

pub enum Row {
    User(String, Said),
    /// Sent while Claude was working, so it joined the turn that ran.
    Added(String, Said),
    Event(Event),
    /// A turn is over: its last message, what it used and when that was.
    End(String, Tokens, u64),
}

/// The latest part of a saved session.
pub fn read_session(dir: &Path, id: &str) -> Vec<Row> {
    read_rows(dir, id, 1500)
}

/// What a line of a session file says about its place.
struct Place {
    parent: Option<String>,
    /// The user typed it.
    said: bool,
    /// From the user or from Claude, and not something Claude Code noted down.
    talk: bool,
}

pub fn read_rows(dir: &Path, id: &str, most: usize) -> Vec<Row> {
    let Some(f) = history_dir(dir).and_then(|h| std::fs::File::open(h.join(format!("{id}.jsonl"))).ok()) else { return vec![] };
    let mut rows = std::collections::VecDeque::new();
    let mut places: HashMap<String, Place> = HashMap::new();
    let mut last = String::new();
    // The turn being read: the message it began with, the last one, its usage, its end, and the answer counted last.
    let mut turn: Option<(String, String, Tokens, u64, (String, Tokens))> = None;
    let end = |t: Option<(String, String, Tokens, u64, _)>| t.filter(|t| !t.1.is_empty()).map(|t| (t.0, Row::End(t.1, t.2, t.3)));
    for line in std::io::BufRead::lines(std::io::BufReader::new(f)).map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["isSidechain"] == true {
            continue;
        }
        let text = |k: &str| v[k].as_str().map(str::to_string);
        let me = text("uuid").unwrap_or_default();
        let typed = if v["type"] == "user" && v["isMeta"] != true { said(&v) } else { None };
        let added = added(&v);
        let talk = v["type"] == "user" || v["type"] == "assistant";
        if !me.is_empty() {
            places.insert(me.clone(), Place { parent: text("parentUuid").or_else(|| text("logicalParentUuid")), said: typed.is_some() || added.is_some(), talk });
            if talk { last = me.clone() }
        }
        if v["isMeta"] == true {
            continue;
        }
        if let Some(t) = typed {
            rows.extend(end(turn.take()));
            rows.push_back((me.clone(), Row::User(t, Said { id: me.clone(), before: before(&places, &me), files: pictures(&v["message"]["content"]) })));
            turn = Some((me.clone(), String::new(), Tokens::default(), 0, Default::default()));
        }
        if let Some((id, t)) = added {
            rows.push_back((me.clone(), Row::Added(t, Said { id, before: before(&places, &me), files: pictures(&v["attachment"]["prompt"]) })));
        }
        for b in v["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "thinking") {
            let t = b["thinking"].as_str().unwrap_or("").trim();
            if !t.is_empty() { rows.push_back((me.clone(), Row::Event(Event::Think(format!("\n\n{t}"))))) }
        }
        if talk {
            rows.extend(engine::message(&v).into_iter().map(|e| (me.clone(), Row::Event(e))));
            if let Some(t) = &mut turn {
                if v["type"] == "assistant" || !t.1.is_empty() { t.1 = me.clone() }
                t.3 = v["timestamp"].as_str().and_then(seconds).unwrap_or(t.3);
                if v["type"] == "assistant" {
                    // One answer takes several lines, and each repeats what the whole answer used.
                    let (id, u) = (v["message"]["id"].as_str().unwrap_or(&me).to_string(), Tokens::read(&v["message"]["usage"]));
                    let old = if t.4.0 == id { t.4.1 } else { Tokens::default() };
                    t.2 = Tokens { fresh: t.2.fresh + u.fresh - old.fresh.min(t.2.fresh), cached: t.2.cached + u.cached - old.cached.min(t.2.cached), out: t.2.out + u.out - old.out.min(t.2.out) };
                    t.4 = (id, u);
                }
            }
        }
        while rows.len() > most {
            rows.pop_front();
        }
    }
    rows.extend(end(turn));
    let gone = taken_back(&places, &last);
    rows.into_iter().filter(|(id, _)| !gone(id)).map(|r| r.1).collect()
}

/// What the user sent while Claude was working, with the id it was sent under. Claude Code keeps it as an attachment;
/// what agents in the background report looks alike.
fn added(v: &Value) -> Option<(String, String)> {
    let a = &v["attachment"];
    if a["type"] != "queued_command" || a["commandMode"].as_str().is_some_and(|m| m != "prompt") {
        return None;
    }
    let id = a["source_uuid"].as_str().or(v["uuid"].as_str())?.to_string();
    Some((id, said(&serde_json::json!({"message": {"content": a["prompt"]}}))?))
}

fn pictures(content: &Value) -> usize {
    content.as_array().into_iter().flatten().filter(|b| b["type"] == "image" || b["type"] == "document").count()
}

/// The last line of the conversation before this one.
fn before(places: &HashMap<String, Place>, id: &str) -> Option<String> {
    let mut at = places.get(id)?.parent.as_ref();
    while let Some(p) = at.and_then(|b| places.get(b)).filter(|p| !p.talk) { at = p.parent.as_ref() }
    at.cloned()
}

/// Where a message that was sent while Claude worked ended up: within the turn, or as one of its own when it came too late.
pub fn find_added(dir: &Path, id: &str, message: &str) -> Option<Said> {
    read_rows(dir, id, usize::MAX).into_iter().rev().find_map(|r| match r { Row::User(_, s) | Row::Added(_, s) if s.id == message => Some(s), _ => None })
}

/// Taken back messages stay in the file, on a branch nothing goes on from. Tells which lines are on such a branch:
/// between the line and the living branch is a message of the user. (Results of tools used side by side also hang off it.)
fn taken_back<'a>(places: &'a HashMap<String, Place>, last: &'a str) -> impl Fn(&str) -> bool + 'a {
    let mut alive = std::collections::HashSet::new();
    let mut at = Some(last);
    while let Some(p) = at.and_then(|a| places.get(a).filter(|_| alive.insert(a))) { at = p.parent.as_deref() }
    // Where the living branch can't be followed to the first message, older lines are none of its side branches.
    move |id| {
        let (mut at, mut typed, mut steps) = (id, false, 0);
        loop {
            if alive.contains(at) { return typed }
            let Some(p) = places.get(at) else { return false };
            typed |= p.said;
            steps += 1;
            match &p.parent { Some(up) if steps <= places.len() => at = up, _ => return false }
        }
    }
}

/// The files that came with a message, as (media type, base64).
pub fn files_of(dir: &Path, id: &str, message: &str) -> Vec<(String, String)> {
    let Some(f) = history_dir(dir).and_then(|h| std::fs::File::open(h.join(format!("{id}.jsonl"))).ok()) else { return vec![] };
    std::io::BufRead::lines(std::io::BufReader::new(f)).map_while(Result::ok).filter(|l| l.contains(message))
        .filter_map(|l| serde_json::from_str::<Value>(&l).ok()).find(|v| v["uuid"] == message || v["attachment"]["source_uuid"] == message)
        .and_then(|v| Some(v["message"]["content"].as_array().or(v["attachment"]["prompt"].as_array())?.iter().filter(|b| b["source"]["type"] == "base64")
            .filter_map(|b| Some((b["source"]["media_type"].as_str()?.into(), b["source"]["data"].as_str()?.into()))).collect())).unwrap_or_default()
}

/// Seconds since 1970 of a time such as 2026-12-23T07:07:02.372Z.
pub fn seconds(t: &str) -> Option<u64> {
    let n = |a: usize, b: usize| t.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let y = if m <= 2 { y - 1 } else { y };
    let e = y.rem_euclid(400);
    let day = y.div_euclid(400) * 146_097 + e * 365 + e / 4 - e / 100 + (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1 - 719_468;
    u64::try_from(day * 86_400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?).ok()
}

/// The other way round.
pub fn stamp(at: u64) -> String {
    let (y, m, d) = crate::setup::date((at / 86_400) as i64);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", at / 3600 % 24, at / 60 % 60, at % 60)
}

pub fn files(dir: &Path) -> Vec<String> {
    if place::is_far(dir) {
        return place::far(dir).map_or(vec![], |f| f.files());
    }
    const SKIP: [&str; 9] = ["node_modules", "target", "dist", "build", "out", "venv", "__pycache__", "vendor", "bin"];
    let mut found = vec![];
    let mut todo = std::collections::VecDeque::from([dir.to_path_buf()]);
    while let Some(d) = todo.pop_front() {
        // Disks list files in no useful order; by name, the cut-off at 5000 is also predictable.
        let mut all: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().collect();
        all.sort_by_key(|e| e.file_name());
        for e in all {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                if !name.starts_with('.') && !SKIP.contains(&name.as_str()) {
                    todo.push_back(e.path());
                }
            } else if t.is_file() {
                if let Ok(p) = e.path().strip_prefix(dir) {
                    found.push(p.to_string_lossy().replace('\\', "/"));
                }
            }
            if found.len() >= 5000 {
                return found;
            }
        }
    }
    found
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: String,
    pub add: usize,
    pub del: usize,
    /// (kind, line number in the new file, text); kind is '+', '-', ' ' or '@'.
    pub lines: Vec<(char, usize, String)>,
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let mut c = Command::new("git");
    // Never run helpers that the opened project may have configured.
    c.current_dir(dir).args(["-c", "core.fsmonitor=false", "-c", "core.quotepath=false"]).args(args).stdin(Stdio::null());
    let o = engine::quiet(&mut c).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

pub fn branch(dir: &Path) -> Option<String> {
    git(dir, &["branch", "--show-current"]).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Uncommitted changes. None when the folder is not a git repository.
pub fn changes(dir: &Path) -> Option<Vec<Change>> {
    git(dir, &["rev-parse", "--git-dir"])?;
    const DIFF: [&str; 4] = ["diff", "--no-color", "--no-ext-diff", "--no-textconv"];
    let d = git(dir, &[&DIFF[..], &["HEAD"]].concat()).or_else(|| git(dir, &DIFF)).unwrap_or_default();
    let mut v = parse_diff(&d);
    for p in git(dir, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default().lines().take(100) {
        let full = dir.join(p);
        let small = std::fs::metadata(&full).is_ok_and(|m| m.len() < 200_000);
        let text = if small { std::fs::read_to_string(&full).unwrap_or_default() } else { String::new() };
        let lines: Vec<_> = text.lines().take(400).enumerate().map(|(i, l)| ('+', i + 1, l.to_string())).collect();
        v.push(Change { path: p.into(), add: text.lines().count(), del: 0, lines });
    }
    Some(v)
}

pub fn parse_diff(d: &str) -> Vec<Change> {
    let mut v: Vec<Change> = vec![];
    let mut at = 0;
    let mut body = false;
    for l in d.lines() {
        if let Some(r) = l.strip_prefix("diff --git ") {
            let path = r.rsplit_once(" b/").map_or(r, |x| x.1).to_string();
            v.push(Change { path, add: 0, del: 0, lines: vec![] });
            body = false;
            continue;
        }
        let Some(c) = v.last_mut() else { continue };
        if l.starts_with("@@") {
            body = true;
            at = l.split('+').nth(1).and_then(|x| x.split([',', ' ']).next()?.parse().ok()).unwrap_or(1);
            c.lines.push(('@', at, String::new()));
        } else if body {
            let kind = l.chars().next().unwrap_or(' ');
            match kind { '+' => c.add += 1, '-' => c.del += 1, ' ' => {} _ => continue }
            if c.lines.len() < 1500 {
                c.lines.push((kind, at, l[1.min(l.len())..].to_string()));
            }
            if kind != '-' {
                at += 1;
            }
        }
    }
    v
}

pub fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i <= c.len() { T[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    o
}

/// Deletes what Rusel keeps about the user, after the program itself is gone. The conversations about
/// code and Claude Code's own settings stay: they work without Rusel.
pub fn forget_everything() {
    for id in Saved::load().lines.iter().map(|l| l.id.as_str()).chain([""]) {
        key::clear(id);
    }
    if let Some(d) = history_dir(&talk_dir()) { let _ = std::fs::remove_dir_all(d); }
    if let Some(c) = claude_dir() {
        // Imported memory and the personas Rusel wrote; those made by the user have other names.
        let _ = std::fs::remove_dir_all(c.join("rules").join("rusel"));
        for e in std::fs::read_dir(c.join("output-styles")).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("rusel-") && n.ends_with(".md") { let _ = std::fs::remove_file(e.path()); }
        }
    }
    if let Some(d) = state_file().and_then(|p| p.parent().map(Path::to_path_buf)) {
        for n in ["update", "far", "skillspector"] { let _ = std::fs::remove_dir_all(d.join(n)); }
        let _ = std::fs::remove_file(d.join("state.json"));
        // Something the user put in there keeps its folder.
        let _ = std::fs::remove_dir(d.join("chats"));
        let _ = std::fs::remove_dir(d);
    }
    if let Some(d) = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)).map(|d| PathBuf::from(d).join("Rusel")) {
        for n in ["WebView", "skillspector"] { let _ = std::fs::remove_dir_all(d.join(n)); }
        let _ = std::fs::remove_dir(d);
    }
}

/// The user's own API key (`id` is empty) and those of lines, in Windows Credential Manager.
/// Elsewhere they last until the program closes.
pub mod key {
    #[cfg(windows)]
    use windows_sys::Win32::Security::Credentials::*;
    #[cfg(windows)]
    fn name(id: &str) -> Vec<u16> {
        format!("Rusel/{}\0", if id.is_empty() { "API Key" } else { id }).encode_utf16().collect()
    }

    /// Where v0.6, then called Rlaude, kept the API key. It had no lines.
    #[cfg(windows)]
    fn old() -> Vec<u16> {
        "Rlaude/API Key\0".encode_utf16().collect()
    }

    #[cfg(windows)]
    fn read(name: &[u16]) -> Option<String> {
        unsafe {
            let mut p: *mut CREDENTIALW = std::ptr::null_mut();
            if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 {
                return None;
            }
            let c = &*p;
            let k = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec();
            CredFree(p as _);
            String::from_utf8(k).ok().filter(|k| !k.is_empty())
        }
    }

    pub fn load(_id: &str) -> Option<String> {
        #[cfg(windows)]
        return read(&name(_id)).or_else(|| {
            let k = read(&old()).filter(|_| _id.is_empty())?;
            if save(_id, &k) {
                unsafe { CredDeleteW(old().as_ptr(), CRED_TYPE_GENERIC, 0) };
            }
            Some(k)
        });
        #[cfg(not(windows))]
        None
    }

    pub fn save(_id: &str, _key: &str) -> bool {
        #[cfg(windows)]
        unsafe {
            let (mut target, mut blob) = (name(_id), _key.as_bytes().to_vec());
            let mut c: CREDENTIALW = std::mem::zeroed();
            c.Type = CRED_TYPE_GENERIC;
            c.TargetName = target.as_mut_ptr();
            c.CredentialBlobSize = blob.len() as u32;
            c.CredentialBlob = blob.as_mut_ptr();
            c.Persist = CRED_PERSIST_LOCAL_MACHINE;
            return CredWriteW(&c, 0) != 0;
        }
        #[cfg(not(windows))]
        true
    }

    pub fn clear(_id: &str) {
        #[cfg(windows)]
        unsafe {
            CredDeleteW(name(_id).as_ptr(), CRED_TYPE_GENERIC, 0);
            if _id.is_empty() {
                CredDeleteW(old().as_ptr(), CRED_TYPE_GENERIC, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn files_go_under_a_message_and_come_back() {
        for text in ["", "看一下", "两段\n\n都在", "@src/a.rs 改一下"] {
            for files in [vec![], vec!["D:/资料/报告 1.docx"], vec!["C:/a.zip", "/home/x/夹 子"]] {
                let t = super::with_files(text, &files);
                assert_eq!(super::split_files(&t), (text, files), "{t}");
            }
        }
        // Typed by hand, or quoted: not ours.
        for t in ["看 @\"a b.txt\"", "a\n\n@\"b\" 这个", "x\n\n\"b\"", "@\"\""] { assert_eq!(super::split_files(t), (t, vec![])) }
        assert_eq!((super::brief("@\"D:/资料/报告.docx\"").as_str(), super::brief("改\n一下\n\n@\"C:/a\"").as_str()), ("报告.docx", "改 一下"));
    }

    /// A conversation that starts with a long text or a picture was missing from the list.
    #[test]
    fn a_long_first_message_still_names_it() {
        let p = std::env::temp_dir().join(format!("rusel-long-{}.jsonl", std::process::id()));
        let row = |kind: &str, content: serde_json::Value| serde_json::json!({"type": kind, "timestamp": "2026-12-24T09:00:00Z", "message": {"role": kind, "content": content}}).to_string();
        let long = format!("开头的几个字\n{}", "很长的一段 ".repeat(20_000));
        let picture = serde_json::json!([{"type": "image", "source": {"type": "base64", "data": "A".repeat(300_000)}}, {"type": "text", "text": "这张图是什么"}]);
        for (first, name) in [(long.into(), "开头的几个字 很长的一段"), (picture, "这张图是什么")] {
            // What was said later isn't the title.
            std::fs::write(&p, [row("user", first), row("assistant", serde_json::json!([{"type": "text", "text": "好".repeat(60_000)}])), row("user", "后来的话".into())].join("\n")).unwrap();
            let t = super::title(&p);
            assert!(t.as_deref().is_some_and(|t| t.starts_with(name)), "{t:?}");
        }
        std::fs::write(&p, "{\"type\":\"mode\"}\n".repeat(20_000)).unwrap();
        assert_eq!(super::title(&p), None);
        let _ = std::fs::remove_file(&p);
    }

    /// What v0.6 kept under the old name is still there under the new one.
    #[test]
    fn carries_over_the_old_level() {
        let old = |t: &str| { let mut s: Saved = serde_json::from_str(t).unwrap(); s.carry_over(); s };
        let s = old(r#"{"detail":2}"#);
        assert_eq!((s.thinking(), s.steps), (crate::thinking::ALL, true));
        assert_eq!((old(r#"{"detail":1}"#).thinking(), old("{}").thinking()), (crate::thinking::ALL, crate::thinking::KEY));
        assert!(!serde_json::to_string(&s).unwrap().contains("detail"));
        // What was chosen since then wins.
        assert_eq!(old(r#"{"detail":2,"think":0}"#).thinking(), crate::thinking::HIDDEN);
    }

    #[test]
    fn new_users_start_in_the_own_interface() {
        let chat = |t: &str| Saved::from_file(Some(t.as_bytes())).rust_chat;
        assert!(Saved::from_file(None).rust_chat);
        // Whoever had the page keeps it, also with a file from before there was a choice.
        assert!(!chat("{}") && !chat(r#"{"rust_chat":false}"#) && chat(r#"{"rust_chat":true}"#));
    }

    #[test]
    fn old_name_moves() {
        let d = std::env::temp_dir().join(format!("rusel-moved-{}", std::process::id()));
        let (old, new) = (d.join("Rlaude"), d.join("Rusel"));
        std::fs::create_dir_all(old.join("chats")).unwrap();
        std::fs::write(old.join("state.json"), "{}").unwrap();
        let (from, to) = (super::history_dir(&old.join("chats")).unwrap(), super::history_dir(&new.join("chats")).unwrap());
        std::fs::create_dir_all(from.join("memory")).unwrap();
        std::fs::write(from.join("a.jsonl"), "old").unwrap();
        std::fs::write(from.join("b.jsonl"), "old").unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("b.jsonl"), "new").unwrap();

        assert_eq!(super::moved(old.clone(), new.clone()), new);
        assert!(!old.exists() && new.join("state.json").is_file());
        super::move_history(&old.join("chats"), &new.join("chats"));
        assert_eq!(std::fs::read_to_string(to.join("a.jsonl")).unwrap(), "old");
        assert!(to.join("memory").is_dir());
        // Nothing is written over; what can't move stays.
        assert_eq!(std::fs::read_to_string(to.join("b.jsonl")).unwrap(), "new");
        assert!(from.join("b.jsonl").is_file());

        // An old folder that comes back is left alone, and without one there is nothing to do.
        std::fs::create_dir_all(&old).unwrap();
        assert_eq!(super::moved(old.clone(), new.clone()), new);
        assert!(old.is_dir());
        assert_eq!(super::moved(d.join("no"), d.join("none")), d.join("none"));
        for p in [d, from, to] {
            let _ = std::fs::remove_dir_all(p);
        }
    }

    #[cfg(windows)]
    #[test]
    fn old_key_moves() {
        use windows_sys::Win32::Security::Credentials::*;
        let old: Vec<u16> = "Rlaude/API Key\0".encode_utf16().collect();
        unsafe {
            let (mut target, mut blob) = (old.clone(), b"test-key".to_vec());
            let mut c: CREDENTIALW = std::mem::zeroed();
            (c.Type, c.TargetName, c.CredentialBlobSize, c.CredentialBlob, c.Persist) = (CRED_TYPE_GENERIC, target.as_mut_ptr(), 8, blob.as_mut_ptr(), CRED_PERSIST_LOCAL_MACHINE);
            assert!(CredWriteW(&c, 0) != 0);
        }
        assert_eq!(super::key::load("line-1"), None);
        assert_eq!(super::key::load("").as_deref(), Some("test-key"));
        let mut p = std::ptr::null_mut();
        assert_eq!(unsafe { CredReadW(old.as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) }, 0, "the old entry is still there");
        assert_eq!(super::key::load("").as_deref(), Some("test-key"));
        super::key::clear("");
        assert_eq!(super::key::load(""), None);
    }

    use super::*;

    #[test]
    fn encodes_base64() {
        assert_eq!(["", "f", "fo", "foo", "foob"].map(|t| base64(t.as_bytes())), ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
    }

    #[test]
    fn reads_a_diff() {
        let v = parse_diff("diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -1,2 +5,2 @@ fn\n a\n--- b\n+++ c\n");
        assert_eq!((v[0].path.as_str(), v[0].add, v[0].del), ("x", 1, 1));
        assert_eq!(v[0].lines, [('@', 5, "".into()), (' ', 5, "a".into()), ('-', 6, "-- b".into()), ('+', 6, "++ c".into())]);
    }
}
