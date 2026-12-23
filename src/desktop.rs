//! What other programs set up for Claude Desktop also works here: the model service in its third-party
//! configuration (cc-switch, Ollama, relays' and companies' installers write it) and the tools (MCP servers) in
//! claude_desktop_config.json. Both are only read, never written.
//! The form: claude.com/docs/third-party/claude-desktop/configuration-format
use crate::bridge::Api;
use crate::i18n::tr;
use crate::lines::{address, usable, Line};
use crate::settings::{line, note, pills};
use crate::theme::*;
use crate::{tf, App};
use egui::{RichText, Ui};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

/// The line that follows Claude Desktop's settings.
pub const ID: &str = "desktop";

#[derive(Clone, Default, PartialEq, Debug)]
pub enum Found {
    #[default]
    Nothing,
    Service(Box<Line>, String),
    /// There is one, but Rusel can't use it; why.
    Unusable(String),
}

#[derive(Default)]
pub struct State {
    found: Found,
    /// The file with its tools, and their names.
    tools: Option<(PathBuf, Vec<String>)>,
    pub at: Option<Instant>,
    /// Asking whether to use what was found.
    pub ask: bool,
}

/// The folders Claude Desktop may keep `Claude` or `Claude-3p` in. The one from the Microsoft Store has its own.
fn places(third: bool) -> Vec<PathBuf> {
    let name = if third { "Claude-3p" } else { "Claude" };
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    if cfg!(windows) {
        let (Some(local), Some(roam)) = (var("LOCALAPPDATA"), var("APPDATA")) else { return vec![] };
        let store = local.join(r"Packages\Claude_pzs8sxrjxfjjc\LocalCache");
        vec![local.join(name), roam.join(name), store.join("Local").join(name), store.join("Roaming").join(name)]
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support").join(name)).into_iter().collect()
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config"))).map(|c| c.join(name)).into_iter().collect()
    }
}

fn changed(p: &Path) -> Option<SystemTime> {
    p.metadata().ok()?.modified().ok()
}

fn json(p: &Path) -> Option<Value> {
    if p.metadata().ok()?.len() > 2 << 20 { return None }
    let b = std::fs::read(p).ok()?;
    serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)).ok()
}

/// The configuration in use and what it is called: the administrator's before the user's.
fn config() -> Option<(String, Value)> {
    #[cfg(windows)]
    if let Some(v) = crate::setup::reg::policy(r"SOFTWARE\Policies\Claude", &KEYS) {
        return Some((String::new(), v));
    }
    let lib = places(true).into_iter().map(|d| d.join("configLibrary")).filter_map(|d| Some((changed(&d.join("_meta.json"))?, d))).max()?.1;
    applied(&lib)
}

/// Every key read here, for the registry.
#[cfg_attr(not(windows), allow(dead_code))]
const KEYS: [&str; 9] = ["inferenceProvider", "inferenceCredentialKind", "inferenceGatewayBaseUrl", "inferenceGatewayApiKey", "inferenceGatewayAuthScheme", "inferenceCustomHeaders", "inferenceModels", "inferenceAnthropicApiKey", "inferenceCredentialHelper"];

fn applied(lib: &Path) -> Option<(String, Value)> {
    let meta = json(&lib.join("_meta.json"))?;
    let id = meta["appliedId"].as_str()?;
    // The name of a file in this folder and nothing else.
    if id.is_empty() || id.len() > 100 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { return None }
    let name = meta["entries"].as_array().into_iter().flatten().find(|e| e["id"] == id).and_then(|e| e["name"].as_str()).unwrap_or("");
    let name = name.chars().filter(|c| !c.is_control()).take(30).collect::<String>().trim().to_string();
    Some((name, json(&lib.join(format!("{id}.json")))?))
}

/// Lists and objects are written as text in the registry, and may be so in a file.
fn open(v: &Value) -> Value {
    v.as_str().and_then(|t| serde_json::from_str(t).ok()).unwrap_or_else(|| v.clone())
}

