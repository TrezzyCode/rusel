//! Lets Claude Code use services that speak OpenAI's API (experimental). Claude Code talks to this
//! small server on this computer as if it were Anthropic; it asks the service in OpenAI's format and
//! turns the answer back while it arrives. It runs only once a line needs it.
//! A service that speaks Anthropic's format but knows only its older way to ask for thinking is
//! reached through here too: everything passes unchanged except that.
//! What Claude Code expects: https://code.claude.com/docs/en/llm-gateway-protocol
use crate::i18n::tr;
use crate::lines::Line;
use crate::net::{self, Part};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// How a line is spoken to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Api {
    #[default]
    Claude,
    /// OpenAI's Chat Completions, which most other services copy.
    Chat,
    /// OpenAI's Responses. Its own newest models use tools only here.
    Responses,
}

/// The longest message taken from Claude Code.
const MOST: usize = 64 << 20;
/// Claude Code gives up on a silent answer, so it hears something this often.
const PING: Duration = Duration::from_secs(8);
/// Seconds a model may think without sending anything.
const WAIT: u32 = 600;
/// Marks a thinking block written here. Real ones carry Anthropic's signature instead.
const MARK: &str = "rusel:";

struct Target {
    id: String,
    url: String,
    key: String,
    x_key: bool,
    /// Headers the service wants besides.
    more: Vec<(String, String)>,
    api: Api,
    /// Stands in for Claude's names, on a line without Claude.
    model: Option<String>,
    /// What this service turned down before, as "model what".
    learned: Mutex<BTreeSet<String>>,
}

struct Bridge {
    port: u16,
    token: String,
    lines: Mutex<BTreeMap<String, Arc<Target>>>,
}

static BRIDGE: OnceLock<Bridge> = OnceLock::new();
static OPENING: Mutex<()> = Mutex::new(());

fn target(l: &Line, key: &str) -> Target {
    Target { id: l.id.clone(), url: l.at(""), key: key.into(), x_key: l.x_key, more: l.headers.clone(), api: l.api, model: l.foreign().then(|| l.main()), learned: Default::default() }
}

/// Makes a line reachable for Claude Code. Gives the address and the key to use there.
pub fn open(l: &Line, key: &str) -> io::Result<(String, String)> {
    let _one = OPENING.lock().unwrap();
    let b = match BRIDGE.get() {
        Some(b) => b,
        None => {
            let door = TcpListener::bind("127.0.0.1:0")?;
            // Other programs on this computer can reach the port, so it asks for a word only Claude Code gets.
            let dice = RandomState::new();
            let token = (0..4).map(|n| format!("{:016x}", dice.hash_one(n))).collect();
            let b = BRIDGE.get_or_init(|| Bridge { port: door.local_addr().map_or(0, |a| a.port()), token, lines: Default::default() });
            std::thread::spawn(move || {
                for c in door.incoming().flatten() {
                    std::thread::spawn(move || {
                        let _ = serve(c, BRIDGE.get().unwrap());
                    });
                }
            });
            b
        }
    };
    let mut all = b.lines.lock().unwrap();
    let new = target(l, key);
    if !all.get(&l.id).is_some_and(|t| (&t.url, &t.key, t.x_key, t.api, &t.model) == (&new.url, &new.key, new.x_key, new.api, &new.model)) {
        all.insert(l.id.clone(), Arc::new(new));
    }
    Ok((format!("http://127.0.0.1:{}/{}", b.port, l.id), b.token.clone()))
}

/// Forgets a line and its key.
pub fn close(id: &str) {
    if let Some(b) = BRIDGE.get() {
        b.lines.lock().unwrap().remove(id);
    }
}

/// One question in Anthropic's format, answered whole. For testing a line.
pub fn once(l: &Line, key: &str, ask: &Value) -> Result<(u16, Value), String> {
    let t = target(l, key);
    Ok(match call(&t, ask) {
        Ok(c) => match whole(&t, c, ask) {
            Ok(v) => (200, v),
            Err((s, e)) => (s, e),
        },
        Err((0, e)) => return Err(e["error"]["message"].as_str().unwrap_or("").into()),
        Err((s, e)) => (s, e),
    })
}

// ---- the small server ----

