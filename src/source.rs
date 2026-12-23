//! What a plugin or skill is made of, seen before it is installed. Its files are fetched into a folder of
//! their own, so that they can be listed and checked while nothing of them is in Claude Code yet.
use crate::i18n::tr;
use crate::{engine, persona, skills, tf};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// Fetched files, deleted when nobody looks at them any more.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new() -> Result<Self, String> {
        static N: AtomicU32 = AtomicU32::new(0);
        let all = std::env::temp_dir();
        if N.load(Ordering::Relaxed) == 0 {
            // Closing Rusel while something is looked at leaves its files behind.
            let old = |e: &std::fs::DirEntry| e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t.as_secs() > 86_400));
            for e in std::fs::read_dir(&all).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("rusel-look-") && old(e)) { Self(e.path()); }
        }
        // Always a new folder: an earlier Rusel with the same number may have left one with other files in it.
        let d = loop {
            let d = all.join(format!("rusel-look-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            match std::fs::create_dir(&d) {
                Ok(()) => break d,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(tf!("写不进硬盘：{}", e)),
            }
        };
        Ok(Self(d))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let d = self.0.clone();
        std::thread::spawn(move || {
            // Git marks its files read-only, which stops Windows from deleting them.
            #[cfg(windows)]
            for f in walk(&d) {
                if let Ok(m) = std::fs::metadata(&f) {
                    let mut p = m.permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    p.set_readonly(false);
                    let _ = std::fs::set_permissions(&f, p);
                }
            }
            let _ = std::fs::remove_dir_all(d);
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum How {
    /// By Claude Code: what it is called there, and the catalogue it is in when that isn't known yet.
    Plugin { id: String, market: Option<String> },
    /// By copying this folder to the user's skills. Plugins without a catalogue work there too.
    Copy(PathBuf),
}

/// Something that can be installed.
#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub about: String,
    pub from: String,
    pub how: How,
}

/// The files of one entry.
pub struct Got {
    pub dir: PathBuf,
    pub parts: Parts,
    seal: String,
    _keep: Arc<Temp>,
}

#[derive(Default, Debug, PartialEq)]
pub struct Parts {
    pub skills: Vec<String>,
    pub commands: usize,
    pub agents: usize,
    /// These start programs by themselves.
    pub hooks: bool,
    pub servers: bool,
    pub programs: usize,
    pub files: usize,
}

/// Every file below a folder, without following links and without what Git and Claude Code add.
fn walk(dir: &Path) -> Vec<PathBuf> {
    let (mut v, mut todo) = (vec![], vec![dir.to_path_buf()]);
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() { todo.push(e.path()) } else { v.push(e.path()) }
        }
    }
    v.sort();
    v
}

/// Files that come from the author.
fn own(dir: &Path) -> Vec<(String, PathBuf)> {
    walk(dir).into_iter().filter_map(|p| {
        let n = p.strip_prefix(dir).ok()?.to_string_lossy().replace('\\', "/");
        let first = n.split('/').next().unwrap_or("");
        (![".git", ".in_use", "node_modules"].contains(&first)).then_some((n, p))
    }).collect()
}

