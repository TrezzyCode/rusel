//! A model's reasoning in the conversation: nothing, the sentences that carry it, or all of it. Claude and
//! OpenAI's models only ever give a summary; DeepSeek and others give everything they thought.
use crate::i18n::tr;
use crate::theme::*;
use egui::{pos2, vec2, FontId, RichText, Sense, Stroke, Ui};

/// How much of it is shown.
pub const HIDDEN: u8 = 0;
pub const KEY: u8 = 1;
pub const ALL: u8 = 2;
pub const LEVELS: [(u8, &str); 3] = [(HIDDEN, "不显示"), (KEY, "关键思考"), (ALL, "全部")];

/// Sentences shown as the key ones, and the characters of each.
const MOST: usize = 5;
const LONG: usize = 180;

#[derive(Clone, Default)]
pub struct Thought {
    pub text: String,
    /// Clicked: shown the other way round than the setting says.
    flip: bool,
    /// The key sentences, for a text of this length, and whether that is less than everything.
    keys: (usize, Vec<String>, bool),
}

impl Thought {
    pub fn new(text: String) -> Self {
        Self { text, ..Default::default() }
    }

    /// Takes no room on the screen.
    pub fn unseen(&self, level: u8) -> bool {
        level == HIDDEN || self.text.trim().is_empty()
    }

    pub fn show(&mut self, ui: &mut Ui, level: u8) {
        if self.unseen(level) {
            return;
        }
        if self.keys.0 != self.text.len() {
            let (keys, less) = key(&self.text);
            self.keys = (self.text.len(), keys, less);
        }
        let l = look(ui);
        let less = self.keys.2;
        let all = (level == ALL) != self.flip || !less;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), if less { Sense::click() } else { Sense::hover() });
        let title = if all { tr("思考过程") } else { tr("关键思考") };
        let g = cut(ui, title, FontId::proportional(13.0), l.dim, r.width() - 30.0);
        let end = r.left() + g.size().x;
        if less {
            wash(ui, &resp, r.expand2(vec2(6.0, 0.0)), 7, l.soft.gamma_multiply(0.7), resp.has_focus());
            arrow(ui.painter(), pos2(end + 11.0, r.center().y), 11.0, follow(ui.ctx(), resp.id.with("open"), all), l.dim);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
            if resp.clicked() {
                self.flip = !self.flip;
            }
            resp.on_hover_text(if all { tr("只看关键思考") } else { tr("看全部思考") });
        }
        ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, l.dim);
        let top = ui.cursor().top() + 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let say = |ui: &mut Ui, t: &str| ui.add(egui::Label::new(RichText::new(t).size(13.5).color(l.dim).line_height(Some(21.0))).wrap());
                if all { say(ui, self.text.trim()); } else { self.keys.1.iter().for_each(|k| { say(ui, k); }) }
            });
        });
        ui.painter().vline(r.left() + 3.0, top..=ui.cursor().top() - 2.0, Stroke::new(2.0_f32, l.line));
    }
}

