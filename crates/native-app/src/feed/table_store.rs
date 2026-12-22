//! `usePersistedDataTableLayout` and the pages' `useXxxTableState`
//! writes for the native pages: a table's column order, sizes, visibility,
//! order lock, sorting and page size, kept as one JSON object under
//! `vrcx-0:table:<id>` in the backend's storage (the WebView's
//! localStorage key, `getDataTableStorageKey`), merged into what is there
//! with `updatedAt` set, as `writePersistedTableState` does.
//!
//! A page keeps a [`TableStore`] beside its table: [`TableStore::read`]
//! fetches the stored object, [`TableStore::apply`] puts it on the table
//! (and from then on changes are written), and [`TableStore::changed`] is
//! called from the page's `cx.observe(&table, ..)` to write what changed.
//! Writes wait [`COLUMN_SIZING_SAVE_DELAY`] and are merged per table, so a
//! resize drag is one write.

use std::collections::HashMap;
use std::future::Future;

use gpui::{App, Entity, Global, Task};
use serde_json::{json, Map, Value};
use vrcx_0_native_kit::data_table::{
    table_storage_key, DataTableState, Sort, TableLayout, COLUMN_SIZING_SAVE_DELAY,
};

use crate::entity::table_prefs;
use crate::session::Session;

/// Writes waiting out the delay: the keys to write and the timer.
#[derive(Default)]
struct Pending(HashMap<String, (Map<String, Value>, Task<()>)>);
impl Global for Pending {}

/// One table's persistence state.
pub struct TableStore {
    id: String,
    /// The columns the table sorts by (`sanitizeXxxSorting`'s ids).
    sort_ids: Vec<String>,
    /// The page size is stored too (not for the group moderation tables).
    keep_page_size: bool,
    /// The stored object was applied (earlier changes are not written).
    loaded: bool,
    version: u64,
    sorting: Option<(String, bool)>,
    page_size: usize,
}

