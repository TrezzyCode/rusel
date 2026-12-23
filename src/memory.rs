//! What Claude should know about the user, brought in from elsewhere: claude.ai's export, another
//! AI's answer, or the instruction files other coding tools keep on this computer.
//!
//! Everything lands as Markdown in a `rules/rusel` folder that Claude Code reads by itself: the
//! user's own for every conversation, or a project's for that folder only. Removing a file undoes it.
use crate::tf;
use crate::i18n::tr;
use crate::store::{claude_dir, talk_dir};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Files and archive entries larger than this are not memory.
const BIG: u64 = 32 << 20;

/// For the user to give another AI; the answer is pasted back.
pub const PROMPT: &str = "请把你记住的、和我有关的内容全部列出来，我要带到另一个助手里用。包括：我给你的个人指令和人格设定、我要求的回答风格、我的个人情况、正在做的项目、常用的工具和偏好。逐条写，尽量保留我的原话，不要总结，也不要省略。把全部内容放进一个代码块，方便我复制；最后说明有没有遗漏。";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Personal,
    Memory,
    Project,
}

#[derive(Clone, Debug)]
pub struct Memo {
    pub kind: Kind,
    pub name: String,
    pub from: String,
    pub text: String,
    pub on: bool,
    /// Index into `places`.
    pub to: usize,
}

impl Memo {
    fn new(kind: Kind, name: impl Into<String>, from: &str, text: String) -> Self {
        Self { kind, name: name.into(), from: from.into(), text: text.trim().into(), on: kind != Kind::Project, to: 0 }
    }
}

/// Where a memo can apply: everywhere, plain chats, or one project folder.
pub fn places(folders: &[PathBuf]) -> Vec<(String, Option<PathBuf>)> {
    let name = |d: &PathBuf| crate::place::title(d);
    [(tr("所有对话").to_string(), None), (tr("只在聊天里").to_string(), Some(talk_dir()))].into_iter().chain(folders.iter().filter(|d| !crate::place::is_far(d)).map(|d| (tf!("只在 {}", name(d)), Some(d.clone())))).collect()
}

/// Instructions other tools keep on this computer. Only these known files are looked at.
pub fn here() -> Vec<Memo> {
    let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from) else { return vec![] };
    [("Codex", ".codex/AGENTS.md"), ("Gemini CLI", ".gemini/GEMINI.md"), ("opencode", ".config/opencode/AGENTS.md"), ("Windsurf", ".codeium/windsurf/memories/global_rules.md")].into_iter().filter_map(|(tool, file)| {
        let p = home.join(file);
        if std::fs::metadata(&p).ok()?.len() > 1 << 20 {
            return None;
        }
        let t = std::fs::read_to_string(&p).ok()?;
        (!t.trim().is_empty()).then(|| Memo::new(Kind::Personal, tf!("{} 的全局指令", tool), file, t))
    }).collect()
}

pub fn pasted(text: &str) -> Option<Memo> {
    let t = text.trim();
    // The whole answer is often one code block.
    let t = match t.strip_prefix("```").and_then(|r| r.split_once('\n')).and_then(|(_, r)| r.trim_end().strip_suffix("```")) {
        Some(inside) if !inside.contains("```") => inside,
        _ => t,
    };
    (!t.trim().is_empty()).then(|| Memo::new(Kind::Personal, tr("粘贴的个人指令和记忆"), tr("粘贴"), t.into()))
}

/// Where claude.ai's memory export starts. The page inside the settings has no documented address.
pub const EXPORT_PAGE: &str = "https://claude.ai/settings";