fn serve(c: TcpStream, b: &Bridge) -> io::Result<()> {
    c.set_nodelay(true)?;
    c.set_read_timeout(Some(Duration::from_secs(60)))?;
    let mut r = BufReader::new(c.try_clone()?);
    let mut line = String::new();
    let mut next = |r: &mut BufReader<TcpStream>| -> io::Result<String> {
        line.clear();
        r.by_ref().take(1 << 16).read_line(&mut line)?;
        Ok(line.trim_end().to_string())
    };
    let first = next(&mut r)?;
    let mut words = first.split(' ');
    let (verb, full) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let path = full.split('?').next().unwrap_or("");
    let (mut len, mut chunked, mut known) = (0usize, false, false);
    let mut own = vec![];
    for _ in 0..200 {
        let h = next(&mut r)?;
        if h.is_empty() {
            break;
        }
        let Some((k, v)) = h.split_once(':') else { continue };
        let v = v.trim();
        match k.to_ascii_lowercase().as_str() {
            "content-length" => len = v.parse().unwrap_or(usize::MAX),
            "transfer-encoding" => chunked = v.to_ascii_lowercase().contains("chunked"),
            "authorization" => known |= v.strip_prefix("Bearer ") == Some(&b.token),
            "x-api-key" => known |= v == b.token,
            "anthropic-version" | "anthropic-beta" => own.push((k.to_string(), v.to_string())),
            "expect" => c.try_clone()?.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?,
            _ => {}
        }
    }
    if verb == "HEAD" {
        return (&c).write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    if !known {
        return whole_reply(&c, 401, &wrong(401, "Rusel: wrong token"));
    }
    let mut body = vec![];
    if chunked {
        loop {
            let n = usize::from_str_radix(next(&mut r)?.split(';').next().unwrap_or("").trim(), 16).map_err(io::Error::other)?;
            if n == 0 {
                break;
            }
            if body.len() + n > MOST {
                return whole_reply(&c, 413, &wrong(413, "request too large"));
            }
            let at = body.len();
            body.resize(at + n, 0);
            r.read_exact(&mut body[at..])?;
            next(&mut r)?;
        }
    } else {
        if len > MOST {
            return whole_reply(&c, 413, &wrong(413, "request too large"));
        }
        body.resize(len, 0);
        r.read_exact(&mut body)?;
    }
    let (id, what) = path.trim_start_matches('/').split_once('/').unwrap_or(("", ""));
    let t = b.lines.lock().unwrap().get(id).cloned();
    match (verb, what, t) {
        ("GET" | "POST", _, Some(t)) if t.api == Api::Claude => pass(&c, &t, full.trim_start_matches('/').split_once("/v1/").map_or("", |x| x.1), own, &body),
        ("GET", "v1/models", Some(_)) => whole_reply(&c, 200, &json!({"data": []})),
        ("POST", "v1/messages", Some(t)) => {
            let Ok(ask) = serde_json::from_slice::<Value>(&body) else { return whole_reply(&c, 400, &wrong(400, "not JSON")) };
            drop(body);
            let got = match call(&t, &ask) {
                Ok(g) => g,
                Err((s, e)) => return whole_reply(&c, if s == 0 { 502 } else { s }, &e),
            };
            if ask["stream"] == true {
                stream_reply(&c, &t, got, &ask)
            } else {
                match whole(&t, got, &ask) {
                    Ok(v) => whole_reply(&c, 200, &v),
                    Err((s, e)) => whole_reply(&c, s, &e),
                }
            }
        }
        // Counting tokens is among these; Claude Code then estimates.
        _ => whole_reply(&c, 404, &wrong(404, "not found")),
    }
}

/// Hands a request in Anthropic's format on, and the answer back as it comes.
fn pass(mut c: &TcpStream, t: &Target, what: &str, own: Vec<(String, String)>, body: &[u8]) -> io::Result<()> {
    let mut ask = if body.is_empty() { Value::Null } else {
        let Ok(v) = serde_json::from_slice(body) else { return whole_reply(c, 400, &wrong(400, "not JSON")) };
        v
    };
    older_thinking(&mut ask);
    let model = ask["model"].as_str().unwrap_or("").to_string();
    let note = |f: &str| format!("{model}\n{f}");
    for f in ["thinking", "output_config", "context_management"] {
        if t.learned.lock().unwrap().contains(&note(f)) { leave_out(&mut ask, f) }
    }
    let mut head = own;
    head.push(if t.x_key { ("x-api-key".into(), t.key.clone()) } else { ("Authorization".into(), format!("Bearer {}", t.key)) });
    head.push(("Content-Type".into(), "application/json".into()));
    head.extend(t.more.iter().cloned());
    let mut new = vec![];
    loop {
        let (rx, status) = match send(format!("{}{what}", t.url), head.clone(), (!ask.is_null()).then(|| ask.to_string())) {
            Ok(x) => x,
            Err(e) => return whole_reply(c, 502, &wrong(502, &e)),
        };
        if status != 200 {
            let said = rest(&rx);
            let text = complaint(&said).0;
            // The service may not know other new things either.
            let f = ["thinking", "output_config", "context_management"].into_iter().find(|f| !ask[*f].is_null() && blames(&text, f));
            if let Some(f) = f.filter(|_| matches!(status, 400 | 422)) {
                leave_out(&mut ask, f);
                new.push(note(f));
                continue;
            }
            let status = if (400..600).contains(&status) { status as u16 } else { 502 };
            return whole_reply(c, status, &serde_json::from_slice(&said).ok().filter(|v: &Value| v["error"].is_object()).unwrap_or_else(|| wrong(status, &text)));
        }
        t.learned.lock().unwrap().extend(new);
        let kind = if ask["stream"] == true { "text/event-stream" } else { "application/json" };
        write!(c, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n")?;
        // An answer that breaks off gets no proper end, so Claude Code notices. Windows reports some of
        // those as finished, so a stream also has to have said its last word.
        let (mut tail, last) = (vec![], b"message_stop");
        let mut over = ask["stream"] != true;
        while let Ok(m) = rx.recv() {
            match m {
                Msg::Bytes(b) if !b.is_empty() => {
                    if !over {
                        tail.extend_from_slice(&b);
                        over = tail.windows(last.len()).any(|w| w == last);
                        tail.drain(..tail.len().saturating_sub(last.len()));
                    }
                    write!(c, "{:x}\r\n", b.len())?;
                    c.write_all(&b)?;
                    c.write_all(b"\r\n")?;
                }
                Msg::End(Ok(())) if over => return c.write_all(b"0\r\n\r\n"),
                Msg::End(_) => break,
                _ => {}
            }
        }
        return Ok(());
    }
}

/// Claude Code asks every model it does not know for `adaptive` thinking, which only new services
/// understand. The older form needs a limit; half of the answer's length leaves room for the answer.
fn older_thinking(ask: &mut Value) {
    if ask["thinking"]["type"] != "adaptive" { return }
    let most = ask["max_tokens"].as_u64().unwrap_or(0) / 2;
    if most >= 1024 { ask["thinking"] = json!({"type": "enabled", "budget_tokens": most}) } else { leave_out(ask, "thinking") }
}

fn leave_out(ask: &mut Value, what: &str) {
    let Some(o) = ask.as_object_mut() else { return };
    o.remove(what);
    // It says what to do with old thinking, which is an error without any.
    if what == "thinking" { o.remove("context_management"); }
}

/// Whether a complaint is about this part of a request, however the service spells it.
fn blames(what: &str, part: &str) -> bool {
    let plain = |t: &str| t.to_lowercase().replace(['_', ' '], "");
    let w = plain(what);
    w.contains(&plain(part)) || part == "output_config" && w.contains("effort")
}

/// Whether an error says that the service knows thinking only in its older form.
pub fn wants_older_thinking(error: &str) -> bool {
    let w = error.to_lowercase();
    w.contains("thinking") && w.contains("type") && (w.contains("adaptive") || w.contains("enabled"))
}

fn whole_reply(mut c: &TcpStream, status: u16, v: &Value) -> io::Result<()> {
    let t = v.to_string();
    write!(c, "HTTP/1.1 {status} -\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{t}", t.len())
}

fn stream_reply(mut c: &TcpStream, t: &Target, got: Call, ask: &Value) -> io::Result<()> {
    c.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n")?;
    let mut send = |all: Vec<Value>| -> io::Result<()> {
        if all.is_empty() {
            return Ok(());
        }
        let t: String = all.iter().map(|v| format!("event: {}\ndata: {v}\n\n", v["type"].as_str().unwrap_or(""))).collect();
        write!(c, "{:x}\r\n{t}\r\n", t.len())
    };
    let mut turn = Turn::new(t, ask, got.names);
    // Leaving early drops the channel, and with it the request to the service.
    while !turn.over {
        match got.rx.recv_timeout(PING) {
            Ok(m) => turn.take(m),
            Err(RecvTimeoutError::Timeout) => turn.out.push(json!({"type": "ping"})),
            Err(RecvTimeoutError::Disconnected) => turn.take(Msg::End(Ok(()))),
        }
        send(std::mem::take(&mut turn.out))?;
    }
    c.write_all(b"0\r\n\r\n")
}

/// The same events put together, for a question that did not ask for a stream.
fn whole(t: &Target, got: Call, ask: &Value) -> Result<Value, (u16, Value)> {
    let mut turn = Turn::new(t, ask, got.names);
    while !turn.over {
        turn.take(got.rx.recv().unwrap_or(Msg::End(Ok(()))));
    }
    let (mut all, mut content, mut args) = (Value::Null, vec![], String::new());
    for v in turn.out {
        match v["type"].as_str().unwrap_or("") {
            "message_start" => all = v["message"].clone(),
            "content_block_start" => {
                content.push(v["content_block"].clone());
                args.clear();
            }
            "content_block_delta" => {
                let (d, b) = (&v["delta"], content.last_mut().unwrap());
                for k in ["text", "thinking", "signature"] {
                    if let Some(s) = d[k].as_str() {
                        b[k] = format!("{}{s}", b[k].as_str().unwrap_or("")).into();
                    }
                }
                if let Some(s) = d["partial_json"].as_str() {
                    args += s;
                    b["input"] = serde_json::from_str(&args).unwrap_or(json!({}));
                }
            }
            "message_delta" => {
                all["stop_reason"] = v["delta"]["stop_reason"].clone();
                all["usage"] = v["usage"].clone();
            }
            "error" => return Err((502, v)),
            _ => {}
        }
    }
    all["content"] = content.into();
    Ok(all)
}

/// An error as Anthropic writes it.
fn wrong(status: u16, what: &str) -> Value {
    let kind = match status {
        400 | 413 | 422 => "invalid_request_error",
        401 => "authentication_error",
        402 => "billing_error",
        403 => "permission_error",
        404 => "not_found_error",
        429 => "rate_limit_error",
        529 => "overloaded_error",
        _ => "api_error",
    };
    json!({"type": "error", "error": {"type": kind, "message": what}})
}

// ---- asking the service ----

enum Msg {
    Status(u32),
    Bytes(Vec<u8>),
    End(Result<(), String>),
}

struct Call {
    rx: Receiver<Msg>,
    names: BTreeMap<String, String>,
}

/// Starts the request and waits until the service agrees to answer. A service that turns down a
/// detail is asked again without it.
fn call(t: &Target, ask: &Value) -> Result<Call, (u16, Value)> {
    let model = model(t, ask);
    let (mut body, names) = if t.api == Api::Responses { responses(t, ask, &model) } else { chat(t, ask, &model) };
    let known: Vec<String> = t.learned.lock().unwrap().iter().filter_map(|l| l.split_once('\n').filter(|l| l.0 == model).map(|l| l.1.to_string())).collect();
    known.iter().for_each(|k| loosen(&mut body, k));
    let url = format!("{}{}", t.url, if t.api == Api::Responses { "responses" } else { "chat/completions" });
    let mut new = vec![];
    loop {
        let head = [("Authorization", format!("Bearer {}", t.key)), ("Content-Type", "application/json".into()), ("Accept", "text/event-stream".into())];
        let (rx, status) = send(url.clone(), head.map(|(k, v)| (k.to_string(), v)).into(), Some(body.to_string())).map_err(|e| (0, wrong(502, &e)))?;
        if status == 200 {
            t.learned.lock().unwrap().extend(new.iter().map(|n| format!("{model}\n{n}")));
            return Ok(Call { rx, names });
        }
        let (what, code) = complaint(&rest(&rx));
        if matches!(status, 400 | 422) {
            if let Some(f) = remedy(&body, &what).filter(|f| !new.contains(f)) {
                loosen(&mut body, f);
                new.push(f);
                continue;
            }
        }
        let status = match status {
            // Out of money, not too fast: trying again would not help.
            429 if code == "insufficient_quota" => 402,
            400..=599 => status as u16,
            _ => 502,
        };
        return Err((status, wrong(status, &explain(&what.replace(&t.key, "…"), &code))));
    }
}

/// Starts a request and waits for the first sign of an answer. What follows arrives over the channel;
/// dropping it ends the request.
fn send(url: String, head: Vec<(String, String)>, text: Option<String>) -> Result<(Receiver<Msg>, u32), String> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let head: Vec<_> = head.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let end = net::stream(&url, &head, text.as_deref(), WAIT, &mut |p| {
            tx.send(match p {
                Part::Status(s) => Msg::Status(s),
                Part::Bytes(b) => Msg::Bytes(b.to_vec()),
            }).is_ok()
        });
        let _ = tx.send(Msg::End(end));
    });
    match rx.recv() {
        Ok(Msg::Status(s)) => Ok((rx, s)),
        Ok(Msg::End(Err(e))) => Err(e),
        _ => Err(tr("没有回应").into()),
    }
}

