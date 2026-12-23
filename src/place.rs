//! Folders on other computers: over SSH, or in a Linux system under WSL. Claude Code runs there, in the
//! same way as here, and talks to Rusel through the connection. Such a folder is kept as
//! `ssh://<name>/<path>` or `wsl://<system>/<path>`. Rusel uses the `ssh` that comes with Windows, with
//! the user's own keys and settings, and never asks for or stores a password.
use crate::engine;
use crate::i18n::tr;
use crate::store::{self, base64, Change};
use crate::tf;
use serde::{Deserialize, Serialize};
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::RwLock;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Machine {
    pub name: String,
    pub wsl: bool,
    /// What `ssh` is called with, the address last. Empty for WSL.
    pub args: Vec<String>,
}

/// A folder on one of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Far {
    pub machine: Machine,
    pub dir: String,
}

/// The machines the user added; a folder's address holds only the name.
static KNOWN: RwLock<Vec<Machine>> = RwLock::new(vec![]);

pub fn know(all: &[Machine]) {
    *KNOWN.write().unwrap() = all.to_vec();
}

pub fn is_far(d: &Path) -> bool {
    d.to_str().is_some_and(|t| t.starts_with("ssh://") || t.starts_with("wsl://"))
}

pub fn far(d: &Path) -> Option<Far> {
    let (kind, rest) = d.to_str()?.split_once("://")?;
    let (name, dir) = rest.split_once('/')?;
    let machine = match kind {
        "wsl" => Machine { name: name.into(), wsl: true, args: vec![] },
        "ssh" => KNOWN.read().unwrap().iter().find(|m| !m.wsl && m.name == name)?.clone(),
        _ => return None,
    };
    Some(Far { machine, dir: format!("/{dir}") })
}

/// A folder's name on screen, with the computer it is on.
pub fn title(d: &Path) -> String {
    if d == store::free_dir() { return tr("不用文件夹").into() }
    let name = d.file_name().unwrap_or(d.as_os_str()).to_string_lossy().into_owned();
    match far(d) { Some(f) => format!("{name} · {}", f.machine.name), None => name }
}

/// A name for its files here. The end keeps two folders apart whose other letters look the same.
pub fn file_name(d: &Path) -> String {
    let t = d.to_string_lossy();
    let sum = t.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    let name = store::project_name(&t);
    format!("{}-{sum:016x}", &name[..name.len().min(120)])
}

fn quote(t: &str) -> String {
    format!("'{}'", t.replace('\'', "'\\''"))
}

/// Splits like a shell would, as far as an address needs it.
fn words(t: &str) -> Vec<String> {
    let (mut all, mut now, mut inside) = (vec![], String::new(), None);
    for c in t.chars() {
        match inside {
            Some(q) if c == q => inside = None,
            None if c == '"' || c == '\'' => inside = Some(c),
            None if c.is_whitespace() => if !now.is_empty() { all.push(std::mem::take(&mut now)) },
            _ => now.push(c),
        }
    }
    if !now.is_empty() { all.push(now) }
    all
}

/// Reads what the user typed: a name from ~/.ssh/config, `user@host`, or a whole ssh command.
/// Only the port, key, user and jump host are taken over; other options could run programs.
pub fn machine(typed: &str) -> Option<Machine> {
    let fine = |s: &str| !s.is_empty() && !s.starts_with('-') && s.chars().all(|c| c.is_alphanumeric() || "-_.@:[]%".contains(c));
    let mut all = words(typed).into_iter().peekable();
    if all.peek().is_some_and(|w| w == "ssh" || w == "ssh.exe") { all.next(); }
    let (mut args, mut host, mut port) = (vec![], None, None);
    while let Some(w) = all.next() {
        if let Some(rest) = w.strip_prefix('-') {
            let (k, stuck) = rest.split_at_checked(1)?;
            let v = if stuck.is_empty() { all.next()? } else { stuck.into() };
            match k {
                "p" => port = Some(v.parse::<u16>().ok()?),
                "l" | "J" if fine(&v) => args.extend([format!("-{k}"), v]),
                "i" if !v.starts_with('-') => args.extend(["-i".into(), v]),
                _ => return None,
            }
        } else if host.is_none() {
            let mut h = w.as_str();
            if let Some(r) = h.strip_prefix("ssh://") {
                h = r.trim_end_matches('/');
                if let Some((a, p)) = h.rsplit_once(':').filter(|(a, _)| !a.contains(':')) {
                    port = Some(p.parse().ok()?);
                    h = a;
                }
            }
            if !fine(h) { return None }
            host = Some(h.to_string());
        } else {
            return None;
        }
    }
    let host = host?;
    if let Some(p) = port { args.extend(["-p".into(), p.to_string()]) }
    let name = match port { Some(p) if p != 22 => format!("{host}:{p}"), _ => host.clone() };
    args.push(host);
    Some(Machine { name, wsl: false, args })
}

