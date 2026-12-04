use super::board::{inline_create_confirm_key_action, InlineCreateConfirmKeyAction};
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

    fn direct_edit_create_confirm_name(&self) -> Option<&str> {
        self.category_direct_edit_state()?
            .create_confirm_name
            .as_deref()
    }

    fn direct_edit_create_confirm_open(&self) -> bool {
        self.direct_edit_create_confirm_name().is_some()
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

    fn category_direct_edit_focus_label(focus: CategoryDirectEditFocus) -> &'static str {
        match focus {
            CategoryDirectEditFocus::Entries => "Entries",
            CategoryDirectEditFocus::Input => "Input",
            CategoryDirectEditFocus::Suggestions => "Suggestions",
        }
    }

    pub(crate) fn cycle_category_direct_edit_focus(&mut self, forward: bool) {
        let mut new_focus = None;
        if let Some(state) = self.category_direct_edit_state_mut() {
            state.focus = if forward {
                state.focus.next()
            } else {
                state.focus.prev()
            };
            new_focus = Some(state.focus);
        }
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
        let before_len = state.rows.len();
        let active = state.active_row;
        let _ = state.remove_row(active);
        let after_len = state.rows.len();
        let kept_single_blank = before_len == 1 && after_len == 1;
        self.sync_category_direct_edit_input_mirror();
        self.update_suggestions();
        self.status = if kept_single_blank {
            "Kept one blank row (cannot remove the last row)".to_string()
        } else {
            "Removed row".to_string()
        };
    }

    fn resolve_active_category_direct_edit_row(
        &mut self,
        category_id: CategoryId,
    ) -> TuiResult<bool> {
        let Some(cat_name) = self
            .categories
            .iter()
            .find(|c| c.id == category_id)
            .map(|c| c.name.clone())
        else {
            return Ok(false);
        };
        let duplicate = match self.category_direct_edit_state() {
            Some(state) => state.row_would_duplicate_category_id(state.active_row, category_id),
            None => return Ok(false),
        };
        if duplicate {
            self.status = "Category already selected in another row".to_string();
            return Ok(false);
        }
        if let Some(row) = self.active_category_direct_edit_row_mut() {
            row.category_id = Some(category_id);
            row.input.set(cat_name.clone());
        }
        self.sync_category_direct_edit_input_mirror();
        self.update_suggestions();
        if self.current_column_parent_is_exclusive() {
            self.status = format!("Resolved row to '{cat_name}'. Press s/S to save");
        } else {
            self.status =
                format!("Resolved row to '{cat_name}'. Press + to add another row or s/S to save");
        }
        Ok(true)
    }

    fn resolve_active_row_from_highlighted_suggestion(&mut self) -> TuiResult<bool> {
        let matches = self.get_current_suggest_matches();
        let Some(state) = self.category_direct_edit_state() else {
            return Ok(false);
        };
        let Some(&id) = matches.get(state.suggest_index.min(matches.len().saturating_sub(1)))
        else {
            return Ok(false);
        };
        self.resolve_active_category_direct_edit_row(id)
    }

    fn open_direct_edit_create_confirm_for_active_row(&mut self) {
        let typed = self
            .active_category_direct_edit_input_text()
            .unwrap_or("")
            .trim()
            .to_string();
        if typed.is_empty() {
            self.status = "Empty row: nothing to create".to_string();
            return;
        }
        if is_reserved_category_name(&typed) {
            self.status = format!(
                "Cannot create reserved category '{}'. Use a different name.",
                typed
            );
            return;
        }
        if let Some(existing_cat) = self
            .categories
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(&typed))
        {
            let parent_name = existing_cat
                .parent
                .and_then(|pid| self.categories.iter().find(|c| c.id == pid))
                .map(|c| c.name.as_str())
                .unwrap_or("(root)");
            self.status = format!(
                "Category '{}' exists under '{}'. Cannot create duplicate.",
                typed, parent_name
            );
            return;
        }
        self.set_direct_edit_create_confirm_name(Some(typed.clone()));
        self.status = format!(
            "Create new category '{}' in this column? y:confirm Esc:cancel",
            typed
        );
    }

    fn desired_child_ids_from_category_direct_edit_draft(&self) -> Vec<CategoryId> {
        let Some(state) = self.category_direct_edit_state() else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        state
            .rows
            .iter()
            .filter_map(|row| row.category_id)
            .filter(|id| seen.insert(*id))
            .collect()
    }

    fn category_direct_edit_has_unresolved_nonempty_rows(&self) -> bool {
        self.category_direct_edit_state()
            .map(|state| {
                state
                    .rows
                    .iter()
                    .any(|row| row.category_id.is_none() && !row.input.trimmed().is_empty())
            })
            .unwrap_or(false)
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

    fn collect_assigned_child_categories_for_parent(
        &self,
        item: &Item,
        parent_id: CategoryId,
    ) -> Vec<CategoryId> {
        let mut assigned_child_ids: HashSet<CategoryId> = item
            .assignments
            .keys()
            .filter(|id| {
                self.categories
                    .iter()
                    .find(|c| c.id == **id)
                    .and_then(|c| c.parent)
                    .map(|pid| pid == parent_id)
                    .unwrap_or(false)
            })
            .copied()
            .collect();

        if assigned_child_ids.is_empty() {
            return Vec::new();
        }

        let mut ordered = Vec::new();
        if let Some(parent) = self.categories.iter().find(|c| c.id == parent_id) {
            for child_id in &parent.children {
                if assigned_child_ids.remove(child_id) {
                    ordered.push(*child_id);
                }
            }
        }

        let mut extras: Vec<CategoryId> = assigned_child_ids.into_iter().collect();
        extras.sort_by(|a, b| {
            let a_name = self
                .categories
                .iter()
                .find(|c| c.id == *a)
                .map(|c| c.name.to_ascii_lowercase())
                .unwrap_or_else(|| a.to_string());
            let b_name = self
                .categories
                .iter()
                .find(|c| c.id == *b)
                .map(|c| c.name.to_ascii_lowercase())
                .unwrap_or_else(|| b.to_string());
            a_name
                .cmp(&b_name)
                .then_with(|| a.to_string().cmp(&b.to_string()))
        });
        ordered.extend(extras);
        ordered
    }

    pub(crate) fn current_column_assigned_child_ids(&self) -> Vec<CategoryId> {
        let Some(meta) = self.current_category_direct_edit_column_meta() else {
            return Vec::new();
        };
        let Some(item) = self.selected_item() else {
            return Vec::new();
        };
        self.collect_assigned_child_categories_for_parent(item, meta.parent_id)
    }

    // TODO(feature): inline column direct-edit not yet triggered; see open_category_direct_edit
    #[allow(dead_code)]
    fn build_current_column_direct_edit_rows(&self) -> Vec<CategoryDirectEditRow> {
        let assigned_child_ids = self.current_column_assigned_child_ids();
        let mut rows: Vec<CategoryDirectEditRow> = assigned_child_ids
            .into_iter()
            .map(|category_id| {
                let name = self
                    .categories
                    .iter()
                    .find(|c| c.id == category_id)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| category_id.to_string());
                CategoryDirectEditRow::resolved(category_id, name)
            })
            .collect();
        if rows.is_empty() {
            rows.push(CategoryDirectEditRow::blank());
        }
        rows
    }

    pub(crate) fn current_column_parent_is_exclusive(&self) -> bool {
        let Some(meta) = self.current_category_direct_edit_column_meta() else {
            return false;
        };
        self.categories
            .iter()
            .find(|c| c.id == meta.parent_id)
            .map(|c| c.is_exclusive)
            .unwrap_or(false)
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
        // End mutable borrow before calling other `self` methods.
        let _ = state;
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
        let rows = self.build_current_column_direct_edit_rows();
        let input_value = rows
            .first()
            .map(|row| row.input.text().to_string())
            .unwrap_or_default();

        let original_category_ids: Vec<Option<CategoryId>> =
            rows.iter().map(|r| r.category_id).collect();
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
        self.category_direct_edit_create_confirm = None;
        self.status = "Set category: type to filter, Enter assign/create, Esc cancel".to_string();
        self.update_suggestions();
    }

    pub(crate) fn get_current_column_child_ids(&self) -> Vec<CategoryId> {
        let Some(meta) = self.current_category_direct_edit_column_meta() else {
            return Vec::new();
        };
        self.categories
            .iter()
            .find(|c| c.id == meta.parent_id)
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
        let text = self
            .active_category_direct_edit_input_text()
            .unwrap_or("")
            .to_string();
        let matches = self.get_current_suggest_matches();
        if matches.is_empty() {
            self.category_suggest = None;
            if let Some(state) = self.category_direct_edit_state_mut() {
                state.suggest_index = 0;
            }
            self.status = if text.trim().is_empty() {
                "No categories in this column yet. Enter clears current value.".to_string()
            } else {
                "No categories found. Enter creates a new child category.".to_string()
            };
        } else {
            if let Some(state) = self.category_direct_edit_state_mut() {
                state.suggest_index = state.suggest_index.min(matches.len() - 1);
            }
            self.category_suggest = Some(CategorySuggestState { suggest_index: 0 });
            self.status =
                "Choose category: type to narrow, ↑↓ select, Enter apply, Esc cancel".to_string();
        }
    }

    fn move_suggest_cursor(&mut self, delta: i32) {
        if self.direct_edit_create_confirm_open() {
            return;
        }
        let matches = self.get_current_suggest_matches();
        let len = matches.len();
        if len == 0 {
            return;
        }
        let Some(state) = self.category_direct_edit_state() else {
            return;
        };
        let current_idx = state.suggest_index.min(len - 1);
        let new_idx = (current_idx as i64 + delta as i64).rem_euclid(len as i64) as usize;
        if let Some(state) = self.category_direct_edit_state_mut() {
            state.suggest_index = new_idx;
        }
    }

    fn autocomplete_from_suggestion(&mut self) {
        if self.direct_edit_create_confirm_open() {
            return;
        }
        let matches = self.get_current_suggest_matches();
        let Some(state) = self.category_direct_edit_state() else {
            return;
        };
        let Some(&id) = matches.get(state.suggest_index.min(matches.len().saturating_sub(1)))
        else {
            return;
        };
        let Some(cat_name) = self
            .categories
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
        else {
            return;
        };
        if let Some(row) = self.active_category_direct_edit_row_mut() {
            row.input.set(cat_name);
        }
        self.update_suggestions();
    }

    fn assign_selected_suggestion(&mut self, _aglet: &Aglet<'_>) -> TuiResult<()> {
        self.resolve_active_row_from_highlighted_suggestion()?;
        Ok(())
    }

    fn exact_current_column_child_match_id(&self) -> Option<CategoryId> {
        let child_ids = self.get_current_column_child_ids();
        exact_category_name_match_in_scope(
            &child_ids,
            &self.categories,
            self.active_category_direct_edit_input_text()?,
        )
    }

    fn confirm_inline_create_category_direct_edit(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(name) = self.direct_edit_create_confirm_name().map(str::to_string) else {
            return Ok(());
        };
        let child_parent_id = self.current_view().and_then(|view| {
            self.current_slot().and_then(|slot| {
                let section = match slot.context {
                    SlotContext::Section { section_index }
                    | SlotContext::GeneratedSection { section_index, .. } => {
                        view.sections.get(section_index)
                    }
                    _ => None,
                }?;
                let section_column_index =
                    Self::board_column_to_section_column_index(section, self.column_index)?;
                Some(section.columns.get(section_column_index)?.heading)
            })
        });
        let Some(parent_id) = child_parent_id else {
            self.set_direct_edit_create_confirm_name(None);
            return Ok(());
        };

        let mut category = Category::new(name.clone());
        category.parent = Some(parent_id);
        category.enable_implicit_string = true;
        let cat_id = category.id;
        aglet.create_category(&category)?;
        self.refresh_category_cache(aglet.store())?;
        self.set_direct_edit_create_confirm_name(None);
        let _ = self.resolve_active_category_direct_edit_row(cat_id)?;
        self.status = format!("Created category '{}' and resolved current row", name);
        Ok(())
    }

    fn apply_category_direct_edit_draft(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        if self.direct_edit_create_confirm_open() {
            self.status = "Confirm or cancel category creation before saving".to_string();
            return Ok(());
        }
        if self.category_direct_edit_has_unresolved_nonempty_rows() {
            self.status = "Resolve or clear all non-empty rows before saving".to_string();
            return Ok(());
        }
        if self
            .category_direct_edit_state()
            .map(|s| s.has_duplicate_resolved_category_ids())
            .unwrap_or(false)
        {
            self.status =
                "Duplicate categories in draft; remove duplicates before saving".to_string();
            return Ok(());
        }

        let desired_ids = self.desired_child_ids_from_category_direct_edit_draft();
        if self.current_column_parent_is_exclusive() && desired_ids.len() > 1 {
            self.status =
                "Cannot save: parent category is exclusive (only one row may be resolved)"
                    .to_string();
            return Ok(());
        }

        let current_ids = self.current_column_assigned_child_ids();
        let current_set: HashSet<CategoryId> = current_ids.iter().copied().collect();
        let desired_set: HashSet<CategoryId> = desired_ids.iter().copied().collect();
        let to_remove: Vec<CategoryId> = current_ids
            .iter()
            .copied()
            .filter(|id| !desired_set.contains(id))
            .collect();
        let to_add: Vec<CategoryId> = desired_ids
            .iter()
            .copied()
            .filter(|id| !current_set.contains(id))
            .collect();

        let Some(state) = self.category_direct_edit_state() else {
            return Ok(());
        };
        let item_id = state.item_id;
        let item_label = state.item_label.clone();
        let view_name = self.current_view().map(|v| v.name.clone());
        let column_index = self.column_index;

        for id in to_remove {
            aglet.unassign_item_manual(item_id, id)?;
        }
        for id in to_add {
            aglet.assign_item_manual(
                item_id,
                id,
                Some("manual:tui.direct_edit.multi".to_string()),
            )?;
        }

        self.mode = Mode::Normal;
        self.clear_input();
        self.clear_category_direct_edit_session();
        self.refresh(aglet.store())?;
        if let Some(name) = view_name {
            self.set_view_selection_by_name(&name);
        }
        self.set_item_selection_by_id(item_id);
        self.column_index = column_index.min(self.current_slot_column_count());
        self.status = format!(
            "Saved column edits for '{}'",
            truncate_board_cell(&item_label, 40)
        );
        Ok(())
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
                InlineCreateConfirmKeyAction::DismissAndContinue => {
                    self.set_direct_edit_create_confirm_name(None);
                    self.status = "Create canceled. Continue editing category.".to_string();
                    self.update_suggestions();
                }
                InlineCreateConfirmKeyAction::None => {}
            }
        }

        match code {
            _ if is_ctrl_s(key) => {
                self.apply_category_direct_edit_draft(aglet)?;
                return Ok(false);
            }
            KeyCode::Char('S')
                if !matches!(
                    self.active_category_direct_edit_focus(),
                    Some(CategoryDirectEditFocus::Input)
                ) =>
            {
                self.apply_category_direct_edit_draft(aglet)?;
                return Ok(false);
            }
            KeyCode::BackTab => {
                self.cycle_category_direct_edit_focus(false);
                return Ok(false);
            }
            KeyCode::Tab => {
                self.cycle_category_direct_edit_focus(true);
                return Ok(false);
            }
            KeyCode::Right
                if matches!(
                    self.active_category_direct_edit_focus(),
                    Some(CategoryDirectEditFocus::Suggestions)
                ) =>
            {
                self.autocomplete_from_suggestion();
                return Ok(false);
            }
            KeyCode::Char('+')
                if !matches!(
                    self.active_category_direct_edit_focus(),
                    Some(CategoryDirectEditFocus::Input)
                ) =>
            {
                self.category_direct_edit_add_blank_row_guarded();
                return Ok(false);
            }
            KeyCode::Char('n') | KeyCode::Char('a')
                if matches!(
                    self.active_category_direct_edit_focus(),
                    Some(CategoryDirectEditFocus::Entries)
                ) =>
            {
                self.category_direct_edit_add_blank_row_guarded();
                return Ok(false);
            }
            KeyCode::Char('x')
                if matches!(
                    self.active_category_direct_edit_focus(),
                    Some(CategoryDirectEditFocus::Entries)
                ) =>
            {
                self.remove_active_category_direct_edit_row();
                return Ok(false);
            }
            KeyCode::Up | KeyCode::Down => {
                let delta = if matches!(code, KeyCode::Up) { -1 } else { 1 };
                match self
                    .active_category_direct_edit_focus()
                    .unwrap_or(CategoryDirectEditFocus::Input)
                {
                    CategoryDirectEditFocus::Entries => {
                        self.move_category_direct_edit_active_row(delta)
                    }
                    CategoryDirectEditFocus::Suggestions => self.move_suggest_cursor(delta),
                    CategoryDirectEditFocus::Input => {}
                }
                return Ok(false);
            }
            KeyCode::Char('j') | KeyCode::Char('k')
                if !matches!(
                    self.active_category_direct_edit_focus(),
                    Some(CategoryDirectEditFocus::Input)
                ) =>
            {
                let delta = if matches!(code, KeyCode::Char('k')) {
                    -1
                } else {
                    1
                };
                match self
                    .active_category_direct_edit_focus()
                    .unwrap_or(CategoryDirectEditFocus::Input)
                {
                    CategoryDirectEditFocus::Entries => {
                        self.move_category_direct_edit_active_row(delta)
                    }
                    CategoryDirectEditFocus::Suggestions => self.move_suggest_cursor(delta),
                    CategoryDirectEditFocus::Input => {}
                }
                return Ok(false);
            }
            KeyCode::Enter => {
                let active_text = self
                    .active_category_direct_edit_input_text()
                    .unwrap_or("")
                    .to_string();
                if active_text.trim().is_empty() {
                    let row_count = self
                        .category_direct_edit_state()
                        .map(|s| s.rows.len())
                        .unwrap_or(0);
                    self.remove_active_category_direct_edit_row();
                    self.status = if row_count <= 1 {
                        "Empty row kept (must keep one row). Press s/S to save cleared column"
                            .to_string()
                    } else {
                        "Removed empty row".to_string()
                    };
                } else if let Some(category_id) = self.exact_current_column_child_match_id() {
                    let _ = self.resolve_active_category_direct_edit_row(category_id)?;
                } else if !self.get_current_suggest_matches().is_empty() {
                    self.assign_selected_suggestion(aglet)?;
                } else {
                    self.open_direct_edit_create_confirm_for_active_row();
                }
                return Ok(false);
            }
            _ => {}
        }

        match code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.status = "Cancelled column edits".to_string();
                self.clear_input();
                self.clear_category_direct_edit_session();
            }
            _ => {
                if matches!(
                    self.active_category_direct_edit_focus(),
                    Some(CategoryDirectEditFocus::Input)
                ) {
                    let text_key = key;
                    if let Some(row) = self.active_category_direct_edit_row_mut() {
                        row.input.handle_key_event(text_key, false);
                        row.category_id = None;
                    }
                    self.sync_category_direct_edit_input_mirror();
                    self.update_suggestions();
                }
            }
        }
        Ok(false)
    }
}
