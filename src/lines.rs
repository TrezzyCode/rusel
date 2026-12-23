//! Lines (experimental): other services, used through Claude Code's own gateway settings. Claude Code
//! stays as it is; only the address and the key it starts with change. Services that speak
//! Anthropic's API are used directly, those that speak OpenAI's through `bridge`.
//! https://code.claude.com/docs/en/llm-gateway
use crate::tf;
use crate::i18n::{self, tr};
use crate::bridge::{self, Api};
use crate::engine::Model;
use crate::settings::{line, note, pills};
use crate::theme::*;
use crate::{engine, net, store, App, Done, Login};
use egui::{pos2, vec2, FontId, Rect, RichText, Sense, Stroke, Ui, UiBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub id: String,
    pub name: String,
    /// Without /v1 at the end, as Claude Code wants it.
    pub url: String,
    /// The key goes in x-api-key instead of Authorization.
    pub x_key: bool,
    pub api: Api,
    /// Speaks Anthropic's format but knows only its older way to ask for thinking. Found out when it says so.
    pub older: bool,
    pub models: Vec<String>,
    /// The model to use where Claude Code would pick one, for a line without Claude. Empty: the first.
    pub model: String,
    /// Models the user added by name, and those switched off.
    pub own: Vec<String>,
    pub off: BTreeSet<String>,
    /// When the service last gave its list, in Unix seconds.
    pub listed: u64,
    /// How much a model can read at once, where the service says so.
    pub reads: BTreeMap<String, u32>,
    /// What a model is really called, where the service takes the name of another for it.
    pub labels: BTreeMap<String, String>,
    /// The list was set by someone; what the service lists itself doesn't count.
    pub fixed: bool,
    /// Headers the service wants with each request.
    pub headers: Vec<(String, String)>,
    /// Outcome of the last test.
    pub ok: Option<bool>,
    pub ms: u32,
    pub balance: String,
    pub said: String,
}

/// What Claude Code is started with to use a line.
#[derive(Clone, Copy)]
pub struct Via<'a> {
    pub line: &'a Line,
    pub key: &'a str,
    /// Give up on a dead line soon, because another one is waiting.
    pub quick: bool,
}

impl Via<'_> {
    /// The environment for a start with `chosen` as the model.
    pub fn env(&self, chosen: &str) -> std::io::Result<Vec<(&'static str, Option<String>)>> {
        let l = self.line;
        let mut v = vec![];
        let mut set = |k, t: &str| v.push((k, Some(t.to_string())));
        if l.api == Api::Claude && !l.older {
            set(if l.x_key { "ANTHROPIC_API_KEY" } else { "ANTHROPIC_AUTH_TOKEN" }, self.key);
            set("ANTHROPIC_BASE_URL", &l.url);
            // As Claude Desktop does it: the services made for it may refuse what is still being tried out.
            if l.id == crate::desktop::ID { set("CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS", "1") }
        } else {
            let (url, word) = bridge::open(l, self.key)?;
            set("ANTHROPIC_AUTH_TOKEN", &word);
            set("ANTHROPIC_BASE_URL", &url);
            // These would go to a service that does not know them.
            if l.api != Api::Claude { set("CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS", "1") }
            // It is on this computer, so no proxy.
            let old = std::env::var("NO_PROXY").or_else(|_| std::env::var("no_proxy")).unwrap_or_default();
            let direct = if old.is_empty() { "127.0.0.1".to_string() } else { format!("{old},127.0.0.1") };
            set("NO_PROXY", &direct);
            set("no_proxy", &direct);
        }
        if l.foreign() {
            let m = l.pick(chosen);
            for k in ["ANTHROPIC_MODEL", "ANTHROPIC_DEFAULT_OPUS_MODEL", "ANTHROPIC_DEFAULT_SONNET_MODEL", "ANTHROPIC_DEFAULT_HAIKU_MODEL", "ANTHROPIC_DEFAULT_FABLE_MODEL"] {
                set(k, &m);
            }
            // Claude Code takes a model it does not know for one that reads a million tokens.
            set("CLAUDE_CODE_MAX_CONTEXT_TOKENS", &l.window(&m).to_string());
        } else {
            set("CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY", "1");
        }
        if !l.headers.is_empty() {
            set("ANTHROPIC_CUSTOM_HEADERS", &l.headers.iter().map(|h| format!("{}: {}", h.0, h.1)).collect::<Vec<_>>().join("\n"));
        }
        if self.quick {
            set("CLAUDE_CODE_MAX_RETRIES", "2");
        }
        v.push((if l.api == Api::Claude && !l.older && l.x_key { "ANTHROPIC_AUTH_TOKEN" } else { "ANTHROPIC_API_KEY" }, None));
        Ok(v)
    }
}

/// A choice that means "one of Claude's models" rather than a name of the line's own.
pub fn ours(m: &str) -> bool {
    m.is_empty() || m.contains("claude") || ["default", "opus", "sonnet", "haiku", "fable", "opusplan"].contains(&m)
}

pub fn is_claude(name: &str) -> bool {
    let n = name.to_lowercase();
    ["claude", "opus", "sonnet", "haiku", "fable"].iter().any(|f| n.contains(f))
}

impl Line {
    fn host(&self) -> &str {
        host(&self.url)
    }

