//! The interface's language. The Chinese text in the code is the key; another language is a table from
//! it. A text missing from a table stays Chinese, and a test keeps that from happening.
//!
//! To add a language: write `i18n/xx.rs` and `i18n/personas_xx.rs` like the English ones, and add a
//! line to `LANGS`.
mod en;
mod personas_en;

use crate::personas::Words;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;

type Table = &'static [(&'static str, &'static str)];

pub struct Lang {
    /// The start of the system's language tags, and what is saved when it is chosen.
    pub code: &'static str,
    /// In the language itself, so its readers find it whatever the interface says now.
    pub name: &'static str,
    text: Table,
    personas: &'static [(&'static str, Words)],
}

pub static LANGS: [Lang; 2] = [
    Lang { code: "zh", name: "简体中文", text: &[], personas: &[] },
    Lang { code: "en", name: "English", text: &en::TEXT, personas: &personas_en::PERSONAS },
];
/// For everyone whose language is not here yet.
const COMMON: usize = 1;

// Tests run side by side in one process, so there each thread has its own language.
#[cfg(not(test))]
mod now {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    static NOW: AtomicUsize = AtomicUsize::new(0);
    pub fn get() -> usize { NOW.load(Relaxed) }
    pub fn set(i: usize) { NOW.store(i, Relaxed) }
}
#[cfg(test)]
mod now {
    thread_local!(static NOW: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
    pub fn get() -> usize { NOW.get() }
    pub fn set(i: usize) { NOW.set(i) }
}

/// Switches to the saved choice; empty, or one this version does not have, follows the system.
pub fn choose(saved: &str) {
    if cfg!(test) && saved.is_empty() {
        return; // a test says which language it is for
    }
    now::set(LANGS.iter().position(|l| l.code == saved).unwrap_or_else(|| {
        static SYSTEM: OnceLock<usize> = OnceLock::new();
        *SYSTEM.get_or_init(|| best(&system()))
    }));
}

/// The first of the system's languages, in the user's order, that there is a table for.
fn best(tags: &[String]) -> usize {
    tags.iter().find_map(|t| {
        let main = t.split(['-', '_', '.']).next().unwrap_or("");
        LANGS.iter().position(|l| l.code.eq_ignore_ascii_case(main))
    }).unwrap_or(COMMON)
}

/// The languages Windows shows its own interface in, best first, such as `zh-CN`.
#[cfg(windows)]
fn system() -> Vec<String> {
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let (mut count, mut len) = (0, 0);
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, std::ptr::null_mut(), &mut len) == 0 {
            return vec![];
        }
        let mut buf = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buf.as_mut_ptr(), &mut len) == 0 {
            return vec![];
        }
        buf.split(|c| *c == 0).filter(|t| !t.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

/// Programs opened from the Dock get no LANG, so the setting itself is read.
#[cfg(target_os = "macos")]
fn system() -> Vec<String> {
    let out = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output();
    let out = out.map_or(String::new(), |o| String::from_utf8_lossy(&o.stdout).into_owned());
    out.split(['(', ')', ',', '"', '\n']).map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system() -> Vec<String> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let main = var("LC_ALL").or_else(|| var("LC_MESSAGES")).or_else(|| var("LANG")).unwrap_or_default();
    // LANGUAGE is a list in the user's order; it does not count in the plain C locale.
    let more = var("LANGUAGE").filter(|_| !matches!(main.split('.').next(), Some("" | "C" | "POSIX"))).unwrap_or_default();
    more.split(':').chain([main.as_str()]).filter(|t| !t.is_empty()).map(String::from).collect()
}

/// The checks run side by side, each thread with a language of its own; this hands it on to a helper thread.
#[cfg(test)]
pub fn hand_on() -> impl FnOnce() + Send {
    let i = now::get();
    move || now::set(i)
}

/// Whether the interface is in this language.
pub fn is(code: &str) -> bool {
    LANGS[now::get()].code == code
}

/// The text in the interface's language.
pub fn tr(zh: &str) -> &str {
    static MAPS: [OnceLock<HashMap<&str, &str>>; LANGS.len()] = [const { OnceLock::new() }; LANGS.len()];
    let i = now::get();
    if LANGS[i].text.is_empty() {
        return zh;
    }
    MAPS[i].get_or_init(|| LANGS[i].text.iter().copied().collect()).get(zh).copied().unwrap_or(zh)
}

/// Whether this is a text of the interface, in the language it is in.
#[cfg(test)]
pub fn is_ours(text: &str) -> bool {
    LANGS.iter().flat_map(|l| l.text).any(|(k, _)| {
        let t = tr(k);
        // One with values in it is told by how it starts and ends.
        let ends = t.split_once('{').zip(t.rsplit_once('}')).map(|(a, b)| (a.0, b.1)).filter(|(a, b)| a.len() + b.len() > 11);
        t == text || ends.is_some_and(|(a, b)| text.starts_with(a) && text.ends_with(b))
    })
}

/// One of the built-in personas in the interface's language.
pub fn persona(id: &str) -> Option<&'static Words> {
    LANGS[now::get()].personas.iter().find(|p| p.0 == id).map(|p| &p.1)
}

