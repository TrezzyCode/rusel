//! What Claude Code wrote down on this computer: how much each model read and wrote, how many conversations
//! there are, and getting them out as text files or deleting them.
use crate::engine::Event;
use crate::i18n::tr;
use crate::store::{self, seconds, Row};
use crate::tf;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The last day, week and month, in seconds.
pub const SPANS: [u64; 3] = [86_400, 7 * 86_400, 30 * 86_400];

#[derive(Default, Debug)]
pub struct Ledger {
    /// The busiest first.
    pub models: Vec<Model>,
    /// Plain chats, then conversations in projects.
    pub count: (usize, usize),
    pub bytes: u64,
}

#[derive(Clone, Default, Debug)]
pub struct Model {
    pub name: String,
    /// For each span what it read and wrote, in tokens.
    pub sum: [(u64, u64); 3],
    /// The conversations that called it, the latest first.
    pub talks: Vec<Talk>,
}

/// What one conversation asked of one model.
#[derive(Clone, Default, Debug)]
pub struct Talk {
    pub id: String,
    /// The folder it ran in.
    pub dir: PathBuf,
    pub title: String,
    pub at: u64,
    /// Tokens read and written, and how many calls, for each span.
    pub sum: [(u64, u64, usize); 3],
    /// The latest calls, newest first.
    pub calls: Vec<Call>,
}

/// One request, with the counts the service gave: what a provider's own list of calls can be held against.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Call {
    pub at: u64,
    /// Read anew, from the cache and into the cache.
    pub get: [u64; 3],
    pub put: u64,
    /// The provider it went to, "" for the official one, None when it wasn't sent from Rusel.
    pub line: Option<String>,
    /// The model that was asked for, when another one answered.
    pub asked: Option<String>,
}

impl Call {
    fn read(&self) -> u64 {
        self.get.iter().sum()
    }
}

/// How many calls and conversations are kept for the page.
const CALLS: usize = 30;
const TALKS: usize = 50;

/// Conversations and those of their helpers, which lie in folders below.
fn files(dir: &Path, deep: u8, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (p, Ok(t)) = (e.path(), e.file_type()) else { continue };
        if t.is_dir() && deep > 0 {
            files(&p, deep - 1, out);
        } else if t.is_file() && p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
}

/// An answer as it was written down.
#[derive(Default)]
struct Note {
    model: String,
    session: String,
    /// By a helper of the conversation.
    helper: bool,
    call: Call,
}

/// Answers by name, and where the conversations ran.
#[derive(Default)]
struct Seen {
    notes: HashMap<String, Note>,
    dirs: HashMap<String, PathBuf>,
}

/// One line of a record. An answer is written down once for each of its blocks, with the counts growing.
fn tally(line: &str, seen: &mut Seen) {
    if !line.contains("\"usage\"") {
        return;
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else { return };
    let (m, u) = (&v["message"], &v["message"]["usage"]);
    let (Some(id), Some(model), Some(at)) = (m["id"].as_str(), m["model"].as_str(), v["timestamp"].as_str().and_then(seconds)) else { return };
    // Claude Code's own remarks carry a name in brackets.
    if v["type"] != "assistant" || model.starts_with('<') {
        return;
    }
    let n = |k: &str| u[k].as_u64().unwrap_or(0);
    let session = v["sessionId"].as_str().unwrap_or("");
    if let Some(d) = v["cwd"].as_str().filter(|_| !seen.dirs.contains_key(session)) { seen.dirs.insert(session.into(), d.into()); }
    // Some services call every answer the same, so the session is part of the name.
    let e = seen.notes.entry(format!("{session}{id}{}", v["requestId"].as_str().unwrap_or(""))).or_insert_with(|| Note { model: model.into(), session: session.into(), helper: v["isSidechain"] == true, call: Call { at, ..Default::default() } });
    for (x, k) in e.call.get.iter_mut().zip(["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"]) { *x = (*x).max(n(k)) }
    e.call.put = e.call.put.max(n("output_tokens"));
}

// ---- who was asked ----

/// Claude Code notes which model answered, but not which provider it went to or what was asked for. Rusel adds that
/// here, a line for each message: when, conversation, provider and model.
fn asked_file() -> Option<PathBuf> {
    store::state_file().map(|f| f.with_file_name("asked.txt"))
}

pub fn asked(session: &str, line: &str, model: &str) {
    use std::io::Write;
    let Some(p) = asked_file() else { return };
    let flat = |t: &str| t.replace(['\t', '\n', '\r'], " ");
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = f.write_all(format!("{at}\t{session}\t{}\t{}\n", flat(line), flat(model)).as_bytes());
    }
}

