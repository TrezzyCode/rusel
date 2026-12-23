//! Who made Rusel, where it comes from and under which licence, so that nobody has to pay a reseller for
//! it. The licence asks those who pass Rusel on to keep these notices (see NOTICE).
use crate::i18n::tr;
use crate::settings::{line, note};
use crate::theme::*;
use crate::{tf, App};
use egui::{vec2, OpenUrl, RichText, Sense, Stroke, Ui};

pub const AUTHOR: &str = env!("CARGO_PKG_AUTHORS");
pub const HOME: &str = env!("CARGO_PKG_REPOSITORY");
const LICENSE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/HEAD/LICENSE");
const OTHERS: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/HEAD/THIRD-PARTY-NOTICES.txt");

/// Where users write to.
pub const MAIL: &str = "ruselqna@gmail.com";

/// Starts a mail to the author in the user's own mail program. False when there is none.
fn write_mail(ctx: &egui::Context) -> bool {
    let to = format!("mailto:{MAIL}?subject=Rusel%20{}", env!("CARGO_PKG_VERSION"));
    // egui hands every link to the browser, also where another program is there for mail.
    #[cfg(windows)]
    {
        let _ = ctx;
        let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let r = unsafe { windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(), w("open").as_ptr(), w(&to).as_ptr(), std::ptr::null(), std::ptr::null(), windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
        r as usize > 32
    }
    #[cfg(not(windows))]
    {
        ctx.open_url(OpenUrl::new_tab(to));
        true
    }
}

/// The address with ways to use it. Many have no mail program, so it can be copied too.
fn contact(ui: &mut Ui) {
    let id = egui::Id::new("mail-copied");
    let now = ui.input(|i| i.time);
    let left = ui.data(|d| d.get_temp::<f64>(id)).map_or(0.0, |t| t + 2.5 - now);
    if left > 0.0 { ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left)) }
    line(ui, tr("反馈和联系"), MAIL, 250.0, |ui| {
        let copy = button(ui, Some(if left > 0.0 { Icon::Check } else { Icon::Copy }), if left > 0.0 { tr("已复制") } else { tr("复制地址") }, false, None, 32.0).clicked();
        let write = button(ui, Some(Icon::Mail), tr("写邮件"), false, None, 32.0).clicked();
        if copy || (write && !write_mail(ui.ctx())) {
            ui.ctx().copy_text(MAIL.into());
            ui.data_mut(|d| d.insert_temp(id, now));
            ui.ctx().request_repaint();
        }
    });
}

pub fn author_page() -> String {
    format!("https://github.com/{AUTHOR}")
}

fn bare(url: &str) -> &str {
    url.trim_start_matches("https://")
}

/// One quiet line for the first screen.
pub fn signature(ui: &mut Ui) {
    let l = look(ui);
    if ui.link(small(tf!("免费软件，禁止倒卖，作者 @{}", AUTHOR), l.dim)).on_hover_text(HOME).clicked() {
        ui.ctx().open_url(OpenUrl::new_tab(author_page()));
    }
}

impl App {
    pub fn about(&mut self, ui: &mut Ui) {
        let l = look(ui);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
            mark(ui, r.center(), 52.0);
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add_space(5.0);
                ui.label(RichText::new(format!("Rusel {}", env!("CARGO_PKG_VERSION"))).font(bold(17.0)));
                ui.label(small(format!("Copyright © 2026 {AUTHOR}"), l.dim));
            });
        });
        ui.add_space(12.0);
        egui::Frame::new().fill(l.glass).stroke(Stroke::new(1.5_f32, l.accent)).corner_radius(12).inner_margin(16).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tr("Rusel 免费，禁止倒卖")).font(bold(15.0)));
            ui.add_space(2.0);
            note(ui, tr("作者只在 GitHub 上免费发布，不允许任何人收费出售。如果你是花钱买来的，请找卖家退款，再到下面的地址下载官方版本。"));
        });
        ui.add_space(8.0);
        self.update_line(ui);
        self.setup_line(ui);
        contact(ui);
        for (t, about, to) in [
            (tr("作者"), bare(&author_page()), author_page()),
            (tr("源代码和官方下载"), bare(HOME), HOME.into()),
            (tr("许可证：Apache-2.0 加 Commons Clause"), tr("可以免费使用、修改和分享，要保留署名，不能出售"), LICENSE.into()),
            (tr("第三方组件"), tr("Rusel 里别人写的代码和字体，以及它们的许可证"), OTHERS.into()),
        ] {
            line(ui, t, about, 110.0, |ui| {
                if button(ui, Some(Icon::Globe), tr("打开"), false, None, 32.0).clicked() {
                    ui.ctx().open_url(OpenUrl::new_tab(to));
                }
            });
        }
        ui.add_space(10.0);
        note(ui, tr("Rusel 按原样提供，不带任何担保。它是独立项目，不由 Anthropic 制作、认可或支持。Claude 和 Claude Code 是 Anthropic 的商标。"));
    }
}