    /// The address of one of the service's functions. OpenAI's kind may have its own version in it, such as /v4.
    pub fn at(&self, what: &str) -> String {
        let versioned = self.api != Api::Claude && self.url.split('/').skip(3).any(|p| p.strip_prefix('v').is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit())));
        format!("{}{}/{what}", self.url, if versioned { "" } else { "/v1" })
    }

    /// Has no Claude at all, so Claude Code has to be told which model to use.
    pub fn foreign(&self) -> bool {
        if self.mapped() { return true }
        let claude = |m: &String| m.to_lowercase().contains("claude");
        if self.on().next().is_none() { self.api != Api::Claude } else { !self.on().any(claude) }
    }

    /// Answers with other models under the names of Claude's.
    pub fn mapped(&self) -> bool {
        self.labels.values().any(|t| !is_claude(t))
    }

    /// What a model is called on screen.
    pub fn label(&self, m: &str) -> String {
        self.labels.get(m).cloned().unwrap_or_else(|| m.into())
    }

    /// Whether this choice means this line's usual model.
    pub fn usual(&self, chosen: &str) -> bool {
        ours(chosen) && !(self.mapped() && self.on().any(|m| m == chosen))
    }

    /// The model that answers for this choice on a line without Claude.
    pub fn pick(&self, chosen: &str) -> String {
        if self.usual(chosen) { self.main() } else { chosen.into() }
    }

    /// The name the answer should carry, "" when that isn't known: a service that answers under other names is free to
    /// tell either, and without a choice Claude Code takes its own usual model.
    pub fn wants(&self, chosen: &str) -> String {
        if self.mapped() || !self.foreign() && ours(chosen) && ["", "default"].contains(&chosen) { String::new() } else { self.pick(chosen) }
    }

    pub fn main(&self) -> String {
        if self.model.is_empty() || self.off.contains(&self.model) { self.on().next().cloned().unwrap_or_default() } else { self.model.clone() }
    }

    /// Every model known here: the service's list and what the user added.
    pub fn all(&self) -> impl Iterator<Item = &String> {
        // v0.11.1 and before kept a name that was typed in only as the usual one.
        let usual = Some(&self.model).filter(|m| !m.is_empty() && !self.models.contains(m) && !self.own.contains(m));
        usual.into_iter().chain(&self.models).chain(self.own.iter().filter(|m| !self.models.contains(m)))
    }

    /// Those the user left on.
    pub fn on(&self) -> impl Iterator<Item = &String> {
        self.all().filter(|m| !self.off.contains(*m))
    }

    /// Claude's versions, by Anthropic's own name for them, that this line has only switched off.
    pub fn hidden(&self) -> Vec<String> {
        let plain = |m: &str| {
            let m = m.rsplit('/').next().unwrap_or(m).to_lowercase().replace('.', "-");
            match m.rsplit_once('-') { Some((a, b)) if b.len() == 8 && b.chars().all(|c| c.is_ascii_digit()) => a.to_string(), _ => m }
        };
        let on: BTreeSet<_> = self.on().map(|m| plain(m)).collect();
        self.off.iter().map(|m| plain(m)).filter(|m| m.contains("claude") && !on.contains(m)).collect()
    }

    /// Where the service may list its models, the likeliest first. Those that speak Anthropic's format under
    /// an address of its own mostly keep the list with their OpenAI format. Always the same host: the key goes along.
    fn shelves(&self) -> Vec<String> {
        let site = self.url.find("://").and_then(|i| self.url[i + 3..].find('/').map(|j| &self.url[..i + 3 + j])).unwrap_or(&self.url);
        let known: &[&str] = match self.host() {
            "api.deepseek.com" => &["/models"],
            "api.moonshot.cn" | "api.moonshot.ai" => &["/v1/models"],
            "open.bigmodel.cn" | "api.z.ai" => &["/api/paas/v4/models"],
            h if h.starts_with("dashscope") => &["/compatible-mode/v1/models", "/api/v1/models?page_size=100"],
            _ => &[],
        };
        let mut v: Vec<String> = known.iter().map(|p| format!("{site}{p}")).collect();
        v.push(self.at("models"));
        if self.url.ends_with("/anthropic") { v.push(format!("{site}/v1/models")) }
        let mut seen = BTreeSet::new();
        v.retain(|u| seen.insert(u.clone()));
        v
    }

    fn window(&self, m: &str) -> u32 {
        self.reads.get(m).copied().unwrap_or_else(|| reads(m)).max(32_000)
    }

    /// What the model menu offers besides Claude's own.
    pub fn extras(&self) -> impl Iterator<Item = Model> + '_ {
        let efforts = if self.api == Api::Responses { &["low", "medium", "high"][..] } else { &[] };
        self.on().filter(|m| self.mapped() || !m.to_lowercase().contains("claude")).map(move |m| Model {
            value: m.clone(), name: self.label(m), about: if self.foreign() { String::new() } else { tr("不是 Claude，工具可能不好用").into() }, efforts: efforts.iter().map(|e| e.to_string()).collect(), ..Default::default()
        })
    }
}

/// How much a model reads at once, a little under what its maker says. Checked on 2026-12-22. An unknown one
/// gets a careful guess: too low only shortens long conversations sooner, too high breaks them.
fn reads(m: &str) -> u32 {
    let m = m.rsplit('/').next().unwrap_or(m).to_lowercase();
    let known = [("gpt-6", 900_000), ("gpt-5.4", 900_000), ("gpt-5.5", 900_000), ("gpt-5.6", 900_000), ("gpt-5", 270_000), ("deepseek-v4", 1_000_000), ("deepseek-flash", 1_000_000), ("kimi-k3", 1_000_000), ("qwen3.7", 983_616), ("qwen4", 983_616), ("gemini-", 1_000_000), ("glm-5", 200_000), ("minimax-m", 200_000)];
    known.iter().find(|k| m.starts_with(k.0)).map_or(128_000, |k| k.1)
}

/// Not for talking: a service lists its models for pictures, sound and search alongside.
fn talks(m: &str) -> bool {
    let m = m.to_lowercase();
    !["embed", "whisper", "tts", "dall-e", "image", "audio", "realtime", "moderation", "transcribe", "sora", "rerank", "veo", "imagen", "babbage", "davinci", "speech", "instruct"].iter().any(|x| m.contains(x))
}

/// A service the user can pick instead of typing its address.
pub struct Preset {
    pub name: &'static str,
    /// (address, where), one for each site the service runs.
    urls: &'static [(&'static str, &'static str)],
    api: Api,
    /// The first is used unless the user names another. Empty: ask the service.
    models: &'static [&'static str],
    note: &'static str,
}

/// Addresses and models from each service's own guide, checked on 2026-12-22.
impl Preset {
    /// The site to start with: those with two have one for mainland China first, one for the rest second.
    fn near(&self) -> &'static str {
        self.urls[if i18n::is("zh") { 0 } else { self.urls.len() - 1 }].0
    }
}

pub const PRESETS: [Preset; 9] = [
    Preset { name: "OpenAI", urls: &[("https://api.openai.com", "")], api: Api::Responses, models: &["gpt-6.1-sol"], note: "用 GPT。密钥在 platform.openai.com 的 API keys 页面，按用量付费，和 ChatGPT 会员分开算。" },
    Preset { name: "DeepSeek", urls: &[("https://api.deepseek.com/anthropic", "")], api: Api::Claude, models: &["deepseek-v4-pro", "deepseek-flash"], note: "密钥在 platform.deepseek.com 的 API keys 页面。" },
    Preset { name: "Kimi", urls: &[("https://api.moonshot.cn/anthropic", "国内站"), ("https://api.moonshot.ai/anthropic", "国际站")], api: Api::Claude, models: &["kimi-k3"], note: "密钥在 Kimi 开放平台。国内站和国际站的密钥不通用。" },
    Preset { name: "智谱 GLM", urls: &[("https://open.bigmodel.cn/api/anthropic", "国内站"), ("https://api.z.ai/api/anthropic", "国际站")], api: Api::Claude, models: &["glm-5.4"], note: "密钥在智谱开放平台。国内站和国际站的密钥不通用。" },
    Preset { name: "通义千问", urls: &[("https://dashscope.aliyuncs.com/apps/anthropic", "国内站"), ("https://dashscope-intl.aliyuncs.com/apps/anthropic", "国际站")], api: Api::Claude, models: &["qwen3.7-max", "qwen3.6-flash"], note: "密钥在阿里云百炼。买了套餐的，要把网址换成套餐页面上的那个。" },
    Preset { name: "MiniMax", urls: &[("https://api.minimax.cn/anthropic", "国内站"), ("https://api.minimax.io/anthropic", "国际站")], api: Api::Claude, models: &["MiniMax-M4", "MiniMax-M3"], note: "密钥在 MiniMax 开放平台。国内站和国际站的密钥不通用。" },
    Preset { name: "Gemini", urls: &[("https://generativelanguage.googleapis.com/v1beta/openai", "")], api: Api::Chat, models: &["gemini-3.8-flash"], note: "密钥在 Google AI Studio 的 API keys 页面。" },
    Preset { name: "OpenRouter", urls: &[("https://openrouter.ai/api", "")], api: Api::Claude, models: &[], note: "一个密钥用很多家的模型，也有 Claude。密钥在 openrouter.ai 的 Keys 页面。" },
    Preset { name: "本机 Ollama", urls: &[("http://localhost:11434", "")], api: Api::Claude, models: &[], note: "模型跑在你自己的电脑上，不花钱，也不联网。要选会用工具的模型，并在 Ollama 里把上下文长度调到 64K 以上。" },
];