/// Reads claude.ai's data export or memory export (ZIP), or one Markdown, text or JSON file.
pub fn read(path: &Path) -> Result<Vec<Memo>, String> {
    let file = std::fs::File::open(path).map_err(|e| tf!("打不开这个文件：{}", e))?;
    let ends = |e: &str| path.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
    let mut found = Found::default();
    if ends("zip") {
        let mut z = zip::ZipArchive::new(file).map_err(|e| tf!("这个压缩包打不开：{}", e))?;
        for i in 0..z.len() {
            let Ok(e) = z.by_index(i) else { continue };
            let Some(name) = e.enclosed_name().map(|n| n.to_string_lossy().replace('\\', "/")) else { continue };
            let low = name.to_lowercase();
            found.chats |= low.ends_with("conversations.json");
            if !e.is_file() || e.size() > BIG || !(low.ends_with(".json") || low.ends_with(".md")) || low.ends_with("conversations.json") || low.contains("artifacts/") {
                continue;
            }
            let mut t = String::new();
            if e.take(BIG).read_to_string(&mut t).is_ok() {
                found.add(&name, t);
            }
        }
    } else {
        if file.metadata().map_or(0, |m| m.len()) > BIG {
            return Err(tr("这个文件太大，不像记忆或指令。聊天记录请用“导入聊天记录”。").into());
        }
        let t = std::fs::read_to_string(path).map_err(|_| tr("读不了这个文件，它要是 UTF-8 文字。").to_string())?;
        found.add(&path.file_name().unwrap_or_default().to_string_lossy(), t);
    }
    let why = found.nothing();
    let v = found.memos();
    if v.is_empty() { Err(why) } else { Ok(v) }
}

#[derive(Default)]
struct Found {
    /// Project id → (name, instructions, documents left out).
    projects: BTreeMap<String, (String, String, usize)>,
    of_project: BTreeMap<String, String>,
    general: Vec<String>,
    files: Vec<(String, String)>,
    /// The archive has conversations, so it is the export of the account's data.
    chats: bool,
    /// Files that by their name hold memory.
    named: Vec<String>,
    /// It is only the list of an export's parts.
    list: bool,
}

impl Found {
    fn add(&mut self, name: &str, text: String) {
        let low = name.to_lowercase();
        if !low.ends_with(".json") {
            return self.files.push((name.into(), text));
        }
        self.chats |= low.ends_with("conversations.json");
        // An export of an account without memory can still have the file, with nothing in it.
        if low.contains("memor") && text.chars().any(|c| !c.is_whitespace() && !"[]{}".contains(c)) {
            self.named.push(name.into());
        }
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            match v {
                Value::Array(a) => a.iter().for_each(|v| self.object(v)),
                v => self.object(&v),
            }
        }
    }

    /// The export format is not documented and has changed before, so pieces are known by their fields.
    fn object(&mut self, v: &Value) {
        let text = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        self.list |= v["data_files"].is_array();
        if v["prompt_template"].is_string() {
            let about = [text("description"), text("prompt_template")].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
            self.projects.insert(text("uuid"), (text("name"), about, v["docs"].as_array().map_or(0, Vec::len)));
        }
        if !text("conversations_memory").is_empty() {
            self.general.push(text("conversations_memory"));
        }
        for (id, t) in v["project_memories"].as_object().into_iter().flatten() {
            if let Some(t) = t.as_str().filter(|t| !t.trim().is_empty()) {
                self.of_project.insert(id.clone(), t.trim().into());
            }
        }
        for f in v["memory_files"].as_array().into_iter().flatten() {
            if let (Some(p), Some(t)) = (f["path"].as_str(), f["content"].as_str()) {
                self.files.push((p.into(), t.into()));
            }
        }
    }

    /// What to tell the user when there turns out to be nothing to bring in.
    fn nothing(&self) -> String {
        if self.list {
            tr("这是 claude.ai 的下载清单，里面只有链接。记忆在清单里的 memories-000.zip，项目说明在 projects-000.zip，下载以后再选。只要记忆的话，用 Export memory 导出更快。").into()
        } else if let Some(n) = self.named.first() {
            tf!("压缩包里有记忆文件 {}，但它是空的，或者格式有变化。", n)
        } else if self.chats {
            tr("这是账号数据的导出，里面有聊天记录，没有记忆。聊天记录请用左边的“导入聊天记录…”。").into()
        } else {
            tr("这个文件里没有找到记忆、个人指令或项目说明。导出有时会分成几个压缩包，可以换另一个试试。").into()
        }
    }

    fn memos(mut self) -> Vec<Memo> {
        const FROM: &str = "claude.ai";
        let mut v = vec![];
        let mut projects = vec![];
        for (id, (name, about, docs)) in std::mem::take(&mut self.projects) {
            let mut t = about;
            if let Some(m) = self.of_project.remove(&id) {
                t += &tf!("\n\n## 记忆\n\n{}", m);
            }
            if !t.trim().is_empty() {
                let from = if docs > 0 { tf!("{} 的项目，缺 {} 份文件", FROM, docs) } else { tf!("{} 的项目", FROM) };
                projects.push(Memo::new(Kind::Project, if name.is_empty() { tr("没有名字的项目").into() } else { name }, &from, t));
            }
        }
        projects.extend(self.of_project.into_values().map(|t| Memo::new(Kind::Project, tr("没有名字的项目"), FROM, t)));
        let one = self.files.len() == 1;
        for (path, t) in self.files {
            let stem = path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".md").trim_end_matches(".txt").to_string();
            if t.trim().is_empty() {
                continue;
            }
            if one {
                v.push(Memo::new(Kind::Personal, stem, &path, t));
            } else if path.trim_start_matches('/').split('/').any(|p| p == "projects") {
                projects.push(Memo::new(Kind::Project, stem, FROM, t));
            } else {
                self.general.push(format!("## {stem}\n\n{}", t.trim()));
            }
        }
        if !self.general.is_empty() {
            v.insert(0, Memo::new(Kind::Memory, tr("claude.ai 的记忆"), FROM, self.general.join("\n\n")));
        }
        projects.sort_by_key(|p| p.name.to_lowercase());
        v.extend(projects);
        v
    }
}

