use crate::*;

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

/// Whether a column of this kind shows a date only Aglet sets.
fn is_read_only(kind: ColumnKind) -> bool {
    matches!(kind, ColumnKind::Entry | ColumnKind::Done)
}

impl App {
    pub(crate) fn board_add_column_input_text(&self) -> Option<&str> {
        self.board_add_column.as_ref().map(|s| s.input.text())
    }

    /// The column picker's filter text, untrimmed.
    fn column_picker_filter(&self) -> &str {
        self.category_column_picker
            .as_ref()
            .map_or("", |s| s.filter.text())
    }

    pub(crate) fn category_column_picker_matches(&self) -> Vec<CategoryId> {
        filter_category_ids_by_query(
            &self.get_current_column_child_ids(),
            &self.categories,
            self.column_picker_filter(),
            self.search_mode,
            true,
        )
    }

    fn clamp_category_column_picker_list_index(&mut self) {
        let len = self.category_column_picker_matches().len();
        if let Some(state) = self.category_column_picker.as_mut() {
            state.list_index = state.list_index.min(len.saturating_sub(1));
        }
    }

    /// Saves `view` (an edited copy of the current view) when given, then
    /// refreshes and reselects the current view and `item_id`.
    pub(super) fn save_and_reselect(
        &mut self,
        aglet: &Aglet<'_>,
        view: Option<&View>,
        item_id: Option<ItemId>,
    ) -> TuiResult<()> {
        let view_name = self.current_view().map(|v| v.name.clone());
        if let Some(view) = view {
            aglet.store().update_view(view)?;
        }
        self.refresh(aglet.store())?;
        if let Some(name) = view_name {
            self.set_view_selection_by_name(&name);
        }
        if let Some(item_id) = item_id {
            self.set_item_selection_by_id(item_id);
        }
        Ok(())
    }

    /// `save_and_reselect`, then restores the column cursor.
    fn save_keeping_column(
        &mut self,
        aglet: &Aglet<'_>,
        view: Option<&View>,
        item_id: Option<ItemId>,
    ) -> TuiResult<()> {
        let column_index = self.column_index;
        self.save_and_reselect(aglet, view, item_id)?;
        self.column_index = column_index.min(self.current_slot_column_count());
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
        self.save_keeping_column(aglet, None, Some(item_id))?;
        self.status = format!(
            "Saved column edits for '{}'",
            truncate_board_cell(item_label, 40)
        );
        Ok(())
    }

    /// Restores the slot cursor to `slot_index`, clamped to the slots.
    pub(super) fn restore_slot_index(&mut self, slot_index: usize) {
        self.slot_index = slot_index.min(self.slots.len().saturating_sub(1));
    }