/// By conversation: when, the provider and the model.
type Asked = HashMap<String, Vec<(u64, String, String)>>;

/// Lines older than the longest span are let go once the file has grown.
fn all_asked(now: u64) -> Asked {
    let mut all = Asked::new();
    let Some(p) = asked_file() else { return all };
    let t = std::fs::read_to_string(&p).unwrap_or_default();
    let young: Vec<_> = t.lines().filter(|l| l.split('\t').next().and_then(|n| n.parse::<u64>().ok()).is_some_and(|n| n + SPANS[2] >= now)).collect();
    for l in &young {
        let mut w = l.split('\t');
        if let (Some(Ok(at)), Some(id), Some(line), Some(model)) = (w.next().map(str::parse), w.next(), w.next(), w.next()) {
            all.entry(id.into()).or_default().push((at, line.into(), model.into()));
        }
    }
    if t.len() > 1 << 20 && young.len() < t.lines().count() {
        let _ = std::fs::write(p, young.join("\n") + "\n");
    }
    all
}

/// Whether two names can mean the same model: "claude-opus-5-6" is also "anthropic/claude-opus-5.6" and "claude-opus-5-6-20260401".
pub fn same_model(a: &str, b: &str) -> bool {
    let bare = |t: &str| t.rsplit('/').next().unwrap_or(t).split(['[', ':']).next().unwrap_or("").to_lowercase().replace(['.', '_', ' '], "-");
    let (a, b) = (bare(a), bare(b));
    a.is_empty() || b.is_empty() || a.contains(&b) || b.contains(&a)
}

fn add_up(seen: Seen, asked: &Asked, now: u64) -> Vec<Model> {
    let mut models: BTreeMap<String, (Model, HashMap<String, Talk>)> = BTreeMap::new();
    for mut n in seen.notes.into_values().filter(|n| n.call.read() + n.call.put > 0) {
        // The message it belongs to is the last one sent before the answer. Clocks may differ by a little.
        if let Some((_, line, model)) = asked.get(&n.session).and_then(|v| v.iter().rev().find(|a| a.0 <= n.call.at + 2)) {
            // A helper may have a model of its own.
            if !model.is_empty() && !n.helper && !same_model(model, &n.model) { n.call.asked = Some(model.clone()) }
            n.call.line = Some(line.clone());
        }
        let (m, talks) = models.entry(n.model.clone()).or_default();
        let t = talks.entry(n.session.clone()).or_insert_with(|| Talk { dir: seen.dirs.get(&n.session).cloned().unwrap_or_default(), id: n.session, ..Default::default() });
        for (i, _) in SPANS.iter().enumerate().filter(|s| n.call.at + *s.1 >= now) {
            let (get, put) = (n.call.read(), n.call.put);
            m.sum[i] = (m.sum[i].0 + get, m.sum[i].1 + put);
            t.sum[i] = (t.sum[i].0 + get, t.sum[i].1 + put, t.sum[i].2 + 1);
        }
        t.at = t.at.max(n.call.at);
        t.calls.push(n.call);
    }
    let mut all: Vec<_> = models.into_iter().map(|(name, (m, talks))| {
        let mut talks: Vec<_> = talks.into_values().filter(|t| t.sum[2].2 > 0).collect();
        talks.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
        talks.truncate(TALKS);
        for t in &mut talks {
            t.calls.sort_by_key(|c| std::cmp::Reverse(c.at));
            t.calls.truncate(CALLS);
            t.calls.shrink_to_fit();
        }
        Model { name, talks, ..m }
    }).filter(|m| m.sum[2] != (0, 0)).collect();
    all.sort_by_key(|m| std::cmp::Reverse(m.sum[2].0 + m.sum[2].1));
    all
}

