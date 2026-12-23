//! Runs the user's own, unmodified Claude Code and turns its JSON lines into events.
//! Account sign-in happens entirely inside Claude Code; this program never sees a token.
use crate::i18n::tr;
use crate::place;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::Sender;

/// Longest tool input or output kept for display.
const KEEP: usize = 12_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Model {
    pub value: String,
    /// The exact model behind a name such as "opus".
    pub resolved: String,
    pub name: String,
    pub about: String,
    pub efforts: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slash {
    pub name: String,
    pub about: String,
    pub hint: String,
    /// Part of Claude Code, not a skill or plugin someone added.
    pub builtin: bool,
}

/// Claude Code is waiting for the user to decide something.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub id: String,
    pub tool: String,
    pub input: Value,
    /// Rules Claude Code offers for "always allow".
    pub rules: Value,
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Ready { slash: Vec<Slash>, models: Vec<Model>, account: String },
    Session(String),
    Mode(String),
    Text(String),
    /// A complete text block; used when no partial text arrived.
    TextDone(String),
    Think(String),
    Tool { id: String, name: String, detail: String, body: String },
    ToolDone { id: String, failed: bool, out: String },
    Ask(Ask),
    AskGone(String),
    /// Answer to a request of ours, by kind.
    Reply(String, Value),
    Failed(String, String),
    Todos(Vec<(String, u8)>),
    Suggest(String),
    Background(i32),
    /// `down` is the HTTP status when the service failed, 0 when it gave no answer at all.
    TurnDone { error: Option<String>, cost: f64, down: Option<u16> },
    /// The newest message of the conversation, by its id. The conversation can be cut or branched there.
    Leaf(String),
    /// What the turn that ends next has used.
    Spent(Tokens),
    Exited(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tokens {
    pub fresh: u64,
    /// Read from or written to the service's cache.
    pub cached: u64,
    pub out: u64,
}

impl Tokens {
    pub fn read(u: &Value) -> Self {
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        Self { fresh: n("input_tokens"), cached: n("cache_read_input_tokens") + n("cache_creation_input_tokens"), out: n("output_tokens") }
    }

    pub fn all(&self) -> u64 {
        self.fresh + self.cached + self.out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Login {
    Checking,
    Missing,
    LoggedOut,
    LoggedIn(String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Account,
    Sso,
    Console,
}

pub fn find_claude() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("RUSEL_CLAUDE") {
        return Some(PathBuf::from(p)).filter(|p| p.is_file());
    }
    installed().or_else(|| crate::install::first_copy().filter(|p| p.is_file()))
}

/// Claude Code as its own installer, npm or a package manager put it.
pub fn installed() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "claude.exe" } else { "claude" };
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let native = home.map(|h| Path::new(&h).join(".local").join("bin").join(exe));
    let on_path = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).map(|d| d.join(exe)).collect::<Vec<_>>())
        .unwrap_or_default();
    native.into_iter().chain(on_path).find(|p| p.is_file())
}

pub fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let bases: Vec<PathBuf> = ["ProgramW6432", "ProgramFiles"].iter().filter_map(std::env::var_os).map(PathBuf::from).chain(std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs"))).collect();
        if let Some(p) = path_with_git(std::env::var_os("PATH").unwrap_or_default(), &bases) {
            cmd.env("PATH", p);
        }
    }
    cmd
}

/// Git that was installed while Rusel runs is not on Rusel's PATH yet, so its usual folders are added.
/// None when there is nothing to change.
#[cfg(any(windows, test))]
fn path_with_git(path: std::ffi::OsString, bases: &[PathBuf]) -> Option<std::ffi::OsString> {
    let exe = if cfg!(windows) { "git.exe" } else { "git" };
    let dir = bases.iter().map(|b| b.join("Git").join("cmd")).find(|d| d.join(exe).is_file())?;
    let mut all: Vec<PathBuf> = std::env::split_paths(&path).collect();
    if all.iter().any(|d| d.join(exe).is_file()) { return None }
    all.push(dir);
    std::env::join_paths(all).ok()
}

fn missing() -> std::io::Error {
    std::io::Error::other(tr("没有找到 Claude Code"))
}