fn service(name: &str, v: &Value) -> Found {
    let text = |k: &str| v[k].as_str().map_or("", str::trim);
    let title = if name.is_empty() { "Claude Desktop".to_string() } else { format!("Claude Desktop · {name}") };
    let (url, key, x_key) = match text("inferenceProvider") {
        "" => return Found::Nothing,
        "gateway" => (text("inferenceGatewayBaseUrl"), text("inferenceGatewayApiKey"), text("inferenceGatewayAuthScheme") == "x-api-key"),
        "anthropic" => ("https://api.anthropic.com", text("inferenceAnthropicApiKey"), true),
        p => {
            let p = match p { "bedrock" | "mantle" => "Amazon Bedrock", "vertex" => "Google Vertex AI", "foundry" => "Azure AI Foundry", _ => p };
            return Found::Unusable(tf!("Claude Desktop 现在接的是 {}，Rusel 还用不了这一种。", p.chars().take(40).collect::<String>()));
        }
    };
    if key.is_empty() {
        return Found::Unusable(tr("Claude Desktop 现在的服务要用公司账号或程序取得密钥，Rusel 还用不了这一种。").into());
    }
    let url = match address(url) { Ok(u) => u, Err(e) => return Found::Unusable(e) };
    if !usable(key) { return Found::Unusable(tr("Claude Desktop 设置里的密钥不能用。").into()) }
    let mut l = Line { id: ID.into(), name: title, url, x_key, api: Api::Claude, ..Default::default() };
    for m in open(&v["inferenceModels"]).as_array().into_iter().flatten().take(200) {
        let Some(n) = m.as_str().or(m["name"].as_str()).map(|n| n.trim().trim_end_matches("[1m]")) else { continue };
        if n.is_empty() || n.len() > 120 || !n.chars().all(|c| c.is_ascii_graphic()) || l.models.iter().any(|x| x == n) { continue }
        l.models.push(n.into());
        // Some services take the name of a Claude model and answer with another; then this says which.
        if let Some(t) = m["labelOverride"].as_str().map(str::trim).filter(|t| !t.is_empty() && *t != n) {
            l.labels.insert(n.into(), t.chars().filter(|c| !c.is_control()).take(60).collect());
        }
        if m["supports1m"] == true { l.reads.insert(n.into(), 1_000_000); }
    }
    l.fixed = !l.models.is_empty();
    let plain = |t: &str| t.len() < 2000 && t.chars().all(|c| c == ' ' || c.is_ascii_graphic());
    for (k, t) in open(&v["inferenceCustomHeaders"]).as_object().into_iter().flatten() {
        if let Some(t) = t.as_str().filter(|t| plain(t) && !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) { l.headers.push((k.clone(), t.into())) }
    }
    Found::Service(Box::new(l), key.into())
}

/// The file with Claude Desktop's tools and their names.
pub fn tools() -> Option<(PathBuf, Vec<String>)> {
    let all = places(false).into_iter().chain(places(true)).map(|d| d.join("claude_desktop_config.json"));
    let mut have: Vec<_> = all.filter_map(|p| Some((changed(&p)?, tool_names(&json(&p)?)?, p))).collect();
    have.sort();
    have.pop().map(|(_, n, p)| (p, n))
}

/// None when there are none, or when one of them would keep Claude Code from starting.
fn tool_names(v: &Value) -> Option<Vec<String>> {
    let all = v["mcpServers"].as_object().filter(|m| !m.is_empty())?;
    let good = |v: &Value| v["command"].as_str().is_some_and(|c| !c.is_empty()) && (v["args"].is_null() || v["args"].as_array().is_some_and(|a| a.iter().all(Value::is_string))) && (v["env"].is_null() || v["env"].as_object().is_some_and(|e| e.values().all(Value::is_string)));
    all.values().all(good).then(|| all.keys().cloned().collect())
}

