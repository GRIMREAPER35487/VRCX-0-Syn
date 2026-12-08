//! `ScreenshotShareOptions.tsx`: the fields a message carries, the image
//! quality and the print, spoiler and metadata switches.

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, FontWeight, SharedString, Window};
use vrcx_0_core::screenshots::{ScreenshotShareCompression, ScreenshotShareFields};
use vrcx_0_native_kit::components::Switch;
use vrcx_0_native_kit::forms::label;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::ui::check_row;

/// What changed fields do.
pub type OnFields = Rc<dyn Fn(ScreenshotShareFields, &mut Window, &mut App)>;

const COMPRESSIONS: [(ScreenshotShareCompression, &str); 3] = [
    (ScreenshotShareCompression::High, "high"),
    (ScreenshotShareCompression::Standard, "standard"),
    (ScreenshotShareCompression::Original, "original"),
];

#[derive(Clone, Copy)]
enum Info {
    World,
    Time,
    PlayerCount,
    People,
    Stay,
}

const INFO_FIELDS: [(Info, &str, &str); 5] = [
    (
        Info::World,
        "world",
        "view.tools.screenshot_share.fields.world",
    ),
    (
        Info::Time,
        "time",
        "view.tools.screenshot_share.fields.time",
    ),
    (
        Info::PlayerCount,
        "player-count",
        "view.tools.screenshot_share.fields.player_count",
    ),
    (
        Info::People,
        "people",
        "view.tools.screenshot_share.fields.people",
    ),
    (
        Info::Stay,
        "stay",
        "view.tools.screenshot_share.fields.stay",
    ),
];

fn info_value(fields: &ScreenshotShareFields, field: Info) -> bool {
    match field {
        Info::World => fields.world,
        Info::Time => fields.time,
        Info::PlayerCount => fields.player_count,
        Info::People => fields.people,
        Info::Stay => fields.stay,
    }
}

fn with_info(mut fields: ScreenshotShareFields, field: Info, value: bool) -> ScreenshotShareFields {
    match field {
        Info::World => fields.world = value,
        Info::Time => fields.time = value,
        Info::PlayerCount => fields.player_count = value,
        Info::People => fields.people = value,
        Info::Stay => fields.stay = value,
    }
    fields
}

fn compression_key(compression: ScreenshotShareCompression) -> &'static str {
    COMPRESSIONS
        .iter()
        .find(|(value, _)| *value == compression)
        .map_or("high", |(_, key)| key)
}

/// `ScreenshotShareOptions`. `width` is the select's width (the content
/// width, as `w-full`).
pub fn share_options(
    id_prefix: &str,
    value: ScreenshotShareFields,
    disabled: bool,
    width: f32,
    on_change: OnFields,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let small_muted = move |content: SharedString| {
        div()
            .text_size(px(text::XS))
            .text_color(muted)
            .child(content)
    };

    let checks = div()
        .grid()
        .grid_cols(2)
        .gap_x(px(16.))
        .gap_y(px(10.))
        .children(INFO_FIELDS.iter().map(|(field, slug, key)| {
            let on_change = on_change.clone();
            let field = *field;
            check_row(
                format!("{id_prefix}-field-{slug}"),
                info_value(&value, field),
                disabled,
                t(key, cx),
                Rc::new(move |checked, window, cx| {
                    on_change(with_info(value, field, checked), window, cx)
                }),
            )
        }));
    let fields_block = div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(text::SM))
                .font_weight(FontWeight::MEDIUM)
                .child(t("view.tools.screenshot_share.fields.title", cx)),
        )
        .child(checks);

    let labels: Vec<SharedString> = COMPRESSIONS
        .iter()
        .map(|(_, key)| {
            t(
                &format!("view.tools.screenshot_share.compression.{key}"),
                cx,
            )
        })
        .collect();
    let selected = COMPRESSIONS
        .iter()
        .position(|(c, _)| *c == value.compression)
        .unwrap_or(0);
    let compression_select = {
        let on_change = on_change.clone();
        Select::new(format!("{id_prefix}-compression"), labels, selected, width).on_change(
            move |index, window, cx| {
                if let Some((compression, _)) = COMPRESSIONS.get(index) {
                    on_change(
                        ScreenshotShareFields {
                            compression: *compression,
                            ..value
                        },
                        window,
                        cx,
                    );
                }
            },
        )
    };
    let compression_block = div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(label(
            t("view.tools.screenshot_share.compression.title", cx),
            cx,
        ))
        .child(if disabled {
            div()
                .opacity(0.5)
                .child(compression_select)
                .into_any_element()
        } else {
            compression_select.into_any_element()
        })
        .child(small_muted(t(
            &format!(
                "view.tools.screenshot_share.compression.{}_hint",
                compression_key(value.compression)
            ),
            cx,
        )));

    let switch_row =
        |id: String,
         checked: bool,
         title: SharedString,
         hint: Option<SharedString>,
         set: fn(ScreenshotShareFields, bool) -> ScreenshotShareFields| {
            let on_change = on_change.clone();
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .text_size(px(text::SM))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(title)
                        .children(hint.map(&small_muted)),
                )
                .child(
                    Switch::new(id, checked)
                        .disabled(disabled)
                        .on_change(move |on, window, cx| on_change(set(value, on), window, cx)),
                )
        };
    let switches = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(switch_row(
            format!("{id_prefix}-print"),
            value.print,
            t("view.tools.screenshot_share.print", cx),
            Some(t("view.tools.screenshot_share.print_hint", cx)),
            |fields, print| ScreenshotShareFields { print, ..fields },
        ))
        .child(switch_row(
            format!("{id_prefix}-spoiler"),
            value.spoiler,
            t("view.tools.screenshot_share.spoiler", cx),
            None,
            |fields, spoiler| ScreenshotShareFields { spoiler, ..fields },
        ))
        .children(
            (value.compression == ScreenshotShareCompression::Original).then(|| {
                switch_row(
                    format!("{id_prefix}-metadata"),
                    value.metadata,
                    t("view.tools.screenshot_share.metadata", cx),
                    Some(t("view.tools.screenshot_share.metadata_hint", cx)),
                    |fields, metadata| ScreenshotShareFields { metadata, ..fields },
                )
            }),
        );

    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(fields_block)
        .child(compression_block)
        .child(switches)
        .into_any_element()
}
