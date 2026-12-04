use crate::*;

/// Name of the category `id`, if it exists.
pub(super) fn category_name(categories: &[Category], id: CategoryId) -> Option<&str> {
    categories
        .iter()
        .find(|c| c.id == id)
        .map(|c| c.name.as_str())
}

/// The id at `index` in a picker list, clamped to the last row.
pub(super) fn highlighted(ids: &[CategoryId], index: usize) -> Option<CategoryId> {
    ids.get(index.min(ids.len().saturating_sub(1))).copied()
}

/// Moves a picker selection by `delta` with wraparound; no-op on an empty list.
pub(super) fn wrap_selection(index: &mut usize, len: usize, delta: i32) {
    if len > 0 {
        *index = next_index((*index).min(len - 1), len, delta);
    }
}

/// Unassigns the `current` column children missing from `desired`, then
/// assigns the `desired` ones not yet assigned, in order.
pub(super) fn write_child_diff(
    aglet: &Aglet<'_>,
    item_id: ItemId,
    current: &[CategoryId],
    desired: &[CategoryId],
    origin: &str,
) -> TuiResult<()> {
    for id in current.iter().filter(|id| !desired.contains(id)) {
        aglet.unassign_item_manual(item_id, *id)?;
    }
    for id in desired.iter().filter(|id| !current.contains(id)) {
        aglet.assign_item_manual(item_id, *id, Some(origin.to_string()))?;
    }
    Ok(())
}

impl App {
    pub(crate) fn board_add_column_input_text(&self) -> Option<&str> {
        self.board_add_column.as_ref().map(|s| s.input.text())
    }

    pub(crate) fn category_column_picker_matches(&self) -> Vec<CategoryId> {
        let child_ids = self.get_current_column_child_ids();
        let query = self
            .category_column_picker
            .as_ref()
            .map_or("", |s| s.filter.text());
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
        if let Some(state) = self.category_column_picker.as_mut() {
            state.list_index = state.list_index.min(len.saturating_sub(1));
        }
    }

    /// Refreshes from the store, then reselects `view_name` and `item_id`.
    pub(super) fn refresh_and_reselect(
        &mut self,
        store: &Store,
        view_name: Option<&str>,
        item_id: Option<ItemId>,
    ) -> TuiResult<()> {
        self.refresh(store)?;
        if let Some(name) = view_name {
            self.set_view_selection_by_name(name);
        }
        if let Some(item_id) = item_id {
            self.set_item_selection_by_id(item_id);
        }
        Ok(())
    }

    /// Ends a saved column edit: refreshes, restores the view, item, and
    /// column, and reports the save.
    pub(super) fn finish_column_edit(
        &mut self,
        aglet: &Aglet<'_>,
        item_id: ItemId,
        item_label: &str,
    ) -> TuiResult<()> {
        let view_name = self.current_view().map(|v| v.name.clone());
        let column_index = self.column_index;
        self.refresh_and_reselect(aglet.store(), view_name.as_deref(), Some(item_id))?;
        self.column_index = column_index.min(self.current_slot_column_count());
        self.status = format!(
            "Saved column edits for '{}'",
            truncate_board_cell(item_label, 40)
        );
        Ok(())
    }

