//! `OpenSourceNoticeDialog.tsx`: the third-party packages and their licenses.
//! A search field, the package list on the left and the chosen package's
//! license text on the right. The manifest is
//! `licenses/third-party-licenses.json`, read from beside the executable (or
//! the repository's `dist` / `public` folders when run from the source tree).
// Not wired yet: the TS opens it from the About dialog, which is not ported.
#![allow(dead_code)]

use std::path::PathBuf;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::layout::{Empty, ScrollArea};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use crate::dialogs::host;

const DIALOG: &str = "open-source-notice";
const MANIFEST_PATH: &str = "licenses/third-party-licenses.json";
const DEFAULT_NOTICE_PATH: &str = "licenses/THIRD_PARTY_NOTICES.txt";

/// `sm:max-w-5xl`.
fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    1024f32.min(f32::from(viewport.width) - 32.)
}

/// `max-h-[85vh]`.
fn dialog_height(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    f32::from(viewport.height) * 0.85
}

/// An `OpenSourceEntry`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub license: String,
    pub source_label: String,
    pub projects: Vec<String>,
    pub project_url: String,
    pub license_url: String,
    pub notice_text: String,
}

/// An `OpenSourceManifest`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub entries: Vec<Entry>,
    pub notice_path: Option<String>,
}

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// `normalizeOpenSourceManifest`: each entry's `noticeTextIndexes` pick the
/// manifest's `noticeTexts`, joined by a blank line.
pub fn normalize_manifest(value: &Value) -> Manifest {
    let notice_texts: Vec<&Value> = value
        .get("noticeTexts")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let entries = value
        .get("entries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|e| e.is_object())
        .map(|entry| {
            let notice_text = match entry.get("noticeTextIndexes").and_then(Value::as_array) {
                Some(indexes) => indexes
                    .iter()
                    .filter_map(Value::as_u64)
                    .filter_map(|i| notice_texts.get(i as usize))
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n"),
                None => text_of(entry, "noticeText"),
            };
            Entry {
                id: text_of(entry, "id"),
                name: text_of(entry, "name"),
                version: text_of(entry, "version"),
                license: text_of(entry, "license"),
                source_label: text_of(entry, "sourceLabel"),
                projects: entry
                    .get("projects")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|p| p.as_str().map(str::to_string))
                    .collect(),
                project_url: text_of(entry, "projectUrl"),
                license_url: text_of(entry, "licenseUrl"),
                notice_text,
            }
        })
        .collect();
    Manifest {
        entries,
        notice_path: value
            .get("noticePath")
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}

/// The entries whose name, version, license, source or projects hold the
/// query (`filteredEntries`).
pub fn filter_entries<'a>(entries: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return entries.iter().collect();
    }
    entries
        .iter()
        .filter(|entry| {
            let mut haystack = vec![
                entry.name.as_str(),
                entry.version.as_str(),
                entry.license.as_str(),
                entry.source_label.as_str(),
            ];
            haystack.extend(entry.projects.iter().map(String::as_str));
            haystack
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
                .contains(&query)
        })
        .collect()
}

/// Where the manifest may sit, first found wins.
fn manifest_candidates() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
    {
        roots.push(dir.clone());
        roots.push(dir.join("resources"));
        for up in dir.ancestors().skip(1).take(4) {
            roots.push(up.join("dist"));
            roots.push(up.join("public"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.clone());
        roots.push(cwd.join("dist"));
        roots.push(cwd.join("public"));
    }
    roots.into_iter().map(|r| r.join(MANIFEST_PATH)).collect()
}

fn load_manifest() -> Option<Manifest> {
    manifest_candidates()
        .into_iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|value| normalize_manifest(&value))
}

/// Opens the dialog (`setSystemHostOpen`-style: `openSourceNoticeOpen`).
pub fn open(window: &mut Window, cx: &mut App) {
    let query = input_state(
        &t("dialog.open_source.search_placeholder", cx),
        "",
        window,
        cx,
    );
    let dialog = cx.new(|cx| OpenSourceDialog::new(query, window, cx));
    let mut spec = host::DialogSpec::popover(dialog_width);
    spec.height = Some(dialog_height);
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    OpenSourceDialog::load(&dialog, cx);
}