/// The body of an error, as far as it is of interest.
fn rest(rx: &Receiver<Msg>) -> Vec<u8> {
    let mut said = vec![];
    while let Ok(Msg::Bytes(b)) = rx.recv() {
        said.extend(b);
        if said.len() > 1 << 18 {
            break;
        }
    }
    said
}

/// What an error says and its code, in the shapes services use.
fn complaint(body: &[u8]) -> (String, String) {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let v = if v.is_array() { &v[0] } else { &v };
    let e = &v["error"];
    let text = e["message"].as_str().or(e.as_str()).or(v["message"].as_str()).or(v["detail"].as_str());
    let text = text.map_or_else(|| String::from_utf8_lossy(body).chars().take(300).collect(), str::to_string);
    (text, e["code"].as_str().or(e["type"].as_str()).unwrap_or("").into())
}

/// Claude Code shortens a conversation that is too long, but only when told in words it knows.
fn explain(what: &str, code: &str) -> String {
    let w = what.to_lowercase();
    let long = code == "context_length_exceeded" || ["context length", "context window", "maximum context", "too many tokens", "prompt is too long", "input is too long", "input token count"].iter().any(|s| w.contains(s));
    if long { format!("capability_rejected: prompt_too_long (prompt is too long) {what}") } else { what.into() }
}