fn host(url: &str) -> &str {
    url.split_once("://").map_or(url, |x| x.1).split('/').next().unwrap_or("")
}

/// The address as Claude Code wants it, or why it cannot be used.
pub fn address(t: &str) -> Result<String, String> {
    let t = t.trim();
    let t = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
    let t = t.trim_end_matches('/');
    let t = ["/messages", "/chat/completions", "/responses", "/models"].iter().find_map(|e| t.strip_suffix(e)).unwrap_or(t).trim_end_matches('/');
    let t = t.strip_suffix("/v1").unwrap_or(t).trim_end_matches('/');
    let (kind, rest) = t.split_once("://").unwrap_or(("", t));
    let place = rest.split('/').next().unwrap_or("");
    if place.is_empty() || !t.chars().all(|c| c.is_ascii_graphic()) || t.contains(['@', '?', '#', '"', '\\']) {
        return Err(tr("网址不对。它一般像 https://api.example.com 这样。").into());
    }
    let host = if place.starts_with('[') { place.split(']').next().unwrap_or("").trim_start_matches('[') } else { place.split(':').next().unwrap_or("") };
    match kind {
        "https" => {}
        "http" if ["localhost", "127.0.0.1", "::1"].contains(&host) => {}
        "http" => return Err(tr("这个网址没有加密（http），密钥和聊天内容会被路上的人看到。请用 https 开头的网址。").into()),
        _ => return Err(tr("网址要以 https:// 开头。").into()),
    }
    Ok(t.to_string())
}

/// A key travels in a header, so nothing that could end it early.
pub fn usable(key: &str) -> bool {
    key.len() >= 6 && key.len() <= 2000 && key.chars().all(|c| c.is_ascii_graphic())
}

fn head<'a>(x: bool, key: &'a str, bearer: &'a str, more: &'a [(String, String)]) -> Head<'a> {
    let first = [if x { ("x-api-key", key) } else { ("Authorization", bearer) }, ("anthropic-version", "2023-06-01"), ("content-type", "application/json")];
    first.into_iter().chain(more.iter().map(|h| (h.0.as_str(), h.1.as_str()))).collect()
}

type Head<'a> = Vec<(&'a str, &'a str)>;

/// What a line said about its models. Some services have no list.
fn list(l: &mut Line, head: &Head) -> Result<u32, String> {
    let mut first = None;
    for at in l.shelves() {
        let got = list_at(l, &at, head);
        // Out of reach is out of reach for all of them.
        if matches!(got, Ok(200) | Err(_)) {
            return got;
        }
        // Of several refusals, one about the key says the most.
        if first.is_none() || matches!(got, Ok(401 | 403)) { first = Some(got) }
    }
    first.unwrap()
}

/// 200 only when there were models in the answer.
fn list_at(l: &mut Line, at: &str, head: &Head) -> Result<u32, String> {
    let a = net::ask(at, head, None)?;
    let v: Value = serde_json::from_slice(&a.body).unwrap_or(Value::Null);
    let rows = v["data"].as_array().or(v["output"]["models"].as_array());
    let all: Vec<_> = rows.into_iter().flatten().filter_map(|m| Some((m["id"].as_str().or(m["model"].as_str())?.trim_start_matches("models/"), m))).filter(|m| m.0.len() < 120 && m.0.chars().all(|c| c.is_ascii_graphic()) && talks(m.0)).take(500).collect();
    if a.status == 200 && l.fixed { return Ok(200) }
    if a.status == 200 && !all.is_empty() {
        let usual = l.main();
        l.models = all.iter().map(|m| m.0.to_string()).collect();
        // The first is the usual one; that should not change because of the order of a list.
        if let Some(i) = l.models.iter().position(|m| *m == usual) {
            l.models[..=i].rotate_right(1);
        }
        let size = |m: &Value| ["context_length", "context_window", "max_model_len", "max_input_tokens"].iter().find_map(|k| m[*k].as_u64()).filter(|n| (1..1 << 31).contains(n));
        l.reads = all.iter().filter_map(|m| Some((m.0.to_string(), size(m.1).or(size(&m.1["model_info"]))? as u32))).collect();
        l.listed = crate::line_models::now();
        return Ok(200);
    }
    Ok(if a.status == 200 { 204 } else { a.status })
}

/// The models of a line, without spending anything.
pub fn fetch(l: &Line, key: &str) -> Result<Line, String> {
    let mut l = l.clone();
    let bearer = format!("Bearer {key}");
    let more = l.headers.clone();
    let head = |x: bool| head(x, key, &bearer, &more);
    let x = l.x_key;
    let mut got = list(&mut l, &head(x))?;
    if matches!(got, 401 | 403) && l.api == Api::Claude {
        // Which header the list wants says nothing about the one for messages.
        let other = list(&mut l, &head(!x))?;
        if other == 200 { got = 200 }
    }
    match got {
        200 => Ok(l),
        204 | 404 | 405 => Err(tr("对方没有模型列表，可以在下面手动添加").into()),
        n => Err(reason(n as u16)),
    }
}

/// Asks a line for its models, one tiny answer, and what is left on the account. Finds out by itself
/// which header it reads the key from, and whether it speaks Anthropic's or OpenAI's format.
fn test(l: &Line, key: &str) -> Line {
    let mut l = Line { ok: Some(false), ms: 0, balance: String::new(), said: String::new(), ..l.clone() };
    if l.host() == "api.openai.com" {
        l.api = Api::Responses;
    }
    let bearer = format!("Bearer {key}");
    let more = l.headers.clone();
    let head = |x: bool| head(x, key, &bearer, &more);
    let x = l.x_key;
    match list(&mut l, &head(x)) {
        Err(e) => { l.said = e; return l }
        Ok(401 | 403) if l.api == Api::Claude && list(&mut l, &head(!x)) == Ok(200) => l.x_key = !x,
        Ok(_) => {}
    }
    let model = if l.foreign() && !l.main().is_empty() { l.main() } else { small_model(&l.on().cloned().collect::<Vec<_>>()) };
    let mut best: Option<(Api, bool, Result<(u16, Value), String>)> = None;
    let tries = if l.api == Api::Claude { [Api::Claude, Api::Chat, Api::Responses] } else { [l.api, if l.api == Api::Chat { Api::Responses } else { Api::Chat }, Api::Claude] };
    for api in tries {
        let mut x = l.x_key;
        let t = Instant::now();
        let mut got = say_hi(&Line { api, ..l.clone() }, key, &model, &head(x));
        if api == Api::Claude && matches!(got, Ok((401, _))) {
            let other = say_hi(&Line { api, ..l.clone() }, key, &model, &head(!x));
            if matches!(other, Ok((200, _))) {
                (x, got) = (!x, other);
            }
        }
        let good = matches!(&got, Ok((200, v)) if v["content"].is_array());
        // A page that is not there says nothing about the key or the model; the next format may know more.
        let clear = good || matches!(&got, Ok((_, v)) if v["error"]["message"].as_str().is_some_and(|m| !m.is_empty()));
        if best.is_none() || good || clear && !best.as_ref().unwrap().1 {
            l.ms = t.elapsed().as_millis() as u32;
            best = Some((api, clear, got));
            if good {
                (l.api, l.x_key) = (api, x);
            }
        }
        // Wrong key, no money, too fast: another format would say the same.
        let end = matches!(&best.as_ref().unwrap().2, Ok((401 | 402 | 429, _)) | Err(_));
        if good || end {
            break;
        }
    }
    match best.unwrap().2 {
        Err(e) => l.said = e,
        Ok((status, v)) => {
            if status == 200 && v["content"].is_array() {
                l.ok = Some(true);
                let real = v["model"].as_str().unwrap_or("");
                if !real.is_empty() && !real.contains(&model) && !model.contains(real) {
                    l.said = tf!("要的是 {}，回答的却是 {}", model, clip(real, 40));
                }
            } else {
                let why = v["error"]["message"].as_str().or(v["message"].as_str()).unwrap_or("").replace(key, "…");
                l.said = match status {
                    200 => tr("回答的格式不对，它可能不是 AI 接口的网址").into(),
                    n => format!("{}{}", reason(n), if why.is_empty() { String::new() } else { tf!("：{}", clip(&why, 120)) }),
                };
            }
        }
    }
    l.balance = balance(&l, &head(false)).unwrap_or_default();
    l
}