impl App {
    /// Follows Claude Desktop's settings. Looks at the files at most every two seconds, and only while Rusel draws.
    pub fn follow_desktop(&mut self) {
        if self.desktop.at.is_some_and(|t| t.elapsed().as_secs() < 2) { return }
        let first = self.desktop.at.replace(Instant::now()).is_none();
        self.desktop.tools = tools();
        let now = config().map_or(Found::Nothing, |(n, v)| service(&n, &v));
        if now == self.desktop.found && !first { return }
        let was = std::mem::replace(&mut self.desktop.found, now.clone());
        let used = self.sh.saved.line == ID;
        let at = self.sh.saved.lines.iter().position(|l| l.id == ID);
        let Found::Service(new, key) = now else {
            self.desktop.ask = false;
            self.sh.keys.remove(ID);
            if let Some(i) = at { self.sh.saved.lines.remove(i); }
            if used {
                self.use_line("");
                self.problem = tr("Claude Desktop 那边取消了模型服务，已经换回官方。").into();
            } else if at.is_some() {
                self.sh.saved.save();
            }
            return;
        };
        // What was found out about the same service, and what the user switched off, stays.
        let new = match at.map(|i| &self.sh.saved.lines[i]).filter(|o| o.url == new.url) {
            Some(o) => Line { models: if new.models.is_empty() { o.models.clone() } else { new.models.clone() }, model: o.model.clone(), own: o.own.clone(), off: o.off.clone(), older: o.older, ok: o.ok, ms: o.ms, balance: o.balance.clone(), listed: o.listed, api: o.api, ..*new },
            None => *new,
        };
        let host = new.url.clone();
        match at { Some(i) => self.sh.saved.lines[i] = new, None => self.sh.saved.lines.push(new) }
        self.sh.keys.insert(ID.into(), key);
        if used {
            // At the start everything is read anew anyway.
            if !first && was != self.desktop.found {
                self.use_line(ID);
                self.test_line(ID);
            }
        } else if self.sh.saved.desktop_asked != host {
            self.desktop.ask = true;
        }
        self.sh.saved.save();
    }