/// The same for the same files, so what is installed can be compared with what was looked at.
pub fn seal(dir: &Path) -> String {
    let mut h = Sha256::new();
    for (n, p) in own(dir) {
        let body = if p.is_symlink() { std::fs::read_link(&p).map(|l| l.to_string_lossy().into_owned().into_bytes()) } else { std::fs::read(&p) };
        h.update(n.as_bytes());
        h.update([0]);
        h.update(Sha256::digest(body.unwrap_or_default()));
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn parts(dir: &Path) -> Parts {
    let mut p = Parts::default();
    let json = |n: &str| std::fs::read(dir.join(n)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null);
    let about = json(".claude-plugin/plugin.json");
    let some = |v: &Value| !v.is_null() && v.as_object().is_none_or(|o| !o.is_empty());
    for (n, _) in own(dir) {
        p.files += 1;
        let at: Vec<&str> = n.split('/').collect();
        match at[..] {
            ["SKILL.md"] => p.skills.push(String::new()),
            [.., d, "SKILL.md"] => p.skills.push(d.into()),
            ["commands", .., f] if f.ends_with(".md") => p.commands += 1,
            ["agents", .., f] if f.ends_with(".md") => p.agents += 1,
            ["hooks", "hooks.json"] => p.hooks = true,
            [".mcp.json"] => p.servers = true,
            _ => {}
        }
        let end = n.rsplit('.').next().unwrap_or("").to_lowercase();
        if ["sh", "bash", "ps1", "bat", "cmd", "exe", "dll", "py", "js", "mjs", "cjs", "ts", "rb", "pl", "so", "dylib", "jar", "vbs", "lua"].contains(&end.as_str()) && at.len() > usize::from(n.starts_with('.')) {
            p.programs += 1;
        }
    }
    p.hooks |= some(&about["hooks"]);
    p.servers |= some(&about["mcpServers"]);
    p
}

/// The address to clone, the branch and the folder inside, from what people paste. None when it is no address.
fn address(t: &str) -> Option<(String, Option<String>, String)> {
    let t = t.trim().trim_end_matches('/');
    let fine = |s: &str| !s.is_empty() && !s.starts_with(['-', '.']) && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let rest = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")).unwrap_or(t);
    let rest = rest.split(['?', '#']).next()?;
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let bits: Vec<&str> = rest.split('/').collect();
    let (host, bits) = match bits[..] {
        [o, r] if !t.contains("://") && !o.contains('.') => ("github.com", vec![o, r]),
        [h, ..] if h.contains('.') && bits.len() > 2 => (h, bits[1..].to_vec()),
        _ => return None,
    };
    if !fine(host) || !bits.iter().all(|b| fine(b) || (b.starts_with('.') && *b != ".." && fine(&b[1..]))) {
        return None;
    }
    if host != "github.com" {
        return Some((format!("https://{host}/{}", bits.join("/")), None, String::new()));
    }
    let base = format!("https://github.com/{}/{}", bits[0], bits[1].trim_end_matches(".git"));
    match bits[2..] {
        [] => Some((base, None, String::new())),
        ["tree" | "blob", branch, ref path @ ..] => Some((base, Some(branch.into()), path.join("/").trim_end_matches("SKILL.md").trim_end_matches('/').into())),
        _ => None,
    }
}

/// What `git clone` needs for a repository the user wants to work in, and the name of its folder.
pub fn clone_url(typed: &str) -> Option<(String, String)> {
    let t = typed.trim().trim_end_matches('/');
    // With a key: git@host:owner/name
    if let Some((host, path)) = t.strip_prefix("git@").and_then(|r| r.split_once(':')) {
        let fine = |s: &str| !s.is_empty() && !s.starts_with(['-', '.']) && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
        let bits: Vec<&str> = path.split('/').collect();
        return (fine(host) && bits.len() > 1 && bits.iter().all(|b| fine(b))).then(|| (t.into(), bits[bits.len() - 1].trim_end_matches(".git").into()));
    }
    let (url, ..) = address(t)?;
    let name = url.rsplit('/').next()?.trim_end_matches(".git").to_string();
    (!name.is_empty()).then_some((url, name))
}

/// Clones it. The process is left in `hold`, so the window can end it.
pub fn clone_to(url: &str, to: &Path, hold: &Mutex<Option<Child>>) -> Result<(), String> {
    let mut c = Command::new("git");
    c.args(["-c", "core.longpaths=true", "clone", "--quiet", "--"]).arg(clone_from(url)).arg(to).env("GIT_TERMINAL_PROMPT", "0");
    let mut p = engine::quiet(&mut c).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { tr("这台电脑上还没有 Git。在“设置 > 技能和插件”里可以一键安装。").into() } else { e.to_string() })?;
    let err = p.stderr.take();
    *hold.lock().unwrap() = Some(p);
    let mut why = String::new();
    if let Some(mut e) = err { let _ = std::io::Read::read_to_string(&mut e, &mut why); }
    let ok = hold.lock().unwrap().as_mut().is_some_and(|p| p.wait().is_ok_and(|s| s.success()));
    if ok { return Ok(()) }
    let _ = std::fs::remove_dir_all(to); // a half copy; the folder was not there before
    let why = why.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(200).collect::<String>();
    Err(tf!("没有克隆成功。请检查地址、网络，以及你有没有权限看这个仓库。{}", why))
}

/// Fetches a repository and says what in it can be installed.
pub fn open(typed: &str) -> Result<(Vec<Entry>, Arc<Temp>), String> {
    let (url, branch, path) = address(typed).ok_or_else(|| tr("这不像仓库地址。例如：https://github.com/作者/仓库").to_string())?;
    let temp = Arc::new(Temp::new()?);
    let to = temp.0.join("repo");
    let mut c = Command::new("git");
    c.args(["-c", "core.symlinks=false", "-c", "core.longpaths=true", "clone", "--quiet", "--depth", "1", "--single-branch"]);
    if let Some(b) = &branch { c.args(["--branch", b]); }
    // A private or missing repository fails at once instead of asking for a password nobody sees.
    c.arg("--").arg(clone_from(&url)).arg(&to).envs([("GIT_TERMINAL_PROMPT", "0"), ("GCM_INTERACTIVE", "never"), ("GIT_LFS_SKIP_SMUDGE", "1")]);
    let o = engine::quiet(&mut c).stdin(Stdio::null()).output().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { tr("装插件要用 Git，这台电脑上还没有。").into() } else { e.to_string() })?;
    if !o.status.success() {
        let why = String::from_utf8_lossy(&o.stderr).lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(200).collect::<String>();
        return Err(tf!("取不到这个仓库。请检查地址和网络，私有仓库装不了。{}", why));
    }
    let root = to.join(&path);
    if !root.is_dir() {
        return Err(tf!("仓库里没有“{}”这个文件夹。", path));
    }
    let v = entries(&root, &url, branch.as_deref(), path.is_empty());
    if v.is_empty() { Err(tr("这个仓库里没有插件，也没有技能（SKILL.md）。").into()) } else { Ok((v, temp)) }
}

