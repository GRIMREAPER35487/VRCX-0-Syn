//! `ScreenshotShareMenu.tsx` and `ScreenshotPrintButton.tsx`: the
//! toolbar's Send to Discord split button and the Add frame button.

use gpui::{div, prelude::*, AnyElement, App, Context, ElementId, Entity, Subscription, Window};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem, Tipped};
use vrcx_0_native_kit::scale::px;

use super::state::{self, ShareStore};
use super::{open_print, open_share_dialog, open_targets, quick_send};
use crate::session::Session;

/// The state `ScreenshotShareMenu` keeps between renders.
struct ShareMenu {
    id: ElementId,
    session: Entity<Session>,
    store: Entity<ShareStore>,
    paths: Vec<String>,
    disabled: bool,
    /// The targets load started (`useEffect`'s `!loaded`).
    requested: bool,
    _subscription: Subscription,
}

/// `ScreenshotShareMenu`: `Send to Discord` (one click to every starred
/// webhook) and the chevron menu to pick a webhook or manage them. Keep
/// calling it with the current selection every frame: it holds its own
/// state under `id`.
pub fn share_menu(
    id: impl Into<ElementId>,
    session: &Entity<Session>,
    paths: Vec<String>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id: ElementId = id.into();
    let store = state::store(cx);
    let menu = window.use_keyed_state(id.clone(), cx, |_, cx| ShareMenu {
        id: id.clone(),
        session: session.clone(),
        store: store.clone(),
        paths: Vec::new(),
        disabled: false,
        requested: false,
        _subscription: cx.observe(&store, |_, _, cx| cx.notify()),
    });
    menu.update(cx, |menu, _| {
        menu.session = session.clone();
        menu.paths = paths;
        menu.disabled = disabled;
    });
    menu.into_any_element()
}

impl Render for ShareMenu {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.requested {
            self.requested = true;
            super::service::ensure_targets(&self.session, cx, |_| {});
        }
        let (targets, sending) = {
            let store = self.store.read(cx);
            (store.targets.clone(), store.sending)
        };
        let quick: Vec<_> = targets
            .iter()
            .filter(|target| target.quick && !target.invalid)
            .cloned()
            .collect();
        let off = self.disabled || sending;
        let id = self.id.clone();

        let send = {
            let (session, paths) = (self.session.clone(), self.paths.clone());
            Button::new(
                (id.clone(), "send"),
                t("view.tools.screenshot_share.send", cx),
            )
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .icon("send")
            .disabled(off)
            .on_click(move |_, window, cx| quick_send(&session, paths.clone(), window, cx))
        };
        let send: AnyElement = if quick.is_empty() {
            send.into_any_element()
        } else {
            Tipped::new(
                (id.clone(), "send-tip"),
                send,
                t_with(
                    "view.tools.screenshot_share.quick_tooltip",
                    &[(
                        "targets",
                        quick
                            .iter()
                            .map(|target| target.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                    )],
                    cx,
                ),
            )
            .into_any_element()
        };

        let chevron = Tipped::new(
            (id.clone(), "more-tip"),
            Button::new((id.clone(), "more"), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("chevron-up")
                .disabled(off),
            t("view.tools.screenshot_share.more", cx),
        )
        .intent();
        let mut menu = DropdownMenu::new((id.clone(), "menu"), chevron)
            .align(Align::End)
            .fit()
            .min_width(192.);
        if !targets.is_empty() {
            menu = menu.label(t("view.tools.screenshot_share.choose_target", cx));
            for target in &targets {
                let (session, paths, target_id) =
                    (self.session.clone(), self.paths.clone(), target.id.clone());
                menu = menu.entry(
                    MenuItem::new(target.name.clone())
                        .icon(if target.quick { "star" } else { "send" })
                        .disabled(target.invalid)
                        .on_select(move |window, cx| {
                            open_share_dialog(
                                &session,
                                paths.clone(),
                                Some(target_id.clone()),
                                window,
                                cx,
                            )
                        }),
                );
            }
            menu = menu.separator();
        }
        let session = self.session.clone();
        menu = menu.entry(
            MenuItem::new(t("view.tools.screenshot_share.manage", cx))
                .icon("settings-2")
                .on_select(move |window, cx| open_targets(&session, window, cx)),
        );

        div()
            .flex()
            .items_center()
            .gap(px(0.))
            .child(send)
            .child(menu)
    }
}

/// `ScreenshotPrintButton`: the Add frame button, which opens the print
/// dialog for `paths`.
pub fn print_button(
    id: impl Into<ElementId>,
    session: &Entity<Session>,
    paths: Vec<String>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    let session = session.clone();
    Button::new(id, t("view.tools.screenshot_print.menu", cx))
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Sm)
        .icon("image")
        .disabled(disabled)
        .on_click(move |_, window, cx| open_print(&session, paths.clone(), window, cx))
        .into_any_element()
}