    /// Asked once for each service another program sets up.
    pub fn desktop_view(&mut self, ui: &Ui) {
        if !self.desktop.ask || !self.news.is_empty() || self.setup.open || self.lines.link.is_some() { return }
        let Some(x) = self.sh.saved.lines.iter().find(|l| l.id == ID).cloned() else { return };
        let l = look(ui);
        let mut yes = None;
        let r = egui::Modal::new("desktop".into()).frame(egui::Frame::popup(ui.style()).inner_margin(24).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(440.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(tr("也用 Claude Desktop 的模型服务吗？")).font(bold(18.0)));
            ui.add(egui::Label::new(RichText::new(tr("别的软件给 Claude Desktop 接好了模型，Rusel 认得这份设置。用上以后，在那边切换，这里也跟着换。")).size(14.0).color(l.dim).line_height(Some(22.0))).wrap());
            egui::Frame::new().fill(l.soft).corner_radius(10).inner_margin(14).show(ui, |ui| {
                ui.set_width(ui.available_width());
                crate::link::row(ui, tr("来源"), &x.name);
                crate::link::row(ui, tr("网址"), &x.url);
                let all: Vec<_> = x.models.iter().map(|m| x.label(m)).collect();
                if !all.is_empty() { crate::link::row(ui, tr("模型"), &(all.iter().take(6).cloned().collect::<Vec<_>>().join(tr("、")) + if all.len() > 6 { "…" } else { "" })) }
            });
            note(ui, tr("线路的经营者能看到你发送的全部内容，只加你信得过的。"));
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if button(ui, None, tr("使用"), true, None, 34.0).clicked() { yes = Some(true) }
                if button(ui, None, tr("不用"), false, None, 34.0).clicked() { yes = Some(false) }
            });
        });
        if yes.is_some() || r.should_close() {
            self.desktop.ask = false;
            self.sh.saved.desktop_asked = x.url;
            self.sh.saved.save();
        }
        if yes == Some(true) {
            self.use_line(ID);
            self.test_line(ID);
        }
    }

    /// In Settings > Lines, when there is something Rusel can't use.
    pub fn desktop_note(&self, ui: &mut Ui) {
        if let Found::Unusable(why) = &self.desktop.found { note(ui, why) }
    }

    /// In Settings > Skills & plugins.
    pub fn desktop_tools_line(&mut self, ui: &mut Ui) {
        let Some((_, names)) = self.desktop.tools.clone() else { return };
        let some = names.iter().take(4).cloned().collect::<Vec<_>>().join(tr("、")) + if names.len() > 4 { "…" } else { "" };
        line(ui, tr("用 Claude Desktop 里的工具（MCP）"), &some, 130.0, |ui| {
            if let Some(v) = pills(ui, self.sh.saved.desktop_tools, &[(false, tr("关")), (true, tr("开"))]) {
                self.sh.saved.desktop_tools = v;
                self.sh.saved.save();
                self.reload_engines();
            }
        });
        ui.add_space(14.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_what_others_write() {
        let d = std::env::temp_dir().join(format!("rusel-desktop-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let put = |n: &str, v: Value| std::fs::write(d.join(n), v.to_string()).unwrap();
        put("_meta.json", json!({"appliedId": "00000000-0000-4000-8000-000000000001", "entries": [{"id": "a", "name": "Old"}, {"id": "00000000-0000-4000-8000-000000000001", "name": "CC Switch"}]}));
        // As cc-switch writes it when it answers with another service's models.
        put("00000000-0000-4000-8000-000000000001.json", json!({"coworkEgressAllowedHosts": ["*"], "disableDeploymentModeChooser": true, "inferenceGatewayApiKey": "token-123", "inferenceGatewayAuthScheme": "bearer", "inferenceGatewayBaseUrl": "http://127.0.0.1:15721/claude-desktop", "inferenceProvider": "gateway",
            "inferenceModels": [{"name": "claude-sonnet-5", "labelOverride": "DeepSeek V4", "supports1m": true}, "claude-opus-5"]}));
        let (n, v) = applied(&d).unwrap();
        let Found::Service(l, k) = service(&n, &v) else { panic!() };
        assert_eq!((l.name.as_str(), l.url.as_str(), k.as_str(), l.x_key), ("Claude Desktop · CC Switch", "http://127.0.0.1:15721/claude-desktop", "token-123", false));
        assert_eq!((l.models.clone(), l.label("claude-sonnet-5"), l.reads["claude-sonnet-5"]), (vec!["claude-sonnet-5".to_string(), "claude-opus-5".into()], "DeepSeek V4".into(), 1_000_000));
        // It has to be told which model answers, though the names are Claude's.
        assert!(l.foreign() && l.main() == "claude-sonnet-5" && l.pick("claude-opus-5") == "claude-opus-5" && l.pick("opus") == "claude-sonnet-5");
        // Not a way out of the folder.
        put("_meta.json", json!({"appliedId": "../x"}));
        assert!(applied(&d).is_none());
        put("_meta.json", json!({"entries": []}));
        assert!(applied(&d).is_none());
        std::fs::remove_dir_all(&d).unwrap();
        // As text, the way the registry has it.
        let Found::Service(l, _) = service("", &json!({"inferenceProvider": "gateway", "inferenceGatewayBaseUrl": "https://gw.example.com/v1", "inferenceGatewayApiKey": "sk-example", "inferenceGatewayAuthScheme": "x-api-key", "inferenceModels": "[\"m-1\",{\"name\":\"m-2\"}]", "inferenceCustomHeaders": "{\"X-Org-Id\":\"team1\",\"Bad\\nName\":\"x\",\"Y\":\"a\\r\\nb\"}"})) else { panic!() };
        assert_eq!((l.url.as_str(), l.x_key, l.models.len(), l.headers.clone()), ("https://gw.example.com", true, 2, vec![("X-Org-Id".to_string(), "team1".to_string())]));
        assert!(matches!(service("", &json!({"inferenceProvider": "bedrock"})), Found::Unusable(t) if t.contains("Bedrock")));
        assert!(matches!(service("", &json!({"inferenceProvider": "gateway", "inferenceGatewayBaseUrl": "https://a.example.com", "inferenceCredentialKind": "interactive"})), Found::Unusable(_)));
        assert!(matches!(service("", &json!({"inferenceProvider": "gateway", "inferenceGatewayBaseUrl": "http://a.example.com", "inferenceGatewayApiKey": "sk-example"})), Found::Unusable(_)));
        assert_eq!(service("", &json!({"disableAutoUpdates": true})), Found::Nothing);
    }

    #[test]
    fn reads_tools() {
        assert_eq!(tool_names(&json!({"preferences": {}, "mcpServers": {"b": {"command": "npx", "args": ["-y", "x"], "env": {"K": "v"}}, "a": {"command": "uvx"}}})).unwrap().len(), 2);
        for bad in [json!({}), json!({"mcpServers": {}}), json!({"mcpServers": {"a": {}}}), json!({"mcpServers": {"a": {"command": "x", "args": [1]}}})] {
            assert_eq!(tool_names(&bad), None);
        }
    }
}