/// The smallest question there is. In OpenAI's format it carries a tool, because without tools
/// Claude Code can do nothing.
fn say_hi(l: &Line, key: &str, model: &str, head: &Head) -> Result<(u16, Value), String> {
    let mut ask = json!({"model": model, "max_tokens": 16, "messages": [{"role": "user", "content": "hi"}]});
    if l.api == Api::Claude {
        let a = net::ask(&l.at("messages"), head, Some(&ask.to_string()))?;
        return Ok((a.status as u16, serde_json::from_slice(&a.body).unwrap_or(Value::Null)));
    }
    ask["max_tokens"] = 256.into();
    ask["tools"] = json!([{"name": "Read", "description": "Reads a file", "input_schema": {"type": "object", "properties": {"file_path": {"type": "string"}}, "required": ["file_path"]}}]);
    bridge::once(l, key, &ask)
}

fn clip(t: &str, n: usize) -> String {
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > n { t.chars().take(n).chain(['…']).collect() } else { t }
}

/// The cheapest model the line lists.
fn small_model(all: &[String]) -> String {
    let claude = || all.iter().filter(|m| m.to_lowercase().contains("claude"));
    claude().find(|m| m.contains("haiku-5")).or_else(|| claude().find(|m| m.contains("haiku"))).or_else(|| claude().next()).or(all.first()).cloned().unwrap_or_else(|| "claude-haiku-5-5".into())
}

/// Why a line did not work, from its HTTP status; 0 is no answer at all.
pub fn reason(status: u16) -> String {
    match status {
        0 => tr("没有回应").into(),
        401 => tr("密钥不对").into(),
        402 => tr("余额不够").into(),
        403 => tr("拒绝了请求").into(),
        404 => tr("用不了当前的模型").into(),
        429 => tr("太频繁，或额度用完了").into(),
        n => tf!("出错了（{}）", n),
    }
}

/// Another line may do better. A bad request would fail everywhere.
pub fn worth_switching(status: u16) -> bool {
    matches!(status, 0 | 401..=404 | 408 | 429 | 500..)
}

/// What is left, where the service says so: OpenRouter's way, then the One API and New API way.
fn balance(l: &Line, head: &[(&str, &str)]) -> Option<String> {
    let get = |p: &str| -> Option<Value> {
        let a = net::ask(&format!("{}{p}", l.url), head, None).ok()?;
        serde_json::from_slice(&a.body).ok()
    };
    if l.host() == "openrouter.ai" {
        let v = get("/v1/key")?;
        let d = &v["data"];
        return Some(match d["limit_remaining"].as_f64() {
            Some(n) => tf!("余额 {:.2}", n),
            None => tf!("不限额，已用 {:.2}", d["usage"].as_f64()?),
        });
    }
    if l.host() == "api.deepseek.com" {
        let a = net::ask("https://api.deepseek.com/user/balance", head, None).ok()?;
        let v: Value = serde_json::from_slice(&a.body).ok()?;
        let b = &v["balance_infos"][0];
        return Some(tf!("余额 {} {}", b["total_balance"].as_str()?, b["currency"].as_str().unwrap_or("")));
    }
    let all = get("/v1/dashboard/billing/subscription")?["hard_limit_usd"].as_f64()?;
    let used = get("/v1/dashboard/billing/usage")?["total_usage"].as_f64()? / 100.0;
    Some(left(all, used))
}

fn left(all: f64, used: f64) -> String {
    if all >= 1e8 { tf!("不限额，已用 {:.2}", used) } else { tf!("余额 {:.2}", all - used) }
}

