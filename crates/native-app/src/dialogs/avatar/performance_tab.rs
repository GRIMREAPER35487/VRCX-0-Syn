//! `AvatarDialogPerformanceTab`: the platform tabs, the rating, the sizes
//! and the detailed stats against VRChat's rank limits, plus the file
//! analysis read behind it (`loadFileAnalysisForUnityPackages`).

use gpui::{
    div, prelude::*, relative, AnyElement, App, Context, Entity, Hsla, SharedString, Window,
};
use serde_json::{Map, Value};
use vrcx_0_native_kit::components::{spinner, Button, ButtonSize, ButtonVariant, Tabs};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::{current_locale, t};
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::theme;

use super::header::{rank_color, rank_label};
use super::performance_data::{
    analysis_outcome, assess_stat, collect_requests, fact_text, format_limit, format_stat_value,
    has_details, package_unity_version, shows_rank_detail, Outcome, Platform, Stat, EMPTY,
    PLATFORMS, STAT_GROUPS, TRIANGLE_STAT,
};
use super::{actions, s, AvatarDialog};

/// `fileAnalysisStatus`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum AnalysisLoad {
    #[default]
    Idle,
    Running,
    Pending,
    Ready,
    Error,
}

/// `fileAnalysis` and its status, and the platform tab shown.
pub(super) struct Analysis {
    pub status: AnalysisLoad,
    /// By VRChat platform name (`standalonewindows`, `android`, `ios`).
    pub records: Map<String, Value>,
    generation: u64,
    platform: Platform,
}

impl Default for Analysis {
    fn default() -> Self {
        Self {
            status: AnalysisLoad::Idle,
            records: Map::new(),
            generation: 0,
            platform: Platform::Pc,
        }
    }
}

impl AvatarDialog {
    /// `showPerformanceTab`.
    pub(super) fn show_performance_tab(&self) -> bool {
        matches!(
            self.analysis.status,
            AnalysisLoad::Running | AnalysisLoad::Pending
        ) || has_details(&self.analysis.records)
    }

    /// `useAvatarDialogSideData`'s file analysis: one VRChat read per
    /// platform's newest package.
    pub(super) fn load_analysis(&mut self, cx: &mut Context<Self>) {
        self.analysis.generation += 1;
        let generation = self.analysis.generation;
        self.analysis.records = Map::new();
        let packages = self
            .avatar
            .as_ref()
            .and_then(|a| a.get("unityPackages"))
            .cloned();
        let backend = self.session.read(cx).backend.clone();
        // Without the SDK's Unity version this is a superset of the final
        // requests: enough to know whether to show the loading state.
        let candidates = !collect_requests(packages.as_ref(), "").is_empty();
        let Some(backend) = backend.filter(|_| candidates) else {
            self.analysis.status = AnalysisLoad::Idle;
            cx.notify();
            return;
        };
        self.analysis.status = AnalysisLoad::Running;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let sdk = match h.vrchat_config().get().await {
                        Ok(r) => serde_json::from_str::<Value>(&r.data)
                            .map(|c| package_unity_version(&c))
                            .unwrap_or_default(),
                        Err(_) => String::new(),
                    };
                    let requests = collect_requests(packages.as_ref(), &sdk);
                    let mut records = Map::new();
                    let mut pending = false;
                    for request in &requests {
                        let reply = h
                            .vrchat_remote()
                            .file_analysis(
                                request.file_id.clone(),
                                request.version,
                                request.variant.clone(),
                            )
                            .await;
                        let Ok(reply) = reply else { continue };
                        match analysis_outcome(reply.status, &reply.data) {
                            Outcome::Record(record) => {
                                records.insert(request.platform.clone(), record);
                            }
                            Outcome::Pending => pending = true,
                            Outcome::Failed => {}
                        }
                    }
                    (!requests.is_empty(), records, pending)
                })
                .await;
            let _ = this.update(cx, |d, cx| {
                if d.analysis.generation != generation {
                    return;
                }
                let (any, records, pending) = result.unwrap_or((true, Map::new(), false));
                d.analysis.status = if !any {
                    AnalysisLoad::Idle
                } else if pending {
                    AnalysisLoad::Pending
                } else if records.is_empty() {
                    AnalysisLoad::Error
                } else {
                    AnalysisLoad::Ready
                };
                d.analysis.records = records;
                cx.notify();
            });
        })
        .detach();
    }
}

// ------------------------------------------------------------ Colours

