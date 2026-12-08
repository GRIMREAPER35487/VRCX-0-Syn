//! `ChatboxConnectionMenu`: the OSC address and port in a popover from the
//! page header. Each is saved when its field loses focus (or on Enter).

use gpui::{div, prelude::*, Context, Subscription, Window};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::overlay::{Align, Popover, Tipped};
use vrcx_0_native_kit::page::on_search_commit;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::ui::Synced;
use super::PageHandle;

/// `Number.parseInt(text, 10)`: the leading whole number, if any.
pub fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    digits[..end].parse::<i64>().ok().map(|n| n * sign)
}

/// `commitPort`: the entered port when it is `1..=65535`, else the saved one.
pub fn committed_port(text: &str, current: u16) -> u16 {
    match parse_int(text) {
        Some(port) if port > 0 && port < 65536 => port as u16,
        _ => current,
    }
}

/// `commitHost`: the entered address trimmed, or the saved one when empty.
pub fn committed_host(text: &str, current: &str) -> String {
    let host = text.trim();
    if host.is_empty() {
        current.to_string()
    } else {
        host.to_string()
    }
}

pub struct ConnectionMenu {
    page: PageHandle,
    host: Synced,
    port: Synced,
    _subs: Vec<Subscription>,
}

impl ConnectionMenu {
    pub fn new(page: PageHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let host = Synced::new("", "", window, cx);
        let port = Synced::new("", "", window, cx);
        let subs = vec![
            on_search_commit(&host.input, true, window, cx, |this, value, window, cx| {
                this.commit_host(value, window, cx)
            }),
            on_search_commit(&port.input, true, window, cx, |this, value, window, cx| {
                this.commit_port(value, window, cx)
            }),
        ];
        Self {
            page,
            host,
            port,
            _subs: subs,
        }
    }

    fn saved(&self, cx: &mut Context<Self>) -> Option<(String, u16)> {
        self.page
            .read_with(cx, |page, _| {
                page.config().map(|c| (c.osc_host.clone(), c.osc_port))
            })
            .ok()
            .flatten()
    }

    fn commit_host(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((current, _)) = self.saved(cx) else {
            return;
        };
        let host = committed_host(&value, &current);
        self.host.set(&host, window, cx);
        if host != current {
            let _ = self.page.update(cx, |page, cx| {
                page.update_config(|config| config.osc_host = host, cx)
            });
        }
    }

    fn commit_port(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, current)) = self.saved(cx) else {
            return;
        };
        let port = committed_port(&value, current);
        self.port.set(&port.to_string(), window, cx);
        if port != current {
            let _ = self.page.update(cx, |page, cx| {
                page.update_config(|config| config.osc_port = port, cx)
            });
        }
    }
}

impl Render for ConnectionMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((host, port)) = self.saved(cx) {
            self.host.sync(&host, window, cx);
            self.port.sync(&port.to_string(), window, cx);
        }
        let muted = theme(cx).palette().get("muted-foreground");
        let label = t("view.tools.chatbox.settings.connection", cx);
        let (host_label, port_label) = (
            t("view.tools.chatbox.settings.host", cx),
            t("view.tools.chatbox.settings.port", cx),
        );
        let (host_input, port_input) = (self.host.input.clone(), self.port.input.clone());
        let title = label.clone();
        Popover::new(
            "chatbox-connection",
            Tipped::new(
                "chatbox-connection-tip",
                Button::new("chatbox-connection-button", "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("settings-2"),
                label,
            )
            .intent(),
        )
        .align(Align::End)
        .width(288.)
        .content(move |_, _, _| {
            let field = |caption: gpui::SharedString| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .child(div().text_color(muted).child(caption))
            };
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(title.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap(px(8.))
                        .child(
                            field(host_label.clone())
                                .flex_1()
                                .child(TextInput::new(&host_input)),
                        )
                        .child(
                            field(port_label.clone())
                                .w(px(96.))
                                .child(TextInput::new(&port_input)),
                        ),
                )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_leading_whole_number_like_parse_int() {
        assert_eq!(parse_int("9000"), Some(9000));
        assert_eq!(parse_int("  80abc"), Some(80));
        assert_eq!(parse_int("-5"), Some(-5));
        assert_eq!(parse_int("abc"), None);
        assert_eq!(parse_int(""), None);
        assert_eq!(parse_int("+7"), Some(7));
    }

    #[test]
    fn a_port_outside_the_range_keeps_the_saved_one() {
        assert_eq!(committed_port("9001", 9000), 9001);
        assert_eq!(committed_port("0", 9000), 9000);
        assert_eq!(committed_port("65536", 9000), 9000);
        assert_eq!(committed_port("65535", 9000), 65535);
        assert_eq!(committed_port("x", 9000), 9000);
    }

    #[test]
    fn an_empty_address_keeps_the_saved_one() {
        assert_eq!(committed_host("  192.168.0.2 ", "127.0.0.1"), "192.168.0.2");
        assert_eq!(committed_host("   ", "127.0.0.1"), "127.0.0.1");
    }
}