/// The checks bring repositories of their own.
fn clone_from(url: &str) -> String {
    std::env::var("RUSEL_REPOS").map_or_else(|_| url.into(), |d| url.replace("https://github.com", &d))
}

fn entries(root: &Path, url: &str, branch: Option<&str>, top: bool) -> Vec<Entry> {
    let json = |p: PathBuf| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let text = |v: &Value| v.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(240).collect::<String>();
    // A name goes to a command line, so one that could be read as an option is no name.
    let named = |v: &Value| v.as_str().filter(|n| !n.is_empty() && !n.starts_with('-') && !n.contains(['@', '/', '\\'])).map(str::to_string);
    if let Some(m) = json(root.join(".claude-plugin/marketplace.json")).filter(|_| top) {
        let market = branch.map_or(url.to_string(), |b| format!("{url}#{b}"));
        return m["plugins"].as_array().into_iter().flatten().filter_map(|p| Some(Entry { name: named(&p["name"])?, about: text(&p["description"]), from: url.into(), how: How::Plugin { id: named(&p["name"])?, market: Some(market.clone()) } })).collect();
    }
    if let Some(p) = json(root.join(".claude-plugin/plugin.json")) {
        let name = named(&p["name"]).unwrap_or_else(|| url.rsplit('/').next().unwrap_or("plugin").into());
        return vec![Entry { name, about: text(&p["description"]), from: url.into(), how: How::Copy(root.into()) }];
    }
    own(root).into_iter().filter(|(n, _)| n == "SKILL.md" || n.ends_with("/SKILL.md")).filter_map(|(_, p)| {
        let dir = p.parent()?.to_path_buf();
        let body = std::fs::read_to_string(&p).ok()?;
        let name = skills::named(&body).or_else(|| Some(skills::slug(&dir.file_name()?.to_string_lossy()))).filter(|_| dir != root)
            .or_else(|| skills::named(&body)).unwrap_or_else(|| skills::slug(url.rsplit('/').next().unwrap_or("skill")));
        Some(Entry { name, about: persona::parse(&dir, &body).about, from: url.into(), how: How::Copy(dir) })
    }).collect()
}