    /// The current view (cloned) and the index of the section with the current
    /// slot's columns, or the status explaining why there is none.
    fn current_section_target(
        &self,
        unmatched_status: &'static str,
    ) -> Result<(View, usize), &'static str> {
        let section_index = match self.current_slot().ok_or("No active board slot")?.context {
            SlotContext::Section { section_index }
            | SlotContext::GeneratedSection { section_index, .. } => section_index,
            SlotContext::Unmatched => return Err(unmatched_status),
        };
        let mut view = self.current_view().ok_or("No active view")?.clone();
        view.layout_section_mut(section_index)
            .ok_or("Current section not found")?;
        let section_index = view.layout_index(section_index);
        Ok((view, section_index))
    }

    /// `current_section_target`, setting the status when there is none.
    fn section_target_or_status(
        &mut self,
        unmatched_status: &'static str,
    ) -> Option<(View, usize)> {
        match self.current_section_target(unmatched_status) {
            Ok(target) => Some(target),
            Err(status) => {
                self.status = status.to_string();
                None
            }
        }
    }

    /// Name of a column heading category, or `(deleted)`.
    fn column_heading_name(&self, heading: CategoryId) -> String {
        self.category_name(heading)
            .unwrap_or("(deleted)")
            .to_string()
    }

    fn current_board_add_column_anchor(&self) -> TuiResult<BoardAddColumnAnchor> {
        let (view, section_index) =
            self.current_section_target("Cannot add columns from unmatched lane")?;
        let section = &view.sections[section_index];
        if self.column_index > section.columns.len() {
            return Err("Current column is out of range".into());
        }
        let item_column_index = Self::section_item_column_index(section);
        let insert_index = if self.column_index == item_column_index {
            item_column_index
        } else {
            Self::board_column_to_section_column_index(section, self.column_index)
                .ok_or("Current column is out of range")?
                + 1
        };

        Ok(BoardAddColumnAnchor {
            slot_index: self.slot_index,
            section_index,
            current_board_column_index: self.column_index,
            item_column_index_before: item_column_index,
            insert_index,
            direction: AddColumnDirection::Right,
        })
    }

    /// Column headings already in the add-column picker's section.
    fn board_add_column_section_headings(&self) -> HashSet<CategoryId> {
        self.board_add_column
            .as_ref()
            .and_then(|state| {
                self.current_view()
                    .and_then(|v| v.layout_section(state.anchor.section_index))
            })
            .map(|section| section.columns.iter().map(|c| c.heading).collect())
            .unwrap_or_default()
    }

    /// Column headings not yet in the add-column picker's section. Entry and
    /// Done come after the ones that can be edited, and the empty categories,
    /// most of them tags, after everything with something to show.
    fn board_add_column_scope_ids(&self) -> Vec<CategoryId> {
        let existing = self.board_add_column_section_headings();
        let mut headings: Vec<&Category> = self
            .categories
            .iter()
            .filter(|c| !existing.contains(&c.id))
            .collect();
        headings.sort_by_key(|c| {
            let read_only = is_read_only(ColumnKind::for_heading(&c.name));
            (is_empty_tag(c), read_only)
        });
        headings.iter().map(|c| c.id).collect()
    }

    pub(crate) fn get_board_add_column_suggest_matches(&self) -> Vec<CategoryId> {
        filter_category_ids_by_query(
            &self.board_add_column_scope_ids(),
            &self.categories,
            self.board_add_column_input_text().unwrap_or(""),
            self.search_mode,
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
        self.status = if len > 0 {
            "Add column: type to filter, ↑↓ select, Tab autocomplete, Enter insert"
        } else if typed_empty {
            "Add column: type to filter categories"
        } else {
            "No category matches. Enter explains why."
        }
        .to_string();
    }

    fn autocomplete_board_add_column_from_suggestion(&mut self) {
        let matches = self.get_board_add_column_suggest_matches();
        let name = self
            .board_add_column
            .as_ref()
            .and_then(|s| highlighted(&matches, s.suggest_index))
            .and_then(|id| self.category_name(id))
            .map(str::to_string);
        if let (Some(name), Some(state)) = (name, self.board_add_column.as_mut()) {
            state.input.set(name);
            self.update_board_add_column_suggestions();
        }
    }

    pub(crate) fn open_board_add_column_picker(&mut self) -> TuiResult<()> {
        let anchor = self.current_board_add_column_anchor()?;
        self.mode = Mode::BoardAddColumnPicker;
        self.board_add_column = Some(BoardAddColumnState {
            anchor,
            input: text_buffer::TextBuffer::empty(),
            suggest_index: 0,
            create_confirm_name: None,
        });
        self.update_board_add_column_suggestions();
        Ok(())
    }

    /// Enter with no matching heading: explains why the typed name cannot
    /// become a column.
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
            // Every other category is a valid heading.
            format!("Column '{}' already exists in this section.", existing.name)
        } else {
            format!("No category named '{typed}'. Create it first: Esc, then c.")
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
        let Some(section) = view.layout_section_mut(anchor.section_index) else {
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
        let Some(heading) = self.category_by_id(category_id) else {
            self.status = "Selected category no longer exists".to_string();
            return Ok(());
        };
        let is_empty = is_empty_tag(heading);
        let column = Column {
            kind: ColumnKind::for_heading(&heading.name),
            heading: category_id,
            width: Column::DEFAULT_WIDTH,
            summary_fn: None,
        };
        let insert_index = anchor.insert_index.min(section.columns.len());
        let item_index_before = anchor.item_column_index_before.min(section.columns.len());
        section.columns.insert(insert_index, column);
        // The item column shifts right when the new column lands at or before it.
        let inserted_board_index_before = anchor.current_board_column_index + 1;
        let item_shift = usize::from(inserted_board_index_before <= item_index_before);
        section.item_column_index = (item_index_before + item_shift).min(section.columns.len());
        let inserted_board_column_index =
            Self::section_column_to_board_column_index(section, insert_index);

        let selected_item_id = self.selected_item_id();
        self.board_add_column = None;
        self.mode = Mode::Normal;
        self.save_and_reselect(aglet, Some(&view), selected_item_id)?;
        self.restore_slot_index(anchor.slot_index);
        self.column_index = inserted_board_column_index.min(self.current_slot_column_count());
        let name = self.category_name(category_id).unwrap_or("(unknown)");
        self.status = if is_empty {
            format!("Inserted column '{name}'. Enter in a cell adds its first category")
        } else {
            format!("Inserted column '{name}' to the right")
        };
        Ok(())
    }

    pub(crate) fn move_current_board_column_relative(
        &mut self,
        delta: i32,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let Some((mut view, section_index)) =
            self.section_target_or_status("Cannot reorder columns in unmatched lane")
        else {
            return Ok(());
        };
        let section = &mut view.sections[section_index];
        let current = self.column_index;
        if current > section.columns.len() {
            self.status = "Current column is out of range".to_string();
            return Ok(());
        }
        let target = next_index_clamped(current, section.columns.len() + 1, delta);
        if current == target {
            self.status = "Column is already in that position".to_string();
            return Ok(());
        }

        let moved_label = match Self::board_column_to_section_column_index(section, current) {
            Some(index) => self.column_heading_name(section.columns[index].heading),
            None => view
                .item_column_label
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Item".to_string()),
        };

        // Board order is the section columns with the item column (None) spliced in.
        let item_board_index = Self::section_item_column_index(section);
        let mut board_tokens: Vec<Option<Column>> = section.columns.drain(..).map(Some).collect();
        board_tokens.insert(item_board_index, None);
        let moved = board_tokens.remove(current);
        board_tokens.insert(target, moved);
        section.item_column_index = board_tokens.iter().position(Option::is_none).unwrap_or(0);
        section.columns = board_tokens.into_iter().flatten().collect();

        let selected_slot_index = self.slot_index;
        let selected_item_id = self.selected_item_id();
        self.save_and_reselect(aglet, Some(&view), None)?;
        self.restore_slot_index(selected_slot_index);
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

    /// The current view, its section index, and the section column under
    /// the board cursor, or the status explaining why it cannot be removed.
    fn removable_column_target(&self) -> Result<(View, usize, usize), &'static str> {
        let (view, section_index) =
            self.current_section_target("Cannot remove columns from unmatched lane")?;
        let section = &view.sections[section_index];
        if self.column_index == Self::section_item_column_index(section) {
            return Err("Cannot delete Item column (move it with H/L)");
        }
        let column = Self::board_column_to_section_column_index(section, self.column_index)
            .ok_or("Current column is out of range")?;
        Ok((view, section_index, column))
    }

    pub(crate) fn open_remove_current_board_column_confirm(&mut self) {
        match self.removable_column_target() {
            Ok((view, section_index, column)) => {
                let label =
                    self.column_heading_name(view.sections[section_index].columns[column].heading);
                self.status = format!("WARNING: Delete column '{label}' from this section? [Y/n]");
                self.mode = Mode::BoardColumnDeleteConfirm { label };
            }
            Err(status) => self.status = status.to_string(),
        }
    }

    fn remove_current_board_column(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let (mut view, section_index, column) = match self.removable_column_target() {
            Ok(target) => target,
            Err(status) => {
                self.status = status.to_string();
                return Ok(());
            }
        };
        let section = &mut view.sections[section_index];
        let item_board_index = Self::section_item_column_index(section);
        let removed_column = section.remove_column(column);
        section.item_column_index = if column < item_board_index {
            item_board_index.saturating_sub(1)
        } else {
            item_board_index.min(section.columns.len())
        };
        let removed_label = self.column_heading_name(removed_column.heading);
        let selected_item_id = self.selected_item_id();
        self.save_keeping_column(aglet, Some(&view), selected_item_id)?;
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
            KeyCode::Esc | KeyCode::Char('n') => {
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
        match meta.column_kind {
            ColumnKind::When => return self.open_date_column_editor(&meta, None),
            ColumnKind::Entry => {
                self.status = "Entry is the day the item was added. It cannot change".to_string();
                return;
            }
            ColumnKind::Done => {
                self.status = "Done is the day the item was marked done. d marks it".to_string();
                return;
            }
            ColumnKind::Standard => {}
        }
        let (value_kind, is_exclusive) = self
            .category_by_id(meta.parent_id)
            .map_or_else(Default::default, |c| (c.value_kind, c.is_exclusive));
        match value_kind {
            CategoryValueKind::Numeric => {
                self.open_numeric_column_editor(&meta);
                return;
            }
            CategoryValueKind::Date => {
                return self.open_date_column_editor(&meta, Some(meta.parent_id));
            }
            CategoryValueKind::Tag => {}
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
        });
        self.clear_input();
        self.clamp_category_column_picker_list_index();
    }

    /// The date field for When, or for the date category `category_id`.
    fn open_date_column_editor(
        &mut self,
        meta: &CategoryDirectEditColumnMeta,
        category_id: Option<CategoryId>,
    ) {
        let current_value = self
            .selected_item()
            .and_then(|item| match category_id {
                Some(id) => item.assignments.get(&id)?.date_value,
                None => item.when_date,
            })
            .map(aglet_core::dates::format_human_datetime)
            .unwrap_or_default();
        self.when_edit_target = Some(WhenEditTarget {
            item_id: meta.item_id,
            category_id,
        });
        self.input_panel = Some(input_panel::InputPanel::new_date_input(
            &current_value,
            &meta.item_label,
            &meta.parent_name,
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
        let label = self.category_name(id).unwrap_or("(missing)");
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
        self.edit_item_undoably(aglet, state.item_id, &[], || {
            write_child_diff(aglet, state.item_id, &current, &desired, origin)
        })?;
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
        let typed = self.column_picker_filter().trim().to_string();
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
        }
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
        let typed = self.column_picker_filter().trim().to_string();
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
                        // Never set; tests read the field, and this write keeps it live.
                        state.create_confirm_name = None;
                        self.update_board_add_column_suggestions();
                    }
                }
            }
        }
        Ok(false)
    }
}