/// The sentences in which the reasoning starts, turns or settles, in their order, and whether anything was left out.
fn key(text: &str) -> (Vec<String>, bool) {
    // Words that decide something, then words that only turn.
    const SETTLE: [&str; 14] = ["therefore", "so ", "the key", "the issue", "the problem", "because", "in short", "conclusion", "decide", "i'll ", "i should", "the best", "this means", "root cause"];
    const TURN: [&str; 7] = ["but ", "however", "wait", "actually", "need to", "note that", "instead"];
    const SETTLE_ZH: &str = "所以 因此 结论 决定 关键 问题在于 原因 应该 最好 总之 发现 说明";
    const TURN_ZH: &str = "但是 不过 然而 等等 需要 注意 其实";
    let all = sentences(text);
    let last = all.len().saturating_sub(1);
    if all.len() <= 3 && all.iter().all(|s| s.0.chars().count() <= LONG) {
        return (all.into_iter().map(|s| s.0).collect(), false);
    }
    let mut score: Vec<(i32, usize)> = all.iter().enumerate().map(|(i, (s, opens))| {
        let low = format!("{} ", s.to_lowercase());
        // An English word only at the start of a word: "but" is not in "button", nor "so " in "also ".
        let has = |w: &&str| low.match_indices(*w).any(|(at, _)| !low[..at].ends_with(|c: char| c.is_ascii_alphanumeric()));
        let n = s.chars().count();
        let mut v = if i == 0 || i == last { 4 } else { 0 };
        v += i32::from(*opens);
        if SETTLE.iter().any(has) || SETTLE_ZH.split(' ').any(|w| low.contains(w)) { v += 3 }
        if TURN.iter().any(has) || TURN_ZH.split(' ').any(|w| low.contains(w)) { v += 2 }
        if n < 8 { v -= 3 }
        (-v, i)
    }).collect();
    score.sort();
    let mut pick: Vec<usize> = score.into_iter().take(MOST).map(|x| x.1).collect();
    pick.sort();
    let mut out: Vec<String> = vec![];
    for i in pick {
        let s = &all[i].0;
        let s = if s.chars().count() > LONG { s.chars().take(LONG).chain(['…']).collect() } else { s.clone() };
        if !out.contains(&s) { out.push(s) }
    }
    (out, true)
}

/// (sentence, starts a paragraph), without code and without the marks of lists and headings.
fn sentences(text: &str) -> Vec<(String, bool)> {
    let (mut out, mut code) = (vec![], false);
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            code = !code;
            continue;
        }
        let t = line.trim().trim_start_matches(['#', '-', '*', '>', '•', ' ']).replace("**", "").replace('`', "");
        if code || t.is_empty() {
            continue;
        }
        let (mut from, mut opens) = (0, true);
        let mut it = t.char_indices().peekable();
        while let Some((i, c)) = it.next() {
            let next = it.peek().map(|x| x.1);
            // "1. " and "3.14" do not end a sentence.
            let ends = matches!(c, '。' | '！' | '？' | '；') || matches!(c, '.' | '!' | '?') && next.is_none_or(|n| n == ' ') && !t[from..i].trim().chars().all(|c| c.is_ascii_digit());
            if ends || next.is_none() {
                let s = t[from..i + c.len_utf8()].trim();
                if !s.is_empty() {
                    out.push((s.to_string(), std::mem::take(&mut opens)));
                }
                from = i + c.len_utf8();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_matters() {
        let t = "用户想修复登录。先看代码。\n\n文件里有三个函数。第一个读配置。第二个发请求。第三个写日志。\n```\n所以 = 1\n```\n但是请求没有带令牌。所以服务器拒绝了它。\n\n改一行就够了。";
        let (k, less) = key(t);
        assert!(less && k.len() == MOST, "{k:?}");
        assert_eq!((k[0].as_str(), k.last().unwrap().as_str()), ("用户想修复登录。", "改一行就够了。"));
        assert!(k.contains(&"但是请求没有带令牌。".into()) && k.contains(&"所以服务器拒绝了它。".into()) && !k.iter().any(|s| s.contains("= 1")));
        let (k, _) = key("Look at the button. It also has a color. It is 3.14 wide. It is red. Wait, the click does nothing. So the handler is missing. Fine. Add it.");
        assert!(k.contains(&"Wait, the click does nothing.".into()) && k.contains(&"So the handler is missing.".into()) && !k.contains(&"Fine.".into()), "{k:?}");
        assert_eq!(sentences("1. First thing. Next").len(), 2);
        assert_eq!(key("短短一句"), (vec!["短短一句".to_string()], false));
        let (k, less) = key(&"长".repeat(500));
        assert!(less && k[0].chars().count() == LONG + 1);
        assert_eq!(key(""), (vec![], false));
    }
}