/// Which detail a service complained about, if leaving it out may help.
fn remedy(body: &Value, what: &str) -> Option<&'static str> {
    let w = what.to_lowercase();
    let has = |k: &str| !body[k].is_null();
    let says = |all: &[&str]| all.iter().any(|s| w.contains(s));
    if has("messages") && says(&["reasoning_content"]) { return Some("thoughts") }
    if has("max_tokens") && says(&["max_completion_tokens"]) { return Some("rename") }
    if (has("max_tokens") || has("max_completion_tokens") || has("max_output_tokens")) && says(&["max_tokens", "max_completion_tokens", "max_output_tokens", "output tokens", "completion tokens", "in the completion"]) { return Some("max") }
    if has("stream_options") && says(&["stream_options", "include_usage"]) { return Some("usage") }
    if !body["reasoning"]["summary"].is_null() && says(&["summary", "summaries"]) { return Some("summary") }
    if has("include") && says(&["encrypted", "include"]) { return Some("include") }
    if has("reasoning") && says(&["effort", "reasoning"]) { return Some("reasoning") }
    None
}

fn loosen(body: &mut Value, what: &str) {
    // Claude Code drops old thinking when the model changes, but some services miss it.
    if what == "thoughts" {
        return body["messages"].as_array_mut().into_iter().flatten().filter(|m| m["role"] == "assistant" && m["reasoning_content"].is_null()).for_each(|m| m["reasoning_content"] = "".into());
    }
    let Some(b) = body.as_object_mut() else { return };
    let mut drop = |k: &str| b.remove(k);
    match what {
        "rename" => {
            if let Some(n) = drop("max_tokens") {
                b.insert("max_completion_tokens".into(), n);
            }
        }
        "max" => ["max_tokens", "max_completion_tokens", "max_output_tokens"].iter().for_each(|k| { drop(k); }),
        "usage" => { drop("stream_options"); }
        "include" => { drop("include"); }
        "reasoning" => { drop("reasoning"); }
        "summary" => { b.get_mut("reasoning").and_then(|r| r.as_object_mut()).map(|r| r.remove("summary")); }
        _ => {}
    }
}

/// Some of Claude Code's own small jobs ask for a Claude model by name, which this service lacks.
fn model(t: &Target, ask: &Value) -> String {
    let m = ask["model"].as_str().unwrap_or("");
    match &t.model {
        Some(own) if m.is_empty() || m.contains("claude") => own.clone(),
        _ => m.trim_end_matches("[1m]").into(),
    }
}

/// OpenAI allows 64 characters of a few kinds in a tool's name.
fn short(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    if n.len() <= 64 {
        return n;
    }
    let sum = name.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{}_{:08x}", &n[..55], sum as u32)
}

/// Tools as (short name, description, schema), and the way back from short names. Tools that run at
/// Anthropic have no schema and are left out.
fn tools(ask: &Value) -> (Vec<(String, Value, Value)>, BTreeMap<String, String>) {
    let mut names = BTreeMap::new();
    let all = ask["tools"].as_array().into_iter().flatten().filter(|t| t["input_schema"].is_object()).map(|t| {
        let name = t["name"].as_str().unwrap_or("");
        let mut s = t["input_schema"].clone();
        s.as_object_mut().unwrap().remove("$schema");
        names.insert(short(name), name.to_string());
        (short(name), t["description"].clone(), s)
    }).collect();
    (all, names)
}

fn texts(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        _ => v.as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n\n"),
    }
}

/// The instructions, without the line Claude Code adds for Anthropic's billing. It changes every
/// time, which would keep the service from reusing what it has read.
fn system(ask: &Value) -> String {
    match &ask["system"] {
        Value::Array(a) => a.iter().filter_map(|b| b["text"].as_str()).filter(|t| !t.starts_with("x-anthropic-billing-header")).collect::<Vec<_>>().join("\n\n"),
        v => texts(v),
    }
}

/// A message's content as blocks.
fn blocks(m: &Value) -> Vec<Value> {
    match &m["content"] {
        Value::String(s) => vec![json!({"type": "text", "text": s})],
        Value::Array(a) => a.clone(),
        _ => vec![],
    }
}

/// An address OpenAI accepts for a picture or a PDF.
fn link(b: &Value) -> String {
    let s = &b["source"];
    match s["url"].as_str() {
        Some(u) => u.into(),
        None => format!("data:{};base64,{}", s["media_type"].as_str().unwrap_or(""), s["data"].as_str().unwrap_or("")),
    }
}

/// What was kept in a thinking block written here for this line.
fn kept(t: &Target, b: &Value) -> Option<Value> {
    let (line, v) = b["signature"].as_str()?.strip_prefix(MARK)?.split_once(':')?;
    if line == t.id { serde_json::from_str(v).ok() } else { None }
}

fn chat(t: &Target, ask: &Value, model: &str) -> (Value, BTreeMap<String, String>) {
    let mut out = vec![];
    let sys = system(ask);
    if !sys.is_empty() {
        out.push(json!({"role": "system", "content": sys}));
    }
    let google = t.url.contains("generativelanguage.googleapis.com");
    for m in ask["messages"].as_array().into_iter().flatten() {
        let all = blocks(m);
        if m["role"] == "assistant" {
            let (mut text, mut calls, mut v) = (vec![], vec![], json!({"role": "assistant"}));
            let mut extra = BTreeMap::new();
            for b in &all {
                match b["type"].as_str().unwrap_or("") {
                    "text" => text.push(b["text"].as_str().unwrap_or("")),
                    "thinking" => {
                        let k = kept(t, b).unwrap_or(Value::Null);
                        // Services that show their thinking want it back under the same name.
                        if let Some(f) = k["field"].as_str() {
                            v[f] = b["thinking"].clone();
                        }
                        if let Some(id) = k["call"].as_str() {
                            extra.insert(id.to_string(), k["extra"].clone());
                        }
                    }
                    "tool_use" => {
                        let id = b["id"].as_str().unwrap_or("");
                        let mut c = json!({"id": id, "type": "function", "function": {"name": short(b["name"].as_str().unwrap_or("")), "arguments": b["input"].to_string()}});
                        if let Some(e) = extra.remove(id) {
                            c["extra_content"] = e;
                        } else if google && calls.is_empty() {
                            // Gemini wants its signature on the first call; this stands in for one it did not write.
                            c["extra_content"] = json!({"google": {"thought_signature": "skip_thought_signature_validator"}});
                        }
                        calls.push(c);
                    }
                    _ => {}
                }
            }
            v["content"] = if text.is_empty() { Value::Null } else { text.join("\n\n").into() };
            if text.is_empty() && calls.is_empty() {
                continue;
            }
            if !calls.is_empty() {
                v["tool_calls"] = calls.into();
            }
            out.push(v);
            continue;
        }
        // Results come right after the calls they answer; pictures in them follow as a message.
        let (mut parts, mut seen) = (vec![], false);
        let mut add = |b: &Value, parts: &mut Vec<Value>| match b["type"].as_str().unwrap_or("") {
            "text" => parts.push(json!({"type": "text", "text": b["text"]})),
            "image" => {
                seen = true;
                parts.push(json!({"type": "image_url", "image_url": {"url": link(b)}}));
            }
            "document" if b["source"]["type"] == "text" => parts.push(json!({"type": "text", "text": b["source"]["data"]})),
            "document" => {
                seen = true;
                parts.push(json!({"type": "file", "file": {"filename": b["title"].as_str().unwrap_or("file.pdf"), "file_data": link(b)}}));
            }
            _ => {}
        };
        for b in &all {
            if b["type"] == "tool_result" {
                out.push(json!({"role": "tool", "tool_call_id": b["tool_use_id"], "content": texts(&b["content"])}));
                b["content"].as_array().into_iter().flatten().filter(|x| x["type"] != "text").for_each(|x| add(x, &mut parts));
            } else {
                add(b, &mut parts);
            }
        }
        if parts.is_empty() {
            continue;
        }
        let words = parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n\n");
        let words = if m["role"] == "system" { format!("<system-reminder>\n{words}\n</system-reminder>") } else { words };
        // Plain text is what every service understands.
        out.push(json!({"role": "user", "content": if seen { Value::Array(parts) } else { words.into() }}));
    }
    let mut v = json!({"model": model, "messages": out, "stream": true, "stream_options": {"include_usage": true}});
    if ask["max_tokens"].is_u64() {
        v["max_tokens"] = ask["max_tokens"].clone();
    }
    if ask["stop_sequences"].as_array().is_some_and(|s| !s.is_empty()) {
        v["stop"] = ask["stop_sequences"].clone();
    }
    let (all, names) = tools(ask);
    if !all.is_empty() {
        v["tools"] = all.into_iter().map(|(n, d, s)| json!({"type": "function", "function": {"name": n, "description": d, "parameters": s}})).collect();
        v["tool_choice"] = choice(ask, |n| json!({"type": "function", "function": {"name": n}}));
    }
    (v, names)
}