/// Linux systems under WSL on this computer.
pub fn systems() -> Vec<String> {
    if !cfg!(windows) {
        return vec![];
    }
    let mut c = Command::new("wsl.exe");
    c.args(["--list", "--quiet"]).env("WSL_UTF8", "1").stdin(Stdio::null());
    engine::quiet(&mut c).output().ok().filter(|o| o.status.success()).map_or(vec![], |o| names(&o.stdout))
}

/// Older versions of WSL answer in UTF-16.
fn names(b: &[u8]) -> Vec<String> {
    let t = if b.contains(&0) { String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()) } else { String::from_utf8_lossy(b).into_owned() };
    t.lines().map(|l| l.trim_matches(['\u{feff}', '\0', ' ', '\r']).to_string()).filter(|l| !l.is_empty() && !l.contains('/') && !l.starts_with("docker-desktop")).collect()
}

/// Puts the path of Claude Code into $c. It may have been installed in a place only an interactive shell knows.
const FIND: &str = r#"PATH="$HOME/.local/bin:$HOME/.claude/local:/usr/local/bin:/opt/homebrew/bin:$PATH"; export PATH
c=$(command -v claude) || c=$("${SHELL:-/bin/sh}" -lic 'command -v claude' 2>/dev/null </dev/null | tail -n 1)
case "$c" in /*) ;; *) c= ;; esac
"#;

/// Why a machine could not be used.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// Never connected before: the kind and fingerprint of its key.
    NewKey(String),
    Other(String),
}

impl Machine {
    /// Runs a script for `sh` there. It travels as letters and digits only, so that neither Windows'
    /// rules for command lines nor the other side's shell can change it.
    fn command(&self, script: &str, more: &[&str]) -> Command {
        let boot = format!("IFS=;set -f;eval $(echo {}|base64 -d)", base64(format!("unset IFS;set +f\n{script}").as_bytes()));
        if self.wsl {
            let mut c = Command::new("wsl.exe");
            c.args(["-d", &self.name, "--exec", "/bin/sh", "-c", &boot]).env("WSL_UTF8", "1");
            return c;
        }
        let mut c = Command::new("ssh");
        c.args(["-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=15", "-o", "ServerAliveInterval=20", "-o", "ServerAliveCountMax=3", "-o", "ForwardAgent=no", "-o", "ForwardX11=no"]);
        c.args(more).args(&self.args).arg(format!("exec /bin/sh -c '{boot}'"));
        c
    }

    fn run(&self, script: &str, more: &[&str]) -> Result<Vec<u8>, String> {
        let o = engine::quiet(&mut self.command(script, more)).stdin(Stdio::null()).output().map_err(|e| self.missing(&e))?;
        if o.status.success() { Ok(o.stdout) } else { Err(String::from_utf8_lossy(&o.stderr).into_owned()) }
    }

    fn missing(&self, e: &std::io::Error) -> String {
        match e.kind() {
            std::io::ErrorKind::NotFound if self.wsl => tr("这台电脑上没有 WSL。").into(),
            std::io::ErrorKind::NotFound => tr("这台电脑上没有 ssh。在 Windows 的“设置 > 系统 > 可选功能”里添加“OpenSSH 客户端”。").into(),
            _ => e.to_string(),
        }
    }

    /// Looks into a folder there, the home folder when None. `whole` also asks about Claude Code.
    pub fn look(&self, dir: Option<&str>, whole: bool, trust: bool) -> Result<View, Trouble> {
        let mut s = format!("cd {} 2>/dev/null || {{ echo @gone; exit 0; }}\n", dir.map_or("\"$HOME\"".into(), quote));
        s += "printf '@dir %s\\n' \"$(pwd -P)\"\n";
        if whole {
            s += FIND;
            s += "if [ -n \"$c\" ]; then printf '@ver %s\\n' \"$(\"$c\" --version 2>/dev/null </dev/null | head -n 1)\"; \"$c\" auth status >/dev/null 2>&1 </dev/null && echo @in; fi\n";
        }
        s += "for d in */; do d=\"${d%/}\"; [ -d \"$d\" ] && printf '@sub %s\\n' \"$d\"; done | head -n 400\necho @end\n";
        let more: &[&str] = if trust { &["-o", "StrictHostKeyChecking=accept-new"] } else { &[] };
        match self.run(&s, more) {
            Ok(b) => View::read(&String::from_utf8_lossy(&b)).ok_or_else(|| Trouble::Other(tr("连上了，但那台电脑用的不是 Linux 或 macOS 的命令行，还不支持。").into())),
            Err(e) if !self.wsl && !trust && unknown_key(&e) => Err(self.fingerprint().map_or_else(|| Trouble::Other(why(&e)), Trouble::NewKey)),
            Err(e) => Err(Trouble::Other(why(&e))),
        }
    }

    /// The key the machine shows, as `ED25519 SHA256:…`.
    fn fingerprint(&self) -> Option<String> {
        let e = self.run("exit 0", &["-v"]).err()?;
        let l = e.lines().rev().find_map(|l| l.split_once("Server host key: "))?.1.trim();
        let (kind, sum) = l.split_once(' ')?;
        Some(format!("{} {sum}", kind.trim_start_matches("ssh-").to_uppercase()))
    }

    /// The official install script, run there after the user asked for it.
    pub fn install(&self) -> Result<(), String> {
        self.run("curl -fsSL https://claude.ai/install.sh | bash >&2 || exit 1", &[]).map(|_| ()).map_err(|e| tf!("没有装上：{}", why(&e)))
    }

    /// A terminal window there: signing in, or just a shell in a folder.
    pub fn terminal(&self, sign_in: bool, dir: &str) -> std::io::Result<()> {
        // Typed out plainly for people to see; it holds nothing secret.
        let run = if sign_in { "PATH=$HOME/.local/bin:$PATH claude auth login".to_string() } else { format!("cd {} && exec $SHELL -l", quote(dir)) };
        let mut c;
        if self.wsl {
            c = Command::new("wsl.exe");
            c.args(["-d", &self.name]);
            if sign_in { c.args(["--exec", "/bin/sh", "-c", &run]); } else { c.args(["--cd", dir]); }
        } else {
            c = Command::new("ssh");
            c.arg("-t").args(&self.args).arg(run);
        }
        engine::terminal(&mut c).map(|_| ())
    }
}

