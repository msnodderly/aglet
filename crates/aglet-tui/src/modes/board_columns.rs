use super::board::{inline_create_confirm_key_action, InlineCreateConfirmKeyAction};
use crate::*;

impl App {
    pub(crate) fn category_column_picker_state(&self) -> Option<&CategoryColumnPickerState> {
        self.category_column_picker.as_ref()
    }

    fn category_column_picker_state_mut(&mut self) -> Option<&mut CategoryColumnPickerState> {
        self.category_column_picker.as_mut()
    }

    fn clear_category_column_picker_session(&mut self) {
        self.category_column_picker = None;
    }

    fn board_add_column_state(&self) -> Option<&BoardAddColumnState> {
        self.board_add_column.as_ref()
    }

    fn board_add_column_state_mut(&mut self) -> Option<&mut BoardAddColumnState> {
        self.board_add_column.as_mut()
    }

    fn clear_board_add_column_session(&mut self) {
        self.board_add_column = None;
        self.category_suggest = None;
    }

    pub(crate) fn board_add_column_input_text(&self) -> Option<&str> {
        self.board_add_column_state().map(|s| s.input.text())
    }

    pub(crate) fn board_add_column_create_confirm_name(&self) -> Option<&str> {
        self.board_add_column_state()?
            .create_confirm_name
            .as_deref()
    }

    fn board_add_column_create_confirm_open(&self) -> bool {
        self.board_add_column_create_confirm_name().is_some()
    }

    fn set_board_add_column_create_confirm_name(&mut self, name: Option<String>) {
        if let Some(state) = self.board_add_column_state_mut() {
            state.create_confirm_name = name;
        }
    }

    fn category_column_picker_filter_text(&self) -> Option<&str> {
        self.category_column_picker_state().map(|s| s.filter.text())
    }

    pub(crate) fn category_column_picker_matches(&self) -> Vec<CategoryId> {
        let child_ids = self.get_current_column_child_ids();
        let query = self.category_column_picker_filter_text().unwrap_or("");
        filter_category_ids_by_query(
            &child_ids,
            &self.categories,
            query,
            self.search_mode,
            true,
            true,
        )
    }

    fn clamp_category_column_picker_list_index(&mut self) {
        let len = self.category_column_picker_matches().len();
        if let Some(state) = self.category_column_picker_state_mut() {
            state.list_index = if len == 0 {
                0
            } else {
                state.list_index.min(len - 1)
            };
        }
    }

    fn current_board_add_column_anchor(
        &self,
        direction: AddColumnDirection,
    ) -> TuiResult<BoardAddColumnAnchor> {
        let slot = self
            .current_slot()
            .ok_or("No active board slot".to_string())?;
        let (section_index, is_generated_section) = match slot.context {
            SlotContext::Section { section_index } => (section_index, false),
            SlotContext::GeneratedSection { section_index, .. } => (section_index, true),
            SlotContext::Unmatched => {
                return Err("Cannot add columns from unmatched lane".into());
            }
        };
        let view = self
            .current_view()
            .ok_or("No active view available".to_string())?;
        let section = view
            .sections
            .get(section_index)
            .ok_or("Current section not found".to_string())?;
        if self.column_index > section.columns.len() {
            return Err("Current column is out of range".into());
        }
        let item_column_index = Self::section_item_column_index(section);
        let current_section_column_index = if self.column_index == item_column_index {
            item_column_index
        } else {
            Self::board_column_to_section_column_index(section, self.column_index)
                .ok_or("Current column is out of range".to_string())?
        };
        let insert_index = if self.column_index == item_column_index {
            item_column_index
        } else {
            match direction {
                AddColumnDirection::Left => current_section_column_index,
                AddColumnDirection::Right => current_section_column_index + 1,
            }
        };

        Ok(BoardAddColumnAnchor {
            slot_index: self.slot_index,
            section_index,
            current_board_column_index: self.column_index,
            current_section_column_index,
            item_column_index_before: item_column_index,
            insert_index,
            direction,
            is_generated_section,
        })
    }

    fn is_valid_board_column_heading_category(category: &Category) -> bool {
        is_valid_column_heading(category)
    }

    fn board_add_column_scope_ids(&self) -> Vec<CategoryId> {
        let existing_in_section: HashSet<CategoryId> = self
            .board_add_column_state()
            .and_then(|state| {
                self.current_view()
                    .and_then(|v| v.sections.get(state.anchor.section_index))
                    .map(|section| section.columns.iter().map(|c| c.heading).collect())
            })
            .unwrap_or_default();
        self.categories
            .iter()
            .filter(|c| Self::is_valid_board_column_heading_category(c))
            .filter(|c| !existing_in_section.contains(&c.id))
            .map(|c| c.id)
            .collect()
    }