struct OpenSourceDialog {
    query: Entity<InputState>,
    manifest: Manifest,
    selected: String,
    loading: bool,
    load_error: bool,
    _sub: Subscription,
}

impl OpenSourceDialog {
    fn new(query: Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sub = cx.subscribe_in(&query, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            query,
            manifest: Manifest::default(),
            selected: String::new(),
            loading: true,
            load_error: false,
            _sub: sub,
        }
    }

    fn load(this: &Entity<Self>, cx: &mut App) {
        let this = this.clone();
        cx.spawn(async move |cx| {
            let manifest = cx
                .background_executor()
                .spawn(async move { load_manifest() })
                .await;
            cx.update(|cx| {
                this.update(cx, |d, cx| {
                    d.loading = false;
                    match manifest {
                        Some(manifest) => {
                            d.selected = manifest
                                .entries
                                .first()
                                .map(|e| e.id.clone())
                                .unwrap_or_default();
                            d.manifest = manifest;
                        }
                        None => d.load_error = true,
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }
}

impl Render for OpenSourceDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let p = theme(cx).palette().clone();
        let query = self.query.read(cx).value().to_string();
        let filtered = filter_entries(&self.manifest.entries, &query);
        // `selectedEntry`: the chosen one if it is listed, else the first.
        let selected = filtered
            .iter()
            .find(|e| e.id == self.selected)
            .or_else(|| filtered.first())
            .copied();
        let notice_path = self
            .manifest
            .notice_path
            .clone()
            .unwrap_or_else(|| DEFAULT_NOTICE_PATH.to_string());

        let header = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("dialog.open_source.header", cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .child(t("dialog.open_source.notice_location_prefix", cx))
                    .child(
                        div()
                            .px(px(4.))
                            .rounded(radius_md())
                            .bg(p.get("muted"))
                            .child(SharedString::from(notice_path)),
                    ),
            );

        let body: AnyElement = if self.loading {
            Empty::new(t("dialog.open_source.loading", cx)).into_any_element()
        } else if self.load_error {
            div()
                .rounded(radius_lg())
                .border_1()
                .border_color(p.alpha("destructive", 40.))
                .bg(p.alpha("destructive", 10.))
                .px(px(12.))
                .py(px(8.))
                .text_size(px(text::SM))
                .text_color(p.get("destructive"))
                .child(t("dialog.open_source.unavailable", cx))
                .into_any_element()
        } else {
            let rows = filtered
                .iter()
                .map(|entry| {
                    let active = Some(entry.id.as_str()) == selected.map(|s| s.id.as_str());
                    let pick = this.clone();
                    let id = entry.id.clone();
                    let version = if entry.version.is_empty() {
                        t("dialog.open_source.no_version", cx).to_string()
                    } else {
                        entry.version.clone()
                    };
                    div()
                        .id(SharedString::from(format!("open-source-{}", entry.id)))
                        .flex()
                        .flex_col()
                        .items_start()
                        .w_full()
                        .min_w_0()
                        .p(px(12.))
                        .rounded(radius_lg())
                        .border_1()
                        .border_color(p.get("border"))
                        .bg(if active {
                            p.get("secondary")
                        } else {
                            gpui::transparent_black()
                        })
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            let id = id.clone();
                            pick.update(cx, |d, cx| {
                                d.selected = id;
                                cx.notify();
                            });
                        })
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(text::SM))
                                .font_weight(FontWeight::MEDIUM)
                                .child(entry.name.clone()),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(text::XS))
                                .text_color(p.get("muted-foreground"))
                                .child(format!("{version} \u{b7} {}", entry.license)),
                        )
                        .into_any_element()
                })
                .collect::<Vec<_>>();
            let list = ScrollArea::new("open-source-list")
                .w(px(288.))
                .flex_none()
                .h_full()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .pr(px(4.))
                        .children(rows)
                        .when(filtered.is_empty(), |el| {
                            el.child(Empty::new(t("dialog.open_source.no_results", cx)))
                        }),
                );

            let detail: AnyElement = match selected {
                Some(entry) => {
                    let link = |id: &'static str, label: &'static str, url: String| {
                        Button::new(id, t(label, cx))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .on_click(move |_, _, cx| {
                                let lower = url.to_ascii_lowercase();
                                if lower.starts_with("https://") || lower.starts_with("http://") {
                                    cx.open_url(&url);
                                }
                            })
                    };
                    let notice: AnyElement = if entry.notice_text.is_empty() {
                        Empty::new(t("dialog.open_source.notice_unavailable", cx))
                            .into_any_element()
                    } else {
                        ScrollArea::new("open-source-notice")
                            .flex_1()
                            .min_h_0()
                            .rounded(radius_md())
                            .bg(p.get("muted"))
                            .child(
                                div()
                                    .p(px(12.))
                                    .text_size(px(text::XS))
                                    .line_height(px(text::XS_LINE))
                                    .child(SharedString::from(entry.notice_text.clone())),
                            )
                            .into_any_element()
                    };
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .rounded(radius_lg())
                        .border_1()
                        .border_color(p.get("border"))
                        .p(px(16.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(px(text::BASE))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(entry.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(text::SM))
                                        .text_color(p.get("muted-foreground"))
                                        .child(format!(
                                            "{} \u{b7} {}",
                                            entry.license, entry.source_label
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.))
                                .when(!entry.project_url.is_empty(), |el| {
                                    el.child(link(
                                        "open-source-project",
                                        "dialog.open_source.open_project",
                                        entry.project_url.clone(),
                                    ))
                                })
                                .when(!entry.license_url.is_empty(), |el| {
                                    el.child(link(
                                        "open-source-license",
                                        "dialog.open_source.open_license_url",
                                        entry.license_url.clone(),
                                    ))
                                }),
                        )
                        .child(notice)
                        .into_any_element()
                }
                None => div()
                    .flex()
                    .flex_1()
                    .h_full()
                    .items_center()
                    .justify_center()
                    .rounded(radius_lg())
                    .border_1()
                    .border_color(p.get("border"))
                    .child(Empty::new(t("dialog.open_source.select_package", cx)))
                    .into_any_element(),
            };
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap(px(16.))
                .child(list)
                .child(detail)
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .h_full()
            .min_h_0()
            .child(header)
            .child(TextInput::new(&self.query))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shows_every_license_text_a_package_points_to() {
        let manifest = normalize_manifest(&json!({
            "noticeTexts": ["MIT text", "Apache text"],
            "entries": [
                {"id": "alpha", "name": "alpha", "license": "MIT OR Apache-2.0", "noticeTextIndexes": [0, 1]},
                {"id": "beta", "name": "beta", "license": "Apache-2.0", "noticeTextIndexes": [1]}
            ]
        }));
        assert_eq!(manifest.entries[0].notice_text, "MIT text\n\nApache text");
        assert_eq!(manifest.entries[1].notice_text, "Apache text");
        assert_eq!(manifest.notice_path, None);
    }

    #[test]
    fn an_entry_without_indexes_keeps_its_own_notice_text() {
        let manifest = normalize_manifest(&json!({
            "noticePath": "licenses/X.txt",
            "entries": [{"id": "a", "name": "a", "noticeText": "own"}, "junk", {"id": "b", "noticeTextIndexes": [7, "x"]}]
        }));
        assert_eq!(manifest.entries.len(), 2);
        assert_eq!(manifest.entries[0].notice_text, "own");
        assert_eq!(manifest.entries[1].notice_text, "");
        assert_eq!(manifest.notice_path.as_deref(), Some("licenses/X.txt"));
    }

    #[test]
    fn the_search_reads_name_version_license_source_and_projects() {
        let entries = vec![
            Entry {
                id: "a".into(),
                name: "Serde".into(),
                version: "1.0".into(),
                license: "MIT".into(),
                source_label: "Rust crates".into(),
                projects: vec!["vrcx-native".into()],
                ..Default::default()
            },
            Entry {
                id: "b".into(),
                name: "react".into(),
                license: "Apache-2.0".into(),
                ..Default::default()
            },
        ];
        assert_eq!(filter_entries(&entries, "").len(), 2);
        assert_eq!(filter_entries(&entries, " SERDE ")[0].id, "a");
        assert_eq!(filter_entries(&entries, "apache")[0].id, "b");
        assert_eq!(filter_entries(&entries, "native")[0].id, "a");
        assert_eq!(filter_entries(&entries, "rust crates")[0].id, "a");
        assert!(filter_entries(&entries, "nothing").is_empty());
    }
}