impl TableStore {
    /// `id` is the table id (`getDataTableStorageKey(id)`).
    pub fn new<T: 'static, S: AsRef<str>>(
        id: impl Into<String>,
        sort_ids: &[S],
        state: &DataTableState<T>,
    ) -> Self {
        Self {
            id: id.into(),
            sort_ids: sort_ids.iter().map(|s| s.as_ref().to_string()).collect(),
            keep_page_size: true,
            loaded: false,
            version: state.layout_version(),
            sorting: sort_of(state),
            page_size: state.rows_per_page(),
        }
    }

    /// Leaves the page size out (`useGroupModerationTable` stores the
    /// layout and sorting only).
    pub fn without_page_size(mut self) -> Self {
        self.keep_page_size = false;
        self
    }

    /// Watches this table's stored layout and the config `keys`, to read
    /// them again when another view of the same table changed them. Mark it
    /// after each [`Self::changed`].
    pub fn seen(&self, keys: &[&str]) -> crate::revisions::ConfigSeen {
        crate::revisions::ConfigSeen::new(keys).storage(&table_storage_key(&self.id))
    }

    /// The stored object (`readPersistedTableState`); `Null` when there is
    /// none. `None` while the session has no backend.
    pub fn read(
        &self,
        session: &Entity<Session>,
        cx: &App,
    ) -> Option<impl Future<Output = Value> + 'static> {
        let backend = session.read(cx).backend.clone()?;
        let key = table_storage_key(&self.id);
        // Another view's write may still be waiting out the delay.
        let pending = cx
            .try_global::<Pending>()
            .and_then(|p| p.0.get(&self.id))
            .map(|(patch, _)| patch.clone());
        Some(async move {
            let stored = backend
                .call(move |h| h.storage_get(&key))
                .await
                .flatten()
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .unwrap_or(Value::Null);
            overlay(stored, pending)
        })
    }

    /// Puts the stored layout and sorting on the table and starts writing
    /// its changes. The page size is the stored one (when it is one of the
    /// `page_sizes`, else the nearest), else `fallback`.
    pub fn apply<T: 'static>(
        &mut self,
        saved: &Value,
        page_sizes: &[usize],
        fallback: usize,
        state: &mut DataTableState<T>,
    ) {
        let mut layout = TableLayout::from_value(saved);
        let stored_size = layout.page_size.take();
        layout.apply(state);
        // Sorting and page size go back to the first page, so a second
        // read leaves alone what has not changed.
        if let Some((id, desc)) = saved_sorting(saved, &self.sort_ids) {
            if let Some(c) = state.column_ids().iter().position(|c| **c == *id) {
                if sort_of(state) != Some((id, desc)) {
                    state.set_sort(c, Some(if desc { Sort::Desc } else { Sort::Asc }));
                }
            }
        } else if self.loaded
            && state.sorting().is_some()
            && saved.get("sorting").is_some_and(Value::is_array)
        {
            state.set_sort(0, None);
        }
        let size = resolve_page_size(
            stored_size
                .filter(|_| self.keep_page_size)
                .map(|n| n as i64),
            page_sizes,
            fallback,
        );
        if size != state.rows_per_page() {
            state.set_page_size(size);
        }
        self.version = state.layout_version();
        self.sorting = sort_of(state);
        self.page_size = state.rows_per_page();
        self.loaded = true;
    }

    /// Writes what changed on the table since the last call (the layout,
    /// the sorting, the page size). Call it when the table notifies.
    pub fn changed<T: 'static>(
        &mut self,
        table: &Entity<DataTableState<T>>,
        session: &Entity<Session>,
        cx: &mut App,
    ) {
        if !self.loaded {
            return;
        }
        let (version, layout, size, sorting) = {
            let state = table.read(cx);
            let mut layout = TableLayout::capture(state);
            // Only resized columns are stored.
            layout.column_sizing.retain(|id, width| {
                state.default_width_of(id).map(|d| d.round().max(1.) as u32) != Some(*width)
            });
            (
                state.layout_version(),
                layout,
                state.rows_per_page(),
                sort_of(state),
            )
        };
        let mut patch = Map::new();
        if version != self.version {
            self.version = version;
            let mut layout = layout;
            // The page size is stored once it has been changed.
            layout.page_size = (self.keep_page_size && size != self.page_size).then_some(size);
            self.page_size = size;
            if let Value::Object(map) = layout.to_value() {
                patch.extend(map);
            }
        }
        if sorting != self.sorting {
            patch.insert("sorting".into(), sorting_value(sorting.as_ref()));
            self.sorting = sorting;
        }
        if !patch.is_empty() {
            schedule(session, &self.id, patch, cx);
        }
    }
}

fn sort_of<T: 'static>(state: &DataTableState<T>) -> Option<(String, bool)> {
    state
        .sorting()
        .map(|(id, dir)| (id.to_string(), dir == Sort::Desc))
}

/// `[{ id, desc }]` (TanStack's sorting state), `[]` for none.
fn sorting_value(sorting: Option<&(String, bool)>) -> Value {
    match sorting {
        Some((id, desc)) => json!([{ "id": id, "desc": desc }]),
        None => json!([]),
    }
}

/// The first stored sorting entry on a column in `ids` (`sanitizeXxxSorting`
/// keeps the entries on known columns; the table sorts by one).
fn saved_sorting<S: AsRef<str>>(saved: &Value, ids: &[S]) -> Option<(String, bool)> {
    saved.get("sorting")?.as_array()?.iter().find_map(|entry| {
        let id = entry.get("id")?.as_str()?;
        ids.iter().any(|i| i.as_ref() == id).then(|| {
            (
                id.to_string(),
                entry.get("desc").and_then(Value::as_bool).unwrap_or(false),
            )
        })
    })
}

/// `resolveFeedPageSize` and its twins: a stored size that is offered, else
/// the nearest offered one; no usable stored size gives `fallback` (or the
/// nearest offered to it).
pub fn resolve_page_size(candidate: Option<i64>, sizes: &[usize], fallback: usize) -> usize {
    table_prefs::resolve_page_size_or(candidate, sizes, fallback, fallback.max(1))
}