/// Brings an entry's files. Plugins are fetched by Claude Code itself, into a settings folder that is
/// thrown away, so these are the files it would install.
pub fn fetch(e: &Entry, repo: Option<Arc<Temp>>) -> Result<Got, String> {
    let (dir, keep) = match &e.how {
        How::Copy(d) => (d.clone(), repo.map_or_else(|| Temp::new().map(Arc::new), Ok)?),
        How::Plugin { id, market } => {
            let t = Arc::new(Temp::new()?);
            let mut a = vec!["install", id.as_str(), "--json"];
            let near = repo.as_ref().map(|r| r.0.join("repo").to_string_lossy().into_owned());
            if market.is_some() { a.extend(["--marketplace", near.as_deref().unwrap_or_default()]) }
            // The folder it was cloned to says nothing to people.
            skills::plugin_in(Some(&t.0), &a).map_err(|e| near.as_deref().map_or(e.clone(), |n| e.replace(n, "")))?;
            let d = place(Some(&t.0), id)?;
            // One that lies in the repository is used from there, so that has to stay as well.
            if d.starts_with(&t.0) { (d, t) } else { (copy_of(&d, &t.0.join("files"))?, t) }
        }
    };
    Ok(Got { parts: parts(&dir), seal: seal(&dir), dir, _keep: keep })
}

fn copy_of(from: &Path, to: &Path) -> Result<PathBuf, String> {
    copy(from, to).map_err(|e| tf!("写不进硬盘：{}", e))?;
    Ok(to.into())
}

/// Where Claude Code put a plugin.
fn place(at: Option<&Path>, id: &str) -> Result<PathBuf, String> {
    let all = skills::plugin_in(at, &["list", "--json"])?;
    let hit = all.as_array().into_iter().flatten().find(|p| p["id"].as_str().is_some_and(|i| i == id || i.split('@').next() == Some(id)));
    hit.and_then(|p| p["installPath"].as_str()).map(PathBuf::from).filter(|p| p.is_dir()).ok_or_else(|| tr("Claude Code 没有取到这个插件的文件。").into())
}

/// Copies files, leaving links out: one could point anywhere on this computer.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for (n, p) in own(from) {
        if p.is_symlink() { continue }
        let t = to.join(n);
        std::fs::create_dir_all(t.parent().unwrap_or(to))?;
        std::fs::copy(p, t)?;
    }
    Ok(())
}

