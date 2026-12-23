//! Adding a line from what a relay's page gives: the `ccswitch://` link behind its "CC Switch" button, or the
//! lines it tells people to paste into a terminal or a settings file. Nothing is added before the user agreed.
//! The link's form: github.com/farion1231/cc-switch, docs/user-manual, 5.3.
use crate::i18n::tr;
use crate::bridge::Api;
use crate::lines::{address, usable, Draft};
use crate::settings::{line, note, pills};
use crate::setup::reg;
use crate::theme::*;
use crate::{tf, App};
use egui::{vec2, RichText, Ui};
use serde_json::Value;
use std::path::Path;

const KEY: &str = if cfg!(test) { r"Software\Classes\ccswitch-rusel-test" } else { r"Software\Classes\ccswitch" };
const OPEN: &str = if cfg!(test) { r"Software\Classes\ccswitch-rusel-test\shell\open\command" } else { r"Software\Classes\ccswitch\shell\open\command" };
pub const START: &str = "ccswitch://";

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Link {
    pub name: String,
    pub url: String,
    pub key: String,
    /// The usual one first.
    pub models: Vec<String>,
    /// Where the link says so; else the test finds out.
    pub api: Option<Api>,
}

/// `%41` and `+` as they stand in a link.
fn plain(t: &str) -> String {
    let b = t.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| t.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(if b[i] == b'+' { b' ' } else { b[i] }));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Base64 in either alphabet; a `+` may have become a space on the way.