pub fn read() -> Ledger {
    let mut l = Ledger::default();
    let Some(root) = store::claude_dir().map(|d| d.join("projects")) else { return l };
    let mut all = vec![];
    files(&root, 4, &mut all);
    let talk = store::history_dir(&store::talk_dir());
    let now = SystemTime::now();
    let today = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut seen = Seen::default();
    let mut lies: HashMap<String, PathBuf> = HashMap::new();
    for p in all {
        let Ok(m) = p.metadata() else { continue };
        l.bytes += m.len();
        if p.parent().and_then(|d| d.parent()) == Some(root.as_path()) {
            if p.parent() == talk.as_deref() { l.count.0 += 1 } else { l.count.1 += 1 }
            if let Some(id) = p.file_stem().and_then(|s| s.to_str()) { lies.insert(id.into(), p.clone()); }
        }
        if m.modified().is_ok_and(|t| now.duration_since(t).is_ok_and(|d| d > Duration::from_secs(SPANS[2]))) {
            continue;
        }
        let Ok(f) = std::fs::File::open(&p) else { continue };
        BufReader::new(f).lines().map_while(Result::ok).for_each(|l| tally(&l, &mut seen));
    }
    l.models = add_up(seen, &all_asked(today), today);
    let mut titles: HashMap<String, String> = HashMap::new();
    for t in l.models.iter_mut().flat_map(|m| &mut m.talks) {
        t.title = titles.entry(t.id.clone()).or_insert_with(|| lies.get(&t.id).and_then(|p| store::title(p)).unwrap_or_default()).clone();
    }
    l
}

/// What one conversation has used, with its helpers: read, written and calls.
pub fn spent(dir: &Path, id: &str) -> (u64, u64, usize) {
    let mut all = vec![];
    if let Some(h) = store::history_dir(dir) {
        all.push(h.join(format!("{id}.jsonl")));
        files(&h.join(id), 3, &mut all);
    }
    let mut seen = Seen::default();
    for f in all.iter().filter_map(|p| std::fs::File::open(p).ok()) {
        BufReader::new(f).lines().map_while(Result::ok).for_each(|l| tally(&l, &mut seen));
    }
    let real = seen.notes.values().map(|n| (n.call.get.iter().sum::<u64>(), n.call.put)).filter(|c| *c != (0, 0));
    real.fold((0, 0, 0), |a, c| (a.0 + c.0, a.1 + c.1, a.2 + 1))
}

/// A file name out of a title, the same on every system.
pub fn file_name(title: &str, id: &str) -> String {
    let t: String = title.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { ' ' } else { c }).take(50).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let id: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
    format!("{} {id}.md", t.trim_matches(['.', ' '])).trim_start().into()
}

/// One conversation as Markdown: what was said, and the steps by name.
fn text(title: &str, rows: Vec<Row>) -> String {
    let mut t = format!("# {title}\n");
    let mut mine = None;
    let mut turn = |t: &mut String, me: bool| if mine != Some(me) {
        *t += &format!("\n## {}\n\n", if me { tr("我") } else { tr("回答") });
        mine = Some(me);
    };
    for r in rows {
        match r {
            Row::User(s, _) | Row::Added(s, _) => { turn(&mut t, true); t += &format!("{s}\n\n"); }
            Row::Event(Event::TextDone(s)) => { turn(&mut t, false); t += &format!("{s}\n\n"); }
            Row::Event(Event::Tool { name, detail, .. }) => { turn(&mut t, false); t += &format!("- {name} `{}`\n\n", detail.replace(['`', '\n'], " ")); }
            _ => {}
        }
    }
    t
}

/// Every conversation of these folders as a file in `to`. Returns how many were written.
pub fn export(dirs: &[PathBuf], titles: &BTreeMap<String, String>, to: &Path) -> Result<usize, String> {
    let mut n = 0;
    for d in dirs {
        let all = store::sessions(d);
        if all.is_empty() {
            continue;
        }
        let name = if *d == store::talk_dir() { tr("聊天").to_string() } else { crate::place::title(d) };
        let into = to.join(name);
        std::fs::create_dir_all(&into).map_err(|e| tf!("没有导出：{}", e))?;
        for p in all {
            let title = titles.get(&p.id).unwrap_or(&p.title);
            std::fs::write(into.join(file_name(title, &p.id)), text(title, store::read_rows(d, &p.id, usize::MAX))).map_err(|e| tf!("没有导出：{}", e))?;
            n += 1;
        }
    }
    Ok(n)
}

/// One conversation as a file.
pub fn export_one(dir: &Path, id: &str, title: &str, to: &Path) -> std::io::Result<()> {
    std::fs::write(to, text(title, store::read_rows(dir, id, usize::MAX)))
}