    /// Section index of the current slot. Without a slot, or in the unmatched
    /// lane, sets the matching status and returns `None`.
    fn current_board_section_index(&mut self, unmatched_status: &str) -> Option<usize> {
        let found = match self.current_slot().map(|slot| &slot.context) {
            None => Err("No active board slot"),
            Some(
                SlotContext::Section { section_index }
                | SlotContext::GeneratedSection { section_index, .. },
            ) => Ok(*section_index),
            Some(SlotContext::Unmatched) => Err(unmatched_status),
        };
        match found {
            Ok(section_index) => Some(section_index),
            Err(status) => {
                self.status = status.to_string();
                None
            }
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
        let (current_section_column_index, insert_index) = if self.column_index == item_column_index
        {
            (item_column_index, item_column_index)
        } else {
            let index = Self::board_column_to_section_column_index(section, self.column_index)
                .ok_or("Current column is out of range".to_string())?;
            let right = usize::from(direction == AddColumnDirection::Right);
            (index, index + right)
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

    /// Column headings already in the add-column picker's section.
    fn board_add_column_section_headings(&self) -> HashSet<CategoryId> {
        self.board_add_column
            .as_ref()
            .and_then(|state| {
                self.current_view()
                    .and_then(|v| v.sections.get(state.anchor.section_index))
            })
            .map(|section| section.columns.iter().map(|c| c.heading).collect())
            .unwrap_or_default()
    }

    /// Valid column headings not yet in the add-column picker's section.
    fn board_add_column_scope_ids(&self) -> Vec<CategoryId> {
        let existing = self.board_add_column_section_headings();
        self.categories
            .iter()
            .filter(|c| is_valid_column_heading(c) && !existing.contains(&c.id))
            .map(|c| c.id)
            .collect()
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

    fn update_board_add_column_suggestions(&mut self) {
        let len = self.get_board_add_column_suggest_matches().len();
        let typed_empty = self
            .board_add_column
            .as_ref()
            .is_none_or(|s| s.input.trimmed().is_empty());
        if let Some(state) = self.board_add_column.as_mut() {
            state.suggest_index = state.suggest_index.min(len.saturating_sub(1));
        }
        self.category_suggest = (len > 0).then_some(CategorySuggestState { suggest_index: 0 });
        self.status = if len > 0 {
            "Add column: type to filter, ↑↓ select, Tab autocomplete, Enter insert"
        } else if typed_empty {
            "Add column: type to filter categories with children (or When)"
        } else {
            "No valid column heading match. Enter explains why (leaf headings are invalid)."
        }
        .to_string();
    }

    fn autocomplete_board_add_column_from_suggestion(&mut self) {
        let matches = self.get_board_add_column_suggest_matches();
        let name = self
            .board_add_column
            .as_ref()
            .and_then(|s| highlighted(&matches, s.suggest_index))
            .and_then(|id| category_name(&self.categories, id))
            .map(str::to_string);
        if let (Some(name), Some(state)) = (name, self.board_add_column.as_mut()) {
            state.input.set(name);
            self.update_board_add_column_suggestions();
        }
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
        self.update_board_add_column_suggestions();
        Ok(())
    }

    /// Enter with no matching heading: explains why the typed name cannot
    /// become a column. Headings must already have children.
    fn explain_board_add_column_no_match(&mut self) {
        let typed = self
            .board_add_column_input_text()
            .unwrap_or("")
            .trim()
            .to_string();
        let existing = self
            .categories
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(&typed));
        self.status = if typed.is_empty() {
            "Type a category name first".to_string()
        } else if is_reserved_category_name(&typed) {
            if typed.eq_ignore_ascii_case("When") {
                "Press Enter to insert the existing 'When' column".to_string()
            } else {
                format!("Cannot create reserved category '{typed}'. Use a different name.")
            }
        } else if let Some(existing) = existing {
            let name = &existing.name;
            let parent = existing
                .parent
                .and_then(|pid| category_name(&self.categories, pid));
            if self
                .board_add_column_section_headings()
                .contains(&existing.id)
            {
                format!("Column '{name}' already exists in this section.")
            } else if is_valid_column_heading(existing) {
                let parent = parent.unwrap_or("(top level)");
                format!(
                    "Category '{name}' already exists under '{parent}'; use Enter to insert it."
                )
            } else if let Some(parent) = parent {
                format!(
                    "Category '{name}' exists under '{parent}' and is not a valid column heading."
                )
            } else {
                format!("Category '{name}' is not a valid column heading: needs subcategories or numeric type.")
            }
        } else {
            format!("Cannot create '{typed}' here: column headings must already have subcategories. Create the category and at least one child first.")
        };
    }

    fn insert_board_column_for_category(
        &mut self,
        aglet: &Aglet<'_>,
        category_id: CategoryId,
    ) -> TuiResult<()> {
        let Some(anchor) = self.board_add_column.as_ref().map(|s| s.anchor) else {
            return Ok(());
        };
        let Some(mut view) = self.current_view().cloned() else {
            return Err("No active view".into());
        };
        let Some(section) = view.sections.get_mut(anchor.section_index) else {
            return Err("Current section not found".into());
        };
        let existing = section
            .columns
            .iter()
            .position(|c| c.heading == category_id);
        if let Some(existing_idx) = existing {
            self.status = "Column already exists in this section".to_string();
            self.column_index = Self::section_column_to_board_column_index(section, existing_idx);
            return Ok(());
        }
        let Some(heading) = self.categories.iter().find(|c| c.id == category_id) else {
            self.status = "Selected category no longer exists".to_string();
            return Ok(());
        };
        if !is_valid_column_heading(heading) {
            self.status = format!(
                "Invalid column heading '{}': needs subcategories, numeric type, or be When",
                heading.name
            );
            return Ok(());
        }

        let column = Column {
            kind: column_kind_for_heading(heading),
            heading: category_id,
            width: 12,
            summary_fn: None,
        };
        let insert_index = anchor.insert_index.min(section.columns.len());
        let item_index_before = anchor.item_column_index_before.min(section.columns.len());
        section.columns.insert(insert_index, column);
        // The item column shifts right when the new column lands at or before it.
        let right = usize::from(anchor.direction == AddColumnDirection::Right);
        let inserted_board_index_before = anchor.current_board_column_index + right;
        let item_shift = usize::from(inserted_board_index_before <= item_index_before);
        section.item_column_index = (item_index_before + item_shift).min(section.columns.len());
        let inserted_board_column_index =
            Self::section_column_to_board_column_index(section, insert_index);

        let selected_item_id = self.selected_item_id();
        aglet.store().update_view(&view)?;
        self.board_add_column = None;
        self.category_suggest = None;
        self.mode = Mode::Normal;
        self.refresh_and_reselect(aglet.store(), Some(&view.name), selected_item_id)?;
        self.slot_index = anchor.slot_index.min(self.slots.len().saturating_sub(1));
        self.column_index = inserted_board_column_index.min(self.current_slot_column_count());
        let name = category_name(&self.categories, category_id).unwrap_or("(unknown)");
        let side = match anchor.direction {
            AddColumnDirection::Left => "to the left",
            AddColumnDirection::Right => "to the right",
        };
        self.status = format!("Inserted column '{name}' {side}");
        Ok(())
    }

    fn move_current_board_column_to_index(
        &mut self,
        target_board_index: usize,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let Some(section_index) =
            self.current_board_section_index("Cannot reorder columns in unmatched lane")
        else {
            return Ok(());
        };
        let Some(mut view) = self.current_view().cloned() else {
            return Err("No active view".into());
        };
        let Some(section) = view.sections.get_mut(section_index) else {
            return Err("Current section not found".into());
        };
        let current = self.column_index;
        if current > section.columns.len() {
            self.status = "Current column is out of range".to_string();
            return Ok(());
        }
        let target = target_board_index.min(section.columns.len());
        if current == target {
            self.status = "Column is already in that position".to_string();
            return Ok(());
        }

        let item_board_index = Self::section_item_column_index(section);
        let moved_label = if current == item_board_index {
            view.item_column_label
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Item".to_string())
        } else {
            let heading = Self::board_column_to_section_column_index(section, current)
                .and_then(|index| section.columns.get(index))
                .map(|c| c.heading)
                .ok_or("Current column is out of range".to_string())?;
            category_name(&self.categories, heading)
                .unwrap_or("(deleted)")
                .to_string()
        };

        // Board order is the section columns with the item column (None) spliced in.
        let mut board_tokens: Vec<Option<Column>> = section.columns.drain(..).map(Some).collect();
        board_tokens.insert(item_board_index, None);
        let moved = board_tokens.remove(current);
        board_tokens.insert(target, moved);
        section.item_column_index = board_tokens.iter().position(Option::is_none).unwrap_or(0);
        section.columns = board_tokens.into_iter().flatten().collect();

        let selected_slot_index = self.slot_index;
        let selected_item_id = self.selected_item_id();
        aglet.store().update_view(&view)?;
        self.refresh_and_reselect(aglet.store(), Some(&view.name), None)?;
        self.slot_index = selected_slot_index.min(self.slots.len().saturating_sub(1));
        if let Some(item_id) = selected_item_id {
            let restored_in_slot = self
                .slots
                .get(self.slot_index)
                .and_then(|slot| slot.items.iter().position(|item| item.id == item_id));
            match restored_in_slot {
                Some(item_index) => self.item_index = item_index,
                None => self.set_item_selection_by_id(item_id),
            }
        }
        self.column_index = target.min(self.current_slot_column_count());
        let direction = if target < current { "left" } else { "right" };
        self.status = format!("Moved column '{moved_label}' {direction}");
        Ok(())
    }

    pub(crate) fn move_current_board_column_relative(
        &mut self,
        delta: i32,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let Some(section_index) =
            self.current_board_section_index("Cannot reorder columns in unmatched lane")
        else {
            return Ok(());
        };
        let max_board_index = self
            .current_view()
            .and_then(|v| v.sections.get(section_index))
            .map_or(0, |s| s.columns.len());
        let target =
            next_index_clamped(self.column_index, max_board_index.saturating_add(1), delta);
        self.move_current_board_column_to_index(target, aglet)
    }

    /// Section column index of the current board column, or the status that
    /// explains why it cannot be deleted.
    fn deletable_section_column(&self, section: &Section) -> Result<usize, &'static str> {
        if self.column_index == Self::section_item_column_index(section) {
            return Err("Cannot delete Item column (move it with H/L)");
        }
        Self::board_column_to_section_column_index(section, self.column_index)
            .ok_or("Current column is out of range")
    }

    pub(crate) fn open_remove_current_board_column_confirm(&mut self) {
        let Some(section_index) =
            self.current_board_section_index("Cannot remove columns from unmatched lane")
        else {
            return;
        };
        let Some(view) = self.current_view() else {
            self.status = "No active view".to_string();
            return;
        };
        let Some(section) = view.sections.get(section_index) else {
            self.status = "Current section not found".to_string();
            return;
        };
        let heading = self.deletable_section_column(section).and_then(|index| {
            let column = section.columns.get(index);
            column
                .map(|c| c.heading)
                .ok_or("Current column is out of range")
        });
        let label = match heading {
            Ok(heading) => category_name(&self.categories, heading)
                .unwrap_or("(deleted)")
                .to_string(),
            Err(status) => {
                self.status = status.to_string();
                return;
            }
        };
        self.status = format!("WARNING: Delete column '{label}' from this section? [Y/n]");
        self.mode = Mode::BoardColumnDeleteConfirm { label };
    }

    fn remove_current_board_column(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(section_index) =
            self.current_board_section_index("Cannot remove columns from unmatched lane")
        else {
            return Ok(());
        };
        let Some(mut view) = self.current_view().cloned() else {
            return Err("No active view".into());
        };
        let Some(section) = view.sections.get_mut(section_index) else {
            return Err("Current section not found".into());
        };
        let section_column_index = match self.deletable_section_column(section) {
            Ok(index) => index,
            Err(status) => {
                self.status = status.to_string();
                return Ok(());
            }
        };

        let item_board_index = Self::section_item_column_index(section);
        let removed_column = section.columns.remove(section_column_index);
        section.item_column_index = if section_column_index < item_board_index {
            item_board_index.saturating_sub(1)
        } else {
            item_board_index.min(section.columns.len())
        };
        let removed_label = category_name(&self.categories, removed_column.heading)
            .unwrap_or("(deleted)")
            .to_string();

        let selected_item_id = self.selected_item_id();
        let old_column_index = self.column_index;
        aglet.store().update_view(&view)?;
        self.refresh_and_reselect(aglet.store(), Some(&view.name), selected_item_id)?;
        self.column_index = old_column_index.min(self.current_slot_column_count());
        self.status = format!("Removed column '{removed_label}'");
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

    pub(crate) fn open_category_column_editor(&mut self) {
        let Some(meta) = self.current_category_direct_edit_column_meta() else {
            return;
        };
        if meta.column_kind == ColumnKind::When {
            self.open_when_column_editor(&meta);
            return;
        }
        let (is_numeric, is_exclusive) = self
            .categories
            .iter()
            .find(|c| c.id == meta.parent_id)
            .map_or((false, false), |c| {
                (c.value_kind == CategoryValueKind::Numeric, c.is_exclusive)
            });
        // Numeric column → open numeric value editor instead of category picker.
        if is_numeric {
            self.open_numeric_column_editor(&meta);
            return;
        }

        let selected_ids = self
            .current_column_assigned_child_ids()
            .into_iter()
            .collect();
        self.mode = Mode::CategoryColumnPicker;
        self.status = format!(
            "Set {}: search or create in the text field, Tab browses the list, Enter uses an exact match or creates a new child, Esc cancels",
            meta.parent_name
        );
        self.category_column_picker = Some(CategoryColumnPickerState {
            anchor: meta.anchor,
            parent_id: meta.parent_id,
            parent_name: meta.parent_name,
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
            .and_then(|item| item.assignments.get(&meta.parent_id)?.numeric_value)
            .map(|v| v.to_string())
            .unwrap_or_default();
        self.numeric_edit_target = Some(NumericEditTarget {
            item_id: meta.item_id,
            category_id: meta.parent_id,
        });
        let context = format!(
            "Category: {}    Item: {}",
            meta.parent_name,
            truncate_board_cell(&meta.item_label, 32)
        );
        self.input_panel = Some(input_panel::InputPanel::new_numeric_value_input(
            &current_value,
            &context,
        ));
        self.name_input_context = Some(NameInputContext::NumericValueEdit);
        self.mode = Mode::InputPanel;
        self.status = format!(
            "Set {} value: type a number, Enter saves, Esc cancels",
            meta.parent_name
        );
    }

    fn move_category_column_picker_list(&mut self, delta: i32) {
        let len = self.category_column_picker_matches().len();
        if let Some(state) = self.category_column_picker.as_mut().filter(|_| len > 0) {
            wrap_selection(&mut state.list_index, len, delta);
            state.focus = CategoryColumnPickerFocus::List;
        }
    }

    fn toggle_category_column_picker_selected(&mut self) {
        let matches = self.category_column_picker_matches();
        let Some(state) = self.category_column_picker.as_mut() else {
            return;
        };
        let Some(id) = highlighted(&matches, state.list_index) else {
            self.status = "No category to toggle".to_string();
            return;
        };
        if state.is_exclusive {
            state.selected_ids.clear();
            state.selected_ids.insert(id);
        } else if !state.selected_ids.insert(id) {
            state.selected_ids.remove(&id);
        }
        state.focus = CategoryColumnPickerFocus::List;
        let verb = if state.is_exclusive {
            "Selected"
        } else {
            "Toggled"
        };
        let label = category_name(&self.categories, id).unwrap_or("(missing)");
        self.status = format!("{verb} '{label}'. Enter saves, Esc cancels");
    }

    /// The child of the picker's parent named `typed`, created when missing.
    fn resolve_category_column_picker_typed_category(
        &mut self,
        aglet: &Aglet<'_>,
        typed: String,
    ) -> TuiResult<Option<CategoryId>> {
        if is_reserved_category_name(&typed) {
            self.status =
                format!("Cannot create reserved category '{typed}'. Use a different name.");
            return Ok(None);
        }
        let Some(parent_id) = self.category_column_picker.as_ref().map(|s| s.parent_id) else {
            return Ok(None);
        };
        if let Some(existing) = self
            .categories
            .iter()
            .find(|c| c.parent == Some(parent_id) && c.name.eq_ignore_ascii_case(&typed))
        {
            return Ok(Some(existing.id));
        }
        self.create_column_child_category(aglet, typed, parent_id)
            .map(Some)
    }

    /// Creates `name` under `parent_id` with implicit matching on, then
    /// reloads the category cache.
    pub(super) fn create_column_child_category(
        &mut self,
        aglet: &Aglet<'_>,
        name: String,
        parent_id: CategoryId,
    ) -> TuiResult<CategoryId> {
        let mut category = Category::new(name);
        category.parent = Some(parent_id);
        category.enable_implicit_string = true;
        aglet.create_category(&category)?;
        self.refresh_category_cache(aglet.store())?;
        Ok(category.id)
    }

    fn apply_category_column_picker_selection(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(state) = self.category_column_picker.clone() else {
            return Ok(());
        };
        if state.is_exclusive && state.selected_ids.len() > 1 {
            self.status = "Cannot save: parent category is exclusive".to_string();
            return Ok(());
        }
        let desired: Vec<CategoryId> = state.selected_ids.iter().copied().collect();
        let current = self.current_column_assigned_child_ids();
        let origin = "manual:tui.column_picker.multi";
        write_child_diff(aglet, state.item_id, &current, &desired, origin)?;
        self.mode = Mode::Normal;
        self.category_column_picker = None;
        self.finish_column_edit(aglet, state.item_id, &state.item_label)
    }

    pub(crate) fn handle_category_column_picker_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let focus = self.category_column_picker.as_ref().map(|s| s.focus);
        let in_list = focus != Some(CategoryColumnPickerFocus::FilterInput);
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.category_column_picker = None;
                self.status = "Cancelled column edits".to_string();
            }
            KeyCode::Enter => self.submit_category_column_picker(aglet, focus)?,
            KeyCode::Tab | KeyCode::BackTab => {
                if let Some(state) = self.category_column_picker.as_mut() {
                    state.focus = match state.focus {
                        CategoryColumnPickerFocus::FilterInput => CategoryColumnPickerFocus::List,
                        CategoryColumnPickerFocus::List => CategoryColumnPickerFocus::FilterInput,
                    };
                }
            }
            KeyCode::Up => self.move_category_column_picker_list(-1),
            KeyCode::Down => self.move_category_column_picker_list(1),
            KeyCode::Char('k') if in_list => self.move_category_column_picker_list(-1),
            KeyCode::Char('j') if in_list => self.move_category_column_picker_list(1),
            KeyCode::PageUp | KeyCode::PageDown => {
                if let Some(state) = self.category_column_picker.as_mut() {
                    let scroll = state.item_preview_scroll;
                    state.item_preview_scroll = if key.code == KeyCode::PageUp {
                        scroll.saturating_sub(1)
                    } else {
                        scroll.saturating_add(1)
                    };
                }
            }
            KeyCode::Char(' ') if in_list => self.toggle_category_column_picker_selected(),
            _ => self.edit_category_column_picker_filter(key),
        }
        Ok(false)
    }

    /// Enter: saves the staged selection from the list or an empty filter;
    /// otherwise uses (or creates) the typed child, selects it, and saves.
    fn submit_category_column_picker(
        &mut self,
        aglet: &Aglet<'_>,
        focus: Option<CategoryColumnPickerFocus>,
    ) -> TuiResult<()> {
        let typed = self
            .category_column_picker
            .as_ref()
            .map_or("", |s| s.filter.text())
            .trim()
            .to_string();
        if focus == Some(CategoryColumnPickerFocus::List) || typed.is_empty() {
            return self.apply_category_column_picker_selection(aglet);
        }
        let Some(category_id) = self.resolve_category_column_picker_typed_category(aglet, typed)?
        else {
            return Ok(());
        };
        if let Some(state) = self.category_column_picker.as_mut() {
            if state.is_exclusive {
                state.selected_ids.clear();
            }
            state.selected_ids.insert(category_id);
            state.focus = CategoryColumnPickerFocus::FilterInput;
            state.filter.clear();
            state.create_confirm_name = None; // never set; kept until the field is removed
        }
        self.clamp_category_column_picker_list_index();
        self.apply_category_column_picker_selection(aglet)
    }

    fn edit_category_column_picker_filter(&mut self, key: KeyEvent) {
        let edited = self
            .category_column_picker
            .as_mut()
            .filter(|state| state.focus == CategoryColumnPickerFocus::FilterInput)
            .is_some_and(|state| state.filter.handle_key_event(key, false));
        if !edited {
            return;
        }
        self.clamp_category_column_picker_list_index();
        let typed = self
            .category_column_picker
            .as_ref()
            .map_or("", |s| s.filter.text())
            .trim()
            .to_string();
        self.status = if typed.is_empty() {
            "Search existing categories or type a new one. Enter uses an exact match or creates it."
                .to_string()
        } else if self.category_column_picker_matches().is_empty() {
            format!("Press Enter to create '{typed}' in this column and save it.")
        } else {
            "Press Enter to use the exact name, or Tab to browse the filtered list.".to_string()
        };
    }

    pub(crate) fn handle_board_add_column_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.board_add_column = None;
                self.category_suggest = None;
                self.status = "Add column canceled".to_string();
            }
            KeyCode::Down | KeyCode::Up => {
                let delta = if key.code == KeyCode::Up { -1 } else { 1 };
                let len = self.get_board_add_column_suggest_matches().len();
                if let Some(state) = self.board_add_column.as_mut() {
                    wrap_selection(&mut state.suggest_index, len, delta);
                }
            }
            KeyCode::Tab => self.autocomplete_board_add_column_from_suggestion(),
            KeyCode::Enter => {
                let exact = self.board_add_column_input_text().and_then(|typed| {
                    let scope_ids = self.board_add_column_scope_ids();
                    exact_category_name_match_in_scope(&scope_ids, &self.categories, typed)
                });
                let matches = self.get_board_add_column_suggest_matches();
                let selected = self
                    .board_add_column
                    .as_ref()
                    .map(|s| highlighted(&matches, s.suggest_index));
                match (exact, selected) {
                    (Some(id), _) | (None, Some(Some(id))) => {
                        self.insert_board_column_for_category(aglet, id)?
                    }
                    (None, Some(None)) => self.explain_board_add_column_no_match(),
                    (None, None) => {}
                }
            }
            _ => {
                if let Some(state) = self.board_add_column.as_mut() {
                    if state.input.handle_key_event(key, false) {
                        state.create_confirm_name = None; // never set; kept until the field is removed
                        self.update_board_add_column_suggestions();
                    }
                }
            }
        }
        Ok(false)
    }
}