fn unpack(t: &str) -> Option<Vec<u8>> {
    let (mut out, mut have, mut bits) = (vec![], 0u32, 0);
    for c in t.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' | b' ' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        (have, bits) = (have << 6 | v as u32, bits + 6);
        if bits >= 8 {
            bits -= 8;
            out.push((have >> bits) as u8);
            have &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The value set for `name` in a shell command, a .env file or a JSON file.
fn value(t: &str, name: &str) -> Option<String> {
    t.match_indices(name).find_map(|(i, _)| {
        // Not the end of a longer name, nor its beginning.
        if t[..i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_') { return None }
        let rest = t[i + name.len()..].trim_start_matches(['"', '\'']).trim_start();
        // `NAME=x`, `"NAME": "x"`, and Windows' `setx NAME x`.
        let rest = match rest.strip_prefix(['=', ':']) {
            Some(r) => r,
            None if t[..i].trim_end().ends_with("setx") => rest,
            None => return None,
        };
        let v: String = rest.trim_start().trim_start_matches(['"', '\'']).chars().take_while(|c| !c.is_whitespace() && !['"', '\'', ',', ';', '}'].contains(c)).collect();
        (!v.is_empty()).then_some(v)
    })
}

fn models(all: [Option<String>; 5]) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for m in all.into_iter().flatten() {
        // `[1m]` is Claude Code's own mark, no part of the name.
        let m = m.trim().trim_end_matches("[1m]").to_string();
        if !m.is_empty() && m.len() < 120 && m.chars().all(|c| c.is_ascii_graphic()) && !v.contains(&m) { v.push(m) }
    }
    v
}

pub fn parse(t: &str) -> Result<Link, String> {
    let t = t.trim();
    let none = || tr("剪贴板里没有认得的导入链接。请在中转站的令牌页面点“CC Switch”，或者复制它给的 ANTHROPIC_BASE_URL 和密钥那几行。").to_string();
    if t.len() > 64_000 { return Err(none()) }
    let l = if let Some(i) = t.find(START) {
        let t = t[i + START.len()..].split_whitespace().next().unwrap_or("");
        let (path, rest) = t.split_once('?').ok_or_else(none)?;
        if path.trim_end_matches('/') != "v1/import" { return Err(tr("这个导入链接的版本太新，Rusel 还不认得。").into()) }
        let get = |k: &str| rest.split('#').next()?.split('&').filter_map(|p| p.split_once('=')).find(|p| p.0 == k).map(|p| plain(p.1)).filter(|v| !v.trim().is_empty());
        if get("resource").as_deref() != Some("provider") { return Err(tr("这个链接导入的不是线路。技能和插件请到“技能和插件”里装。").into()) }
        let app = get("app").unwrap_or_default();
        let api = match get("apiFormat").as_deref() {
            Some("anthropic") => Some(Api::Claude),
            Some("openai_chat") => Some(Api::Chat),
            Some("openai_responses") => Some(Api::Responses),
            Some(_) => return Err(tr("这个链接用的是 Gemini 的接口，Rusel 用不了。请在对方网站选 Claude 再导入。").into()),
            None if ["gemini", "agy"].contains(&app.as_str()) => return Err(tr("这个链接用的是 Gemini 的接口，Rusel 用不了。请在对方网站选 Claude 再导入。").into()),
            None => None,
        };
        // What isn't in the link itself may be in the settings file it carries.
        let more: Value = get("config").and_then(|c| serde_json::from_slice(&unpack(&c)?).ok()).unwrap_or_default();
        let env = |k: &str| more["env"][k].as_str().map(str::to_string);
        Link {
            name: get("name").unwrap_or_default(),
            url: get("endpoint").or(env("ANTHROPIC_BASE_URL")).unwrap_or_default(),
            key: get("apiKey").or(env("ANTHROPIC_AUTH_TOKEN")).or(env("ANTHROPIC_API_KEY")).or(more["auth"]["OPENAI_API_KEY"].as_str().map(str::to_string)).unwrap_or_default(),
            models: models([get("model").or(env("ANTHROPIC_MODEL")), get("opusModel").or(env("ANTHROPIC_DEFAULT_OPUS_MODEL")), get("sonnetModel").or(env("ANTHROPIC_DEFAULT_SONNET_MODEL")), get("haikuModel").or(env("ANTHROPIC_DEFAULT_HAIKU_MODEL")), get("fableModel")]),
            api,
        }
    } else {
        let v = |k| value(t, k);
        Link {
            name: String::new(),
            url: v("ANTHROPIC_BASE_URL").or_else(|| v("OPENAI_BASE_URL")).ok_or_else(none)?,
            key: v("ANTHROPIC_AUTH_TOKEN").or_else(|| v("ANTHROPIC_API_KEY")).or_else(|| v("OPENAI_API_KEY")).unwrap_or_default(),
            models: models([v("ANTHROPIC_MODEL"), v("ANTHROPIC_DEFAULT_OPUS_MODEL"), v("ANTHROPIC_DEFAULT_SONNET_MODEL"), v("ANTHROPIC_DEFAULT_HAIKU_MODEL"), None]),
            api: None,
        }
    };
    // Several addresses of one service stand in a row; the first is the usual one.
    let url = address(l.url.split(',').map(str::trim).find(|u| !u.is_empty()).ok_or_else(|| tr("这个链接里没有网址或密钥，请从对方网站重新导入。").to_string())?)?;
    let key = l.key.trim().to_string();
    if !usable(&key) { return Err(tr("这个链接里没有网址或密钥，请从对方网站重新导入。").into()) }
    let name: String = l.name.chars().filter(|c| !c.is_control()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
    Ok(Link { name, url, key, ..l })
}

/// Enough of a key to tell it from another.
fn masked(k: &str) -> String {
    if k.len() < 16 { "••••••••".into() } else { format!("{}••••••{}", &k[..5], &k[k.len() - 4..]) }
}

/// A name and what stands behind it.
pub fn row(ui: &mut Ui, name: &str, t: &str) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(64.0, 20.0), egui::Layout::left_to_right(egui::Align::Min), |ui| {
            ui.set_min_width(64.0);
            ui.label(RichText::new(name).size(13.5).color(look(ui).dim));
        });
        ui.add(egui::Label::new(RichText::new(t).size(13.5)).wrap());
    });
}

// ---- who opens the links ----

/// The program that opens `ccswitch://` links for this user.
fn opener() -> Option<String> {
    reg::text(OPEN, "").filter(|t| !t.is_empty())
}

pub fn opened_by(exe: &Path) -> bool {
    opener().is_some_and(|t| t.contains(&*exe.to_string_lossy()))
}

pub fn take(exe: &Path) {
    let _ = reg::set(KEY, "", "URL:ccswitch");
    let _ = reg::set(KEY, "URL Protocol", "");
    let _ = reg::set(OPEN, "", &format!("\"{}\" \"%1\"", exe.display()));
}

/// Leaves the links to the program that had them before, if there was one.
pub fn give_back(before: &str) {
    if before.is_empty() { reg::drop_all(KEY) } else { let _ = reg::set(OPEN, "", before); }
}

impl App {
    pub fn open_link(&mut self, t: &str) {
        self.lines.link = Some(parse(t));
    }