/// Deletes one conversation, with what its helpers did.
pub fn delete_one(dir: &Path, id: &str) -> std::io::Result<()> {
    let Some(d) = store::history_dir(dir) else { return Ok(()) };
    if let Some(f) = crate::place::far(dir) {
        let id = id.to_string();
        std::thread::spawn(move || f.forget(&id));
    }
    let _ = std::fs::remove_dir_all(d.join(id));
    match std::fs::remove_file(d.join(format!("{id}.jsonl"))) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Deletes the plain chats; conversations in projects stay. Returns how many could not be deleted.
pub fn delete_chats() -> usize {
    let Some(d) = store::history_dir(&store::talk_dir()) else { return 0 };
    let mut left = 0;
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let (p, Ok(t)) = (e.path(), e.file_type()) else { continue };
        // Beside a chat lies a folder of its name with what its helpers did. What Claude remembers has another name.
        let helpers = t.is_dir() && p.with_extension("jsonl").file_stem().is_some_and(|s| s.len() == 36);
        if helpers {
            let _ = std::fs::remove_dir_all(&p);
        } else if t.is_file() && p.extension().is_some_and(|x| x == "jsonl") && std::fs::remove_file(&p).is_err() {
            left += 1;
        }
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_belong_to_a_conversation() {
        let row = |s: &str, id: &str, model: &str, out: u32| format!(r#"{{"type":"assistant","sessionId":"{s}","cwd":"/p/{s}","timestamp":"2026-12-22T15:21:47Z","message":{{"id":"{id}","model":"{model}","usage":{{"input_tokens":5,"cache_read_input_tokens":100,"output_tokens":{out}}}}}}}"#);
        let at = 1_797_952_907;
        let mut seen = Seen::default();
        for l in [row("a", "1", "m", 3), row("a", "1", "m", 9), row("a", "2", "m", 1), row("b", "1", "m", 1), row("b", "2", "other", 1), row("a", "3", "<synthetic>", 7), "{\"usage\"".into()] { tally(&l, &mut seen) }
        let asked: Asked = [("b".to_string(), vec![(at - 90_000, "Old".into(), "x".into()), (at - 3, "Relay".into(), "m".into()), (at + 60, "Late".into(), "x".into())])].into();
        let all = add_up(seen, &asked, at + 90_000);
        assert_eq!(all.iter().map(|m| (m.name.as_str(), m.sum, m.talks.len())).collect::<Vec<_>>(), [("m", [(0, 0), (315, 11), (315, 11)], 2), ("other", [(0, 0), (105, 1), (105, 1)], 1)]);
        let (a, b) = (&all[0].talks[0], &all[0].talks[1]);
        assert_eq!((a.id.as_str(), a.dir.to_str(), a.sum[1], a.calls.len(), &a.calls[0].line), ("a", Some("/p/a"), (210, 10, 2), 2, &None));
        assert_eq!((b.id.as_str(), b.calls[0].line.as_deref(), &b.calls[0].asked, b.calls[0].get, b.calls[0].put), ("b", Some("Relay"), &None, [5, 100, 0], 1));
        assert_eq!(all[1].talks[0].calls[0].asked.as_deref(), Some("m"));
        assert!(same_model("anthropic/claude-opus-5.6", "claude-opus-5-6-20260401") && same_model("claude-opus-5-6[1m]", "claude-opus-5-6") && same_model("", "x"));
        assert!(!same_model("claude-opus-5-6", "claude-sonnet-5-6") && !same_model("deepseek-v4-pro", "deepseek-v4-flash"));
    }

    /// Run by bench/stress.py with a month of heavy use in $HOME.
    #[test]
    fn reads_a_heavy_month() {
        if std::env::var_os("RUSEL_MONTH").is_none() { return }
        let t = std::time::Instant::now();
        let l = read();
        let calls: usize = l.models.iter().flat_map(|m| &m.talks).map(|t| t.sum[2].2).sum();
        println!("month {} ms, {} MB, {} conversations, {calls} calls, {} models", t.elapsed().as_millis(), l.bytes >> 20, l.count.1, l.models.len());
    }

    #[test]
    fn dates_and_names() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2024-02-29T12:00:00.5Z"), Some(1_709_208_000));
        assert_eq!(seconds("2026-12-22T15:21:47.123Z"), Some(1_797_952_907));
        assert_eq!(seconds("bad"), None);
        assert_eq!(file_name("a/b: c?\n..", "1111-2222-3333"), "a b c 11112222.md");
        assert_eq!(file_name("", "1111"), "1111.md");
        let t = text("T", vec![Row::User("q".into(), Default::default()), Row::Event(Event::Think("secret".into())), Row::Event(Event::TextDone("a".into()))]);
        assert!(t.starts_with("# T\n") && t.contains("\nq\n") && t.contains("\na\n") && !t.contains("secret"));
    }
}