fn rules(place: Option<&Path>) -> Option<PathBuf> {
    Some(match place { Some(d) => d.join(".claude"), None => claude_dir()? }.join("rules").join("rusel"))
}

/// Writes one memo where Claude Code reads it; the same name replaces the earlier import.
pub fn save(m: &Memo, place: Option<&Path>) -> std::io::Result<PathBuf> {
    let d = rules(place).ok_or_else(|| std::io::Error::other(tr("找不到用户文件夹")))?;
    std::fs::create_dir_all(&d)?;
    if place.is_some() {
        let _ = std::fs::write(d.join(".gitignore"), "*\n"); // personal, so it stays out of the project's git
    }
    let stem: String = m.name.chars().map(|c| if c.is_alphanumeric() || "-_".contains(c) { c } else { '-' }).collect::<String>().trim_matches('-').chars().take(60).collect();
    let p = d.join(format!("{}.md", if stem.is_empty() { "memory" } else { &stem }));
    let note = match m.kind {
        Kind::Personal => tr("这是用户的个人指令和情况，请照做。"),
        Kind::Memory => tr("这是以前的助手记下的、关于用户的内容，供参考。和用户现在说的不一致时，以现在说的为准。"),
        Kind::Project => tr("这是用户的一个项目的说明和记忆，谈到这个项目时使用。"),
    };
    std::fs::write(&p, format!("# {}\n\n{note}\n\n{}\n", m.name, plain(&m.text)))?;
    Ok(p)
}

/// Claude Code replaces a bare `@path` with that file's content. Imported text must not do that.
fn plain(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut before = ' ';
    let mut rest = t;
    while let Some(c) = rest.chars().next() {
        if c == '@' && (before.is_whitespace() || "([{（，。：:\"'“".contains(before)) {
            let end = rest.find(|c: char| c.is_whitespace() || c == '`').unwrap_or(rest.len());
            if end > 1 {
                out.push('`');
                out += &rest[..end];
                out.push('`');
                before = '`';
                rest = &rest[end..];
                continue;
            }
        }
        out.push(c);
        before = c;
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// A memory file already in use.
#[derive(Clone)]
pub struct Kept {
    pub path: PathBuf,
    pub name: String,
    pub place: String,
    pub size: u64,
    /// Written by Claude Code itself, not imported.
    pub own: bool,
}

pub fn kept(folders: &[PathBuf]) -> Vec<Kept> {
    let mut v = vec![];
    let mut add = |d: PathBuf, place: &str, own: bool| {
        let mut all: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "md")).collect();
        all.sort_by_key(|e| e.file_name());
        for e in all {
            let stem = e.path().file_stem().unwrap_or_default().to_string_lossy().into_owned();
            // Imports start with their real name; the file name leaves out some characters.
            let head = || std::fs::read_to_string(e.path()).ok()?.lines().next()?.strip_prefix("# ").map(|t| t.trim().to_string());
            let name = if own && stem == "MEMORY" { tr("Claude 的项目记忆").into() } else if own { stem } else { head().unwrap_or(stem) };
            v.push(Kept { name, place: place.into(), size: e.metadata().map_or(0, |m| m.len()), path: e.path(), own });
        }
    };
    for (name, d) in places(folders) {
        if let Some(r) = rules(d.as_deref()) {
            add(r, &name, false);
        }
        if let Some(h) = d.as_deref().and_then(crate::store::history_dir) {
            add(h.join("memory"), &name, true);
        }
    }
    v
}