/// Installs what was looked at, and takes it back when the author changed it in between.
pub fn install(e: &Entry, got: &Got) -> Result<(), String> {
    match &e.how {
        How::Copy(d) => {
            let to = skills::folder().ok_or_else(|| tr("找不到用户文件夹。").to_string())?.join(skills::slug(&e.name));
            if to.exists() {
                return Err(tf!("已经有一个叫“{}”的技能，要先删掉它。", e.name));
            }
            copy(d, &to).map_err(|x| {
                let _ = std::fs::remove_dir_all(&to); // half a skill would only confuse
                tf!("写不进硬盘：{}", x)
            })
        }
        How::Plugin { id, market } => {
            let mut a = vec!["install", id.as_str(), "--json"];
            if let Some(m) = market { a.extend(["--marketplace", m.as_str()]) }
            let v = skills::plugin_in(None, &a)?;
            let full = v["pluginId"].as_str().unwrap_or(id).to_string();
            if place(None, &full).is_ok_and(|d| seal(&d) == got.seal) { return Ok(()) }
            skills::plugin_in(None, &["uninstall", &full, "--json"])?;
            Err(tr("作者刚刚改了文件，和你看到的不一样，所以没有安装。请重新查看。").into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_addresses() {
        let a = |t: &str| address(t).map(|(u, b, p)| (u, b.unwrap_or_default(), p));
        let r = |u: &str, b: &str, p: &str| Some((u.to_string(), b.to_string(), p.to_string()));
        let x = "https://github.com/a/b.c";
        for t in ["a/b.c", "github.com/a/b.c", " https://github.com/a/b.c.git ", "https://www.github.com/a/b.c/", "https://github.com/a/b.c?tab=readme#top"] { assert_eq!(a(t), r(x, "", ""), "{t}") }
        assert_eq!(a("https://github.com/a/b.c/tree/main/skills/x"), r(x, "main", "skills/x"));
        assert_eq!(a("https://github.com/a/b.c/blob/main/.claude/x/SKILL.md"), r(x, "main", ".claude/x"));
        assert_eq!(a("https://gitlab.com/g/sub/r.git"), r("https://gitlab.com/g/sub/r.git", "", ""));
        for t in ["", "hello", "--upload-pack=x/y", "https://github.com/a", "https://github.com/a/../b", "ext::sh -c x/y", "a/b c", "https://github.com/a/b/tree/main/../../x", "file:///etc/x/y", "https://github.com/a/b/issues"] { assert_eq!(a(t), None, "{t}") }
    }

    #[test]
    fn lists_what_a_repository_holds() {
        let t = Temp::new().unwrap();
        let put = |n: &str, b: &str| { let p = t.0.join(n); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, b).unwrap() };
        let names = |top| entries(&t.0, "https://github.com/a/kit", None, top).into_iter().map(|e| (e.name, matches!(e.how, How::Copy(_)))).collect::<Vec<_>>();
        assert!(names(true).is_empty());
        put("skills/one/SKILL.md", "---\nname: First One\ndescription: d\n---\nx");
        put("skills/two/SKILL.md", "x");
        put("skills/two/run.sh", "x");
        assert_eq!(names(true), [("first-one".into(), true), ("two".into(), true)]);
        put(".claude-plugin/plugin.json", r#"{"name": "kit", "mcpServers": {"a": {}}}"#);
        put("hooks/hooks.json", "{}");
        put("commands/go.md", "x");
        put(".git/config", "x");
        assert_eq!(names(true), [("kit".into(), true)]);
        assert_eq!(parts(&t.0), Parts { skills: vec!["one".into(), "two".into()], commands: 1, agents: 0, hooks: true, servers: true, programs: 1, files: 6 });
        let was = seal(&t.0);
        put(".git/config", "y");
        assert_eq!(seal(&t.0), was);
        put("skills/two/run.sh", "y");
        assert_ne!(seal(&t.0), was);
        put(".claude-plugin/marketplace.json", r#"{"plugins": [{"name": "a"}, {"name": "--evil"}, {"name": "b"}]}"#);
        assert_eq!(names(true), [("a".into(), false), ("b".into(), false)]);
        assert_eq!(names(false), [("kit".into(), true)]);
    }

    /// With the real Claude Code and Git, only when RUSEL_REAL_REPO names a repository.
    #[test]
    fn installs_from_a_real_repository() {
        let Ok(r) = std::env::var("RUSEL_REAL_REPO") else { return };
        let (all, temp) = open(&r).unwrap();
        println!("{:?}", all.iter().map(|e| (&e.name, &e.how)).collect::<Vec<_>>());
        let got = fetch(&all[0], Some(temp)).unwrap();
        println!("{:?}", got.parts);
        install(&all[0], &got).unwrap();
    }
}