/// Claude Code's settings file wins over what it is started with, so a line chosen here would do nothing.
fn overridden() -> Option<String> {
    let v: Value = serde_json::from_slice(&std::fs::read(store::claude_dir()?.join("settings.json")).ok()?).ok()?;
    let e = &v["env"];
    let url = e["ANTHROPIC_BASE_URL"].as_str().map(|u| host(u).to_string());
    url.or_else(|| ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY"].iter().any(|k| e[*k].is_string()).then(|| tr("一个密钥").into()))
}

/// The box a line is written in.
#[derive(Default)]
pub struct Draft {
    /// Empty for a new one.
    pub id: String,
    /// The service picked from the list; None is one of the user's own.
    pub preset: Option<usize>,
    pub name: String,
    pub url: String,
    pub key: String,
    pub sure: bool,
    pub said: String,
}

impl Draft {
    fn pick(&mut self, i: Option<usize>) {
        *self = Self { preset: i, key: std::mem::take(&mut self.key), ..Default::default() };
        if let Some(p) = i.map(|i| &PRESETS[i]) {
            (self.name, self.url) = (tr(p.name).into(), p.near().into());
        }
    }

    /// Ollama on this computer asks for no key.
    fn local(&self) -> bool {
        self.preset.is_some_and(|i| PRESETS[i].urls[0].0.starts_with("http://"))
    }
}

#[derive(Default)]
pub struct State {
    pub draft: Option<Draft>,
    pub testing: BTreeSet<String>,
    /// Lines whose list of models is being asked for, and why that failed last.
    pub asking: BTreeSet<String>,
    pub failed: BTreeMap<String, String>,
    pub pick: Option<crate::line_models::Pick>,
    /// What a link or the clipboard asks to add.
    pub link: Option<Result<crate::link::Link, String>>,
    over: Option<String>,
}

impl State {
    pub fn look(&mut self) {
        self.over = overridden();
    }
}

impl App {
    pub fn lines_page(&mut self, ui: &mut Ui) {
        let l = look(ui);
        note(ui, tr("默认直接连 Anthropic。也可以接 OpenAI、DeepSeek、Kimi、中转站、公司网关或本机的模型，这样不用买 Claude 套餐，费用由对方收。"));
        ui.add_space(6.0);
        egui::Frame::new().fill(l.soft).corner_radius(10).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(tr("线路的经营者能看到你发送的全部内容，包括代码和文件。只用你信得过的。Anthropic 不支持在 Claude Code 里用别家的模型，所以改文件、跑命令可能没有 Claude 稳。中转站给的是不是真的 Claude，这里也验证不了。")).size(13.0).line_height(Some(20.0))).wrap());
        });
        if let Some(o) = self.lines.over.clone() {
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(tf!("Claude Code 的设置文件里已经写了 {}（cc-switch 之类的工具会这样写）。它会盖过这里的选择，要先在那边取消。", o)).size(13.0).color(l.red).line_height(Some(20.0))).wrap());
            if let Some(p) = store::claude_dir().map(|d| d.join("settings.json")).filter(|_| button(ui, None, tr("打开设置文件"), false, None, 30.0).clicked()) {
                crate::open_file(&p);
            }
        }
        ui.add_space(10.0);
        let all = self.sh.saved.lines.clone();
        ui.horizontal(|ui| {
            if button(ui, Some(Icon::Plus), tr("添加线路…"), true, None, 36.0).clicked() {
                self.lines.draft = Some(Draft::default());
            }
            if button(ui, Some(Icon::Import), tr("从剪贴板导入"), false, None, 36.0).on_hover_text(tr("中转站的导入链接，或者它给的 ANTHROPIC_BASE_URL 那几行")).clicked() {
                let t = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
                self.open_link(&t);
            }
            if !all.is_empty() && button(ui, None, tr("全部测试"), false, None, 36.0).clicked() {
                all.iter().for_each(|x| self.test_line(&x.id));
            }
        });
        ui.add_space(10.0);
        let now = self.sh.saved.line.clone();
        let mut go = None;
        let who = if now.is_empty() { match &self.login { Login::LoggedIn(n) => n.clone(), _ => String::new() } } else { tr("你的 Claude 账号或 API Key").into() };
        if row(ui, tr("官方"), &tf!("api.anthropic.com，{}", who), ("", l.dim), now.is_empty(), |ui| {
            !now.is_empty() && text_button(ui, tr("使用")).clicked()
        }) {
            go = Some(String::new());
        }
        for x in &all {
            let has = self.sh.keys.contains_key(&x.id);
            let busy = self.lines.testing.contains(&x.id);
            let mut facts = vec![];
            if x.ok == Some(true) {
                facts.push(tf!("{} 毫秒", x.ms));
                if x.foreign() && !x.main().is_empty() { facts.push(x.label(&x.main())) }
                if x.on().count() > 1 { facts.push(tf!("{} 个模型", x.on().count())) }
                if x.api != Api::Claude { facts.push(tr("OpenAI 格式").into()) }
            }
            if !x.balance.is_empty() { facts.push(x.balance.clone()) }
            if !x.said.is_empty() { facts.push(x.said.clone()) }
            let (state, color) = if !has { (tr("需要重新输入密钥").into(), l.red) } else if busy { (tr("正在测试…").into(), l.dim) } else {
                (if x.ok.is_none() { tr("还没有测试").into() } else { facts.join(tr("，")) }, if x.ok == Some(false) || (x.ok.is_some() && !x.said.is_empty()) { l.red } else if x.ok == Some(true) { l.green } else { l.dim })
            };
            let on = x.id == now;
            let used = ui.push_id(&x.id, |ui| row(ui, &x.name, x.host(), (&state, color), on, |ui| {
                // That one is changed where it was set.
                if x.id != crate::desktop::ID && text_button(ui, tr("编辑")).clicked() {
                    self.lines.draft = Some(Draft { id: x.id.clone(), name: x.name.clone(), url: x.url.clone(), ..Default::default() });
                }
                if has && text_button(ui, tr("选模型")).clicked() {
                    self.pick_models(&x.id);
                }
                if has && text_button(ui, tr("测试")).clicked() {
                    self.test_line(&x.id);
                }
                has && !on && text_button(ui, tr("使用")).clicked()
            })).inner;
            if used {
                go = Some(x.id.clone());
            }
        }
        ui.add_space(4.0);
        self.desktop_note(ui);
        self.link_line(ui);
        line(ui, tr("断线自动换"), tr("只在自己加的线路之间换，不会从官方换过去"), 110.0, |ui| {
            if let Some(v) = pills(ui, self.sh.saved.auto_line, &[(false, tr("关")), (true, tr("开"))]) {
                self.sh.saved.auto_line = v;
                self.sh.saved.save();
                self.reload_engines();
            }
        });
        ui.add_space(8.0);
        note(ui, tr("测试会让模型回一句话，花的额度很少。余额的单位和你在对方网站上看到的一样。"));
        if let Some(id) = go {
            self.use_line(&id);
        }
    }

    pub fn test_line(&mut self, id: &str) {
        let (Some(l), Some(k)) = (self.sh.saved.lines.iter().find(|l| l.id == id).cloned(), self.sh.keys.get(id).cloned()) else { return };
        if self.lines.testing.insert(id.into()) {
            self.off(move || Done::Line(test(&l, &k)));
        }
    }

    pub fn tested(&mut self, l: Line) {
        self.lines.testing.remove(&l.id);
        // Its name or address may have been changed while the test ran.
        let Some(have) = self.sh.saved.lines.iter_mut().find(|x| x.id == l.id && x.url == l.url) else { return };
        let was = have.clone();
        // What the user may have set in the meantime stays.
        *have = Line { name: was.name.clone(), model: was.model.clone(), own: was.own.clone(), off: was.off.clone(), older: was.older, ..l };
        if have.listed != was.listed { self.lines.failed.remove(&was.id); }
        self.models_changed(&was);
    }

    /// Everything from the next message on goes through this line; empty is Anthropic.
    pub fn use_line(&mut self, id: &str) {
        self.problem.clear();
        self.sh.saved.line = id.into();
        self.drop_gone();
        self.sh.saved.save();
        self.lines.look();
        self.reload_engines();
        self.check_login();
        if !id.is_empty() && self.login == Login::Missing {
            self.get_claude(None);
        }
        self.fresh_models(id);
    }

    /// A model only the last line had, or one that was switched off, would fail or surprise.
    pub fn drop_gone(&mut self) {
        let have = self.sh.models().into_owned();
        let hidden = self.sh.hidden();
        let gone = |m: &str| hidden.iter().any(|h| h == m) || !ours(m) && !have.iter().any(|x| x.value == m);
        if gone(&self.sh.saved.model) { self.sh.saved.model.clear() }
        self.chats.iter_mut().filter(|c| gone(&c.model)).for_each(|c| c.model.clear());
    }

    /// Lines a conversation could move to, for the sign-in screen: (id, name).
    pub fn usable_lines(&self) -> Vec<(String, String)> {
        self.sh.saved.lines.iter().filter(|l| self.sh.keys.contains_key(&l.id)).map(|l| (l.id.clone(), l.name.clone())).collect()
    }

    /// A line gave no answer: go on with the next one the user added.
    pub fn failover(&mut self) {
        for i in 0..self.chats.len() {
            let Some(d) = self.chats[i].down.take() else { continue };
            let s = &self.sh.saved;
            let name = |id: &str| s.lines.iter().find(|l| l.id == id).map_or(String::new(), |l| l.name.clone());
            let at = s.lines.iter().position(|l| l.id == d.line).map_or(0, |p| p + 1);
            let tried = &self.chats[i].tried;
            let mut rest = s.lines[at.min(s.lines.len())..].iter().chain(&s.lines[..at.min(s.lines.len())]);
            // Another conversation may have moved on already.
            let next = if s.line != d.line && !s.line.is_empty() && !tried.contains(&s.line) { Some(s.line.clone()) } else {
                rest.find(|l| l.id != crate::desktop::ID && self.sh.keys.contains_key(&l.id) && !tried.contains(&l.id) && l.ok != Some(false)).map(|l| l.id.clone())
            };
            let (old, why) = (name(&d.line), reason(d.status));
            let Some(next) = next else {
                self.chats[i].give_up(d, tf!("“{}”{}，也没有别的线路可以换了。", old, why));
                continue;
            };
            let new = name(&next);
            if next != self.sh.saved.line {
                self.use_line(&next);
            }
            self.chats[i].go_on(&self.sh, d, tf!("“{}”{}，已换到“{}”", old, why, new));
        }
    }

    pub fn line_dialog(&mut self, ui: &Ui) {
        let l = look(ui);
        let Some(mut d) = self.lines.draft.take() else { return };
        let mut done = false;
        let r = egui::Modal::new("line".into()).frame(egui::Frame::popup(ui.style()).inner_margin(24).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(460.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                let g = cut(ui, if d.id.is_empty() { tr("添加线路") } else { tr("修改线路") }, bold(18.0), l.ink, 200.0);
                let (r, _) = ui.allocate_exact_size(g.size() + vec2(50.0, 0.0), Sense::hover());
                chip(ui, pos2(r.left() + g.size().x + 10.0, r.center().y + 1.0), tr("实验"), false);
                ui.painter().galley(r.min, g, l.ink);
                if d.id.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| crate::guide::hint(ui, crate::guide::Guide::Line));
                }
            });
            let most = (ui.ctx().content_rect().height() - 190.0).max(200.0);
            egui::ScrollArea::vertical().max_height(most).show(ui, |ui| {
                ui.set_width(460.0);
                let field = |ui: &mut Ui, t: &mut String, hint: &str, hide: bool| ui.add(egui::TextEdit::singleline(t).password(hide).hint_text(RichText::new(hint).color(l.dim)).desired_width(f32::INFINITY).margin(vec2(10.0, 8.0)));
                if d.id.is_empty() {
                    ui.label(small(tr("服务"), l.dim));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for i in (0..PRESETS.len()).map(Some).chain([None]) {
                            if option(ui, i.map_or(tr("其他"), |i| tr(PRESETS[i].name)), d.preset == i).clicked() && d.preset != i {
                                d.pick(i);
                            }
                        }
                    });
                }
                let p = d.preset.map(|i| &PRESETS[i]);
                note(ui, p.map_or(tr("网址和密钥在对方网站的“令牌”或“API Key”页面里。Claude 格式和 OpenAI 格式的接口都行，保存时会自动认出来。"), |p| tr(p.note)));
                if let Some(p) = p.filter(|p| p.urls.len() > 1) {
                    let all: Vec<_> = p.urls.iter().map(|u| (u.0, tr(u.1))).collect();
                    let now = p.urls.iter().find(|u| u.0 == d.url).map_or("", |u| u.0);
                    ui.horizontal(|ui| if let Some(u) = pills(ui, now, &all) { d.url = u.into() });
                }
                if p.is_none() {
                    ui.label(small(tr("名字"), l.dim));
                    field(ui, &mut d.name, tr("随便起，例如：公司网关"), false);
                }
                ui.label(small(tr("网址"), l.dim));
                field(ui, &mut d.url, "https://api.example.com", false);
                let kept = !d.id.is_empty() && self.sh.keys.contains_key(&d.id);
                if !d.local() {
                    ui.label(small(tr("密钥"), l.dim));
                    field(ui, &mut d.key, if kept { tr("不改就留空") } else { "sk-…" }, true);
                    ui.label(small(if cfg!(windows) { tr("密钥只保存在这台电脑的 Windows 凭据管理器里") } else { tr("密钥只在这次运行期间保留") }, l.dim));
                }
                note(ui, tr("模型会自动获取，保存以后可以逐个启用或禁用。"));
                if !d.local() {
                    note(ui, tr("线路的经营者能看到你发送的全部内容，只加你信得过的。"));
                }
            });
            if !d.said.is_empty() {
                ui.add(egui::Label::new(RichText::new(&d.said).size(13.0).color(l.red)).wrap());
            }
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if button(ui, None, if self.set.is_some() { tr("保存并测试") } else { tr("保存并使用") }, true, None, 34.0).clicked() {
                    match self.save_line(&d) {
                        Ok(id) => {
                            self.test_line(&id);
                            if self.set.is_none() {
                                self.use_line(&id);
                            } else if d.id.is_empty() {
                                self.pick_models(&id);
                            }
                            done = true;
                        }
                        Err(e) => d.said = e,
                    }
                }
                if button(ui, None, tr("取消"), false, None, 34.0).clicked() {
                    done = true;
                }
                if !d.id.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, None, if d.sure { tr("确认删除") } else { tr("删除") }, d.sure, None, 34.0).clicked() {
                            if d.sure {
                                self.drop_line(&d.id);
                                done = true;
                            }
                            d.sure = true;
                        }
                    });
                }
            });
        });
        if !done && !r.should_close() {
            self.lines.draft = Some(d);
        }
    }

    pub fn save_line(&mut self, d: &Draft) -> Result<String, String> {
        let url = address(&d.url)?;
        let key = if d.local() { "ollama" } else { d.key.trim() };
        let kept = self.sh.keys.contains_key(&d.id);
        if !(usable(key) || key.is_empty() && kept) {
            return Err(tr("密钥不对，请从对方网站重新复制。").into());
        }
        let lines = &mut self.sh.saved.lines;
        let id = if d.id.is_empty() { (1..).map(|n| format!("line-{n}")).find(|i| !lines.iter().any(|l| l.id == *i)).unwrap() } else { d.id.clone() };
        let i = lines.iter().position(|l| l.id == id).unwrap_or_else(|| { lines.push(Line { id: id.clone(), ..Default::default() }); lines.len() - 1 });
        // A key belongs to the address it was entered for.
        if key.is_empty() && lines[i].url != url && host(&url) != lines[i].host() {
            return Err(tr("换了网址，要重新输入密钥。").into());
        }
        if lines[i].url != url {
            let p = PRESETS.iter().find(|p| p.urls.iter().any(|u| u.0 == url));
            lines[i] = Line { id: id.clone(), url, api: p.map_or(Api::Claude, |p| p.api), models: p.map_or(vec![], |p| p.models.iter().map(|m| m.to_string()).collect()), ..Default::default() };
        }
        let name = d.name.split_whitespace().collect::<Vec<_>>().join(" ");
        lines[i].name = if name.is_empty() { lines[i].host().to_string() } else { name.chars().take(40).collect() };
        self.sh.saved.save();
        if !key.is_empty() {
            self.sh.keys.insert(id.clone(), key.into());
            if !store::key::save(&id, key) {
                self.problem = tr("Windows 没有存下密钥，这次能用，下次要重新输入。").into();
            }
        }
        if self.sh.saved.line == id {
            self.use_line(&id);
        }
        Ok(id)
    }

    fn drop_line(&mut self, id: &str) {
        self.sh.saved.lines.retain(|l| l.id != id);
        self.sh.keys.remove(id);
        store::key::clear(id);
        bridge::close(id);
        if self.sh.saved.line == id { self.use_line("") } else { self.sh.saved.save() }
    }
}