/// The user's own instructions for every conversation: Claude Code's CLAUDE.md.
pub fn personal_file() -> Option<PathBuf> {
    Some(claude_dir()?.join("CLAUDE.md"))
}

pub fn personal() -> String {
    personal_file().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
}

/// Keeps the previous text next to it, because other tools and the user may have written it.
pub fn save_personal(t: &str) -> std::io::Result<()> {
    let p = personal_file().ok_or_else(|| std::io::Error::other(tr("找不到用户文件夹")))?;
    std::fs::create_dir_all(p.parent().unwrap())?;
    if p.exists() {
        std::fs::copy(&p, p.with_extension("md.rusel-bak"))?;
    }
    std::fs::write(p, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_export_formats() {
        let mut f = Found::default();
        f.add("projects/a.json", r#"{"uuid":"p1","name":"网站","description":"","prompt_template":"用 Rust","docs":[{"filename":"x"}]}"#.into());
        f.add("memories.json", r#"[{"conversations_memory":"喜欢简短","project_memories":{"p1":"月底上线"},"account_uuid":"u"}]"#.into());
        f.add("memories/u.json", r#"{"memory_files":[{"path":"/topics/food.md","content":"不吃辣","updated_at":""},{"path":"/projects/app.md","content":"手机应用","updated_at":""}]}"#.into());
        f.add("users.json", r#"[{"uuid":"u","full_name":"x"}]"#.into());
        let v = f.memos();
        assert_eq!(v.iter().map(|m| (m.kind, m.name.as_str(), m.on)).collect::<Vec<_>>(), [(Kind::Memory, "claude.ai 的记忆", true), (Kind::Project, "app", false), (Kind::Project, "网站", false)]);
        assert!(v[0].text.contains("喜欢简短") && v[0].text.contains("不吃辣"));
        assert!(v[2].text.contains("用 Rust") && v[2].text.contains("月底上线") && v[2].from.contains("1 份"));
    }

    #[test]
    fn says_what_a_file_without_memory_is() {
        let dir = std::env::temp_dir().join(format!("rusel-memory-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip = |name: &str, files: &[(&str, &str)]| {
            let p = dir.join(name);
            let mut w = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
            for (n, t) in files {
                w.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
                std::io::Write::write_all(&mut w, t.as_bytes()).unwrap();
            }
            w.finish().unwrap();
            p
        };
        let why = |files: &[(&str, &str)]| read(&zip("a.zip", files)).unwrap_err();
        assert!(why(&[("conversations.json", "[]"), ("users.json", "[]")]).contains("没有记忆"));
        assert!(why(&[("manifest-memories.json", r#"{"data_files":[{"category":"memories"}]}"#)]).contains("下载清单"));
        assert!(why(&[("conversations.json", "[]"), ("memories.json", "[{}]")]).contains("没有记忆"));
        assert!(why(&[("conversations.json", "[]"), ("memories.json", r#"[{"new_field":"x"}]"#)]).contains("memories.json"));
        assert!(why(&[("users.json", "[]")]).contains("换另一个"));
        // claude.ai's memory export: a ZIP of Markdown files.
        let v = read(&zip("b.zip", &[("topics/food.md", "不吃辣"), ("topics/style.md", "喜欢简短"), ("projects/app.md", "手机应用")])).unwrap();
        assert_eq!(v.iter().map(|m| (m.kind, m.name.as_str())).collect::<Vec<_>>(), [(Kind::Memory, "claude.ai 的记忆"), (Kind::Project, "app")]);
        assert!(v[0].text.contains("不吃辣") && v[0].text.contains("喜欢简短"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pasted_text_and_paths() {
        assert_eq!(pasted("```text\n说中文\n```").unwrap().text, "说中文");
        assert!(pasted(" \n").is_none());
        assert_eq!(plain("a@b.com @~/.ssh/id 和 @me"), "a@b.com `@~/.ssh/id` 和 `@me`");
    }
}