/// Points Claude Code to another account's folder.
fn at_home(cmd: &mut Command, home: Option<&Path>) {
    if let Some(h) = home { cmd.env("CLAUDE_CONFIG_DIR", h); }
}

/// `home` is the folder of an account, None for the main one; the same in the functions below.
pub fn login_status(home: Option<&Path>) -> Login {
    let Some(exe) = find_claude() else { return Login::Missing };
    let mut cmd = Command::new(exe);
    at_home(&mut cmd, home);
    match quiet(cmd.args(["auth", "status"])).stdin(Stdio::null()).output() {
        Ok(o) => {
            let v: Value = serde_json::from_slice(&o.stdout).unwrap_or(Value::Null);
            if !o.status.success() || v["loggedIn"] == false {
                return Login::LoggedOut;
            }
            let who = v["email"].as_str().map(str::to_string);
            Login::LoggedIn(who.unwrap_or_else(|| match v["authMethod"].as_str().unwrap_or("") {
                "claude.ai" => tr("Claude 账号").into(),
                "" => tr("已登录").into(),
                _ => "API Key".into(),
            }))
        }
        Err(_) => Login::Missing,
    }
}

/// A sign-in run by Claude Code. It opens the browser and receives the answer itself; only the
/// address it prints is read, so the page can be opened again by hand.
pub struct SignIn {
    pub child: Child,
    pub url: std::sync::Arc<std::sync::Mutex<String>>,
}

pub fn start_login(way: Way, email: &str, home: Option<&Path>) -> std::io::Result<SignIn> {
    let mut cmd = Command::new(find_claude().ok_or_else(missing)?);
    cmd.args(["auth", "login"]);
    at_home(&mut cmd, home);
    match way {
        Way::Account => {}
        Way::Sso => { cmd.arg("--sso"); }
        Way::Console => { cmd.arg("--console"); }
    }
    if !email.is_empty() {
        cmd.args(["--email", email]);
    }
    let mut child = quiet(&mut cmd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let url = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let (out, slot) = (child.stdout.take().unwrap(), url.clone());
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(i) = line.find("https://") {
                *slot.lock().unwrap() = line[i..].split_whitespace().next().unwrap_or("").to_string();
            }
        }
    });
    Ok(SignIn { child, url })
}

/// Same sign-in in a terminal window, for when the browser cannot report back by itself.
pub fn login_in_terminal(home: Option<&Path>) -> std::io::Result<Child> {
    let mut cmd = Command::new(find_claude().ok_or_else(missing)?);
    at_home(&mut cmd, home);
    terminal(cmd.args(["auth", "login"]))
}

/// The version installed, such as "2.1.355".
pub fn version() -> Option<String> {
    let o = quiet(Command::new(find_claude()?).arg("--version")).stdin(Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&o.stdout).split_whitespace().next().map(str::to_string)
}

/// The official script in a terminal window, for when the download inside Rusel fails.
pub fn install_in_terminal() -> std::io::Result<Child> {
    if cfg!(windows) {
        terminal(Command::new("powershell.exe").args(["-NoProfile", "-Command", "irm https://claude.ai/install.ps1 | iex"]))
    } else {
        Command::new("bash").args(["-c", "curl -fsSL https://claude.ai/install.sh | bash"]).spawn()
    }
}

pub fn terminal(cmd: &mut Command) -> std::io::Result<Child> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0010); // CREATE_NEW_CONSOLE
    }
    cmd.spawn()
}

pub fn logout(home: Option<&Path>) {
    if let Some(exe) = find_claude() {
        let mut cmd = Command::new(exe);
        at_home(&mut cmd, home);
        let _ = quiet(cmd.args(["auth", "logout"])).stdin(Stdio::null()).output();
    }
}

