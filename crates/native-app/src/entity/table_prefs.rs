//! Shared table preferences: page sizes, saved table state and density.

use gpui::{div, prelude::*, AnyElement, Context, Entity, FontWeight};
use serde_json::Value;
use vrcx_0_contracts::{resolve_config_key, ConfigReadEntry};
use vrcx_0_native_kit::theme::Palette;

use crate::backend::Backend;
use crate::gallery::model::Density;
use crate::session::Session;

// ------------------------------------------------------------ Page sizes

/// `FEED_TABLE_DEFAULT_PAGE_SIZES` and its twins (`GAME_LOG_DEFAULT_PAGE_SIZES`,
/// `MY_AVATARS_DEFAULT_PAGE_SIZES`, ...): the page sizes a table offers
/// without a `tablePageSizes` preference.
pub const DEFAULT_PAGE_SIZES: [usize; 6] = [10, 15, 20, 25, 50, 100];

/// `sanitizeFeedPageSizes` and its twins (`sanitizeFriendListPageSizes`,
/// `sanitizeGameLogPageSizes`, `sanitizeMyAvatarsPageSizes`): the sizes from
/// 1 to 1000, sorted and unique, else the defaults.
pub fn sanitize_page_sizes(values: &[i64]) -> Vec<usize> {
    let mut sizes: Vec<usize> = values
        .iter()
        .filter(|n| **n > 0 && **n <= 1000)
        .map(|n| *n as usize)
        .collect();
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.is_empty() {
        DEFAULT_PAGE_SIZES.to_vec()
    } else {
        sizes
    }
}

/// `resolveFeedPageSize` and its twins (`resolveFriendListPageSize`,
/// `resolveGameLogPageSize`, `resolveMyAvatarsPageSize`): a stored size that
/// is offered, else the nearest offered one (the first on a tie); no usable
/// stored size gives `fallback` (or the nearest offered to it).
pub fn resolve_page_size(candidate: Option<i64>, sizes: &[usize], fallback: usize) -> usize {
    resolve_page_size_or(candidate, sizes, fallback, DEFAULT_PAGE_SIZES[0])
}

/// `resolve_page_size`, with `empty` as the size when `sizes` has none.
pub fn resolve_page_size_or(
    candidate: Option<i64>,
    sizes: &[usize],
    fallback: usize,
    empty: usize,
) -> usize {
    let allowed: Vec<usize> = sizes.iter().copied().filter(|s| *s > 0).collect();
    let nearest = |value: usize| {
        allowed
            .iter()
            .copied()
            .reduce(|best, size| {
                if size.abs_diff(value) < best.abs_diff(value) {
                    size
                } else {
                    best
                }
            })
            .unwrap_or(empty)
    };
    match candidate.filter(|n| *n > 0) {
        Some(n) => {
            let n = n as usize;
            if allowed.contains(&n) {
                n
            } else {
                nearest(n)
            }
        }
        None if allowed.contains(&fallback) => fallback,
        None => nearest(fallback),
    }
}

/// The `tablePageSizes` preference, sanitized.
pub fn configured_page_sizes(prefs: &Value) -> Vec<usize> {
    let configured: Vec<i64> = prefs
        .get("tablePageSizes")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();
    sanitize_page_sizes(&configured)
}

/// `tablePageSizes` and the starting size (`tablePageSize`, 20, resolved
/// against them; `fallback` picks the size for an unusable one).
pub fn page_sizes_and_size(
    prefs: &Value,
    fallback: impl FnOnce(&[usize]) -> usize,
) -> (Vec<usize>, usize) {
    let sizes = configured_page_sizes(prefs);
    let size = prefs
        .get("tablePageSize")
        .and_then(Value::as_i64)
        .unwrap_or(20);
    let fallback = fallback(&sizes);
    let size = resolve_page_size(Some(size), &sizes, fallback);
    (sizes, size)
}

// ----------------------------------------------------------- Saved state

/// The stored config values, read off the runtime (none without a reply).
pub async fn load_config(backend: &Backend) -> Vec<ConfigReadEntry> {
    backend
        .call(|h| h.local_data().config_list_values())
        .await
        .and_then(Result::ok)
        .unwrap_or_default()
}

/// The stored value of the config `key`, if any.
pub fn config_value(values: &[ConfigReadEntry], key: &str) -> Option<String> {
    let key = resolve_config_key(key);
    values
        .iter()
        .find(|e| e.key == key)
        .map(|e| e.value.clone())
}

/// `readGalleryGridDensityPreference` and `readGridDensityPreference`: reads
/// the stored density at `key` and hands it to `apply`.
pub fn read_saved_density<V: 'static>(
    session: &Entity<Session>,
    key: &'static str,
    cx: &mut Context<V>,
    apply: fn(&mut V, Density),
) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    cx.spawn(async move |this, cx| {
        let values = load_config(&backend).await;
        let saved = config_value(&values, key).unwrap_or_default();
        let _ = this.update(cx, |page, cx| {
            apply(page, Density::sanitize(&saved));
            cx.notify();
        });
    })
    .detach();
}

/// `changeGridDensity`: sets `current` and stores it at `key`.
pub fn set_density<V: 'static>(
    session: &Entity<Session>,
    key: &'static str,
    current: &mut Density,
    density: Density,
    cx: &mut Context<V>,
) {
    if *current == density {
        return;
    }
    *current = density;
    session.update(cx, |s, cx| {
        s.set_config(vec![(key, density.key().to_string())], cx)
    });
    cx.notify();
}

// ------------------------------------------------------------- Rendering

/// `<Trans>`'s `<b>` tags: the marked text in the foreground, medium.
pub fn bold_runs(text: &str, p: &Palette) -> Vec<AnyElement> {
    let mut out: Vec<AnyElement> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<b>") {
        if start > 0 {
            out.push(div().child(rest[..start].to_string()).into_any_element());
        }
        let after = &rest[start + 3..];
        let Some(end) = after.find("</b>") else {
            rest = after;
            break;
        };
        out.push(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("foreground"))
                .child(after[..end].to_string())
                .into_any_element(),
        );
        rest = &after[end + 4..];
    }
    if !rest.is_empty() {
        out.push(div().child(rest.to_string()).into_any_element());
    }
    out
}

// ----------------------------------------------------------------- Grids

/// The number of `minmax(min, 1fr)` cells with `gap` between them that fit
/// `available` (at least one): `cardGridColumns` and the gallery's
/// `auto-fill` columns.
pub fn grid_column_count(available: f32, min: f32, gap: f32) -> usize {
    (((available + gap) / (min + gap)).floor() as usize).max(1)
}

/// The columns of a grid of `minmax(min, 1fr)` cells inside `width`, and
/// the cell width.
pub fn grid_columns(width: f32, min: f32, gap: f32) -> (usize, f32) {
    let min = min.min(width.max(1.));
    let cols = grid_column_count(width, min, gap);
    (cols, (width - gap * (cols as f32 - 1.)) / cols as f32)
}