/// One line in the list: name and address, how the last test went, and what can be done.
fn row(ui: &mut Ui, name: &str, host: &str, state: (&str, egui::Color32), on: bool, add: impl FnOnce(&mut Ui) -> bool) -> bool {
    let l = look(ui);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), if state.0.is_empty() { 60.0 } else { 80.0 }), Sense::hover());
    ui.painter().rect(r, 12, l.glass, Stroke::new(if on { 1.5_f32 } else { 1.0 }, if on { l.accent } else { l.line }), egui::StrokeKind::Inside);
    let x = r.left() + 14.0;
    // The official one has a single button and says more.
    let w = r.width() - if state.0.is_empty() { 110.0 } else { 280.0 };
    let g = cut(ui, name, bold(15.0), l.ink, w - 70.0);
    let end = x + g.size().x + 8.0;
    ui.painter().galley(pos2(x, r.top() + 10.0), g, l.ink);
    if on {
        chip(ui, pos2(end, r.top() + 20.0), tr("正在用"), true);
    }
    let g = cut(ui, host, FontId::proportional(12.5), l.dim, w);
    ui.painter().galley(pos2(x, r.top() + 33.0), g, l.dim);
    if !state.0.is_empty() {
        let g = cut(ui, state.0, FontId::proportional(12.5), state.1, r.width() - 28.0);
        ui.painter().galley(pos2(x, r.top() + 54.0), g, state.1);
        let at = Rect::from_min_max(pos2(x, r.top() + 52.0), pos2(r.right() - 14.0, r.bottom() - 6.0));
        ui.interact(at, ui.id().with("state"), Sense::hover()).on_hover_text(state.0);
    }
    let right = Rect::from_min_max(pos2(r.right() - 270.0, r.top() + 8.0), pos2(r.right() - 8.0, r.top() + 48.0));
    let mut c = ui.new_child(UiBuilder::new().max_rect(right).id_salt(name).layout(egui::Layout::right_to_left(egui::Align::Center)));
    c.spacing_mut().item_spacing.x = 2.0;
    let hit = add(&mut c);
    ui.add_space(4.0);
    hit
}