#[derive(Default)]
pub struct Launch<'a> {
    pub dir: PathBuf,
    pub mode: &'a str,
    pub model: &'a str,
    pub effort: &'a str,
    pub resume: Option<&'a str>,
    /// Goes on from this message instead of the last one.
    pub cut: Option<&'a str>,
    /// Copies the conversation instead of adding to it.
    pub fork: bool,
    pub worktree: bool,
    pub more_dirs: &'a [PathBuf],
    pub key: Option<&'a str>,
    /// A service to go through instead of Anthropic. Takes the place of `key`.
    pub via: Option<crate::lines::Via<'a>>,
    /// The output style by Claude Code's name for it; empty leaves its own setting.
    pub persona: &'a str,
    /// A file with more tools (MCP servers), Claude Desktop's.
    pub tools: Option<PathBuf>,
    /// The folder of the account to use, None for the main one.
    pub home: Option<PathBuf>,
    /// A conversation outside any project.
    pub talk: bool,
}

/// What a chat may use. Skills often write a file or run a program, and each time that asks first.
const TALK_TOOLS: &str = "WebSearch,WebFetch,Read,AskUserQuestion,Skill,Write,Edit,Bash,PowerShell";
const TALK_PROMPT: &str = "This is a general conversation in a chat window, not a coding session. There is no project here: \
do not assume the user is asking about code or about files in the working directory. Answer in the user's language, as fully as the question needs. \
Change files or run commands only when a skill or the user's request needs it.";

const FREE_PROMPT: &str = "The user chose no project for this conversation. The working directory is shared by all such conversations: \
do not assume that files already in it belong to this task. Put the files of a new task into a new subfolder with a short, telling name, and give the user its full path.";

impl Launch<'_> {
    fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = [
            "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
            "--include-partial-messages", "--permission-prompt-tool", "stdio", "--permission-mode", self.mode,
        ].map(String::from).into();
        let mut add = |k: &str, v: &str| a.extend([k.to_string(), v.to_string()]);
        // On a line without Claude the model comes with the environment.
        let foreign = self.via.as_ref().filter(|v| v.line.foreign()).map(|v| v.line);
        let named = foreign.map_or(crate::lines::ours(self.model), |l| l.usual(self.model));
        // Suggesting the next message sends the whole conversation again, which a paid service charges for.
        add("--prompt-suggestions", if foreign.is_some() { "false" } else { "true" });
        if !(foreign.is_some() && named) && !self.model.is_empty() && self.model != "default" { add("--model", self.model) }
        if !self.effort.is_empty() { add("--effort", self.effort) }
        // Without it a program that runs Claude Code gets no text of Claude's thinking.
        let mut set = json!({"showThinkingSummaries": true});
        if !self.persona.is_empty() { set["outputStyle"] = self.persona.into() }
        // On another computer its own settings decide.
        if !crate::place::is_far(&self.dir) { set["cleanupPeriodDays"] = crate::keep::days().into() }
        add("--settings", &set.to_string());
        if let Some(id) = self.resume {
            add("--resume", id);
            if let Some(at) = self.cut { add("--resume-session-at", at) }
            if self.fork { a.push("--fork-session".into()) }
        }
        let mut add = |k: &str, v: &str| a.extend([k.to_string(), v.to_string()]);
        // Searching runs at Anthropic. A service of another kind would make the results up.
        let search = self.via.as_ref().is_none_or(|v| v.line.api == crate::bridge::Api::Claude);
        if !search { add("--disallowedTools", "WebSearch") }
        if self.talk {
            add("--tools", if search { TALK_TOOLS } else { TALK_TOOLS.trim_start_matches("WebSearch,") });
        }
        // Claude Code tells every model that it is Claude.
        let who = foreign.map(|l| l.label(&l.pick(self.model))).filter(|m| !crate::lines::is_claude(m)).map(|m| format!("The model answering here is {m}, not Claude. Say so if asked which model or company you are from."));
        let more = [self.talk.then(|| TALK_PROMPT.to_string()), (self.dir == crate::store::free_dir()).then(|| FREE_PROMPT.to_string()), self.talk.then(crate::store::files_dir).flatten().map(|d| format!("Save files made for the user in {} unless they name another place, and tell them the full path.", d.display())), who].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
        if !more.is_empty() { add("--append-system-prompt", &more) }
        if let Some(p) = &self.tools { add("--mcp-config", &p.to_string_lossy()) }
        for d in self.more_dirs { add("--add-dir", &d.to_string_lossy()) }
        if self.worktree && self.resume.is_none() { a.push("--worktree".into()) }
        a
    }
}