    fn current_board_add_column_section_has_heading(&self, category_id: CategoryId) -> bool {
        self.board_add_column_state()
            .and_then(|state| {
                self.current_view()
                    .and_then(|v| v.sections.get(state.anchor.section_index))
            })
            .map(|section| section.columns.iter().any(|c| c.heading == category_id))
            .unwrap_or(false)
    }

    pub(crate) fn get_board_add_column_suggest_matches(&self) -> Vec<CategoryId> {
        let scope_ids = self.board_add_column_scope_ids();
        let query = self.board_add_column_input_text().unwrap_or("");
        filter_category_ids_by_query(
            &scope_ids,
            &self.categories,
            query,
            self.search_mode,
            true,
            false,
        )
    }

    fn exact_board_add_column_match_id(&self) -> Option<CategoryId> {
        let scope_ids = self.board_add_column_scope_ids();
        exact_category_name_match_in_scope(
            &scope_ids,
            &self.categories,
            self.board_add_column_input_text()?,
        )
    }

    fn update_board_add_column_suggestions(&mut self) {
        if self.board_add_column_create_confirm_open() {
            return;
        }
        let matches = self.get_board_add_column_suggest_matches();
        if matches.is_empty() {
            let typed = self
                .board_add_column_state()
                .map(|s| s.input.trimmed().to_string())
                .unwrap_or_default();
            if let Some(state) = self.board_add_column_state_mut() {
                state.suggest_index = 0;
            }
            self.category_suggest = None;
            self.status = if typed.is_empty() {
                "Add column: type to filter categories with children (or When)".to_string()
            } else {
                "No valid column heading match. Enter explains why (leaf headings are invalid)."
                    .to_string()
            };
        } else {
            if let Some(state) = self.board_add_column_state_mut() {
                state.suggest_index = state.suggest_index.min(matches.len() - 1);
            }
            self.category_suggest = Some(CategorySuggestState { suggest_index: 0 });
            self.status =
                "Add column: type to filter, ↑↓ select, Tab autocomplete, Enter insert".to_string();
        }
    }

    fn move_board_add_column_suggest_cursor(&mut self, delta: i32) {
        if self.board_add_column_create_confirm_open() {
            return;
        }
        let matches = self.get_board_add_column_suggest_matches();
        let len = matches.len();
        if len == 0 {
            return;
        }
        if let Some(state) = self.board_add_column_state_mut() {
            let current = state.suggest_index.min(len - 1);
            state.suggest_index = (current as i64 + delta as i64).rem_euclid(len as i64) as usize;
        }
    }

    fn autocomplete_board_add_column_from_suggestion(&mut self) {
        if self.board_add_column_create_confirm_open() {
            return;
        }
        let matches = self.get_board_add_column_suggest_matches();
        let Some(state) = self.board_add_column_state() else {
            return;
        };
        let Some(&id) = matches.get(state.suggest_index.min(matches.len().saturating_sub(1)))
        else {
            return;
        };
        let Some(name) = self
            .categories
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
        else {
            return;
        };
        if let Some(state) = self.board_add_column_state_mut() {
            state.input.set(name);
        }
        self.update_board_add_column_suggestions();
    }

    pub(crate) fn open_board_add_column_picker(
        &mut self,
        direction: AddColumnDirection,
    ) -> TuiResult<()> {
        let anchor = self.current_board_add_column_anchor(direction)?;
        self.mode = Mode::BoardAddColumnPicker;
        self.board_add_column = Some(BoardAddColumnState {
            anchor,
            input: text_buffer::TextBuffer::empty(),
            suggest_index: 0,
            create_confirm_name: None,
        });
        self.category_suggest = None;
        self.status = match direction {
            AddColumnDirection::Left => "Add column (left): type a category name".to_string(),
            AddColumnDirection::Right => "Add column (right): type a category name".to_string(),
        };
        self.update_board_add_column_suggestions();
        Ok(())
    }

