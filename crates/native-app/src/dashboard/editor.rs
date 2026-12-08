//! `useDashboardEditorState`: the draft a dashboard is edited as (its name
//! and rows) and the changes the editor makes to it.

use super::model::{generate_row_id, Dashboard, Direction, Panel, Row};

#[derive(Default)]
pub struct Editor {
    pub is_editing: bool,
    pub edit_name: String,
    pub edit_rows: Vec<Row>,
    pub is_saving: bool,
}

impl Editor {
    /// `resetEditDraft`.
    pub fn reset(&mut self, dashboard: Option<&Dashboard>) {
        self.edit_name = dashboard.map(|d| d.name.clone()).unwrap_or_default();
        self.edit_rows = dashboard.map(|d| d.rows.clone()).unwrap_or_default();
    }

    /// `isDirty`.
    pub fn is_dirty(&self, dashboard: Option<&Dashboard>) -> bool {
        match dashboard {
            None => false,
            Some(d) => self.edit_name != d.name || self.edit_rows != d.rows,
        }
    }

    /// `handleAddRow`: a row of `panel_count` empty panels at `insert_index`
    /// (the end when `None`).
    pub fn add_row(
        &mut self,
        panel_count: usize,
        direction: Direction,
        insert_index: Option<usize>,
    ) {
        let row = Row {
            id: Some(generate_row_id()),
            direction,
            panels: vec![None; panel_count],
        };
        let at = insert_index
            .unwrap_or(self.edit_rows.len())
            .min(self.edit_rows.len());
        self.edit_rows.insert(at, row);
    }

    /// `handleUpdatePanel`.
    pub fn update_panel(&mut self, row: usize, panel: usize, next: Option<Panel>) {
        let Some(row) = self.edit_rows.get_mut(row) else {
            return;
        };
        row.panels.truncate(2);
        // `panels[panelIndex] = nextPanel` grows the list with holes.
        while row.panels.len() <= panel {
            row.panels.push(None);
        }
        row.panels[panel] = next;
    }

    /// `handleRemovePanel`: a row left with no panels goes too.
    pub fn remove_panel(&mut self, row: usize, panel: usize) {
        if let Some(row) = self.edit_rows.get_mut(row) {
            row.panels.truncate(2);
            if panel < row.panels.len() {
                row.panels.remove(panel);
            }
        }
        self.edit_rows.retain(|r| !r.panels.is_empty());
    }

    /// `handleRemoveRow`.
    pub fn remove_row(&mut self, row: usize) {
        if row < self.edit_rows.len() {
            self.edit_rows.remove(row);
        }
    }

    /// `handleDirectionChange`.
    pub fn set_direction(&mut self, row: usize, direction: Direction) {
        if let Some(row) = self.edit_rows.get_mut(row) {
            row.direction = direction;
        }
    }

    /// What `handleSave` stores: the trimmed name (else the stored one, else
    /// `fallback`) and the rows; `None` for an unchanged draft.
    pub fn saved(&self, dashboard: &Dashboard, fallback: &str) -> Option<(String, Vec<Row>)> {
        if !self.is_dirty(Some(dashboard)) {
            return None;
        }
        let name = [self.edit_name.trim(), dashboard.name.as_str(), fallback]
            .into_iter()
            .find(|n| !n.is_empty())
            .unwrap_or_default()
            .to_string();
        Some((name, self.edit_rows.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dashboard() -> Dashboard {
        let row = |id: &str, key: &str| Row {
            id: Some(id.into()),
            direction: Direction::Horizontal,
            panels: vec![Some(Panel::Key(key.into()))],
        };
        Dashboard {
            id: "dashboard-1".into(),
            name: "Dashboard".into(),
            icon: "layout-dashboard".into(),
            rows: vec![row("row-1", "feed"), row("row-2", "game-log")],
        }
    }

    fn editor(dashboard: &Dashboard) -> Editor {
        let mut editor = Editor::default();
        editor.reset(Some(dashboard));
        editor
    }

    #[test]
    fn inserts_new_layouts_at_the_requested_position_and_marks_the_draft_dirty() {
        let dashboard = dashboard();
        let mut editor = editor(&dashboard);
        editor.add_row(2, Direction::Vertical, Some(1));
        assert_eq!(editor.edit_rows.len(), 3);
        assert_eq!(editor.edit_rows[0].id.as_deref(), Some("row-1"));
        assert_eq!(editor.edit_rows[1].direction, Direction::Vertical);
        assert_eq!(editor.edit_rows[1].panels, vec![None, None]);
        assert_eq!(editor.edit_rows[2].id.as_deref(), Some("row-2"));
        assert!(editor.is_dirty(Some(&dashboard)));
    }

    #[test]
    fn does_not_persist_an_unchanged_draft() {
        let dashboard = dashboard();
        let editor = editor(&dashboard);
        assert!(!editor.is_dirty(Some(&dashboard)));
        assert!(editor.saved(&dashboard, "Dashboard").is_none());
    }

    #[test]
    fn saves_a_trimmed_name_with_fallbacks() {
        let dashboard = dashboard();
        let mut editor = editor(&dashboard);
        editor.edit_name = "  Mine ".into();
        assert_eq!(editor.saved(&dashboard, "x").unwrap().0, "Mine");
        editor.edit_name = "   ".into();
        editor.add_row(1, Direction::Horizontal, None);
        assert_eq!(editor.saved(&dashboard, "x").unwrap().0, "Dashboard");
    }

    #[test]
    fn panel_edits_follow_the_editor() {
        let dashboard = dashboard();
        let mut editor = editor(&dashboard);
        // A second panel arrives as a hole then a value.
        editor.update_panel(0, 1, None);
        assert_eq!(editor.edit_rows[0].panels.len(), 2);
        editor.update_panel(0, 1, Some(Panel::Key("search".into())));
        assert_eq!(
            editor.edit_rows[0].panels[1],
            Some(Panel::Key("search".into()))
        );
        editor.set_direction(0, Direction::Vertical);
        assert_eq!(editor.edit_rows[0].direction, Direction::Vertical);
        editor.remove_panel(0, 1);
        assert_eq!(editor.edit_rows[0].panels.len(), 1);
        // Removing the last panel removes the row.
        editor.remove_panel(0, 0);
        assert_eq!(editor.edit_rows.len(), 1);
        editor.remove_row(0);
        assert!(editor.edit_rows.is_empty());
    }
}