/// The stored object with a waiting write over it.
fn overlay(stored: Value, patch: Option<Map<String, Value>>) -> Value {
    let Some(patch) = patch else {
        return stored;
    };
    let mut base = match stored {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    base.extend(patch);
    Value::Object(base)
}

/// `writePersistedTableState`: the patch over the stored object, with
/// `updatedAt`.
fn merge(existing: Option<&str>, patch: Map<String, Value>, now_ms: i64) -> String {
    let mut base = existing
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|v| match v {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default();
    base.extend(patch);
    base.insert("updatedAt".into(), json!(now_ms));
    Value::Object(base).to_string()
}

/// Queues `patch` for the table's storage key; a later patch for the same
/// table within the delay joins it and restarts the wait.
fn schedule(session: &Entity<Session>, id: &str, patch: Map<String, Value>, cx: &mut App) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let mut merged = cx
        .default_global::<Pending>()
        .0
        .remove(id)
        .map(|(map, _)| map)
        .unwrap_or_default();
    merged.extend(patch);
    let key = table_storage_key(id);
    crate::revisions::storage_written(&key);
    let owner = id.to_string();
    let task = cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(COLUMN_SIZING_SAVE_DELAY)
            .await;
        cx.update(|cx| {
            let Some((patch, _)) = cx.default_global::<Pending>().0.remove(&owner) else {
                return;
            };
            let now = vrcx_0_native_kit::dates::now_ms();
            backend.fire(move |h| {
                let existing = h.storage_get(&key);
                h.storage_set(key.clone(), merge(existing.as_deref(), patch, now));
                if let Err(error) = h.storage_flush() {
                    tracing::warn!("table layout flush failed: {error}");
                }
            });
        });
    });
    cx.default_global::<Pending>()
        .0
        .insert(id.to_string(), (merged, task));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_size_resolves_like_the_web() {
        let sizes = [10, 15, 20, 25, 50, 100];
        assert_eq!(resolve_page_size(Some(50), &sizes, 15), 50);
        assert_eq!(resolve_page_size(Some(40), &sizes, 15), 50);
        assert_eq!(resolve_page_size(Some(0), &sizes, 15), 15);
        assert_eq!(resolve_page_size(None, &sizes, 17), 15);
        assert_eq!(resolve_page_size(None, &[], 17), 17);
    }

    #[test]
    fn stored_sorting_keeps_known_columns() {
        let saved = json!({
            "sorting": [{ "id": "nope", "desc": true }, { "id": "type", "desc": true }]
        });
        assert_eq!(
            saved_sorting(&saved, &["created_at", "type"]),
            Some(("type".to_string(), true))
        );
        assert_eq!(saved_sorting(&saved, &["created_at"]), None);
        assert_eq!(saved_sorting(&json!({ "sorting": "x" }), &["type"]), None);
        assert_eq!(saved_sorting(&Value::Null, &["type"]), None);
    }

    #[test]
    fn sorting_is_stored_as_tanstack_state() {
        assert_eq!(
            sorting_value(Some(&("created".to_string(), true))),
            json!([{ "id": "created", "desc": true }])
        );
        assert_eq!(sorting_value(None), json!([]));
    }

    #[test]
    fn a_waiting_write_reads_over_the_stored_object() {
        let mut patch = Map::new();
        patch.insert("a".into(), json!(2));
        assert_eq!(
            overlay(json!({ "a": 1, "b": 1 }), Some(patch.clone())),
            json!({ "a": 2, "b": 1 })
        );
        assert_eq!(overlay(Value::Null, Some(patch)), json!({ "a": 2 }));
        assert_eq!(overlay(Value::Null, None), Value::Null);
    }

    #[test]
    fn a_write_keeps_the_other_keys_and_stamps_the_time() {
        let mut patch = Map::new();
        patch.insert("columnOrder".into(), json!(["a", "b"]));
        let out: Value = serde_json::from_str(&merge(
            Some(r#"{"columnSizing":{"a":90},"x":1}"#),
            patch,
            42,
        ))
        .unwrap();
        assert_eq!(out["columnSizing"]["a"], 90);
        assert_eq!(out["columnOrder"], json!(["a", "b"]));
        assert_eq!(out["x"], 1);
        assert_eq!(out["updatedAt"], 42);
        let fresh: Value = serde_json::from_str(&merge(Some("junk"), Map::new(), 7)).unwrap();
        assert_eq!(fresh["updatedAt"], 7);
    }
}