fn choice(ask: &Value, one: impl Fn(String) -> Value) -> Value {
    let c = &ask["tool_choice"];
    match c["type"].as_str() {
        Some("any") => "required".into(),
        Some("none") => "none".into(),
        Some("tool") => one(short(c["name"].as_str().unwrap_or(""))),
        _ => "auto".into(),
    }
}

fn responses(t: &Target, ask: &Value, model: &str) -> (Value, BTreeMap<String, String>) {
    let part = |b: &Value| match b["type"].as_str().unwrap_or("") {
        "text" => Some(json!({"type": "input_text", "text": b["text"]})),
        "image" => Some(json!({"type": "input_image", "image_url": link(b)})),
        "document" if b["source"]["type"] == "text" => Some(json!({"type": "input_text", "text": b["source"]["data"]})),
        "document" => Some(json!({"type": "input_file", "filename": b["title"].as_str().unwrap_or("file.pdf"), "file_data": link(b)})),
        _ => None,
    };
    let mut out = vec![];
    for m in ask["messages"].as_array().into_iter().flatten() {
        let role = m["role"].as_str().unwrap_or("user");
        let mut parts = vec![];
        for b in blocks(m) {
            match (role, b["type"].as_str().unwrap_or("")) {
                ("assistant", "text") => out.push(json!({"role": "assistant", "content": [{"type": "output_text", "text": b["text"]}]})),
                ("assistant", "thinking") => out.extend(kept(t, &b).map(|mut k| k["item"].take()).filter(|i| i.is_object())),
                ("assistant", "tool_use") => out.push(json!({"type": "function_call", "call_id": b["id"], "name": short(b["name"].as_str().unwrap_or("")), "arguments": b["input"].to_string()})),
                (_, "tool_result") => {
                    let plain = b["content"].as_array().is_none_or(|a| a.iter().all(|x| x["type"] == "text"));
                    let o: Value = if plain { texts(&b["content"]).into() } else { b["content"].as_array().unwrap().iter().filter_map(part).collect() };
                    out.push(json!({"type": "function_call_output", "call_id": b["tool_use_id"], "output": o}));
                }
                _ => parts.extend(part(&b)),
            }
        }
        if !parts.is_empty() {
            out.push(json!({"role": if role == "system" { "developer" } else { "user" }, "content": parts}));
        }
    }
    let mut v = json!({"model": model, "input": out, "stream": true, "store": false, "include": ["reasoning.encrypted_content"], "reasoning": {"summary": "auto"}});
    let sys = system(ask);
    if !sys.is_empty() {
        v["instructions"] = sys.into();
    }
    if let Some(n) = ask["max_tokens"].as_u64() {
        v["max_output_tokens"] = n.max(16).into();
    }
    if let Some(e) = ask["output_config"]["effort"].as_str() {
        v["reasoning"]["effort"] = e.into();
    }
    let (all, names) = tools(ask);
    if !all.is_empty() {
        v["tools"] = all.into_iter().map(|(n, d, s)| json!({"type": "function", "name": n, "description": d, "parameters": s, "strict": false})).collect();
        v["tool_choice"] = choice(ask, |n| json!({"type": "function", "name": n}));
    }
    (v, names)
}

// ---- turning the answer back ----

#[derive(Default)]
struct Tool {
    at: u64,
    id: String,
    name: String,
    args: String,
    extra: Value,
}

/// One answer on its way: takes OpenAI's pieces, leaves Anthropic's events in `out`.
struct Turn {
    out: Vec<Value>,
    over: bool,
    line: String,
    responses: bool,
    names: BTreeMap<String, String>,
    buf: Vec<u8>,
    /// Blocks begun, and what is open: "text" or "thinking".
    count: u64,
    open: &'static str,
    /// The field a service shows its thinking in.
    field: &'static str,
    /// Calls are held back until they are complete: services mix the pieces of several.
    calls: Vec<Tool>,
    stop: Option<&'static str>,
    usage: Value,
    any: bool,
}

impl Turn {
    fn new(t: &Target, ask: &Value, names: BTreeMap<String, String>) -> Self {
        let model = model(t, ask);
        let id = format!("msg_{:016x}", RandomState::new().hash_one(0));
        let usage = json!({"input_tokens": 0, "output_tokens": 0, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0});
        let start = json!({"type": "message_start", "message": {"id": id, "type": "message", "role": "assistant", "model": model, "content": [], "stop_reason": null, "stop_sequence": null, "usage": usage}});
        Self {
            out: vec![start], over: false, line: t.id.clone(), responses: t.api == Api::Responses, names, buf: vec![], count: 0, open: "", field: "", calls: vec![],
            stop: None, usage, any: false,
        }
    }