    /// Asks before a line from a link is added.
    pub fn link_view(&mut self, ui: &Ui) {
        let Some(got) = self.lines.link.take() else { return };
        let l = look(ui);
        let (mut add, mut done) = (None, false);
        let r = egui::Modal::new("link".into()).frame(egui::Frame::popup(ui.style()).inner_margin(24).corner_radius(16)).show(ui.ctx(), |ui| {
            ui.set_width(440.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            let k = match &got {
                Err(e) => {
                    ui.label(RichText::new(tr("没有导入")).font(bold(18.0)));
                    ui.add(egui::Label::new(RichText::new(e).size(14.0).color(l.dim).line_height(Some(22.0))).wrap());
                    done = button(ui, None, tr("知道了"), true, None, 34.0).clicked();
                    return;
                }
                Ok(k) => k,
            };
            let old = self.same_line(k);
            ui.label(RichText::new(if old.is_some() { tr("更新这条线路？") } else { tr("添加这条线路？") }).font(bold(18.0)));
            egui::Frame::new().fill(l.soft).corner_radius(10).inner_margin(14).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if !k.name.is_empty() { row(ui, tr("名字"), &k.name) }
                row(ui, tr("网址"), &k.url);
                row(ui, tr("密钥"), &masked(&k.key));
                if !k.models.is_empty() { row(ui, tr("模型"), &k.models.join(tr("、"))) }
            });
            note(ui, tr("线路的经营者能看到你发送的全部内容，只加你信得过的。"));
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if button(ui, None, tr("添加并使用"), true, None, 34.0).clicked() { add = Some(true) }
                if button(ui, None, tr("只添加"), false, None, 34.0).clicked() { add = Some(false) }
                done = button(ui, None, tr("取消"), false, None, 34.0).clicked();
            });
        });
        if let (Some(go), Ok(k)) = (add, &got) {
            match self.add_link(k, go) {
                Ok(()) => return,
                Err(e) => return self.lines.link = Some(Err(e)),
            }
        }
        if !done && !r.should_close() { self.lines.link = Some(got) }
    }

    /// The line this link was added as before.
    fn same_line(&self, k: &Link) -> Option<String> {
        self.sh.saved.lines.iter().find(|x| x.url == k.url && (x.name == k.name && !k.name.is_empty() || self.sh.keys.get(&x.id) == Some(&k.key))).map(|x| x.id.clone())
    }

    fn add_link(&mut self, k: &Link, go: bool) -> Result<(), String> {
        let old = self.same_line(k);
        let name = if k.name.is_empty() { old.as_ref().and_then(|i| self.sh.saved.lines.iter().find(|x| x.id == *i)).map_or(String::new(), |x| x.name.clone()) } else { k.name.clone() };
        let id = self.save_line(&Draft { id: old.unwrap_or_default(), name, url: k.url.clone(), key: k.key.clone(), ..Default::default() })?;
        if let Some(x) = self.sh.saved.lines.iter_mut().find(|x| x.id == id) {
            if let Some(m) = k.models.first() { x.model = m.clone() }
            // Until the service gives its list, and for those it leaves out.
            for m in &k.models { if !x.own.contains(m) { x.own.push(m.clone()) } }
            if let Some(a) = k.api { x.api = a }
        }
        self.sh.saved.save();
        self.test_line(&id);
        if go { self.use_line(&id) }
        Ok(())
    }

    /// In Settings > Lines: whether a click on a relay's button comes here.
    pub fn link_line(&mut self, ui: &mut Ui) {
        if !crate::setup::HERE { return }
        let Some(exe) = crate::setup::me() else { return };
        let now = opened_by(&exe);
        let other = opener().filter(|_| !now).map(|t| t.trim_start_matches('"').split('"').next().unwrap_or("").rsplit('\\').next().unwrap_or("").to_string()).filter(|t| !t.is_empty());
        let about = other.map_or_else(|| tr("在网页上点一下，网址、密钥和模型就填好了，添加前会先问你").to_string(), |o| tf!("现在由 {} 打开。关掉时会还给它", o));
        line(ui, tr("中转站的“CC Switch”按钮"), &about, 200.0, |ui| match pills(ui, now, &[(true, tr("用 Rusel 打开")), (false, tr("关"))]) {
            Some(true) => {
                self.sh.saved.link_before = opener().unwrap_or_default();
                self.sh.saved.save();
                take(&exe);
            }
            Some(false) => give_back(&self.sh.saved.link_before),
            None => {}
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_links() {
        // As New API makes them.
        let k = parse("ccswitch://v1/import?resource=provider&app=claude&name=My+Relay%E7%AB%99&endpoint=https%3A%2F%2Fapi.example.com&apiKey=sk-abc%2Bdef123456&model=claude-opus-5-6&haikuModel=claude-haiku-5-5&sonnetModel=claude-opus-5-6&homepage=https%3A%2F%2Fapi.example.com&enabled=true").unwrap();
        assert_eq!(k, Link { name: "My Relay站".into(), url: "https://api.example.com".into(), key: "sk-abc+def123456".into(), models: vec!["claude-opus-5-6".into(), "claude-haiku-5-5".into()], api: None });
        // Made for another program, with a version in the address and a second address.
        let k = parse("点这里 ccswitch://v1/import?resource=provider&app=codex&name=x&endpoint=https://a.example.com/v1,https://b.example.com/v1&apiKey=sk-123456&apiFormat=openai_chat 谢谢").unwrap();
        assert_eq!((k.url.as_str(), k.api), ("https://a.example.com", Some(Api::Chat)));
        // Everything in the settings it carries.
        let c = crate::store::base64(br#"{"env":{"ANTHROPIC_BASE_URL":"https://c.example.com/","ANTHROPIC_AUTH_TOKEN":"sk-654321","ANTHROPIC_MODEL":"m-1[1m]"}}"#).replace('+', "%2B").replace('=', "%3D");
        let k = parse(&format!("ccswitch://v1/import?resource=provider&app=claude&name=c&config={c}")).unwrap();
        assert_eq!((k.url.as_str(), k.key.as_str(), k.models), ("https://c.example.com", "sk-654321", vec!["m-1".to_string()]));
        for bad in [
            "", "https://api.example.com", "ccswitch://", "ccswitch://v1/import", "ccswitch://v2/import?resource=provider", "ccswitch://v1/import?resource=mcp&config=e30",
            "ccswitch://v1/import?resource=provider&app=gemini&name=x&endpoint=https://a.example.com&apiKey=sk-123456",
            "ccswitch://v1/import?resource=provider&app=claude&name=x&endpoint=https://a.example.com",
            "ccswitch://v1/import?resource=provider&app=claude&name=x&endpoint=http://a.example.com&apiKey=sk-123456",
            "ccswitch://v1/import?resource=provider&app=claude&name=x&endpoint=file:///c:/x&apiKey=sk-123456",
            "ccswitch://v1/import?resource=provider&app=claude&name=x&endpoint=https://a.example.com&apiKey=sk-1%0d%0aX-Evil: 1",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert_eq!(plain("100%&%zz%e4%bd%a0"), "100%&%zz你");
    }

    #[test]
    fn reads_what_is_pasted() {
        for t in [
            "export ANTHROPIC_BASE_URL=https://api.example.com/v1\nexport ANTHROPIC_AUTH_TOKEN=\"sk-abcdef\"\nexport ANTHROPIC_MODEL='x-1'",
            "$env:ANTHROPIC_BASE_URL = \"https://api.example.com\"; $env:ANTHROPIC_AUTH_TOKEN=\"sk-abcdef\"; $env:ANTHROPIC_MODEL=\"x-1\"",
            "{\"env\": {\"ANTHROPIC_AUTH_TOKEN\": \"sk-abcdef\", \"ANTHROPIC_BASE_URL\": \"https://api.example.com\", \"ANTHROPIC_MODEL\":\"x-1\"}}",
            "setx ANTHROPIC_BASE_URL \"https://api.example.com\"\nsetx ANTHROPIC_AUTH_TOKEN sk-abcdef\nsetx ANTHROPIC_MODEL x-1",
        ] {
            assert_eq!(parse(t).unwrap(), Link { url: "https://api.example.com".into(), key: "sk-abcdef".into(), models: vec!["x-1".into()], ..Default::default() }, "{t}");
        }
        assert!(masked("sk-abcdefghijklmnop").starts_with("sk-ab•") && !masked("short-key").contains('s'));
    }

    #[test]
    fn links_go_back() {
        let mine = Path::new(r"C:\Rusel\rusel.exe");
        assert!(!opened_by(mine));
        reg::set(OPEN, "", r#""C:\Other\cc-switch.exe" "%1""#).unwrap();
        let before = opener().unwrap();
        take(mine);
        assert!(opened_by(mine));
        give_back(&before);
        assert_eq!(opener(), Some(before));
        give_back("");
        assert_eq!(opener(), None);
    }
}