fn unknown_key(e: &str) -> bool {
    e.contains("Host key verification failed") && !e.contains("IDENTIFICATION HAS CHANGED")
}

/// What went wrong, in words that say what to do.
pub fn why(e: &str) -> String {
    let has = |t: &str| e.contains(t);
    if has("IDENTIFICATION HAS CHANGED") {
        tr("这台电脑的指纹和上次不一样，所以没有连接。可能是重装过系统，也可能有人冒充它。确认没问题后，把旧指纹从 ~/.ssh/known_hosts 里删掉再连。").into()
    } else if has("Host key verification failed") {
        tr("还没有确认过这台电脑的指纹。请从“添加 SSH 连接”重新连一次。").into()
    } else if has("Permission denied") {
        tr("对方拒绝了登录。Rusel 只支持用密钥登录：先把公钥放到那台电脑上，密钥有密码的话先交给 ssh-agent。").into()
    } else if has("Could not resolve") {
        tr("找不到这台电脑，请检查地址。").into()
    } else if has("timed out") || has("refused") || has("unreachable") || has("No route") {
        tr("连不上这台电脑。请确认它开着、能用 SSH，端口也对。").into()
    } else {
        let l = e.lines().rev().find(|l| !l.trim().is_empty() && !l.starts_with("debug")).unwrap_or("").trim();
        if l.is_empty() { tr("连接断开了。").into() } else { engine::clip(l, 400) }
    }
}

/// A folder there and what is in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub dir: String,
    pub subs: Vec<String>,
    /// Claude Code's version there, None when it is missing.
    pub version: Option<String>,
    pub signed_in: bool,
    /// The folder asked for does not exist.
    pub gone: bool,
}

