use super::board::{inline_create_confirm_key_action, InlineCreateConfirmKeyAction};
use super::board_columns::{category_name, highlighted, wrap_selection, write_child_diff};
use crate::*;

impl App {
    pub(crate) fn category_direct_edit_state(&self) -> Option<&CategoryDirectEditState> {
        self.category_direct_edit.as_ref()
    }

    pub(crate) fn category_direct_edit_state_mut(
        &mut self,
    ) -> Option<&mut CategoryDirectEditState> {
        self.category_direct_edit.as_mut()
    }

    fn clear_category_direct_edit_session(&mut self) {
        self.category_direct_edit = None;
        self.category_suggest = None;
        self.category_direct_edit_create_confirm = None; // legacy field; direct-edit now uses state.create_confirm_name
    }

    pub(crate) fn active_category_direct_edit_row(&self) -> Option<&CategoryDirectEditRow> {
        self.category_direct_edit_state()?.active_row()
    }

    pub(crate) fn active_category_direct_edit_focus(&self) -> Option<CategoryDirectEditFocus> {
        self.category_direct_edit_state().map(|state| state.focus)
    }

    fn active_category_direct_edit_row_mut(&mut self) -> Option<&mut CategoryDirectEditRow> {
        self.category_direct_edit_state_mut()?.active_row_mut()
    }

    pub(crate) fn active_category_direct_edit_input_text(&self) -> Option<&str> {
        self.active_category_direct_edit_row()
            .map(|row| row.input.text())
    }

    fn direct_edit_create_confirm_open(&self) -> bool {
        self.category_direct_edit_state()
            .is_some_and(|state| state.create_confirm_name.is_some())
    }

    fn set_direct_edit_create_confirm_name(&mut self, name: Option<String>) {
        if let Some(state) = self.category_direct_edit_state_mut() {
            state.create_confirm_name = name;
        }
    }

    fn sync_category_direct_edit_input_mirror(&mut self) {
        if let Some(text) = self.active_category_direct_edit_input_text() {
            self.set_input(text.to_string());
        }
    }

    pub(crate) fn refresh_category_cache(&mut self, store: &Store) -> TuiResult<()> {
        self.categories = store.get_hierarchy()?;
        self.category_rows = build_category_rows(&self.categories);
        self.category_index = self
            .category_index
            .min(self.category_rows.len().saturating_sub(1));
        Ok(())
    }