/// `performanceRankFillClass`.
fn rank_fill(rank: &str, dark: bool, muted: Hsla, track: Hsla) -> Hsla {
    let pick = |light: u32, dark_: u32| gpui::rgb(if dark { dark_ } else { light }).into();
    match rank {
        "Excellent" | "Good" => Hsla { a: 0.4, ..muted },
        "Medium" => pick(0xd97706, 0xf59e0b),
        "Poor" => pick(0xea580c, 0xf97316),
        "VeryPoor" => pick(0xdc2626, 0xef4444),
        _ => track,
    }
}

/// The rank's name, or the rating itself when it has none (`t(…ranks.<r>,
/// { defaultValue })`).
fn rating_text(rating: &str, cx: &App) -> String {
    if rating == EMPTY {
        rating.into()
    } else {
        rank_label(rating, cx)
    }
}

// ------------------------------------------------------------ Facts

struct Fact {
    id: SharedString,
    label: String,
    value: String,
    limit: Option<String>,
    unit: Option<&'static str>,
    rank: Option<&'static str>,
    ratio: Option<f64>,
}

/// `PerformanceFact`.
fn fact(f: Fact, cx: &App) -> AnyElement {
    let theme = theme(cx);
    let (dark, p) = (theme.is_dark(), theme.palette().clone());
    let muted = p.get("muted-foreground");
    let rank = f.rank.unwrap_or("");
    let color = rank_color(rank, dark, muted);
    let rank_text = f.rank.map(|r| rating_text(r, cx));
    let text = fact_text(&f.value, f.limit.as_deref(), f.unit);
    // `items-baseline` of the `text-sm` value and the `text-xs` rank.
    let margins = vrcx_0_native_kit::theme::baseline_margins(&[(14., 20.), (12., 16.)], cx);
    let mut value = div()
        .min_w_0()
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
        .text_color(color)
        .child(text)
        .into_any_element();
    if let Some(rank_text) = rank_text.clone() {
        value = Tooltip::new(
            SharedString::from(format!("{}-tip", f.id)),
            value,
            rank_text,
        )
        .into_any_element();
    }
    let detail = shows_rank_detail(f.rank)
        .then_some(rank_text)
        .flatten()
        .map(|text| {
            div()
                .mt(px(margins[1]))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(color)
                .child(text)
                .into_any_element()
        });
    let bar = f.ratio.filter(|r| *r != 0.).map(|ratio| {
        div()
            .mt(px(6.))
            .h(px(2.))
            .w(px(80.))
            .overflow_hidden()
            .rounded_full()
            .bg(p.get("border"))
            .child(
                div()
                    .h_full()
                    .rounded_full()
                    .w(relative((ratio as f32).min(1.)))
                    .bg(rank_fill(rank, dark, muted, p.get("muted"))),
            )
    });
    div()
        .id(f.id)
        .min_w_0()
        .px(px(12.))
        .py(px(8.))
        .child(
            div()
                .text_size(px(12.))
                .text_color(p.get("content-tertiary"))
                .child(f.label),
        )
        .child(
            div()
                .mt(px(2.))
                .flex()
                .flex_wrap()
                .items_start()
                .gap_x(px(8.))
                .gap_y(px(4.))
                .child(div().min_w_0().mt(px(margins[0])).child(value))
                .children(detail),
        )
        .children(bar)
        .into_any_element()
}

/// `PerformanceMetric`: none for a stat the platform dropped.
fn metric(
    id: SharedString,
    stat: &Stat,
    stats: &Value,
    platform: Platform,
    locale: &str,
    cx: &App,
) -> Option<Fact> {
    let value = stats.get(stat.key);
    let assessment = assess_stat(stat.key, value, platform);
    if assessment.removed {
        return None;
    }
    let (yes, no) = (
        t("dialog.avatar.performance.yes", cx),
        t("dialog.avatar.performance.no", cx),
    );
    Some(Fact {
        id,
        label: t(
            &format!("dialog.avatar.performance.stat.{}", stat.label),
            cx,
        )
        .to_string(),
        value: format_stat_value(value, stat.format, locale, &yes, &no),
        limit: format_limit(assessment.maximum.as_ref(), stat.format, locale, &yes, &no),
        unit: stat.unit,
        rank: assessment.rank,
        ratio: assessment.ratio,
    })
}