impl View {
    fn read(t: &str) -> Option<Self> {
        let mut v = Self::default();
        let mut whole = false;
        for l in t.lines() {
            match l.split_once(' ').unwrap_or((l, "")) {
                ("@gone", _) => (v.gone, whole) = (true, true),
                ("@dir", d) => v.dir = d.into(),
                ("@ver", x) => v.version = Some(x.split(' ').next().unwrap_or("").into()),
                ("@in", _) => v.signed_in = true,
                ("@sub", d) => v.subs.push(d.into()),
                ("@end", _) => whole = true,
                _ => {}
            }
        }
        whole.then_some(v)
    }
}

impl Far {
    pub fn path(m: &Machine, dir: &str) -> PathBuf {
        PathBuf::from(format!("{}://{}{dir}", if m.wsl { "wsl" } else { "ssh" }, m.name))
    }

    /// Claude Code in this folder, and what has to be written to it first: its environment, because a
    /// key on a command line could be read by every user of that computer.
    pub fn claude(&self, args: &[String], env: &[(&'static str, Option<String>)]) -> std::io::Result<(Command, String)> {
        let mut first = String::new();
        let mut s = String::from("while IFS= read -r l && [ \"$l\" != . ]; do export \"$l\"; done\n");
        let mut tunnel = None;
        for (k, v) in env {
            match v {
                None => s += &format!("unset {k}\n"),
                Some(v) => {
                    let mut v = v.clone();
                    // Rusel's converter listens on this computer only, so the other one gets a way back to it.
                    if let Some((port, path)) = v.strip_prefix("http://127.0.0.1:").filter(|_| *k == "ANTHROPIC_BASE_URL").and_then(|r| r.split_once('/')) {
                        if self.machine.wsl {
                            return Err(std::io::Error::other(tr("这条线路要经过 Rusel 转换，WSL 里用不了。请换成 Anthropic 格式的线路，或者用账号登录。")));
                        }
                        let there = 20_000 + RandomState::new().hash_one(port) % 40_000;
                        tunnel = Some(format!("127.0.0.1:{there}:127.0.0.1:{port}"));
                        v = format!("http://127.0.0.1:{there}/{path}");
                    }
                    if !v.contains(['\n', '\r']) { first += &format!("{k}={v}\n") }
                }
            }
        }
        first += ".\n";
        s += &format!("cd {} || exit 1\n{FIND}", quote(&self.dir));
        s += &format!("[ -n \"$c\" ] || {{ printf '%s\\n' {} >&2; exit 127; }}\n", quote(tr("那台电脑上没有 Claude Code。从“其他机器”重新选它，可以帮你装上。")));
        s += &format!("exec \"$c\" {}\n", args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "));
        let mut more = vec!["-o", "LogLevel=ERROR"];
        if let Some(t) = &tunnel { more.extend(["-o", "ExitOnForwardFailure=yes", "-R", t]) }
        Ok((self.machine.command(&s, &more), first))
    }

    fn history(&self, id: &str) -> Option<String> {
        let fine = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        fine.then(|| format!("f=\"${{CLAUDE_CONFIG_DIR:-$HOME/.claude}}/projects/{}/{id}\"\n", store::project_name(&self.dir)))
    }

    pub fn forget(&self, id: &str) {
        let Some(f) = self.history(id) else { return };
        let _ = self.machine.run(&format!("{f}rm -rf \"$f\"; rm -f \"$f.jsonl\""), &["-o", "LogLevel=ERROR"]);
    }

    pub fn changes(&self) -> (Option<Vec<Change>>, Option<String>) {
        let g = "git -c core.fsmonitor=false -c core.quotepath=false";
        let s = format!("cd {} && git rev-parse --git-dir >/dev/null 2>&1 || {{ echo @none; exit 0; }}\n{g} branch --show-current\necho @@files\n{g} ls-files --others --exclude-standard | head -n 100\necho @@diff\n{g} diff --no-color --no-ext-diff --no-textconv HEAD 2>/dev/null || {g} diff --no-color --no-ext-diff --no-textconv\n", quote(&self.dir));
        let Ok(b) = self.machine.run(&s, &["-o", "LogLevel=ERROR"]) else { return (None, None) };
        let t = String::from_utf8_lossy(&b);
        let Some((branch, (files, diff))) = t.split_once("@@files\n").and_then(|(b, r)| Some((b, r.split_once("@@diff\n")?))) else { return (None, None) };
        let mut v = store::parse_diff(diff);
        v.extend(files.lines().map(|p| Change { path: p.into(), add: 0, del: 0, lines: vec![] }));
        (Some(v), Some(branch.trim().to_string()).filter(|b| !b.is_empty()))
    }

    pub fn files(&self) -> Vec<String> {
        let s = format!("cd {} || exit 1\n{{ git ls-files -co --exclude-standard 2>/dev/null || find . -type f -not -path '*/.*' | sed 's|^\\./||'; }} | head -n 5000\n", quote(&self.dir));
        self.machine.run(&s, &["-o", "LogLevel=ERROR"]).map_or(vec![], |b| String::from_utf8_lossy(&b).lines().map(str::to_string).collect())
    }
}

/// Brings what was added to a conversation there into the copy here, so the list and the text also open
/// without a connection. The file only ever grows, so its new end is enough.
pub fn pull(d: &Path, id: &str) {
    let (Some(f), Some(here)) = (far(d), store::history_dir(d)) else { return };
    let Some(there) = f.history(id) else { return };
    let _ = std::fs::create_dir_all(&here);
    let p = here.join(format!("{id}.jsonl"));
    let have = p.metadata().map_or(0, |m| m.len());
    if let Ok(b) = f.machine.run(&format!("{there}[ -f \"$f.jsonl\" ] && tail -c +{} \"$f.jsonl\"", have + 1), &["-o", "LogLevel=ERROR"]) {
        // Up to the last whole line: the other side may be writing the next one.
        let whole = b.iter().rposition(|c| *c == b'\n').map_or(0, |i| i + 1);
        if let Ok(mut o) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            let _ = std::io::Write::write_all(&mut o, &b[..whole]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_people_type_for_ssh() {
        let m = |t: &str| machine(t).map(|m| (m.name, m.args.join(" ")));
        let is = |n: &str, a: &str| Some((n.to_string(), a.to_string()));
        assert_eq!(m("devbox"), is("devbox", "devbox"));
        assert_eq!(m(" me@10.0.0.5 "), is("me@10.0.0.5", "me@10.0.0.5"));
        assert_eq!(m("ssh -p 2222 -i \"C:\\my keys\\id\" me@host.example"), is("me@host.example:2222", "-i C:\\my keys\\id -p 2222 me@host.example"));
        assert_eq!(m("ssh://me@host:2200/"), is("me@host:2200", "-p 2200 me@host"));
        for bad in ["", "ssh", "-oProxyCommand=calc", "ssh -o ProxyCommand=calc host", "host rm", "me@host;ls", "-p x host", "ssh -i -oX host", "a/b"] {
            assert_eq!(m(bad), None, "{bad}");
        }
    }

    #[test]
    fn keeps_folders_apart() {
        know(&[machine("me@box").unwrap()]);
        let d = Far::path(&machine("me@box").unwrap(), "/home/me/a b");
        assert_eq!(far(&d).unwrap().dir, "/home/me/a b");
        assert_eq!(title(&d), "a b · me@box");
        assert!(is_far(&d) && far(Path::new("ssh://other/x")).is_none() && !is_far(Path::new("/home/me")));
        assert_eq!(far(Path::new("wsl://Ubuntu/srv")).unwrap().machine.name, "Ubuntu");
        assert_ne!(file_name(&d), file_name(Path::new("ssh://me@box/home/me/a-b")));
        assert_eq!(names("Ubuntu\r\ndocker-desktop\r\nDebian\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>().as_slice()), ["Ubuntu", "Debian"]);
    }

    /// Whatever a path or an argument holds, the other side gets exactly that.
    #[cfg(unix)]
    #[test]
    fn scripts_arrive_unchanged() {
        let m = Machine { name: "x".into(), wsl: true, args: vec![] };
        let odd = "it's $HOME \"x\" `id` * \\ 中文";
        let c = m.command(&format!("for w in {} b; do printf '%s|' \"$w\"; done", quote(odd)), &[]);
        let a: Vec<_> = c.get_args().skip(3).collect();
        let o = Command::new(a[0]).args(&a[1..]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{odd}|b|"));
    }
}