    /// Label for a direct-edit pane focus, shared by the status line and the popup.
    pub(crate) fn category_direct_edit_focus_label(focus: CategoryDirectEditFocus) -> &'static str {
        match focus {
            CategoryDirectEditFocus::Entries => "Entries",
            CategoryDirectEditFocus::Input => "Input",
            CategoryDirectEditFocus::Suggestions => "Suggestions",
        }
    }

    pub(crate) fn cycle_category_direct_edit_focus(&mut self, forward: bool) {
        let new_focus = self.category_direct_edit_state_mut().map(|state| {
            state.focus = if forward {
                state.focus.next()
            } else {
                state.focus.prev()
            };
            state.focus
        });
        self.sync_category_direct_edit_input_mirror();
        self.update_suggestions();
        if let Some(focus) = new_focus {
            let label = Self::category_direct_edit_focus_label(focus);
            self.status = format!("Direct edit focus: {label}");
        }
    }

    pub(crate) fn move_category_direct_edit_active_row(&mut self, delta: i32) {
        let Some(state) = self.category_direct_edit_state_mut() else {
            return;
        };
        if state.rows.is_empty() {
            state.ensure_one_row();
        } else {
            state.active_row = next_index_clamped(state.active_row, state.rows.len(), delta);
        }
        state.clamp_active_row();
        self.sync_category_direct_edit_input_mirror();
        self.update_suggestions();
    }

    pub(crate) fn remove_active_category_direct_edit_row(&mut self) {
        let Some(state) = self.category_direct_edit_state_mut() else {
            return;
        };
        // Removing the only row leaves one blank row in its place.
        let kept_single_blank = state.rows.len() == 1;
        state.remove_row(state.active_row);
        self.sync_category_direct_edit_input_mirror();
        self.update_suggestions();
        self.status = if kept_single_blank {
            "Kept one blank row (cannot remove the last row)".to_string()
        } else {
            "Removed row".to_string()
        };
    }

    fn resolve_active_category_direct_edit_row(&mut self, category_id: CategoryId) {
        let Some(cat_name) = category_name(&self.categories, category_id).map(str::to_string)
        else {
            return;
        };
        let Some(state) = self.category_direct_edit_state() else {
            return;
        };
        if state.row_would_duplicate_category_id(state.active_row, category_id) {
            self.status = "Category already selected in another row".to_string();
            return;
        }
        if let Some(row) = self.active_category_direct_edit_row_mut() {
            row.category_id = Some(category_id);
            row.input.set(cat_name.clone());
        }
        self.sync_category_direct_edit_input_mirror();
        self.update_suggestions();
        let add_hint = if self.current_column_parent_is_exclusive() {
            ""
        } else {
            "+ to add another row or "
        };
        self.status = format!("Resolved row to '{cat_name}'. Press {add_hint}s/S to save");
    }

    fn open_direct_edit_create_confirm_for_active_row(&mut self) {
        let typed = self
            .active_category_direct_edit_input_text()
            .unwrap_or("")
            .trim()
            .to_string();
        let existing = self
            .categories
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(&typed));
        self.status = if typed.is_empty() {
            "Empty row: nothing to create".to_string()
        } else if is_reserved_category_name(&typed) {
            format!("Cannot create reserved category '{typed}'. Use a different name.")
        } else if let Some(existing) = existing {
            let parent_name = existing
                .parent
                .and_then(|pid| category_name(&self.categories, pid))
                .unwrap_or("(root)");
            format!("Category '{typed}' exists under '{parent_name}'. Cannot create duplicate.")
        } else {
            let status =
                format!("Create new category '{typed}' in this column? y:confirm Esc:cancel");
            self.set_direct_edit_create_confirm_name(Some(typed));
            status
        };
    }

    pub(crate) fn current_category_direct_edit_column_meta(
        &self,
    ) -> Option<CategoryDirectEditColumnMeta> {
        let slot = self.current_slot()?;
        let item = self.selected_item()?;
        let view = self.current_view()?;

        let (section_index, is_generated_section) = match slot.context {
            SlotContext::Section { section_index } => (section_index, false),
            SlotContext::GeneratedSection { section_index, .. } => (section_index, true),
            SlotContext::Unmatched => return None,
        };

        let section = view.sections.get(section_index)?;
        let section_column_index =
            Self::board_column_to_section_column_index(section, self.column_index)?;
        let column = section.columns.get(section_column_index)?;
        let parent = self.categories.iter().find(|c| c.id == column.heading)?;

        Some(CategoryDirectEditColumnMeta {
            parent_id: parent.id,
            parent_name: parent.name.clone(),
            column_kind: column.kind,
            anchor: CategoryDirectEditAnchor {
                slot_index: self.slot_index,
                section_index,
                section_column_index,
                board_column_index: self.column_index,
                is_generated_section,
            },
            item_id: item.id,
            item_label: board_item_label(item),
        })
    }

    /// The item's assigned children of `parent_id`: in the parent's child
    /// order first, then any others by name.
    fn collect_assigned_child_categories_for_parent(
        &self,
        item: &Item,
        parent_id: CategoryId,
    ) -> Vec<CategoryId> {
        let find = |id: &CategoryId| self.categories.iter().find(|c| c.id == *id);
        let mut assigned: HashSet<CategoryId> = item
            .assignments
            .keys()
            .filter(|id| find(id).and_then(|c| c.parent) == Some(parent_id))
            .copied()
            .collect();
        let mut ordered = Vec::new();
        for child_id in find(&parent_id).map_or(&[][..], |parent| parent.children.as_slice()) {
            if assigned.remove(child_id) {
                ordered.push(*child_id);
            }
        }
        let mut extras: Vec<CategoryId> = assigned.into_iter().collect();
        extras.sort_by_cached_key(|id| {
            let name = find(id).map_or_else(|| id.to_string(), |c| c.name.to_ascii_lowercase());
            (name, id.to_string())
        });
        ordered.extend(extras);
        ordered
    }

    pub(crate) fn current_column_assigned_child_ids(&self) -> Vec<CategoryId> {
        let (Some(meta), Some(item)) = (
            self.current_category_direct_edit_column_meta(),
            self.selected_item(),
        ) else {
            return Vec::new();
        };
        self.collect_assigned_child_categories_for_parent(item, meta.parent_id)
    }

    pub(crate) fn current_column_parent_is_exclusive(&self) -> bool {
        self.current_category_direct_edit_column_meta()
            .and_then(|meta| self.categories.iter().find(|c| c.id == meta.parent_id))
            .is_some_and(|c| c.is_exclusive)
    }

    pub(crate) fn category_direct_edit_add_blank_row_guarded(&mut self) -> bool {
        let is_exclusive = self.current_column_parent_is_exclusive();
        let Some(state) = self.category_direct_edit_state_mut() else {
            return false;
        };
        if is_exclusive && !state.rows.is_empty() {
            self.status = format!("'{}' is exclusive; only one row allowed", state.parent_name);
            return false;
        }
        state.add_blank_row();
        state.focus = CategoryDirectEditFocus::Input;
        state.suggest_index = 0;
        self.sync_category_direct_edit_input_mirror();
        self.update_suggestions();
        self.status = "Added row".to_string();
        true
    }

    // TODO(feature): inline direct-edit for board columns not yet invoked from key handler
    #[allow(dead_code)]
    pub(crate) fn open_category_direct_edit(&mut self) {
        let Some(meta) = self.current_category_direct_edit_column_meta() else {
            return;
        };
        if meta.column_kind == ColumnKind::When {
            self.status = "Editing 'When' date not yet implemented inline".to_string();
            return;
        }
        let mut rows: Vec<CategoryDirectEditRow> = self
            .current_column_assigned_child_ids()
            .into_iter()
            .map(|id| {
                let name = category_name(&self.categories, id)
                    .map_or_else(|| id.to_string(), str::to_string);
                CategoryDirectEditRow::resolved(id, name)
            })
            .collect();
        if rows.is_empty() {
            rows.push(CategoryDirectEditRow::blank());
        }
        let input_value = rows[0].input.text().to_string();
        let original_category_ids = rows.iter().map(|r| r.category_id).collect();
        self.mode = Mode::CategoryDirectEdit;
        self.category_direct_edit = Some(CategoryDirectEditState {
            anchor: meta.anchor,
            parent_id: meta.parent_id,
            parent_name: meta.parent_name,
            item_id: meta.item_id,
            item_label: meta.item_label,
            rows,
            active_row: 0,
            focus: CategoryDirectEditFocus::Input,
            suggest_index: 0,
            create_confirm_name: None,
            original_category_ids,
        });
        self.set_input(input_value);
        self.category_suggest = None;
        self.status = "Set category: type to filter, Enter assign/create, Esc cancel".to_string();
        self.update_suggestions();
    }

    pub(crate) fn get_current_column_child_ids(&self) -> Vec<CategoryId> {
        self.current_category_direct_edit_column_meta()
            .and_then(|meta| self.categories.iter().find(|c| c.id == meta.parent_id))
            .map(|c| c.children.clone())
            .unwrap_or_default()
    }

    pub(crate) fn get_current_suggest_matches(&self) -> Vec<CategoryId> {
        let child_ids = self.get_current_column_child_ids();
        let active_input = self.active_category_direct_edit_input_text().unwrap_or("");
        filter_category_ids_by_query(
            &child_ids,
            &self.categories,
            active_input,
            self.search_mode,
            true,
            true,
        )
    }

    fn update_suggestions(&mut self) {
        if self.direct_edit_create_confirm_open() {
            return;
        }
        let typed_empty = self
            .active_category_direct_edit_input_text()
            .unwrap_or("")
            .trim()
            .is_empty();
        let len = self.get_current_suggest_matches().len();
        if let Some(state) = self.category_direct_edit_state_mut() {
            state.suggest_index = state.suggest_index.min(len.saturating_sub(1));
        }
        self.category_suggest = (len > 0).then_some(CategorySuggestState { suggest_index: 0 });
        self.status = if len > 0 {
            "Choose category: type to narrow, ↑↓ select, Enter apply, Esc cancel"
        } else if typed_empty {
            "No categories in this column yet. Enter clears current value."
        } else {
            "No categories found. Enter creates a new child category."
        }
        .to_string();
    }

    /// Up/Down in the focused list: rows in Entries, suggestions in Suggestions.
    fn move_category_direct_edit_focused_list(&mut self, delta: i32) {
        let focus = self.active_category_direct_edit_focus();
        match focus.unwrap_or(CategoryDirectEditFocus::Input) {
            CategoryDirectEditFocus::Entries => self.move_category_direct_edit_active_row(delta),
            CategoryDirectEditFocus::Suggestions if !self.direct_edit_create_confirm_open() => {
                let len = self.get_current_suggest_matches().len();
                if let Some(state) = self.category_direct_edit_state_mut() {
                    wrap_selection(&mut state.suggest_index, len, delta);
                }
            }
            _ => {}
        }
    }

    fn autocomplete_from_suggestion(&mut self) {
        if self.direct_edit_create_confirm_open() {
            return;
        }
        let matches = self.get_current_suggest_matches();
        let Some(cat_name) = self
            .category_direct_edit_state()
            .and_then(|state| highlighted(&matches, state.suggest_index))
            .and_then(|id| category_name(&self.categories, id))
            .map(str::to_string)
        else {
            return;
        };
        if let Some(row) = self.active_category_direct_edit_row_mut() {
            row.input.set(cat_name);
        }
        self.update_suggestions();
    }

    fn confirm_inline_create_category_direct_edit(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(name) = self
            .category_direct_edit_state()
            .and_then(|state| state.create_confirm_name.clone())
        else {
            return Ok(());
        };
        let child_parent_id = self.current_view().and_then(|view| {
            let section = match self.current_slot()?.context {
                SlotContext::Section { section_index }
                | SlotContext::GeneratedSection { section_index, .. } => {
                    view.sections.get(section_index)
                }
                SlotContext::Unmatched => None,
            }?;
            let section_column_index =
                Self::board_column_to_section_column_index(section, self.column_index)?;
            Some(section.columns.get(section_column_index)?.heading)
        });
        let Some(parent_id) = child_parent_id else {
            self.set_direct_edit_create_confirm_name(None);
            return Ok(());
        };
        let cat_id = self.create_column_child_category(aglet, name.clone(), parent_id)?;
        self.set_direct_edit_create_confirm_name(None);
        self.resolve_active_category_direct_edit_row(cat_id);
        self.status = format!("Created category '{name}' and resolved current row");
        Ok(())
    }

    fn apply_category_direct_edit_draft(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(state) = self.category_direct_edit_state() else {
            return Ok(());
        };
        let unresolved = state
            .rows
            .iter()
            .any(|row| row.category_id.is_none() && !row.input.trimmed().is_empty());
        // Duplicates are refused, so the resolved ids are the desired set.
        let desired: Vec<CategoryId> = state.rows.iter().filter_map(|r| r.category_id).collect();
        let refusal = if state.create_confirm_name.is_some() {
            Some("Confirm or cancel category creation before saving")
        } else if unresolved {
            Some("Resolve or clear all non-empty rows before saving")
        } else if state.has_duplicate_resolved_category_ids() {
            Some("Duplicate categories in draft; remove duplicates before saving")
        } else if desired.len() > 1 && self.current_column_parent_is_exclusive() {
            Some("Cannot save: parent category is exclusive (only one row may be resolved)")
        } else {
            None
        };
        if let Some(refusal) = refusal {
            self.status = refusal.to_string();
            return Ok(());
        }
        let (item_id, item_label) = (state.item_id, state.item_label.clone());
        let current = self.current_column_assigned_child_ids();
        let origin = "manual:tui.direct_edit.multi";
        write_child_diff(aglet, item_id, &current, &desired, origin)?;
        self.mode = Mode::Normal;
        self.clear_input();
        self.clear_category_direct_edit_session();
        self.finish_column_edit(aglet, item_id, &item_label)
    }

    pub(crate) fn handle_category_direct_edit_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        if self.direct_edit_create_confirm_open() {
            match inline_create_confirm_key_action(code) {
                InlineCreateConfirmKeyAction::Confirm => {
                    self.confirm_inline_create_category_direct_edit(aglet)?;
                    return Ok(false);
                }
                InlineCreateConfirmKeyAction::Cancel => {
                    self.set_direct_edit_create_confirm_name(None);
                    self.update_suggestions();
                    self.status = "Create canceled. Continue editing category.".to_string();
                    return Ok(false);
                }
                // Closes the prompt and lets the key edit as usual.
                InlineCreateConfirmKeyAction::DismissAndContinue => {
                    self.set_direct_edit_create_confirm_name(None);
                    self.update_suggestions();
                }
                InlineCreateConfirmKeyAction::None => {}
            }
        }

        let focus = self.active_category_direct_edit_focus();
        let focused = |pane| focus == Some(pane);
        let in_input = focused(CategoryDirectEditFocus::Input);
        let in_entries = focused(CategoryDirectEditFocus::Entries);
        match code {
            _ if is_ctrl_s(key) => self.apply_category_direct_edit_draft(aglet)?,
            KeyCode::Char('S') if !in_input => self.apply_category_direct_edit_draft(aglet)?,
            KeyCode::BackTab => self.cycle_category_direct_edit_focus(false),
            KeyCode::Tab => self.cycle_category_direct_edit_focus(true),
            KeyCode::Right if focused(CategoryDirectEditFocus::Suggestions) => {
                self.autocomplete_from_suggestion();
            }
            KeyCode::Char('+') if !in_input => {
                self.category_direct_edit_add_blank_row_guarded();
            }
            KeyCode::Char('n' | 'a') if in_entries => {
                self.category_direct_edit_add_blank_row_guarded();
            }
            KeyCode::Char('x') if in_entries => self.remove_active_category_direct_edit_row(),
            KeyCode::Up => self.move_category_direct_edit_focused_list(-1),
            KeyCode::Down => self.move_category_direct_edit_focused_list(1),
            KeyCode::Char('k') if !in_input => self.move_category_direct_edit_focused_list(-1),
            KeyCode::Char('j') if !in_input => self.move_category_direct_edit_focused_list(1),
            KeyCode::Enter => self.submit_category_direct_edit_row(),
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.status = "Cancelled column edits".to_string();
                self.clear_input();
                self.clear_category_direct_edit_session();
            }
            _ if in_input => {
                if let Some(row) = self.active_category_direct_edit_row_mut() {
                    row.input.handle_key_event(key, false);
                    row.category_id = None;
                }
                self.sync_category_direct_edit_input_mirror();
                self.update_suggestions();
            }
            _ => {}
        }
        Ok(false)
    }

    /// Enter: an empty row is removed; otherwise the row resolves to the exact
    /// child name, else the highlighted suggestion, else offers to create it.
    fn submit_category_direct_edit_row(&mut self) {
        let typed = self.active_category_direct_edit_input_text().unwrap_or("");
        if typed.trim().is_empty() {
            let row_count = self
                .category_direct_edit_state()
                .map_or(0, |s| s.rows.len());
            self.remove_active_category_direct_edit_row();
            self.status = if row_count <= 1 {
                "Empty row kept (must keep one row). Press s/S to save cleared column".to_string()
            } else {
                "Removed empty row".to_string()
            };
            return;
        }
        let child_ids = self.get_current_column_child_ids();
        let exact = exact_category_name_match_in_scope(&child_ids, &self.categories, typed);
        let matches = self.get_current_suggest_matches();
        let target = exact.or_else(|| {
            let state = self.category_direct_edit_state()?;
            highlighted(&matches, state.suggest_index)
        });
        match target {
            Some(id) => self.resolve_active_category_direct_edit_row(id),
            None => self.open_direct_edit_create_confirm_for_active_row(),
        }
    }
}