    fn open_board_add_column_create_confirm(&mut self) {
        let typed = self
            .board_add_column_input_text()
            .unwrap_or("")
            .trim()
            .to_string();
        if typed.is_empty() {
            self.status = "Type a category name first".to_string();
            return;
        }
        if is_reserved_category_name(&typed) {
            if typed.eq_ignore_ascii_case("When") {
                self.status = "Press Enter to insert the existing 'When' column".to_string();
            } else {
                self.status = format!(
                    "Cannot create reserved category '{}'. Use a different name.",
                    typed
                );
            }
            return;
        }
        if let Some(existing_cat) = self
            .categories
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(&typed))
        {
            if self.current_board_add_column_section_has_heading(existing_cat.id) {
                self.status = format!(
                    "Column '{}' already exists in this section.",
                    existing_cat.name
                );
                return;
            }
            if !is_valid_column_heading(existing_cat) {
                let parent_label = existing_cat
                    .parent
                    .and_then(|pid| self.categories.iter().find(|c| c.id == pid))
                    .map(|c| c.name.as_str());
                self.status = if let Some(parent_name) = parent_label {
                    format!(
                        "Category '{}' exists under '{}' and is not a valid column heading.",
                        existing_cat.name, parent_name
                    )
                } else {
                    format!(
                        "Category '{}' is not a valid column heading: needs subcategories or numeric type.",
                        existing_cat.name
                    )
                };
            } else {
                let parent_label = existing_cat
                    .parent
                    .and_then(|pid| self.categories.iter().find(|c| c.id == pid))
                    .map(|c| c.name.as_str())
                    .unwrap_or("(top level)");
                self.status = format!(
                    "Category '{}' already exists under '{}'; use Enter to insert it.",
                    existing_cat.name, parent_label
                );
            }
            return;
        }
        self.status = format!(
            "Cannot create '{}' here: column headings must already have subcategories. Create the category and at least one child first.",
            typed
        );
    }

    fn insert_board_column_for_category(
        &mut self,
        aglet: &Aglet<'_>,
        category_id: CategoryId,
    ) -> TuiResult<()> {
        let Some(add_state) = self.board_add_column_state().cloned() else {
            return Ok(());
        };
        let Some(mut view) = self.current_view().cloned() else {
            return Err("No active view".into());
        };
        let Some(section) = view.sections.get_mut(add_state.anchor.section_index) else {
            return Err("Current section not found".into());
        };

        if section.columns.iter().any(|col| col.heading == category_id) {
            let existing_idx = section
                .columns
                .iter()
                .position(|col| col.heading == category_id)
                .unwrap_or(0);
            self.status = "Column already exists in this section".to_string();
            self.column_index = Self::section_column_to_board_column_index(section, existing_idx);
            return Ok(());
        }

        let Some(heading_category) = self.categories.iter().find(|c| c.id == category_id) else {
            self.status = "Selected category no longer exists".to_string();
            return Ok(());
        };
        if !Self::is_valid_board_column_heading_category(heading_category) {
            self.status = format!(
                "Invalid column heading '{}': needs subcategories, numeric type, or be When",
                heading_category.name
            );
            return Ok(());
        }

        let kind = column_kind_for_heading(heading_category);

        let insert_index = add_state.anchor.insert_index.min(section.columns.len());
        let item_column_index_before = add_state
            .anchor
            .item_column_index_before
            .min(section.columns.len());
        section.columns.insert(
            insert_index,
            Column {
                kind,
                heading: category_id,
                width: 12,
                summary_fn: None,
            },
        );
        let inserted_board_index_before = match add_state.anchor.direction {
            AddColumnDirection::Left => add_state.anchor.current_board_column_index,
            AddColumnDirection::Right => add_state.anchor.current_board_column_index + 1,
        };
        let should_shift_item_right = inserted_board_index_before <= item_column_index_before;
        let mut new_item_column_index = item_column_index_before;
        if should_shift_item_right {
            new_item_column_index += 1;
        }
        section.item_column_index = new_item_column_index.min(section.columns.len());
        let inserted_board_column_index =
            Self::section_column_to_board_column_index(section, insert_index);

        let view_name = view.name.clone();
        let selected_item_id = self.selected_item_id();
        aglet.store().update_view(&view)?;
        self.clear_board_add_column_session();
        self.mode = Mode::Normal;
        self.refresh(aglet.store())?;
        self.set_view_selection_by_name(&view_name);
        if let Some(item_id) = selected_item_id {
            self.set_item_selection_by_id(item_id);
        }
        self.slot_index = add_state
            .anchor
            .slot_index
            .min(self.slots.len().saturating_sub(1));
        self.column_index = inserted_board_column_index.min(self.current_slot_column_count());
        let category_name = self
            .categories
            .iter()
            .find(|c| c.id == category_id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "(unknown)".to_string());
        self.status = format!(
            "Inserted column '{}' {}",
            category_name,
            match add_state.anchor.direction {
                AddColumnDirection::Left => "to the left",
                AddColumnDirection::Right => "to the right",
            }
        );
        Ok(())
    }

    fn move_current_board_column_to_index(
        &mut self,
        target_board_index: usize,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let Some(slot) = self.current_slot() else {
            self.status = "No active board slot".to_string();
            return Ok(());
        };
        let section_index = match slot.context {
            SlotContext::Section { section_index }
            | SlotContext::GeneratedSection { section_index, .. } => section_index,
            SlotContext::Unmatched => {
                self.status = "Cannot reorder columns in unmatched lane".to_string();
                return Ok(());
            }
        };
        let Some(mut view) = self.current_view().cloned() else {
            return Err("No active view".into());
        };
        let Some(section) = view.sections.get_mut(section_index) else {
            return Err("Current section not found".into());
        };
        if self.column_index > section.columns.len() {
            self.status = "Current column is out of range".to_string();
            return Ok(());
        }

        let max_board_index = section.columns.len();
        let current_board_index = self.column_index.min(max_board_index);
        let target_board_index = target_board_index.min(max_board_index);
        if current_board_index == target_board_index {
            self.status = "Column is already in that position".to_string();
            return Ok(());
        }

        let item_board_index = Self::section_item_column_index(section);
        let item_label = view
            .item_column_label
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Item".to_string());
        let moved_label = if current_board_index == item_board_index {
            item_label
        } else {
            let section_col_index =
                Self::board_column_to_section_column_index(section, current_board_index)
                    .ok_or("Current column is out of range".to_string())?;
            let heading_id = section
                .columns
                .get(section_col_index)
                .map(|c| c.heading)
                .ok_or("Current column is out of range".to_string())?;
            self.categories
                .iter()
                .find(|c| c.id == heading_id)
                .map(|c| c.name.clone())
                .unwrap_or_else(|| "(deleted)".to_string())
        };

        let mut board_tokens: Vec<Option<Column>> = (0..=section.columns.len())
            .map(|board_index| {
                if board_index == item_board_index {
                    None
                } else {
                    let section_col_index =
                        Self::board_column_to_section_column_index(section, board_index)
                            .expect("valid board index");
                    Some(section.columns[section_col_index].clone())
                }
            })
            .collect();
        let moved = board_tokens.remove(current_board_index);
        board_tokens.insert(target_board_index, moved);

        section.columns.clear();
        let mut new_item_column_index = 0usize;
        for (idx, token) in board_tokens.into_iter().enumerate() {
            match token {
                None => new_item_column_index = idx,
                Some(col) => section.columns.push(col),
            }
        }
        section.item_column_index = new_item_column_index.min(section.columns.len());

        let view_name = view.name.clone();
        let selected_slot_index = self.slot_index;
        let selected_item_id = self.selected_item_id();
        aglet.store().update_view(&view)?;
        self.refresh(aglet.store())?;
        self.set_view_selection_by_name(&view_name);
        self.slot_index = selected_slot_index.min(self.slots.len().saturating_sub(1));
        if let Some(item_id) = selected_item_id {
            let restored_in_slot = self
                .slots
                .get(self.slot_index)
                .and_then(|slot| slot.items.iter().position(|item| item.id == item_id));
            if let Some(item_index) = restored_in_slot {
                self.item_index = item_index;
            } else {
                self.set_item_selection_by_id(item_id);
            }
        }
        self.column_index = target_board_index.min(self.current_slot_column_count());
        self.status = format!(
            "Moved column '{}' {}",
            moved_label,
            if target_board_index < current_board_index {
                "left"
            } else {
                "right"
            }
        );
        Ok(())
    }

    pub(crate) fn move_current_board_column_relative(
        &mut self,
        delta: i32,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let Some(slot) = self.current_slot() else {
            self.status = "No active board slot".to_string();
            return Ok(());
        };
        let max_board_index = match slot.context {
            SlotContext::Section { section_index }
            | SlotContext::GeneratedSection { section_index, .. } => self
                .current_view()
                .and_then(|v| v.sections.get(section_index))
                .map(|s| s.columns.len())
                .unwrap_or(0),
            SlotContext::Unmatched => {
                self.status = "Cannot reorder columns in unmatched lane".to_string();
                return Ok(());
            }
        };
        let target =
            next_index_clamped(self.column_index, max_board_index.saturating_add(1), delta);
        self.move_current_board_column_to_index(target, aglet)
    }

    pub(crate) fn open_remove_current_board_column_confirm(&mut self) {
        let Some(slot) = self.current_slot() else {
            self.status = "No active board slot".to_string();
            return;
        };
        let section_index = match slot.context {
            SlotContext::Section { section_index }
            | SlotContext::GeneratedSection { section_index, .. } => section_index,
            SlotContext::Unmatched => {
                self.status = "Cannot remove columns from unmatched lane".to_string();
                return;
            }
        };
        let Some(view) = self.current_view() else {
            self.status = "No active view".to_string();
            return;
        };
        let Some(section) = view.sections.get(section_index) else {
            self.status = "Current section not found".to_string();
            return;
        };
        let item_board_index = Self::section_item_column_index(section);
        if self.column_index == item_board_index {
            self.status = "Cannot delete Item column (move it with H/L)".to_string();
            return;
        }
        let Some(section_column_index) =
            Self::board_column_to_section_column_index(section, self.column_index)
        else {
            self.status = "Current column is out of range".to_string();
            return;
        };
        let Some(column) = section.columns.get(section_column_index) else {
            self.status = "Current column is out of range".to_string();
            return;
        };
        let label = self
            .categories
            .iter()
            .find(|c| c.id == column.heading)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "(deleted)".to_string());
        self.status = format!("WARNING: Delete column '{label}' from this section? [Y/n]");
        self.mode = Mode::BoardColumnDeleteConfirm { label };
    }

    fn remove_current_board_column(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(slot) = self.current_slot() else {
            self.status = "No active board slot".to_string();
            return Ok(());
        };
        let section_index = match slot.context {
            SlotContext::Section { section_index }
            | SlotContext::GeneratedSection { section_index, .. } => section_index,
            SlotContext::Unmatched => {
                self.status = "Cannot remove columns from unmatched lane".to_string();
                return Ok(());
            }
        };
        let Some(mut view) = self.current_view().cloned() else {
            return Err("No active view".into());
        };
        let Some(section) = view.sections.get_mut(section_index) else {
            return Err("Current section not found".into());
        };
        let item_board_index = Self::section_item_column_index(section);
        if self.column_index == item_board_index {
            self.status = "Cannot delete Item column (move it with H/L)".to_string();
            return Ok(());
        }
        let Some(section_column_index) =
            Self::board_column_to_section_column_index(section, self.column_index)
        else {
            self.status = "Current column is out of range".to_string();
            return Ok(());
        };

        let removed_column = section.columns.remove(section_column_index);
        if section_column_index < item_board_index {
            section.item_column_index = item_board_index.saturating_sub(1);
        } else {
            section.item_column_index = item_board_index.min(section.columns.len());
        }
        let removed_label = self
            .categories
            .iter()
            .find(|c| c.id == removed_column.heading)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "(deleted)".to_string());

        let view_name = view.name.clone();
        let selected_item_id = self.selected_item_id();
        let old_column_index = self.column_index;
        aglet.store().update_view(&view)?;
        self.refresh(aglet.store())?;
        self.set_view_selection_by_name(&view_name);
        if let Some(item_id) = selected_item_id {
            self.set_item_selection_by_id(item_id);
        }
        self.column_index = old_column_index.min(self.current_slot_column_count());
        self.status = format!("Removed column '{}'", removed_label);
        Ok(())
    }

    pub(crate) fn handle_board_column_delete_confirm_key(
        &mut self,
        label: String,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        match key.code {
            KeyCode::Char('y') => {
                self.mode = Mode::Normal;
                self.remove_current_board_column(aglet)?;
            }
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.status = format!("Delete column '{label}' canceled");
            }
            _ => {}
        }
        Ok(false)
    }

    fn confirm_inline_create_board_add_column(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(name) = self
            .board_add_column_create_confirm_name()
            .map(str::to_string)
        else {
            return Ok(());
        };
        let mut category = Category::new(name.clone());
        category.enable_implicit_string = true;
        let cat_id = category.id;
        aglet.create_category(&category)?;
        self.refresh_category_cache(aglet.store())?;
        self.set_board_add_column_create_confirm_name(None);
        self.insert_board_column_for_category(aglet, cat_id)?;
        if self.mode == Mode::Normal {
            self.status = format!("Created category '{}' and inserted column", name);
        }
        Ok(())
    }

    pub(crate) fn open_category_column_editor(&mut self) {
        let Some(meta) = self.current_category_direct_edit_column_meta() else {
            return;
        };
        if meta.column_kind == ColumnKind::When {
            self.open_when_column_editor(&meta);
            return;
        }

        // Numeric column → open numeric value editor instead of category picker.
        let is_numeric = self
            .categories
            .iter()
            .find(|c| c.id == meta.parent_id)
            .map(|c| c.value_kind == CategoryValueKind::Numeric)
            .unwrap_or(false);
        if is_numeric {
            self.open_numeric_column_editor(&meta);
            return;
        }

        let is_exclusive = self
            .categories
            .iter()
            .find(|c| c.id == meta.parent_id)
            .map(|c| c.is_exclusive)
            .unwrap_or(false);
        let selected_ids: HashSet<CategoryId> = self
            .current_column_assigned_child_ids()
            .into_iter()
            .collect();
        self.mode = Mode::CategoryColumnPicker;
        self.category_column_picker = Some(CategoryColumnPickerState {
            anchor: meta.anchor,
            parent_id: meta.parent_id,
            parent_name: meta.parent_name.clone(),
            item_id: meta.item_id,
            item_label: meta.item_label,
            item_preview_scroll: 0,
            is_exclusive,
            filter: text_buffer::TextBuffer::empty(),
            focus: CategoryColumnPickerFocus::FilterInput,
            list_index: 0,
            selected_ids,
            create_confirm_name: None,
        });
        self.category_suggest = None;
        self.clear_input();
        self.clamp_category_column_picker_list_index();
        self.status = format!(
            "Set {}: search or create in the text field, Tab browses the list, Enter uses an exact match or creates a new child, Esc cancels",
            meta.parent_name
        );
    }

    fn open_when_column_editor(&mut self, meta: &CategoryDirectEditColumnMeta) {
        let current_value = self
            .selected_item()
            .and_then(|item| item.when_date)
            .map(aglet_core::dates::format_human_datetime)
            .unwrap_or_default();

        self.when_edit_target = Some(WhenEditTarget {
            item_id: meta.item_id,
        });
        self.input_panel = Some(input_panel::InputPanel::new_when_date_input(
            &current_value,
            &meta.item_label,
        ));
        self.name_input_context = Some(NameInputContext::WhenDateEdit);
        self.mode = Mode::InputPanel;
        self.status = String::new();
    }

    fn open_numeric_column_editor(&mut self, meta: &CategoryDirectEditColumnMeta) {
        // Pre-fill with the current numeric value if one exists.
        let current_value = self
            .selected_item()
            .and_then(|item| {
                item.assignments
                    .get(&meta.parent_id)
                    .and_then(|a| a.numeric_value)
            })
            .map(|v| v.to_string())
            .unwrap_or_default();

        self.numeric_edit_target = Some(NumericEditTarget {
            item_id: meta.item_id,
            category_id: meta.parent_id,
        });
        self.input_panel = Some(input_panel::InputPanel::new_numeric_value_input(
            &current_value,
            &format!(
                "Category: {}    Item: {}",
                meta.parent_name,
                truncate_board_cell(&meta.item_label, 32)
            ),
        ));
        self.name_input_context = Some(NameInputContext::NumericValueEdit);
        self.mode = Mode::InputPanel;
        self.status = format!(
            "Set {} value: type a number, Enter saves, Esc cancels",
            meta.parent_name
        );
    }

    fn move_category_column_picker_list(&mut self, delta: i32) {
        let matches = self.category_column_picker_matches();
        let len = matches.len();
        if len == 0 {
            return;
        }
        if let Some(state) = self.category_column_picker_state_mut() {
            let cur = state.list_index.min(len - 1);
            state.list_index = (cur as i64 + delta as i64).rem_euclid(len as i64) as usize;
            state.focus = CategoryColumnPickerFocus::List;
        }
    }

    fn scroll_category_column_picker_item_preview(&mut self, delta: i32) {
        let Some(state) = self.category_column_picker_state_mut() else {
            return;
        };
        match delta.cmp(&0) {
            std::cmp::Ordering::Greater => {
                state.item_preview_scroll = state
                    .item_preview_scroll
                    .saturating_add(delta.unsigned_abs() as u16);
            }
            std::cmp::Ordering::Less => {
                state.item_preview_scroll = state
                    .item_preview_scroll
                    .saturating_sub(delta.unsigned_abs() as u16);
            }
            std::cmp::Ordering::Equal => {}
        }
    }

    fn toggle_category_column_picker_selected(&mut self) {
        let matches = self.category_column_picker_matches();
        let Some(state_ro) = self.category_column_picker_state() else {
            return;
        };
        let Some(&id) = matches.get(state_ro.list_index.min(matches.len().saturating_sub(1)))
        else {
            self.status = "No category to toggle".to_string();
            return;
        };
        let is_exclusive = state_ro.is_exclusive;
        let _ = state_ro;
        if let Some(state) = self.category_column_picker_state_mut() {
            if is_exclusive {
                state.selected_ids.clear();
                state.selected_ids.insert(id);
            } else if !state.selected_ids.insert(id) {
                state.selected_ids.remove(&id);
            }
            state.focus = CategoryColumnPickerFocus::List;
        }
        let label = self
            .categories
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.as_str())
            .unwrap_or("(missing)");
        self.status = if is_exclusive {
            format!("Selected '{label}'. Enter saves, Esc cancels")
        } else {
            format!("Toggled '{label}'. Enter saves, Esc cancels")
        };
    }

    fn resolve_category_column_picker_typed_category(
        &mut self,
        aglet: &Aglet<'_>,
    ) -> TuiResult<Option<CategoryId>> {
        let typed = self
            .category_column_picker_filter_text()
            .unwrap_or("")
            .trim()
            .to_string();
        if typed.is_empty() {
            return Ok(None);
        }
        if is_reserved_category_name(&typed) {
            self.status = format!(
                "Cannot create reserved category '{}'. Use a different name.",
                typed
            );
            return Ok(None);
        }
        let Some(parent_id) = self.category_column_picker_state().map(|s| s.parent_id) else {
            return Ok(None);
        };
        if let Some(existing_id) = self
            .categories
            .iter()
            .find(|c| c.parent == Some(parent_id) && c.name.eq_ignore_ascii_case(&typed))
            .map(|c| c.id)
        {
            return Ok(Some(existing_id));
        }

        let mut category = Category::new(typed);
        category.parent = Some(parent_id);
        category.enable_implicit_string = true;
        aglet.create_category(&category)?;
        self.refresh_category_cache(aglet.store())?;
        Ok(Some(category.id))
    }

    fn apply_category_column_picker_selection(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(state) = self.category_column_picker_state().cloned() else {
            return Ok(());
        };
        if state.is_exclusive && state.selected_ids.len() > 1 {
            self.status = "Cannot save: parent category is exclusive".to_string();
            return Ok(());
        }
        let desired_set: HashSet<CategoryId> = state.selected_ids.clone();
        let current_ids = self.current_column_assigned_child_ids();
        let current_set: HashSet<CategoryId> = current_ids.iter().copied().collect();
        let to_remove: Vec<CategoryId> = current_ids
            .iter()
            .copied()
            .filter(|id| !desired_set.contains(id))
            .collect();
        let to_add: Vec<CategoryId> = desired_set
            .iter()
            .copied()
            .filter(|id| !current_set.contains(id))
            .collect();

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
                Some("manual:tui.column_picker.multi".to_string()),
            )?;
        }

        self.mode = Mode::Normal;
        self.clear_category_column_picker_session();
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

    pub(crate) fn handle_category_column_picker_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        match code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.clear_category_column_picker_session();
                self.status = "Cancelled column edits".to_string();
                return Ok(false);
            }
            KeyCode::Enter => {
                if matches!(
                    self.category_column_picker_state().map(|s| &s.focus),
                    Some(CategoryColumnPickerFocus::List)
                ) {
                    self.apply_category_column_picker_selection(aglet)?;
                    return Ok(false);
                }
                let typed = self
                    .category_column_picker_filter_text()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if typed.is_empty() {
                    self.apply_category_column_picker_selection(aglet)?;
                    return Ok(false);
                }

                if let Some(category_id) =
                    self.resolve_category_column_picker_typed_category(aglet)?
                {
                    if let Some(state) = self.category_column_picker_state_mut() {
                        if state.is_exclusive {
                            state.selected_ids.clear();
                        }
                        state.selected_ids.insert(category_id);
                        state.focus = CategoryColumnPickerFocus::FilterInput;
                        state.filter.clear();
                        state.create_confirm_name = None;
                    }
                    self.clamp_category_column_picker_list_index();
                    self.apply_category_column_picker_selection(aglet)?;
                }
                return Ok(false);
            }
            KeyCode::Tab | KeyCode::BackTab => {
                if let Some(state) = self.category_column_picker_state_mut() {
                    state.focus = match state.focus {
                        CategoryColumnPickerFocus::FilterInput => CategoryColumnPickerFocus::List,
                        CategoryColumnPickerFocus::List => CategoryColumnPickerFocus::FilterInput,
                    };
                }
                return Ok(false);
            }
            KeyCode::Up => {
                self.move_category_column_picker_list(-1);
                return Ok(false);
            }
            KeyCode::Down => {
                self.move_category_column_picker_list(1);
                return Ok(false);
            }
            KeyCode::PageUp => {
                self.scroll_category_column_picker_item_preview(-1);
                return Ok(false);
            }
            KeyCode::PageDown => {
                self.scroll_category_column_picker_item_preview(1);
                return Ok(false);
            }
            KeyCode::Char('k')
                if !matches!(
                    self.category_column_picker_state().map(|s| &s.focus),
                    Some(CategoryColumnPickerFocus::FilterInput)
                ) =>
            {
                self.move_category_column_picker_list(-1);
                return Ok(false);
            }
            KeyCode::Char('j')
                if !matches!(
                    self.category_column_picker_state().map(|s| &s.focus),
                    Some(CategoryColumnPickerFocus::FilterInput)
                ) =>
            {
                self.move_category_column_picker_list(1);
                return Ok(false);
            }
            KeyCode::Char(' ')
                if !matches!(
                    self.category_column_picker_state().map(|s| &s.focus),
                    Some(CategoryColumnPickerFocus::FilterInput)
                ) =>
            {
                self.toggle_category_column_picker_selected();
                return Ok(false);
            }
            _ => {}
        }

        let mut edited = false;
        let text_key = key;
        if let Some(state) = self.category_column_picker_state_mut() {
            if matches!(state.focus, CategoryColumnPickerFocus::FilterInput) {
                edited = state.filter.handle_key_event(text_key, false);
                if edited {
                    state.create_confirm_name = None;
                }
            }
        }
        if edited {
            self.clamp_category_column_picker_list_index();
            let typed = self
                .category_column_picker_filter_text()
                .unwrap_or("")
                .trim()
                .to_string();
            let no_matches = self.category_column_picker_matches().is_empty();
            self.status = if typed.is_empty() {
                "Search existing categories or type a new one. Enter uses an exact match or creates it."
                    .to_string()
            } else if no_matches {
                format!(
                    "Press Enter to create '{}' in this column and save it.",
                    typed
                )
            } else {
                "Press Enter to use the exact name, or Tab to browse the filtered list.".to_string()
            };
        }
        Ok(false)
    }

    pub(crate) fn handle_board_add_column_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        if self.board_add_column_create_confirm_open() {
            match inline_create_confirm_key_action(code) {
                InlineCreateConfirmKeyAction::Confirm => {
                    self.confirm_inline_create_board_add_column(aglet)?;
                    return Ok(false);
                }
                InlineCreateConfirmKeyAction::Cancel => {
                    self.set_board_add_column_create_confirm_name(None);
                    self.update_board_add_column_suggestions();
                    self.status = "Create canceled. Continue picking column.".to_string();
                    return Ok(false);
                }
                InlineCreateConfirmKeyAction::DismissAndContinue => {
                    self.set_board_add_column_create_confirm_name(None);
                    self.update_board_add_column_suggestions();
                    self.status = "Create canceled. Continue picking column.".to_string();
                }
                InlineCreateConfirmKeyAction::None => {}
            }
        }

        match code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.clear_board_add_column_session();
                self.status = "Add column canceled".to_string();
                return Ok(false);
            }
            KeyCode::Down => {
                self.move_board_add_column_suggest_cursor(1);
                return Ok(false);
            }
            KeyCode::Up => {
                self.move_board_add_column_suggest_cursor(-1);
                return Ok(false);
            }
            KeyCode::Tab => {
                self.autocomplete_board_add_column_from_suggestion();
                return Ok(false);
            }
            KeyCode::Enter => {
                if let Some(category_id) = self.exact_board_add_column_match_id() {
                    self.insert_board_column_for_category(aglet, category_id)?;
                } else {
                    let matches = self.get_board_add_column_suggest_matches();
                    if let Some(state) = self.board_add_column_state() {
                        if let Some(&category_id) =
                            matches.get(state.suggest_index.min(matches.len().saturating_sub(1)))
                        {
                            self.insert_board_column_for_category(aglet, category_id)?;
                        } else {
                            self.open_board_add_column_create_confirm();
                        }
                    }
                }
                return Ok(false);
            }
            _ => {}
        }

        let text_key = key;
        if let Some(state) = self.board_add_column_state_mut() {
            if state.input.handle_key_event(text_key, false) {
                state.create_confirm_name = None;
                self.update_board_add_column_suggestions();
            }
        }
        Ok(false)
    }
}