/// `STAT_GRID_CLASS`: one column, or two from `@2xl` (672px) of content,
/// shaded in alternating rows.
fn stat_grid(facts: Vec<Fact>, two_columns: bool, cx: &App) -> AnyElement {
    let shade = theme(cx).palette().alpha("muted", 30.);
    let count = facts.len();
    let cells: Vec<AnyElement> = facts
        .into_iter()
        .enumerate()
        .map(|(index, f)| {
            let shaded = if two_columns {
                index % 4 >= 2
            } else {
                index % 2 == 1
            };
            div()
                .flex_1()
                .min_w_0()
                .when(shaded, |el| el.bg(shade))
                .child(fact(f, cx))
                .into_any_element()
        })
        .collect();
    let mut grid = div().flex().flex_col().w_full();
    if !two_columns {
        return grid.children(cells).into_any_element();
    }
    let mut cells = cells.into_iter();
    let mut remaining = count;
    while remaining > 0 {
        let mut row = div().flex().w_full();
        for _ in 0..remaining.min(2) {
            row = row.children(cells.next());
        }
        remaining -= remaining.min(2);
        grid = grid.child(row);
    }
    grid.into_any_element()
}

/// Is the content wide enough for two columns (`@2xl/performance`)?
fn two_columns(window: &Window) -> bool {
    let viewport = css_size(window.viewport_size());
    let dialog = crate::dialogs::host::entity_dialog_width(viewport);
    // Beside the rail (20rem and the gap) when the layout is wide; the
    // dialog's padding and the tab panel's inset either way.
    let content = if f32::from(viewport.width) >= 880. {
        dialog - 336. - 56.
    } else {
        dialog - 56.
    };
    content >= 672.
}

fn refresh_button(d: &AvatarDialog, this: &Entity<AvatarDialog>, cx: &App) -> AnyElement {
    let this = this.clone();
    Button::new(
        "avatar-dialog-perf-refresh",
        t("common.actions.refresh", cx),
    )
    .variant(ButtonVariant::Outline)
    .size(ButtonSize::Xs)
    .icon("refresh-cw")
    .loading(d.action_status == "refresh")
    .on_click(move |_, _, cx| actions::refresh(&this, cx))
    .into_any_element()
}

/// `PlatformPerformanceSection`.
fn platform_section(
    d: &AvatarDialog,
    this: &Entity<AvatarDialog>,
    platform: Platform,
    analysis: Option<&Value>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let locale = current_locale(cx);
    let stats = analysis
        .and_then(|a| a.get("avatarStats"))
        .filter(|s| s.is_object());
    let texture = assess_stat(
        "totalTextureUsage",
        stats.and_then(|s| s.get("totalTextureUsage")),
        platform,
    );
    let text = |key: &str| s(analysis, key).to_string();
    let texture_usage = text("_totalTextureUsage");
    let id =
        |name: &str| SharedString::from(format!("avatar-dialog-perf-{}-{name}", platform.key()));
    let mut head = vec![
        Fact {
            id: id("download"),
            label: t("dialog.avatar.performance.download_size", cx).to_string(),
            value: text("_fileSize"),
            limit: None,
            unit: None,
            rank: None,
            ratio: None,
        },
        Fact {
            id: id("texture"),
            label: t("dialog.avatar.performance.texture_memory", cx).to_string(),
            value: texture_usage
                .strip_suffix(" MB")
                .map(str::to_string)
                .unwrap_or(texture_usage),
            limit: match texture.maximum {
                Some(super::performance_data::Max::Number(n)) => Some(n.to_string()),
                _ => None,
            },
            unit: Some("MB"),
            rank: texture.rank,
            ratio: texture.ratio,
        },
        Fact {
            id: id("uncompressed"),
            label: t("dialog.avatar.performance.uncompressed_size", cx).to_string(),
            value: text("_uncompressedSize"),
            limit: None,
            unit: None,
            rank: None,
            ratio: None,
        },
    ];
    let empty_stats = Value::Object(Map::new());
    head.extend(metric(
        id("triangles"),
        &TRIANGLE_STAT,
        stats.unwrap_or(&empty_stats),
        platform,
        locale,
        cx,
    ));
    let two = two_columns(window);
    let p = theme(cx).palette().clone();
    let mut section = div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(stat_grid(head, two, cx));
    match stats {
        Some(stats) => {
            for group in &STAT_GROUPS {
                let facts: Vec<Fact> = group
                    .stats
                    .iter()
                    .filter_map(|stat| metric(id(stat.key), stat, stats, platform, locale, cx))
                    .collect();
                section = section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .pt(px(8.))
                        .child(
                            div()
                                .px(px(12.))
                                .text_size(px(14.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(p.get("foreground"))
                                .child(t(
                                    &format!("dialog.avatar.performance.group.{}", group.label),
                                    cx,
                                )),
                        )
                        .child(stat_grid(facts, two, cx)),
                );
            }
        }
        None => {
            section = section.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .text_size(px(14.))
                    .text_color(p.get("muted-foreground"))
                    .child(t("dialog.avatar.performance.analysis_unavailable", cx))
                    .child(refresh_button(d, this, cx)),
            );
        }
    }
    section.into_any_element()
}