    fn take(&mut self, m: Msg) {
        match m {
            Msg::Status(_) => {}
            Msg::Bytes(b) => {
                self.buf.extend(b);
                while let Some(n) = self.buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = self.buf.drain(..=n).collect();
                    self.line(&line);
                    if self.over {
                        return;
                    }
                }
                if self.buf.len() > MOST {
                    self.fail("the answer is too long");
                }
            }
            Msg::End(r) => {
                let rest = std::mem::take(&mut self.buf);
                self.line(&rest);
                // A service that ignores "stream" sends one plain answer.
                if !self.any {
                    if let Ok(mut v) = serde_json::from_slice::<Value>(&rest) {
                        if let Some(c) = v["choices"][0].as_object_mut() {
                            if let Some(m) = c.remove("message") {
                                c.insert("delta".into(), m);
                            }
                        }
                        self.piece(&v);
                    }
                }
                if self.over {
                } else if self.stop.is_some() {
                    self.finish();
                } else {
                    self.fail(&r.err().unwrap_or_else(|| tr("回答没有结束，连接就断了").into()));
                }
            }
        }
    }

    fn line(&mut self, l: &[u8]) {
        let l = l.trim_ascii();
        let Some(d) = l.strip_prefix(b"data:").map(|d| d.trim_ascii()) else { return };
        if d == b"[DONE]" {
            if self.stop.is_none() && (self.count > 0 || !self.calls.is_empty()) {
                self.stop = Some("end_turn");
            }
            if self.stop.is_some() { self.finish() } else { self.fail(tr("对方没有给出回答")) }
        } else if let Ok(v) = serde_json::from_slice(d) {
            self.any = true;
            self.piece(&v);
        }
    }

    fn piece(&mut self, v: &Value) {
        if self.responses { self.response(v) } else { self.choice(v) }
    }

    fn choice(&mut self, v: &Value) {
        if !v["error"].is_null() {
            let (what, code) = complaint(v.to_string().as_bytes());
            return self.fail(&explain(&what, &code));
        }
        let u = &v["usage"];
        if u.is_object() {
            let cached = u["prompt_tokens_details"]["cached_tokens"].as_u64().or(u["prompt_cache_hit_tokens"].as_u64()).unwrap_or(0);
            self.count_tokens(&u["prompt_tokens"], cached, &u["completion_tokens"]);
        }
        let c = &v["choices"][0];
        let d = &c["delta"];
        for f in ["reasoning_content", "reasoning"] {
            if let Some(t) = d[f].as_str().filter(|t| !t.is_empty()) {
                self.field = f;
                self.say("thinking", t);
                break;
            }
        }
        for f in ["content", "refusal"] {
            if let Some(t) = d[f].as_str().filter(|t| !t.is_empty()) {
                self.say("text", t);
            }
        }
        for (i, t) in d["tool_calls"].as_array().into_iter().flatten().enumerate() {
            let id = t["id"].as_str().unwrap_or("");
            // Some services leave the number out, or give every call the same one.
            let at = t["index"].as_u64().unwrap_or(i as u64);
            let found = self.calls.iter().rposition(|c| c.at == at && (id.is_empty() || c.id == id || c.id.is_empty()));
            let n = found.unwrap_or_else(|| {
                self.calls.push(Tool { at, ..Default::default() });
                self.calls.len() - 1
            });
            let c = &mut self.calls[n];
            if c.id.is_empty() { c.id = id.into() }
            if c.name.is_empty() { c.name = t["function"]["name"].as_str().unwrap_or("").into() }
            match &t["function"]["arguments"] {
                Value::String(s) => c.args += s,
                Value::Null => {}
                v => c.args = v.to_string(),
            }
            if !t["extra_content"].is_null() { c.extra = t["extra_content"].clone() }
        }
        if let Some(r) = c["finish_reason"].as_str() {
            self.stop = Some(match r {
                "length" => "max_tokens",
                "content_filter" => "refusal",
                _ => "end_turn",
            });
        }
    }

    fn response(&mut self, v: &Value) {
        match v["type"].as_str().unwrap_or("") {
            "response.output_text.delta" | "response.refusal.delta" => self.say("text", v["delta"].as_str().unwrap_or("")),
            "response.reasoning_summary_text.delta" => self.say("thinking", v["delta"].as_str().unwrap_or("")),
            // A summary comes in parts, each a paragraph.
            "response.reasoning_summary_part.added" if self.open == "thinking" => self.say("thinking", "\n\n"),
            "response.output_item.done" => {
                let i = &v["item"];
                match i["type"].as_str().unwrap_or("") {
                    "function_call" => self.calls.push(Tool { id: i["call_id"].as_str().unwrap_or("").into(), name: i["name"].as_str().unwrap_or("").into(), args: i["arguments"].as_str().unwrap_or("").into(), ..Default::default() }),
                    "reasoning" if i["encrypted_content"].is_string() => {
                        self.begin("thinking");
                        // It is wanted back unread in the next question.
                        self.sign(json!({"item": {"type": "reasoning", "id": i["id"], "summary": [], "encrypted_content": i["encrypted_content"]}}));
                        self.end();
                    }
                    "reasoning" => self.end(),
                    _ => {}
                }
            }
            t @ ("response.completed" | "response.incomplete") => {
                let r = &v["response"];
                let u = &r["usage"];
                self.count_tokens(&u["input_tokens"], u["input_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0), &u["output_tokens"]);
                self.stop = Some(match r["incomplete_details"]["reason"].as_str() {
                    Some("content_filter") => "refusal",
                    _ if t == "response.incomplete" => "max_tokens",
                    _ => "end_turn",
                });
                self.finish();
            }
            "response.failed" => {
                let (what, code) = complaint(v["response"].to_string().as_bytes());
                self.fail(&explain(&what, &code));
            }
            "error" => {
                let (what, code) = complaint(v.to_string().as_bytes());
                self.fail(&explain(&what, if code.is_empty() { v["code"].as_str().unwrap_or("") } else { &code }));
            }
            _ => {}
        }
    }

    fn count_tokens(&mut self, all: &Value, cached: u64, out: &Value) {
        self.usage["input_tokens"] = all.as_u64().unwrap_or(0).saturating_sub(cached).into();
        self.usage["cache_read_input_tokens"] = cached.into();
        self.usage["output_tokens"] = out.as_u64().unwrap_or(0).into();
    }

    fn begin(&mut self, kind: &'static str) {
        if self.open == kind {
            return;
        }
        self.end();
        let b = if kind == "text" { json!({"type": "text", "text": ""}) } else { json!({"type": "thinking", "thinking": "", "signature": ""}) };
        self.start(b);
        self.open = kind;
    }

    fn start(&mut self, b: Value) {
        self.out.push(json!({"type": "content_block_start", "index": self.count, "content_block": b}));
        self.count += 1;
    }

    fn delta(&mut self, d: Value) {
        self.out.push(json!({"type": "content_block_delta", "index": self.count - 1, "delta": d}));
    }

    fn say(&mut self, kind: &'static str, t: &str) {
        self.begin(kind);
        self.delta(if kind == "text" { json!({"type": "text_delta", "text": t}) } else { json!({"type": "thinking_delta", "thinking": t}) });
    }

    fn sign(&mut self, v: Value) {
        self.delta(json!({"type": "signature_delta", "signature": format!("{MARK}{}:{v}", self.line)}));
    }

    fn end(&mut self) {
        if self.open.is_empty() {
            return;
        }
        if self.open == "thinking" && !self.responses {
            self.sign(json!({"field": self.field}));
        }
        self.open = "";
        self.out.push(json!({"type": "content_block_stop", "index": self.count - 1}));
    }

    fn finish(&mut self) {
        self.end();
        let calls: Vec<Tool> = std::mem::take(&mut self.calls).into_iter().filter(|c| !c.name.is_empty()).collect();
        for (i, c) in calls.iter().enumerate() {
            let id: String = c.id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(64).collect();
            let id = if id.is_empty() { format!("call_{i}_{:08x}", RandomState::new().hash_one(i) as u32) } else { id };
            if !c.extra.is_null() {
                self.start(json!({"type": "thinking", "thinking": "", "signature": ""}));
                self.sign(json!({"call": id, "extra": c.extra}));
                self.out.push(json!({"type": "content_block_stop", "index": self.count - 1}));
            }
            let name = self.names.get(&c.name).unwrap_or(&c.name).clone();
            self.start(json!({"type": "tool_use", "id": id, "name": name, "input": {}}));
            self.delta(json!({"type": "input_json_delta", "partial_json": if c.args.trim().is_empty() { "{}" } else { c.args.trim() }}));
            self.out.push(json!({"type": "content_block_stop", "index": self.count - 1}));
        }
        let stop = match self.stop {
            Some("end_turn") if !calls.is_empty() => "tool_use",
            s => s.unwrap_or("end_turn"),
        };
        self.out.push(json!({"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": null}, "usage": self.usage}));
        self.out.push(json!({"type": "message_stop"}));
        self.over = true;
    }

    fn fail(&mut self, what: &str) {
        self.out.push(wrong(500, what));
        self.over = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(api: Api) -> Target {
        Target { id: "line-1".into(), url: "https://a/".into(), key: "sk-secret".into(), x_key: false, more: vec![], api, model: Some("own".into()), learned: Default::default() }
    }

    /// A conversation with everything Claude Code sends.
    fn long() -> Value {
        json!({"model": "claude-haiku-5-5", "max_tokens": 100, "stream": true, "output_config": {"effort": "high"},
            "system": [{"type": "text", "text": "x-anthropic-billing-header: cc=1"}, {"type": "text", "text": "be good"}],
            "tools": [{"name": "Read", "description": "reads", "input_schema": {"$schema": "x", "type": "object"}}, {"name": format!("mcp__{}", "a.b".repeat(30)), "input_schema": {"type": "object"}}, {"type": "web_search_20250305", "name": "web_search"}],
            "messages": [
                {"role": "user", "content": "hi"},
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "hm", "signature": "rusel:line-1:{\"field\":\"reasoning_content\",\"item\":{\"type\":\"reasoning\",\"id\":\"rs\"}}"},
                    {"type": "thinking", "thinking": "not ours", "signature": "EqQB"},
                    {"type": "text", "text": "look"}, {"type": "tool_use", "id": "t1", "name": "Read", "input": {"file_path": "a"}}]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "A"}, {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "QUJD"}}]},
                    {"type": "text", "text": "and?"}]},
                {"role": "system", "content": "note"}]})
    }

    #[test]
    fn asks_in_chat_format() {
        let (v, names) = chat(&line(Api::Chat), &long(), "own");
        let m = v["messages"].as_array().unwrap();
        assert_eq!(m.iter().map(|m| m["role"].as_str().unwrap()).collect::<Vec<_>>(), ["system", "user", "assistant", "tool", "user", "user"]);
        assert_eq!((m[0]["content"].as_str(), m[1]["content"].as_str(), m[3]["content"].as_str()), (Some("be good"), Some("hi"), Some("A")));
        assert_eq!((&m[2]["reasoning_content"], &m[2]["tool_calls"][0]["function"]["arguments"]), (&json!("hm"), &json!("{\"file_path\":\"a\"}")));
        assert_eq!(m[4]["content"][0]["image_url"]["url"], "data:image/png;base64,QUJD");
        assert!(m[5]["content"].as_str().unwrap().starts_with("<system-reminder>\nnote"));
        let t = v["tools"].as_array().unwrap();
        assert!(t.len() == 2 && t[0]["function"]["parameters"] == json!({"type": "object"}));
        let long = t[1]["function"]["name"].as_str().unwrap();
        assert!(long.len() == 64 && names[long].len() == 95);
        assert_eq!(model(&line(Api::Chat), &long_ask("claude-opus-5-6")), "own");
        assert_eq!(model(&line(Api::Chat), &long_ask("gpt-x[1m]")), "gpt-x");
    }

    fn long_ask(m: &str) -> Value {
        json!({"model": m})
    }

    #[test]
    fn asks_in_responses_format() {
        let (v, _) = responses(&line(Api::Responses), &long(), "own");
        let kinds: Vec<_> = v["input"].as_array().unwrap().iter().map(|i| i["type"].as_str().or(i["role"].as_str()).unwrap()).collect();
        assert_eq!(kinds, ["user", "reasoning", "assistant", "function_call", "function_call_output", "user", "developer"]);
        assert_eq!(v["input"][4]["output"][1]["type"], "input_image");
        assert_eq!((&v["instructions"], &v["max_output_tokens"], &v["reasoning"]["effort"], &v["store"]), (&json!("be good"), &json!(100), &json!("high"), &json!(false)));
    }

    /// Feeds bytes in small pieces, as a network does, and puts the events together.
    fn read(api: Api, t: &str) -> Vec<Value> {
        let l = line(api);
        let mut turn = Turn::new(&l, &json!({}), BTreeMap::from([("Read_1".into(), "Read.1".into())]));
        t.as_bytes().chunks(5).for_each(|c| if !turn.over { turn.take(Msg::Bytes(c.to_vec())) });
        if !turn.over { turn.take(Msg::End(Ok(()))) }
        turn.out
    }

    fn kinds(v: &[Value]) -> Vec<&str> {
        v.iter().map(|e| e["type"].as_str().unwrap()).filter(|t| !t.ends_with("delta") || *t == "message_delta").map(|t| t.trim_start_matches("content_block_")).collect()
    }

    #[test]
    fn reads_chat_answers() {
        let v = read(Api::Chat, "data: {\"choices\":[{\"delta\":{\"reasoning\":\"嗯\"}}]}\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}\n\n\
            data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"a.b:0\",\"function\":{\"name\":\"Read_1\",\"arguments\":\"{\"},\"extra_content\":{\"g\":1}}]}}]}\n\
            data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":1,\"id\":\"b\",\"function\":{\"name\":\"X\"}}]}}]}\n\
            data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"}\"}}]},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":3,\"prompt_tokens_details\":{\"cached_tokens\":4}}}\n\ndata: [DONE]\n\n");
        assert_eq!(kinds(&v), ["message_start", "start", "stop", "start", "stop", "start", "stop", "start", "stop", "start", "stop", "message_delta", "message_stop"]);
        let calls: Vec<_> = v.iter().filter(|e| e["content_block"]["type"] == "tool_use").map(|e| (e["content_block"]["id"].as_str().unwrap(), e["content_block"]["name"].as_str().unwrap())).collect();
        assert_eq!(calls, [("a_b_0", "Read.1"), ("b", "X")]);
        let args: Vec<_> = v.iter().filter_map(|e| e["delta"]["partial_json"].as_str()).collect();
        assert_eq!(args, ["{}", "{}"]);
        assert!(v.iter().any(|e| e["delta"]["signature"] == "rusel:line-1:{\"field\":\"reasoning\"}") && v.iter().any(|e| e["delta"]["signature"].as_str().is_some_and(|s| s.contains("a_b_0"))));
        let end = &v[v.len() - 2];
        assert_eq!((&end["delta"]["stop_reason"], &end["usage"]["input_tokens"], &end["usage"]["cache_read_input_tokens"]), (&json!("tool_use"), &json!(6), &json!(4)));

        let plain = read(Api::Chat, "{\"choices\":[{\"message\":{\"content\":\"all at once\"},\"finish_reason\":\"length\"}]}");
        assert_eq!((kinds(&plain).last(), &plain[plain.len() - 2]["delta"]["stop_reason"]), (Some(&"message_stop"), &json!("max_tokens")));
        for bad in ["data: {\"choices\":[{\"delta\":{\"content\":\"half\"}}]}\n\n", "data: {\"error\":{\"message\":\"busy\"}}\n\n", "<html>", ""] {
            assert_eq!(read(Api::Chat, bad).last().unwrap()["type"], "error", "{bad}");
        }
    }

    #[test]
    fn reads_responses_answers() {
        let v = read(Api::Responses, "event: x\ndata: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"think\"}\n\n\
            data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"reasoning\",\"id\":\"rs\",\"encrypted_content\":\"E=\"}}\n\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"hi\"}\n\n\
            data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"function_call\",\"call_id\":\"c1\",\"name\":\"Read_1\",\"arguments\":\"{}\"}}\n\n\
            data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":9,\"output_tokens\":2}}}\n\n");
        assert_eq!(kinds(&v), ["message_start", "start", "stop", "start", "stop", "start", "stop", "message_delta", "message_stop"]);
        assert_eq!(v[v.len() - 2]["delta"]["stop_reason"], "tool_use");
        let sign = v.iter().find_map(|e| e["delta"]["signature"].as_str()).unwrap();
        assert_eq!(kept(&line(Api::Responses), &json!({"signature": sign})).unwrap()["item"]["encrypted_content"], "E=");
        let other = Target { id: "line-2".into(), ..line(Api::Responses) };
        assert!(kept(&other, &json!({"signature": sign})).is_none(), "another service got what is not its own");
        let bad = read(Api::Responses, "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"context_length_exceeded\",\"message\":\"x\"}}}\n\n");
        assert!(bad.last().unwrap()["error"]["message"].as_str().unwrap().contains("prompt_too_long"));
    }

    #[test]
    fn asks_for_thinking_the_older_way() {
        assert!(wants_older_thinking("API Error: 400 field Thinking.Type invalid, should be one of: enabled, disabled"));
        assert!(wants_older_thinking("thinking.type: Input tag 'adaptive' found using 'type' does not match any of the expected tags: 'disabled', 'enabled'"));
        assert!(!wants_older_thinking("API Error: 400 max_tokens is too large") && !wants_older_thinking("thinking budget too small"));
        let ask = |max: u32| json!({"max_tokens": max, "thinking": {"type": "adaptive", "display": "summarized"}, "context_management": {"edits": []}});
        let mut v = ask(32000);
        older_thinking(&mut v);
        assert_eq!(v["thinking"], json!({"type": "enabled", "budget_tokens": 16000}));
        assert!(!v["context_management"].is_null());
        let mut v = ask(1500);
        older_thinking(&mut v);
        assert_eq!(v, json!({"max_tokens": 1500}));
        assert!(blames("field ContextManagement unknown", "context_management") && blames("effort not supported", "output_config") && !blames("bad key", "thinking"));
    }

    #[test]
    fn finds_what_to_leave_out() {
        let (mut v, _) = chat(&line(Api::Chat), &long(), "own");
        assert_eq!(remedy(&v, "Unsupported parameter: 'max_tokens'. Use 'max_completion_tokens' instead."), Some("rename"));
        loosen(&mut v, "rename");
        assert!(v["max_tokens"].is_null() && v["max_completion_tokens"] == 100);
        assert_eq!(remedy(&v, "max_completion_tokens is too large"), Some("max"));
        loosen(&mut v, "max");
        assert_eq!(remedy(&v, "max_completion_tokens is too large"), None);
        let (mut v, _) = responses(&line(Api::Responses), &long(), "own");
        assert_eq!(remedy(&v, "must be verified to generate reasoning summaries"), Some("summary"));
        loosen(&mut v, "summary");
        assert_eq!(remedy(&v, "reasoning.effort: unsupported value"), Some("reasoning"));
        assert_eq!(complaint(b"[{\"error\":{\"message\":\"m\",\"code\":400}}]").0, "m");
    }
}