/// The account's name in the side bar while a line is in use.
pub fn label(l: &Line) -> String {
    tf!("线路：{}", l.name)
}

/// Signed in through a line needs only Claude Code itself.
pub fn login(l: &Line) -> Login {
    if engine::find_claude().is_some() { Login::LoggedIn(label(l)) } else { Login::Missing }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_addresses() {
        for t in ["https://a.example.com/v1/messages", " https://a.example.com/v1/ ", "a.example.com", "https://a.example.com/"] {
            assert_eq!(address(t).unwrap(), "https://a.example.com");
        }
        assert_eq!(address("https://openrouter.ai/api/v1").unwrap(), "https://openrouter.ai/api");
        assert_eq!(address("http://127.0.0.1:3000").unwrap(), "http://127.0.0.1:3000");
        assert_eq!(address("http://[::1]:3000/v1").unwrap(), "http://[::1]:3000");
        for t in ["", "http://a.example.com", "http://localhost.evil.com", "http://127.0.0.1@evil.com", "ftp://a", "https://", "https://a b", "https://a.com?x=1"] {
            assert!(address(t).is_err(), "{t}");
        }
        assert!(usable("sk-123456") && !usable("sk-1\r\nX: y") && !usable("sk"));
    }

    #[test]
    fn picks_and_reads() {
        let v = ["gpt-x", "claude-opus-5-6", "claude-haiku-4-5", "claude-haiku-5-5"].map(String::from);
        assert_eq!(small_model(&v), "claude-haiku-5-5");
        assert_eq!(small_model(&v[..2]), "claude-opus-5-6");
        assert_eq!((left(100_000_000.0, 2.5), left(20.0, 2.5)), ("不限额，已用 2.50".into(), "余额 17.50".into()));
        assert!(worth_switching(0) && worth_switching(503) && worth_switching(429) && !worth_switching(400));
        let l = Line { url: "https://a.com/x".into(), x_key: true, ..Default::default() };
        let e = Via { line: &l, key: "k", quick: true }.env("").unwrap();
        assert!(e.contains(&("ANTHROPIC_API_KEY", Some("k".into()))) && e.contains(&("ANTHROPIC_AUTH_TOKEN", None)) && e.contains(&("ANTHROPIC_BASE_URL", Some("https://a.com/x".into()))));
        assert_eq!(l.host(), "a.com");
        // A line without Claude: every name Claude Code may use means the line's own model.
        let l = Line { url: PRESETS[1].urls[0].0.into(), models: PRESETS[1].models.iter().map(|m| m.to_string()).collect(), ..Default::default() };
        let e = Via { line: &l, key: "k", quick: false }.env("claude-opus-5-6").unwrap();
        let get = |k: &str| e.iter().rfind(|x| x.0 == k).and_then(|x| x.1.clone()).unwrap_or_default();
        assert_eq!((get("ANTHROPIC_DEFAULT_OPUS_MODEL").as_str(), get("CLAUDE_CODE_MAX_CONTEXT_TOKENS").as_str(), get("ANTHROPIC_BASE_URL").as_str()), ("deepseek-v4-pro", "1000000", "https://api.deepseek.com/anthropic"));
        assert!(Via { line: &l, key: "k", quick: false }.env("deepseek-flash").unwrap().contains(&("ANTHROPIC_MODEL", Some("deepseek-flash".into()))));
        let at = |api, url: &str| Line { api, url: address(url).unwrap(), ..Default::default() }.at("x");
        assert_eq!(at(Api::Chat, "https://a.cn/api/paas/v4/chat/completions"), "https://a.cn/api/paas/v4/x");
        assert_eq!(at(Api::Chat, "https://g.com/v1beta/openai/"), "https://g.com/v1beta/openai/x");
        assert_eq!(at(Api::Responses, "https://api.openai.com/v1/responses"), "https://api.openai.com/v1/x");
        assert!(talks("gpt-6.1-sol") && !talks("text-embedding-3-large") && !talks("gpt-image-2"));
        for p in &PRESETS {
            assert!(p.urls.iter().all(|u| address(u.0).as_deref() == Ok(u.0)), "{}", p.name);
        }
    }

    #[test]
    fn models_on_and_off() {
        let v = |t: &[&str]| t.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        let mut l = Line { url: "https://a.com".into(), models: v(&["anthropic/claude-opus-5.6", "claude-haiku-5-5-20260901", "x"]), own: v(&["mine", "x"]), ..Default::default() };
        assert_eq!(l.all().count(), 4);
        assert!(!l.foreign());
        l.off = v(&["anthropic/claude-opus-5.6", "x"]).into_iter().collect();
        assert_eq!((l.hidden(), l.on().count()), (v(&["claude-opus-5-6"]), 2));
        l.off.insert("claude-haiku-5-5-20260901".into());
        // Without any Claude left on, the line's own model takes Claude's place.
        assert!(l.foreign() && l.main() == "mine");
        // A name typed into v0.11.1 is still the usual one, until it is switched off.
        let mut l = Line { model: "typed".into(), models: v(&["a"]), ..Default::default() };
        assert_eq!((l.main(), l.all().count(), l.foreign()), ("typed".into(), 2, true));
        l.off.insert("typed".into());
        assert_eq!(l.main(), "a");
        let at = |url: &str| Line { url: url.into(), ..Default::default() }.shelves();
        assert_eq!(at("https://api.deepseek.com/anthropic")[0], "https://api.deepseek.com/models");
        assert_eq!(at("https://dashscope-intl.aliyuncs.com/apps/anthropic")[0], "https://dashscope-intl.aliyuncs.com/compatible-mode/v1/models");
        assert_eq!(at("https://api.minimax.io/anthropic"), ["https://api.minimax.io/anthropic/v1/models", "https://api.minimax.io/v1/models"]);
        assert_eq!(at("http://localhost:11434"), ["http://localhost:11434/v1/models"]);
        // The key goes along, so no address may lead to another host.
        for (p, u) in PRESETS.iter().flat_map(|p| p.urls.iter().map(move |u| (p, u.0))) {
            assert!(Line { url: u.into(), api: p.api, ..Default::default() }.shelves().iter().all(|s| host(s) == host(u)));
        }
    }

    /// A service that speaks Anthropic's format under one address and keeps its list under another, as several do.
    #[test]
    fn finds_the_list() {
        use std::io::{BufRead, Write};
        let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/anthropic", s.local_addr().unwrap());
        std::thread::spawn(move || for c in s.incoming().map_while(Result::ok) {
            let mut lines = std::io::BufReader::new(&c).lines().map_while(Result::ok).take_while(|l| !l.is_empty());
            let first = lines.next().unwrap_or_default();
            let good = lines.fold(false, |g, l| g | l.eq_ignore_ascii_case("authorization: bearer sk-good"));
            let (code, body) = match first.split(' ').nth(1) {
                Some("/v1/models") if !good => (401, "{}"),
                Some("/v1/models") => (200, r#"{"data":[{"id":"a","context_window":200000},{"id":"text-embedding-1"},{"id":"b"}]}"#),
                _ => (404, "not here"),
            };
            let _ = write!(&c, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        });
        let l = Line { url, model: "b".into(), models: vec!["old".into()], ..Default::default() };
        let got = fetch(&l, "sk-good").unwrap();
        assert_eq!((got.models, got.reads.get("a"), got.listed > 0, got.x_key), (vec!["b".to_string(), "a".into()], Some(&200_000), true, false));
        assert_eq!(fetch(&l, "sk-wrong").unwrap_err(), "密钥不对");
        let none = Line { url: l.url.replace("/anthropic", "/other"), ..l.clone() };
        assert!(fetch(&none, "sk-good").unwrap_err().starts_with("对方没有模型列表"));
        assert_eq!(fetch(&Line { url: "http://127.0.0.1:9".into(), ..l }, "sk-good").unwrap_err(), "连不上");
    }

    /// Against a running relay ($RUSEL_LINE_URL, $RUSEL_LINE_KEYS). Also run under Wine, for the Windows client.
    #[test]
    fn asks_a_relay() {
        let (Ok(url), Ok(keys)) = (std::env::var("RUSEL_LINE_URL"), std::env::var("RUSEL_LINE_KEYS")) else { return };
        let l = Line { url: url.clone(), ..Default::default() };
        let good = test(&l, keys.split(',').next().unwrap());
        assert!(good.ok == Some(true) && good.models.len() > 1 && good.balance.starts_with("余额"), "{good:?}");
        let bad = test(&l, "sk-not-a-key");
        assert!(bad.ok == Some(false) && bad.said.starts_with("密钥不对"), "{bad:?}");
        let gone = test(&Line { url: "http://127.0.0.1:9".into(), ..Default::default() }, "sk-123456");
        assert_eq!((gone.ok, gone.said.as_str()), (Some(false), "连不上"));
        if cfg!(windows) {
            assert!(store::key::save("line-test", "sk-abc"));
            assert_eq!(store::key::load("line-test").as_deref(), Some("sk-abc"));
            store::key::clear("line-test");
            assert_eq!(store::key::load("line-test"), None);
        }
    }

    /// Against the stand-ins of `openai_services_work`. Also run under Wine, for the Windows client: an answer has
    /// to pass through while it arrives, and a slow one has to be kept alive.
    #[test]
    fn asks_openai_services() {
        use std::io::{Read, Write};
        let Ok(urls) = std::env::var("RUSEL_OPENAI_URLS") else { return };
        for (n, url) in urls.split(',').enumerate() {
            let l = Line { id: format!("t{n}"), url: address(url).unwrap(), ..Default::default() };
            let good = test(&l, "sk-good");
            assert!(good.ok == Some(true) && good.api == [Api::Chat, Api::Responses][n] && good.models.len() == 2, "{good:?}");
            assert!(test(&good, "sk-wrong").said.starts_with("密钥不对"));
            assert_eq!(test(&good, "sk-broke").said, "余额不够：You exceeded your current quota");
            let (base, word) = bridge::open(&good, "sk-good").unwrap();
            let (place, path) = base.trim_start_matches("http://").split_once('/').unwrap();
            let ask = |word: &str, text: &str| {
                let body = json!({"model": "gpt-big", "max_tokens": 99, "stream": true, "messages": [{"role": "user", "content": text}]}).to_string();
                let mut c = std::net::TcpStream::connect(place).unwrap();
                write!(c, "POST /{path}/v1/messages?beta=true HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {word}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
                let (mut all, mut part, mut reads) = (String::new(), [0u8; 4096], 0);
                while let Ok(n @ 1..) = c.read(&mut part) {
                    all += &String::from_utf8_lossy(&part[..n]);
                    reads += 1;
                }
                (all, reads)
            };
            let (all, reads) = ask(&word, "hi");
            assert!(all.starts_with("HTTP/1.1 200") && all.contains("message_stop") && all.ends_with("0\r\n\r\n"), "{all}");
            assert!(n == 1 || reads > 5, "the answer came in {reads} pieces");
            assert!(ask("guess", "hi").0.starts_with("HTTP/1.1 401"));
            if n == 0 {
                assert!(ask(&word, "slow").0.contains("event: ping"));
                assert!(ask(&word, "cut-off").0.contains("event: error"));
            }
        }
    }

    /// A service in Anthropic's format that knows only the older thinking ($RUSEL_OLDER_URL). Also run under Wine.
    #[test]
    fn asks_an_older_service() {
        use std::io::{Read, Write};
        let Ok(url) = std::env::var("RUSEL_OLDER_URL") else { return };
        let good = test(&Line { id: "older".into(), url: address(&url).unwrap(), ..Default::default() }, "sk-good");
        assert!(good.ok == Some(true) && good.api == Api::Claude && !good.older && good.models == ["older-one", "older-strict"], "{good:?}");
        let l = Line { older: true, ..good };
        let ask = |key: &str, model: &str, text: &str| {
            let env = Via { line: &l, key, quick: false }.env("").unwrap();
            let get = |k: &str| env.iter().find(|e| e.0 == k).and_then(|e| e.1.clone()).unwrap_or_default();
            assert!(get("ANTHROPIC_AUTH_TOKEN") != key && get("CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS").is_empty());
            let base = get("ANTHROPIC_BASE_URL");
            let (place, path) = base.trim_start_matches("http://").split_once('/').unwrap();
            let body = json!({"model": model, "max_tokens": 32000, "stream": true, "thinking": {"type": "adaptive"}, "output_config": {"effort": "high"}, "messages": [{"role": "user", "content": text}]}).to_string();
            let mut c = std::net::TcpStream::connect(place).unwrap();
            write!(c, "POST /{path}/v1/messages?beta=true HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nanthropic-version: 2023-06-01\r\nContent-Length: {}\r\n\r\n{body}", get("ANTHROPIC_AUTH_TOKEN"), body.len()).unwrap();
            let mut all = vec![];
            let _ = c.read_to_end(&mut all);
            String::from_utf8_lossy(&all).into_owned()
        };
        for m in ["older-one", "older-strict", "older-strict"] {
            let all = ask("sk-good", m, "hi");
            assert!(all.starts_with("HTTP/1.1 200") && all.contains("thinking_delta") && all.contains("message_stop") && all.ends_with("0\r\n\r\n"), "{all}");
        }
        let all = ask("sk-good", "older-one", "cut-off");
        assert!(all.starts_with("HTTP/1.1 200") && !all.ends_with("0\r\n\r\n"), "{all}");
        let all = ask("sk-wrong", "older-one", "hi");
        assert!(all.starts_with("HTTP/1.1 401") && all.contains("Incorrect API key"), "{all}");
    }
}