pub struct Engine {
    child: Child,
    stdin: Option<ChildStdin>,
    count: u32,
    /// On another computer.
    away: bool,
}

impl Engine {
    pub fn start(o: &Launch, tx: Sender<(u64, Event)>, run: u64, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let env = match (&o.via, o.key) {
            (Some(v), _) => v.env(o.model)?,
            (None, Some(k)) => vec![("ANTHROPIC_API_KEY", Some(k.to_string()))],
            _ => vec![],
        };
        let away = place::is_far(&o.dir);
        let (mut cmd, first) = if away {
            place::far(&o.dir).ok_or_else(|| std::io::Error::other(tr("这台电脑已经从列表里移除了。")))?.claude(&o.args(), &env)?
        } else {
            let mut cmd = Command::new(find_claude().ok_or_else(missing)?);
            if o.dir == crate::store::free_dir() { std::fs::create_dir_all(&o.dir)? }
            cmd.current_dir(&o.dir).args(o.args());
            for (k, v) in env {
                match v { Some(v) => cmd.env(k, v), None => cmd.env_remove(k) };
            }
            at_home(&mut cmd, o.home.as_deref());
            // Keeps what files looked like before each message, so that a message can be taken back with its changes.
            if !o.talk { cmd.env("CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING", "true"); }
            (cmd, String::new())
        };
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = quiet(&mut cmd).spawn()?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let err = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = stderr.read_to_end(&mut b);
            clip(String::from_utf8_lossy(&b).trim(), 2000)
        });
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            let mut line = Vec::new();
            while matches!(r.read_until(b'\n', &mut line), Ok(n) if n > 0) {
                if let Ok(v) = serde_json::from_slice::<Value>(&line) {
                    let all = parse(&v);
                    let any = !all.is_empty();
                    for e in all {
                        if tx.send((run, e)).is_err() {
                            return;
                        }
                    }
                    if any {
                        wake();
                    }
                }
                line.clear();
                line.shrink_to(1 << 16); // one long tool result should not hold memory
            }
            let e = err.join().unwrap_or_default();
            let _ = tx.send((run, Event::Exited(if away && !e.is_empty() { place::why(&e) } else { e })));
            wake();
        });
        let mut e = Self { child, stdin, count: 0, away };
        if let Some(p) = e.stdin.as_mut().filter(|_| !first.is_empty()) {
            p.write_all(first.as_bytes())?;
        }
        e.request("initialize", json!({}))?;
        Ok(e)
    }

    fn line(&mut self, v: Value) -> std::io::Result<()> {
        let pipe = self.stdin.as_mut().ok_or_else(|| std::io::Error::other(tr("进程已关闭")))?;
        writeln!(pipe, "{v}")?;
        pipe.flush()
    }

    /// Asks Claude Code for something, such as `set_model`. The answer arrives as `Reply(kind, ..)`.
    pub fn request(&mut self, kind: &str, mut args: Value) -> std::io::Result<()> {
        self.count += 1;
        args["subtype"] = kind.into();
        self.line(json!({"type": "control_request", "request_id": format!("{}:{kind}", self.count), "request": args}))
    }

    /// `images` are (media type, base64).
    pub fn send(&mut self, id: &str, text: &str, images: &[(String, String)]) -> std::io::Result<()> {
        let mut c: Vec<Value> = images
            .iter()
            .map(|(t, d)| json!({"type": if t == "application/pdf" { "document" } else { "image" }, "source": {"type": "base64", "media_type": t, "data": d}}))
            .collect();
        c.push(json!({"type": "text", "text": text}));
        self.line(json!({"type": "user", "uuid": id, "message": {"role": "user", "content": c}}))
    }

    pub fn answer(&mut self, id: &str, reply: Value) -> std::io::Result<()> {
        self.line(json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": reply}}))
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Lets an idle process finish by itself, so the session is saved.
    pub fn close(mut self) {
        self.stdin = None;
        std::thread::spawn(move || {
            for _ in 0..50 {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            kill_tree(&mut self.child);
        });
    }

    /// Ends a running turn, including commands it started.
    pub fn stop(mut self) {
        if self.away {
            // Ending the connection alone would let the other computer finish the turn.
            let _ = self.request("interrupt", json!({}));
            return self.close();
        }
        kill_tree(&mut self.child);
    }
}

pub fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    let _ = quiet(Command::new("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()])).output();
    let _ = child.kill();
    let _ = child.wait();
}

fn s(x: &Value) -> String {
    x.as_str().unwrap_or("").to_string()
}

pub fn clip(t: &str, max: usize) -> String {
    match t.char_indices().nth(max) {
        Some((i, _)) => format!("{}\n…", &t[..i]),
        None => t.to_string(),
    }
}

pub fn parse(v: &Value) -> Vec<Event> {
    let sub = v["parent_tool_use_id"].is_string();
    match v["type"].as_str().unwrap_or("") {
        "control_request" if v["request"]["subtype"] == "can_use_tool" => {
            let r = &v["request"];
            vec![Event::Ask(Ask { id: s(&v["request_id"]), tool: s(&r["tool_name"]), input: r["input"].clone(), rules: r["permission_suggestions"].clone() })]
        }
        "control_cancel_request" => vec![Event::AskGone(s(&v["request_id"]))],
        "control_response" => {
            let r = &v["response"];
            let id = s(&r["request_id"]);
            let kind = id.split_once(':').map_or("", |x| x.1).to_string();
            if r["subtype"] != "success" {
                vec![Event::Failed(kind, s(&r["error"]))]
            } else if kind == "initialize" {
                vec![ready(&r["response"])]
            } else {
                vec![Event::Reply(kind, r["response"].clone())]
            }
        }
        "system" => match v["subtype"].as_str().unwrap_or("") {
            "init" => vec![Event::Session(s(&v["session_id"])), Event::Mode(s(&v["permissionMode"]))],
            "status" if v["permissionMode"].is_string() => vec![Event::Mode(s(&v["permissionMode"]))],
            "task_started" => vec![Event::Background(1)],
            "task_notification" => vec![Event::Background(-1)],
            _ => vec![],
        },
        "stream_event" if !sub => match v["event"]["delta"]["type"].as_str().unwrap_or("") {
            "text_delta" => vec![Event::Text(s(&v["event"]["delta"]["text"]))],
            "thinking_delta" => vec![Event::Think(s(&v["event"]["delta"]["thinking"]))],
            // One thought after another starts a new paragraph.
            _ if v["event"]["content_block"]["type"] == "thinking" => vec![Event::Think("\n\n".into())],
            _ => vec![],
        },
        "assistant" | "user" if !sub => {
            let mut e = message(v);
            e.extend(v["uuid"].as_str().map(|u| Event::Leaf(u.into())));
            e
        }
        "prompt_suggestion" => vec![Event::Suggest(s(&v["suggestion"]))],
        "result" => {
            let failed = v["is_error"] == true || v["subtype"].as_str().is_some_and(|x| x != "success");
            let stopped = v["terminal_reason"].as_str().is_some_and(|x| x.starts_with("aborted"));
            let text = s(&v["result"]);
            let error = (failed && !stopped).then(|| if text.is_empty() { s(&v["subtype"]) } else { text });
            let down = (v["terminal_reason"] == "api_error").then(|| v["api_error_status"].as_u64().unwrap_or(0) as u16);
            let done = Event::TurnDone { error, down, cost: v["total_cost_usd"].as_f64().unwrap_or(0.0) };
            v["usage"].is_object().then(|| Event::Spent(Tokens::read(&v["usage"]))).into_iter().chain([done]).collect()
        }
        _ => vec![],
    }
}

/// Content of one message, live or read back from a saved session.
pub fn message(v: &Value) -> Vec<Event> {
    let user = v["type"] == "user";
    v["message"]["content"].as_array().into_iter().flatten().flat_map(|b| match b["type"].as_str().unwrap_or("") {
        "text" if !user => vec![Event::TextDone(s(&b["text"]))],
        "tool_use" => {
            let i = &b["input"];
            let mut e = vec![Event::Tool { id: s(&b["id"]), name: s(&b["name"]), detail: tool_detail(i), body: tool_body(i) }];
            if b["name"] == "TodoWrite" {
                e.push(Event::Todos(i["todos"].as_array().into_iter().flatten().map(|t| {
                    (s(&t["content"]), match t["status"].as_str() { Some("completed") => 2, Some("in_progress") => 1, _ => 0 })
                }).collect()));
            }
            e
        }
        "tool_result" => {
            let out = match &b["content"] {
                Value::String(t) => t.clone(),
                c => c.as_array().into_iter().flatten().filter_map(|x| x["text"].as_str()).collect::<Vec<_>>().join("\n"),
            };
            vec![Event::ToolDone { id: s(&b["tool_use_id"]), failed: b["is_error"] == true, out: clip(out.trim_end(), KEEP) }]
        }
        _ => vec![],
    }).collect()
}

fn ready(r: &Value) -> Event {
    let list = |k: &str| r[k].as_array().cloned().unwrap_or_default();
    Event::Ready {
        slash: list("commands").iter().map(|c| Slash {
            name: s(&c["name"]),
            about: s(if c["menuDescription"].is_string() { &c["menuDescription"] } else { &c["description"] }),
            hint: s(&c["argumentHint"]),
            builtin: c["builtin"] == true,
        }).collect(),
        models: list("models").iter().map(|m| Model {
            value: s(&m["value"]),
            resolved: s(&m["resolvedModel"]),
            name: s(&m["displayName"]),
            about: s(&m["description"]),
            efforts: m["supportedEffortLevels"].as_array().into_iter().flatten().map(s).collect(),
        }).collect(),
        account: s(&r["account"]["email"]),
    }
}

pub fn tool_detail(input: &Value) -> String {
    let text = ["file_path", "notebook_path", "command", "pattern", "path", "url", "query", "skill", "description", "subject", "prompt"]
        .iter()
        .find_map(|k| input[*k].as_str())
        .unwrap_or("");
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 160 { one.chars().take(160).chain(['…']).collect() } else { one }
}

/// What a tool is about to do, in full: a diff for edits, the command for shells, else its input.
pub fn tool_body(i: &Value) -> String {
    let lines = |mark: char, t: &str| t.lines().map(|l| format!("{mark}{l}\n")).collect::<String>();
    let one = |e: &Value| lines('-', &s(&e["old_string"])) + &lines('+', &s(&e["new_string"]));
    let t = if i["old_string"].is_string() {
        one(i)
    } else if let Some(all) = i["edits"].as_array() {
        all.iter().map(one).collect::<Vec<_>>().join("\n")
    } else if let (true, Some(c)) = (i["file_path"].is_string(), i["content"].as_str()) {
        lines('+', c)
    } else if let Some(c) = i["command"].as_str() {
        c.to_string()
    } else {
        i.as_object().into_iter().flatten().map(|(k, v)| match v {
            Value::String(t) => format!("{k}: {t}\n"),
            v => format!("{k}: {v}\n"),
        }).collect()
    };
    clip(t.trim_end(), KEEP)
}

/// Memory of a process and everything it started, such as a build or a test run.
pub fn memory_tree(root: u32) -> Option<u64> {
    let all = parents();
    let mut sum = memory(root)?;
    let mut seen = vec![root];
    let mut i = 0;
    while i < seen.len() {
        for &(pid, parent) in &all {
            // Windows reuses process ids, so a stale parent id could form a loop.
            if parent == seen[i] && !seen.contains(&pid) {
                seen.push(pid);
                sum += memory(pid).unwrap_or(0);
            }
        }
        i += 1;
    }
    Some(sum)
}

/// (process, parent) for every running process.
fn parents() -> Vec<(u32, u32)> {
    let mut v = vec![];
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE {
            return v;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of_val(&e) as u32;
        let mut ok = Process32FirstW(h, &mut e);
        while ok != 0 {
            v.push((e.th32ProcessID, e.th32ParentProcessID));
            ok = Process32NextW(h, &mut e);
        }
        CloseHandle(h);
    }
    #[cfg(not(windows))]
    for d in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = d.file_name().to_str().and_then(|n| n.parse().ok()) else { continue };
        let Ok(t) = std::fs::read_to_string(d.path().join("stat")) else { continue };
        // The name field may hold spaces and brackets; the parent id follows the last ')'.
        if let Some(p) = t.rsplit(')').next().and_then(|r| r.split_whitespace().nth(1)?.parse().ok()) {
            v.push((pid, p));
        }
    }
    v
}

/// Working set of one process, in bytes.
pub fn memory(pid: u32) -> Option<u64> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::ProcessStatus::*;
        use windows_sys::Win32::System::Threading::*;
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        let ok = K32GetProcessMemoryInfo(h, &mut c, std::mem::size_of_val(&c) as u32);
        CloseHandle(h);
        (ok != 0).then_some(c.WorkingSetSize as u64)
    }
    #[cfg(not(windows))]
    {
        let t = std::fs::read_to_string(format!("/proc/{pid}/statm")).ok()?;
        t.split_whitespace().nth(1)?.parse::<u64>().ok().map(|p| p * 4096)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_git_installed_a_moment_ago() {
        let t = std::env::temp_dir().join(format!("rusel-git-{}", std::process::id()));
        let (cmd, other) = (t.join("Git").join("cmd"), t.join("other"));
        std::fs::create_dir_all(&cmd).unwrap();
        let path = |v: &[&PathBuf]| std::env::join_paths(v).unwrap();
        assert_eq!(path_with_git(path(&[&other]), &[t.clone()]), None);
        std::fs::write(cmd.join(if cfg!(windows) { "git.exe" } else { "git" }), "").unwrap();
        assert_eq!(path_with_git(path(&[&other]), &[other.clone(), t.clone()]), Some(path(&[&other, &cmd])));
        assert_eq!(path_with_git(path(&[&other, &cmd]), &[t.clone()]), None);
        std::fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn reads_the_stream() {
        let p = |t: &str| parse(&serde_json::from_str(t).unwrap());
        assert_eq!(p(r#"{"type":"system","subtype":"init","session_id":"a","permissionMode":"plan"}"#), [Event::Session("a".into()), Event::Mode("plan".into())]);
        assert_eq!(
            p(r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"你"}}}"#),
            [Event::Text("你".into())]
        );
        assert!(p(r#"{"type":"stream_event","parent_tool_use_id":"x","event":{"delta":{"type":"text_delta","text":"no"}}}"#).is_empty());
        assert_eq!(p(r#"{"type":"result","subtype":"error_max_turns","is_error":true}"#), [Event::TurnDone { error: Some("error_max_turns".into()), cost: 0.0, down: None }]);
        assert_eq!(p(r#"{"type":"result","subtype":"success","is_error":true,"result":"x","terminal_reason":"api_error","api_error_status":503}"#), [Event::TurnDone { error: Some("x".into()), cost: 0.0, down: Some(503) }]);
        assert_eq!(p(r#"{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_streaming"}"#), [Event::TurnDone { error: None, cost: 0.0, down: None }]);
        assert!(matches!(&p(r#"{"type":"control_request","request_id":"q","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}"#)[..], [Event::Ask(a)] if a.id == "q" && a.tool == "Bash"));
        assert!(matches!(&p(r#"{"type":"control_response","response":{"subtype":"success","request_id":"3:get_usage","response":{"a":1}}}"#)[..], [Event::Reply(k, _)] if k == "get_usage"));
        assert!(p(r#"{"type":"something_new"}"#).is_empty());
    }

    #[test]
    fn shows_edits_as_a_diff() {
        assert_eq!(tool_body(&json!({"file_path": "a", "old_string": "x\ny", "new_string": "z"})), "-x\n-y\n+z");
        assert_eq!(tool_body(&json!({"command": "rm -rf build && make"})), "rm -rf build && make");
        assert_eq!(tool_detail(&json!({"command": "字".repeat(200)})).chars().count(), 161);
    }

    #[cfg(unix)]
    #[test]
    fn counts_child_processes() {
        let mut c = Command::new("sleep").arg("5").spawn().unwrap();
        let me = std::process::id();
        assert!(parents().contains(&(c.id(), me)));
        assert!(memory_tree(me) > memory(c.id()));
        let _ = c.kill();
        let _ = c.wait();
    }
}