/// `AvatarDialogPerformanceTab`.
pub(super) fn performance_tab(
    d: &AvatarDialog,
    this: &Entity<AvatarDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let content = entity_dialog_tab_content("avatar-dialog-performance", window, cx);
    if d.analysis.status == AnalysisLoad::Running {
        return content
            .child(
                div()
                    .flex()
                    .min_h(px(160.))
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .text_size(px(14.))
                    .text_color(p.get("muted-foreground"))
                    .child(spinner("avatar-dialog-perf-loading", cx))
                    .child(t("dialog.avatar.performance.analysis_loading", cx)),
            )
            .into_any_element();
    }
    let pending = d.analysis.status == AnalysisLoad::Pending;
    let rows = super::platform_rows(d.avatar.as_ref(), &d.analysis.records);
    let displayed: Vec<(Platform, Option<&Value>, String)> = PLATFORMS
        .into_iter()
        .filter_map(|platform| {
            let analysis = d.analysis.records.get(platform.analysis_key());
            let row = rows.iter().find(|r| r.key == platform.key());
            let shown = if pending {
                analysis.is_some()
            } else {
                row.is_some() || analysis.is_some()
            };
            shown.then(|| {
                (
                    platform,
                    analysis,
                    row.map(|r| r.rating.clone()).unwrap_or_default(),
                )
            })
        })
        .collect();
    let mut body = div().flex().flex_col().gap(px(16.));
    if pending {
        body = body.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .rounded(vrcx_0_native_kit::theme::radius_md())
                .border_1()
                .border_dashed()
                .border_color(p.get("border"))
                .px(px(12.))
                .py(px(8.))
                .text_size(px(14.))
                .text_color(p.get("muted-foreground"))
                .child(t("dialog.avatar.performance.analysis_pending", cx))
                .child(refresh_button(d, this, cx)),
        );
    }
    if let Some(&(platform, analysis, ref row_rating)) = displayed
        .iter()
        .find(|(platform, ..)| *platform == d.analysis.platform)
        .or(displayed.first())
    {
        let rating = [s(analysis, "performanceRating"), row_rating.as_str()]
            .into_iter()
            .find(|r| !r.is_empty())
            .unwrap_or(EMPTY);
        let dark = theme(cx).is_dark();
        let color = rank_color(rating, dark, p.get("muted-foreground"));
        // `items-baseline` of the `text-xs` label and the `text-xl` rating.
        let rating_margins =
            vrcx_0_native_kit::theme::baseline_margins(&[(12., 16.), (20., 28.)], cx);
        let mut header = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(px(16.))
            .gap_y(px(8.))
            .px(px(12.));
        if displayed.len() > 1 {
            let keys: Vec<Platform> = displayed.iter().map(|(p, ..)| *p).collect();
            let selected = keys.iter().position(|p| *p == platform).unwrap_or(0);
            let handle = this.clone();
            header = header.child(
                Tabs::new(
                    "avatar-dialog-perf-platforms",
                    keys.iter().map(|p| p.label()),
                )
                .selected(selected)
                .on_select(move |index, _, cx| {
                    if let Some(next) = keys.get(index).copied() {
                        handle.update(cx, |d, cx| {
                            d.analysis.platform = next;
                            cx.notify();
                        });
                    }
                }),
            );
        }
        let docs = platform.docs_url();
        header = header
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .mt(px(rating_margins[0]))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(p.get("muted-foreground"))
                            .child(t("dialog.avatar.performance.rating", cx)),
                    )
                    .child(
                        div()
                            .mt(px(rating_margins[1]))
                            .text_size(px(20.))
                            .line_height(px(28.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(color)
                            .child(rating_text(rating, cx)),
                    ),
            )
            .child(
                div().ml_auto().child(
                    Button::new(
                        "avatar-dialog-perf-docs",
                        t(
                            if platform == Platform::Pc {
                                "dialog.avatar.performance.pc_rules"
                            } else {
                                "dialog.avatar.performance.mobile_rules"
                            },
                            cx,
                        ),
                    )
                    .variant(ButtonVariant::Link)
                    .size(ButtonSize::Xs)
                    .icon("external-link")
                    .text_color(p.get("muted-foreground"))
                    .on_click(move |_, _, cx| cx.open_url(&docs)),
                ),
            );
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(header)
                .child(platform_section(d, this, platform, analysis, window, cx)),
        );
    }
    content.child(body).into_any_element()
}