/// `format!` for a text that is only known when it runs. `{}` takes the next value, `{1}` a certain
/// one, for languages with another word order, and `{:.1}` sets the digits.
pub fn fill(text: &str, with: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let (mut rest, mut next) = (text, 0);
    while let Some((before, (hole, after))) = rest.split_once('{').and_then(|(b, r)| Some((b, r.split_once('}')?))) {
        out += before;
        rest = after;
        if hole == "s" {
            // The plural s of the number just before; only tables that need one use it.
            if next > 0 && with[next - 1].to_string() != "1" { out.push('s') }
            continue;
        }
        let (n, digits) = hole.split_once(":.").unwrap_or((hole, ""));
        let i = n.parse().unwrap_or(next);
        next = i + 1;
        match (with.get(i), digits.parse::<usize>()) {
            (Some(v), Ok(d)) => out += &format!("{v:.d$}"),
            (Some(v), _) => out += &v.to_string(),
            _ => debug_assert!(false, "no value for {{{hole}}} in {text}"),
        }
    }
    out + rest
}

/// `format!` in the interface's language: `tf!("找到：{}", names)`.
#[macro_export]
macro_rules! tf {
    ($text:literal $(, $v:expr)* $(,)?) => { $crate::i18n::fill($crate::i18n::tr($text), &[$(&$v as &dyn std::fmt::Display),*]) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::personas::OURS;

    fn chinese(t: &str) -> bool {
        t.chars().any(|c| matches!(c, '\u{3000}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}'))
    }

    /// The Chinese string literals in the interface's source, between their quotes.
    fn literals() -> Vec<String> {
        let mut v = vec![];
        for e in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten() {
            let name = e.file_name().into_string().unwrap();
            if !name.ends_with(".rs") || ["ui_check.rs", "i18n.rs", "personas.rs"].contains(&name.as_str()) {
                continue;
            }
            let all = std::fs::read_to_string(e.path()).unwrap();
            for l in all.split("#[cfg(test)]\nmod tests").next().unwrap().lines().filter(|l| !l.trim_start().starts_with("//")) {
                let (mut text, mut open, mut escaped) = (String::new(), false, false);
                for c in l.replace("'\"'", "").chars() {
                    match c {
                        '"' if !escaped => {
                            open = !open;
                            if !open && chinese(&text) { v.push(std::mem::take(&mut text)) }
                            text.clear();
                        }
                        _ if open => text.push(c),
                        _ => {}
                    }
                    escaped = c == '\\' && !escaped;
                }
            }
        }
        v
    }

    #[test]
    fn every_text_is_translated() {
        // Not texts: the characters after which `@` starts a path, the words `thinking` looks for, and names of files.
        let all: Vec<_> = literals().into_iter().filter(|t| !["([{", "所以 因此", "但是 不过", "使用说明.md", "先看这里.txt"].iter().any(|n| t.starts_with(n))).chain(OURS.iter().map(|o| o.field.to_string())).collect();
        assert!(all.len() > 500);
        for l in LANGS.iter().filter(|l| !l.text.is_empty()) {
            let table = std::fs::read_to_string(format!("{}/src/i18n/{}.rs", env!("CARGO_MANIFEST_DIR"), l.code)).unwrap();
            let gone: Vec<_> = all.iter().filter(|t| !table.contains(&format!("\n    (\"{t}\", \""))).collect();
            assert!(gone.is_empty(), "{} has no text for: {gone:#?}", l.code);
            assert_eq!(l.text.iter().copied().collect::<HashMap<_, _>>().len(), l.text.len(), "{}: a text is there twice", l.code);
            let old: Vec<_> = table.lines().filter_map(|r| Some(r.strip_prefix("    (\"")?.split_once("\", \"")?.0)).filter(|k| !all.iter().any(|t| t == k)).collect();
            assert!(old.is_empty(), "{}: nothing uses {old:#?}", l.code);
            for (k, v) in l.text {
                let holes = |t: &str| t.matches('{').count() - t.matches("{s}").count();
                assert!(holes(k) == holes(v) || v.contains("{1}"), "{k} | {v}");
                assert!(!chinese(v), "{v}");
            }
            for o in &OURS {
                let w = &l.personas.iter().find(|p| p.0 == o.id).unwrap_or_else(|| panic!("{}: no {}", l.code, o.id)).1;
                assert!(!w.text.contains("\n---") && w.about.chars().count() <= 115 && w.text.matches("<example>").count() == w.text.matches("</example>").count(), "{}", w.name);
            }
        }
    }

    #[test]
    fn follows_the_system() {
        let best = |t: &[&str]| LANGS[best(&t.iter().map(|t| t.to_string()).collect::<Vec<_>>())].code;
        assert_eq!((best(&["zh-CN"]), best(&["zh_TW.UTF-8"]), best(&["en-GB"]), best(&["fr-FR"]), best(&[]), best(&["C.UTF-8"])), ("zh", "zh", "en", "en", "en", "en"));
        // The first one there is a table for, in the user's order.
        assert_eq!(best(&["ja-JP", "zh-CN", "en-US"]), "zh");
        println!("system: {:?} -> {}", system(), best(&system().iter().map(String::as_str).collect::<Vec<_>>()));
    }

    #[test]
    fn fills_in_values() {
        choose("en");
        assert_eq!(tf!("用 {} 换 {:.1}", "a{b}", 2.55), "用 a{b} 换 2.5");
        assert_eq!((fill("{1}, {0}", &[&1, &2]), fill("{} item{s}, {} day{s}", &[&1, &2])), ("2, 1".into(), "1 item, 2 days".into()));
        assert_eq!((tr("设置"), tr("没有这一条")), ("Settings", "没有这一条"));
        choose("zh");
        assert_eq!(tr("设置"), "设置");
    }
}
