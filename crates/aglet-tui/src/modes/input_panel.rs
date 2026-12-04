use super::board::exclusive_siblings_to_clear;
use crate::*;
use aglet_core::model::RecurrenceRule;

#[derive(Clone)]
pub(crate) struct InputPanelCategorySelection {
    pub(crate) row_index: usize,
    pub(crate) row: CategoryListRow,
}

impl App {
    fn cancel_input_panel_with_status(&mut self, kind: input_panel::InputPanelKind) {
        self.input_panel = None;
        match kind {
            input_panel::InputPanelKind::NameInput
            | input_panel::InputPanelKind::WhenDate
            | input_panel::InputPanelKind::NumericValue
            | input_panel::InputPanelKind::CategoryCreate => {
                self.mode = self.name_input_return_mode();
                self.name_input_context = None;
                self.numeric_edit_target = None;
                self.when_edit_target = None;
            }
            input_panel::InputPanelKind::AddItem | input_panel::InputPanelKind::EditItem => {
                self.mode = Mode::Normal;
            }
        }
        self.status = "Canceled".to_string();
    }

    fn handle_input_panel_discard_confirm_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        match code {
            KeyCode::Char('y') => {
                // Save: delegate to existing save functions
                let kind = self
                    .input_panel
                    .as_ref()
                    .map(|p| p.kind)
                    .unwrap_or(input_panel::InputPanelKind::AddItem);
                match kind {
                    input_panel::InputPanelKind::AddItem => {
                        self.save_input_panel_add(aglet)?;
                    }
                    input_panel::InputPanelKind::EditItem => {
                        self.save_input_panel_edit(aglet)?;
                    }
                    _ => {
                        self.save_input_panel_name(aglet)?;
                    }
                }
            }
            KeyCode::Char('n') => {
                // Discard: close without saving
                let kind = self
                    .input_panel
                    .as_ref()
                    .map(|p| p.kind)
                    .unwrap_or(input_panel::InputPanelKind::AddItem);
                self.cancel_input_panel_with_status(kind);
            }
            KeyCode::Esc => {
                // Keep editing: clear confirm flag
                if let Some(panel) = &mut self.input_panel {
                    panel.discard_confirm = false;
                }
                self.status = "Resumed editing".to_string();
            }
            _ => {} // ignore other keys during confirm
        }
        Ok(false)
    }

    pub(crate) fn input_panel_visible_category_row_indices_for(
        &self,
        panel: &input_panel::InputPanel,
    ) -> Vec<usize> {
        let query = panel.category_filter.text().trim();
        // Hide reserved categories in AddItem/EditItem panels
        let hide_reserved = matches!(
            panel.kind,
            input_panel::InputPanelKind::AddItem | input_panel::InputPanelKind::EditItem
        );
        let rows: Vec<usize> = self
            .category_rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !(hide_reserved && row.is_reserved))
            .map(|(idx, _)| idx)
            .collect();
        self.filter_category_row_indices_by_query(rows, query)
    }

    pub(crate) fn input_panel_visible_category_row_indices(&self) -> Vec<usize> {
        self.input_panel
            .as_ref()
            .map(|panel| self.input_panel_visible_category_row_indices_for(panel))
            .unwrap_or_default()
    }

    pub(crate) fn input_panel_selected_category_row_for(
        &self,
        panel: &input_panel::InputPanel,
    ) -> Option<InputPanelCategorySelection> {
        let visible_indices = self.input_panel_visible_category_row_indices_for(panel);
        let suggestion_len = panel.pending_suggestions.len();
        let cursor = panel.category_cursor;
        // Suggestions occupy indices 0..suggestion_len; categories start at suggestion_len.
        if cursor < suggestion_len {
            return None;
        }
        let row_index = *visible_indices.get(cursor - suggestion_len)?;
        let row = self.category_rows.get(row_index)?.clone();
        Some(InputPanelCategorySelection { row_index, row })
    }

    pub(crate) fn input_panel_selected_category_row(&self) -> Option<InputPanelCategorySelection> {
        self.input_panel
            .as_ref()
            .and_then(|panel| self.input_panel_selected_category_row_for(panel))
    }

    fn clamp_input_panel_category_cursor(&mut self) {
        let visible_len = self.input_panel_visible_category_row_indices().len();
        let suggestion_len = self
            .input_panel
            .as_ref()
            .map(|p| p.pending_suggestions.len())
            .unwrap_or(0);
        let total_len = suggestion_len + visible_len;
        if let Some(panel) = &mut self.input_panel {
            panel.category_cursor = if total_len == 0 {
                0
            } else {
                panel.category_cursor.min(total_len - 1)
            };
        }
    }

    fn handle_input_panel_category_filter_key(&mut self, key: KeyEvent) -> bool {
        let code = key.code;
        let mut status: Option<String> = None;
        let mut should_clamp = false;
        let mut show_matches = false;
        let text_key = key;
        let consumed = {
            let Some(panel) = self.input_panel.as_mut() else {
                return false;
            };
            if panel.kind != input_panel::InputPanelKind::AddItem
                || panel.focus != input_panel::InputPanelFocus::Categories
            {
                return false;
            }

            if code == KeyCode::Char('/') {
                panel.category_filter_editing = true;
                status =
                    Some("Type to filter categories, Enter to keep filter, Esc done".to_string());
                true
            } else if !panel.category_filter_editing {
                false
            } else {
                match code {
                    KeyCode::Enter => {
                        panel.category_filter_editing = false;
                        status = Some("Category filter applied".to_string());
                        true
                    }
                    KeyCode::Esc => {
                        panel.category_filter_editing = false;
                        status = Some("Category filter exited".to_string());
                        true
                    }
                    KeyCode::Tab | KeyCode::BackTab => {
                        panel.category_filter_editing = false;
                        false
                    }
                    _ => {
                        if panel.category_filter.handle_key_event(text_key, false) {
                            should_clamp = true;
                            show_matches = true;
                        }
                        true
                    }
                }
            }
        };

        if should_clamp {
            self.clamp_input_panel_category_cursor();
        }
        if show_matches {
            let matches = self.input_panel_visible_category_row_indices().len();
            self.status = format!("Category filter matches: {matches}");
        } else if let Some(status) = status {
            self.status = status;
        }
        consumed
    }

    /// Resolves category IDs to display names, sorted case-insensitively.
    fn sorted_category_names(&self, ids: &HashSet<CategoryId>) -> Vec<String> {
        let names = category_name_map(&self.categories);
        let mut resolved: Vec<String> =
            ids.iter().filter_map(|id| names.get(id).cloned()).collect();
        resolved.sort_by_key(|name| name.to_ascii_lowercase());
        resolved
    }

    /// Open an InputPanel for adding a new item in the current section.
    pub(crate) fn open_input_panel_add_item(&mut self) {
        let (section_title, on_insert_assign) = self
            .current_slot()
            .map(|slot| {
                let title = slot.title.clone();
                let on_insert = match &slot.context {
                    SlotContext::GeneratedSection {
                        on_insert_assign, ..
                    } => on_insert_assign.clone(),
                    SlotContext::Section { section_index } => {
                        let idx = *section_index;
                        self.current_view()
                            .and_then(|v| v.sections.get(idx))
                            .map(|s| s.on_insert_assign.clone())
                            .unwrap_or_default()
                    }
                    SlotContext::Unmatched => HashSet::new(),
                };
                (title, on_insert)
            })
            .unwrap_or_else(|| ("Items".to_string(), HashSet::new()));

        let auto_assign_names = self.sorted_category_names(&on_insert_assign);
        let mut panel = input_panel::InputPanel::new_add_item(
            &section_title,
            &on_insert_assign,
            &auto_assign_names,
        );

        // For datebook views, pre-fill the when date from the current section's
        // date range so items are created in the focused time slot.
        if let Some(date_str) = self.datebook_slot_date_string() {
            panel.when_buffer = text_buffer::TextBuffer::new(date_str.clone());
            panel.original_when = date_str;
        }

        self.input_panel = Some(panel);
        self.mode = Mode::InputPanel;
        self.status = "Add item: type text, Tab for note/categories, Esc to close".to_string();
    }

    /// Open an InputPanel for editing the currently selected item.
    pub(crate) fn open_input_panel_edit_item(&mut self) {
        if let Some(item) = self.selected_item() {
            let text = item.text.clone();
            let note = item.note.clone().unwrap_or_default();
            // Collect all assigned category IDs for the draft so Edit view
            // mirrors Assign/Column picker check states (manual + derived).
            let categories: HashSet<aglet_core::model::CategoryId> =
                item.assignments.keys().copied().collect();
            // Collect numeric buffers and originals for assigned numeric categories.
            let mut numeric_buffers = std::collections::HashMap::new();
            let mut numeric_originals = std::collections::HashMap::new();
            for (cat_id, assignment) in &item.assignments {
                let cat = self.categories.iter().find(|c| c.id == *cat_id);
                if let Some(cat) = cat {
                    if cat.value_kind == aglet_core::model::CategoryValueKind::Numeric {
                        numeric_buffers.insert(
                            *cat_id,
                            crate::text_buffer::TextBuffer::new(
                                assignment
                                    .numeric_value
                                    .map(|v| v.normalize().to_string())
                                    .unwrap_or_default(),
                            ),
                        );
                        numeric_originals.insert(*cat_id, assignment.numeric_value);
                    }
                }
            }
            let item_id = item.id;
            let existing_recurrence = item.recurrence_rule.clone();
            let when_value = item
                .when_date
                .map(aglet_core::dates::format_human_datetime)
                .unwrap_or_default();
            let mut panel = input_panel::InputPanel::new_edit_item(
                item_id,
                text,
                note,
                when_value,
                categories,
                numeric_buffers,
                numeric_originals,
            );
            panel.parsed_recurrence_rule = existing_recurrence;
            // Populate pending classification suggestions for inline review.
            if let Some(review_item) = self
                .classification
                .ui
                .review_items
                .iter()
                .find(|ri| ri.item_id == item_id)
            {
                panel.pending_suggestions = review_item
                    .suggestions
                    .iter()
                    .map(|s| (s.clone(), SuggestionDecision::Pending))
                    .collect();
            }
            self.input_panel = Some(panel);
            self.mode = Mode::InputPanel;
            self.status = "Edit item: Tab cycles fields, Esc to save and close".to_string();
        } else {
            self.status = "No selected item to edit".to_string();
        }
    }

    fn recalculate_input_panel_when(&mut self) -> TuiResult<bool> {
        let Some(panel) = self.input_panel.as_mut() else {
            return Ok(false);
        };
        if !matches!(
            panel.kind,
            input_panel::InputPanelKind::AddItem | input_panel::InputPanelKind::EditItem
        ) || panel.focus != input_panel::InputPanelFocus::When
        {
            return Ok(false);
        }

        let raw = panel.when_buffer.trimmed().to_string();
        if raw.is_empty() {
            panel.parsed_recurrence_rule = None;
            self.status = "When cleared".to_string();
            return Ok(true);
        }

        match Self::parse_when_datetime_input(&raw) {
            Ok(Some((dt, rule))) => {
                let normalized = dt.strftime("%Y-%m-%d %H:%M").to_string();
                // If the user typed new text (not the already-normalized value),
                // always update the rule — including clearing it when the new
                // input is a plain one-time date like "tomorrow at 2pm".
                // Only preserve the existing rule when re-parsing the normalized
                // buffer itself (second Tab/Enter on the same value).
                let is_reparse_of_normalized = raw == normalized;
                if rule.is_some() {
                    panel.parsed_recurrence_rule = rule;
                } else if !is_reparse_of_normalized {
                    panel.parsed_recurrence_rule = None;
                }
                panel.when_buffer.set(normalized.clone());
                let effective_rule = panel.parsed_recurrence_rule.as_ref();
                let rule_display = effective_rule.map(|r| format!(" ({})", r.display()));
                self.status = format!(
                    "When set to {normalized}{}",
                    rule_display.unwrap_or_default()
                );
                Ok(true)
            }
            Ok(None) => {
                panel.when_buffer.set(String::new());
                panel.parsed_recurrence_rule = None;
                self.status = "When cleared".to_string();
                Ok(true)
            }
            Err(e) => {
                self.status = format!("Could not parse when date: {e}");
                Ok(false)
            }
        }
    }

    /// True when the categories-pane cursor sits on an assigned numeric
    /// category whose inline value field captures printable keys.
    fn input_panel_cursor_row_is_assigned_numeric(&self) -> bool {
        self.input_panel
            .as_ref()
            .and_then(|panel| {
                if panel.focus != input_panel::InputPanelFocus::Categories {
                    return Some(false);
                }
                self.input_panel_selected_category_row().map(|selection| {
                    let row = &selection.row;
                    panel.categories.contains(&row.id)
                        && row.value_kind == aglet_core::model::CategoryValueKind::Numeric
                })
            })
            .unwrap_or(false)
    }

    /// Handle a key event while in Mode::InputPanel.
    pub(crate) fn handle_input_panel_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        let Some(_) = &self.input_panel else {
            self.mode = Mode::Normal;
            self.status = "InputPanel error: no panel state".to_string();
            return Ok(false);
        };

        if self.input_panel.as_ref().is_some_and(|panel| {
            panel.kind == input_panel::InputPanelKind::EditItem && panel.details_popup_open
        }) {
            let max_scroll = self
                .input_panel
                .as_ref()
                .map(|panel| self.input_panel_edit_details_line_count(panel))
                .unwrap_or(1);
            match code {
                KeyCode::Char('i') | KeyCode::Char('I') | KeyCode::Esc => {
                    if let Some(panel) = &mut self.input_panel {
                        panel.details_popup_open = false;
                    }
                    self.status = "Closed item details".to_string();
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if let Some(panel) = &mut self.input_panel {
                        panel.details_scroll = panel
                            .details_scroll
                            .saturating_add(1)
                            .min(max_scroll.saturating_sub(1));
                    }
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if let Some(panel) = &mut self.input_panel {
                        panel.details_scroll = panel.details_scroll.saturating_sub(1);
                    }
                }
                KeyCode::PageDown => {
                    if let Some(panel) = &mut self.input_panel {
                        panel.details_scroll = panel
                            .details_scroll
                            .saturating_add(8)
                            .min(max_scroll.saturating_sub(1));
                    }
                }
                KeyCode::PageUp => {
                    if let Some(panel) = &mut self.input_panel {
                        panel.details_scroll = panel.details_scroll.saturating_sub(8);
                    }
                }
                KeyCode::Home => {
                    if let Some(panel) = &mut self.input_panel {
                        panel.details_scroll = 0;
                    }
                }
                KeyCode::End => {
                    if let Some(panel) = &mut self.input_panel {
                        panel.details_scroll = max_scroll.saturating_sub(1);
                    }
                }
                _ => {}
            }
            return Ok(false);
        }

        // Ctrl+G: open the focused text buffer in $EDITOR.
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(code, KeyCode::Char('g') | KeyCode::Char('G'))
        {
            if let Some(panel) = &self.input_panel {
                let target = match panel.focus {
                    input_panel::InputPanelFocus::Note => ExternalEditorTarget::Note,
                    _ => ExternalEditorTarget::Text,
                };
                let allowed = matches!(
                    panel.kind,
                    input_panel::InputPanelKind::AddItem | input_panel::InputPanelKind::EditItem
                ) || matches!(panel.focus, input_panel::InputPanelFocus::Text);
                if allowed {
                    self.transient.pending_external_edit = Some(target);
                    return Ok(false);
                }
            }
        }

        if matches!(code, KeyCode::Char('i') | KeyCode::Char('I'))
            && self.input_panel.as_ref().is_some_and(|panel| {
                panel.kind == input_panel::InputPanelKind::EditItem
                    && !panel.details_popup_open
                    && !panel.category_filter_editing
                    && !matches!(
                        panel.focus,
                        input_panel::InputPanelFocus::Text
                            | input_panel::InputPanelFocus::Note
                            | input_panel::InputPanelFocus::When
                    )
            })
        {
            if let Some(panel) = &mut self.input_panel {
                panel.details_popup_open = true;
                panel.details_scroll = 0;
            }
            self.status = "Inspect item details: Esc or i closes".to_string();
            return Ok(false);
        }

        // `a` opens the full assign picker from the EditItem categories pane
        // (like the `i`/`I` inspector shortcut, it wins over typing a letter
        // into a numeric value row — letters are never valid there).
        if matches!(code, KeyCode::Char('a'))
            && self.input_panel.as_ref().is_some_and(|panel| {
                panel.kind == input_panel::InputPanelKind::EditItem
                    && panel.focus == input_panel::InputPanelFocus::Categories
                    && !panel.category_filter_editing
                    && !panel.details_popup_open
            })
        {
            self.open_item_assign_from_edit_panel(aglet);
            return Ok(false);
        }

        if self.handle_input_panel_category_filter_key(key) {
            return Ok(false);
        }

        if self.input_panel.as_ref().is_some_and(|panel| {
            panel.focus == input_panel::InputPanelFocus::When
                && matches!(
                    panel.kind,
                    input_panel::InputPanelKind::AddItem | input_panel::InputPanelKind::EditItem
                )
        }) {
            match code {
                KeyCode::Enter => {
                    self.recalculate_input_panel_when()?;
                    return Ok(false);
                }
                KeyCode::Tab => {
                    if self.recalculate_input_panel_when()? {
                        if let Some(panel) = &mut self.input_panel {
                            panel.cycle_focus_forward();
                        }
                    }
                    return Ok(false);
                }
                KeyCode::BackTab => {
                    if self.recalculate_input_panel_when()? {
                        if let Some(panel) = &mut self.input_panel {
                            panel.cycle_focus_backward();
                        }
                    }
                    return Ok(false);
                }
                _ => {}
            }
        }

        // Handle discard-confirm prompt before normal key routing.
        if self.input_panel.as_ref().is_some_and(|p| p.discard_confirm) {
            return self.handle_input_panel_discard_confirm_key(key, aglet);
        }

        let current_row_is_assigned_numeric = self.input_panel_cursor_row_is_assigned_numeric();

        let input_key = key;
        let action = {
            let panel = self
                .input_panel
                .as_mut()
                .expect("input panel checked above");
            panel.handle_key_event(input_key, current_row_is_assigned_numeric)
        };

        use input_panel::InputPanelAction;
        match action {
            InputPanelAction::Save => {
                let kind = self
                    .input_panel
                    .as_ref()
                    .map(|p| p.kind)
                    .unwrap_or(input_panel::InputPanelKind::AddItem);
                match kind {
                    input_panel::InputPanelKind::AddItem => {
                        self.save_input_panel_add(aglet)?;
                    }
                    input_panel::InputPanelKind::EditItem => {
                        self.save_input_panel_edit(aglet)?;
                    }
                    input_panel::InputPanelKind::NameInput => {
                        self.save_input_panel_name(aglet)?;
                    }
                    input_panel::InputPanelKind::WhenDate => {
                        self.save_input_panel_name(aglet)?;
                    }
                    input_panel::InputPanelKind::NumericValue => {
                        self.save_input_panel_name(aglet)?;
                    }
                    input_panel::InputPanelKind::CategoryCreate => {
                        self.save_input_panel_category_create(aglet)?;
                    }
                }
            }
            InputPanelAction::Cancel => {
                let kind = self
                    .input_panel
                    .as_ref()
                    .map(|p| p.kind)
                    .unwrap_or(input_panel::InputPanelKind::AddItem);
                match kind {
                    // Complex editors: dirty-confirm if changes exist
                    input_panel::InputPanelKind::AddItem
                    | input_panel::InputPanelKind::EditItem => {
                        let is_dirty = self
                            .input_panel
                            .as_ref()
                            .map(|p| p.is_dirty())
                            .unwrap_or(false);
                        if is_dirty {
                            if let Some(panel) = &mut self.input_panel {
                                panel.discard_confirm = true;
                            }
                            self.status =
                                "Save changes? y:save  n:discard  Esc:keep editing".to_string();
                        } else {
                            self.cancel_input_panel_with_status(kind);
                        }
                    }
                    // Simple single-field editors: cancel immediately
                    input_panel::InputPanelKind::NameInput
                    | input_panel::InputPanelKind::WhenDate
                    | input_panel::InputPanelKind::NumericValue
                    | input_panel::InputPanelKind::CategoryCreate => {
                        self.cancel_input_panel_with_status(kind);
                    }
                }
            }
            InputPanelAction::ToggleCategory => {
                // Suggestions occupy indices 0..suggestion_len; categories start after
                let suggestion_len = self
                    .input_panel
                    .as_ref()
                    .map(|p| p.pending_suggestions.len())
                    .unwrap_or(0);
                let cursor = self
                    .input_panel
                    .as_ref()
                    .map(|p| p.category_cursor)
                    .unwrap_or(0);
                let suggestion_index = if cursor < suggestion_len {
                    Some(cursor)
                } else {
                    None
                };

                if let Some(si) = suggestion_index {
                    // Toggle suggestion decision: Pending → Accept → Reject → Pending
                    let new_status = if let Some(panel) = &mut self.input_panel {
                        if let Some(entry) = panel.pending_suggestions.get_mut(si) {
                            entry.1 = entry.1.next();
                            let cat_names = category_name_map(&self.categories);
                            let cat_name =
                                candidate_assignment_label(&entry.0.assignment, &cat_names);
                            Some(format!(
                                "Suggestion '{}': {}",
                                cat_name,
                                match entry.1 {
                                    SuggestionDecision::Pending => "pending",
                                    SuggestionDecision::Accept => "accept",
                                    SuggestionDecision::Reject => "reject",
                                }
                            ))
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(status) = new_status {
                        self.status = status;
                    }
                } else {
                    let selection = self.input_panel_selected_category_row();
                    if let Some(selection) = selection {
                        let idx = selection.row_index;
                        let row = selection.row;
                        if !row.is_reserved {
                            let is_adding = self
                                .input_panel
                                .as_ref()
                                .map(|p| !p.categories.contains(&row.id))
                                .unwrap_or(false);
                            let is_numeric =
                                row.value_kind == aglet_core::model::CategoryValueKind::Numeric;
                            // If adding into an exclusive parent group, clear siblings first.
                            if is_adding {
                                let to_clear =
                                    exclusive_siblings_to_clear(&self.category_rows, idx);
                                if let Some(panel) = &mut self.input_panel {
                                    for sibling_id in &to_clear {
                                        panel.categories.remove(sibling_id);
                                        panel.numeric_buffers.remove(sibling_id);
                                    }
                                }
                            }
                            if let Some(panel) = &mut self.input_panel {
                                panel.toggle_category(row.id);
                                // Manage numeric buffer — keep buffer on toggle-off
                                // so the value is preserved if user toggles back on.
                                if is_numeric && is_adding {
                                    panel
                                        .numeric_buffers
                                        .entry(row.id)
                                        .or_insert_with(crate::text_buffer::TextBuffer::empty);
                                }
                            }
                            let selected = self
                                .input_panel
                                .as_ref()
                                .map(|p| p.categories.len())
                                .unwrap_or(0);
                            self.status =
                                format!("Category '{}' toggled — {} selected", row.name, selected);
                        } else {
                            self.status = format!("'{}' cannot be assigned here", row.name);
                        }
                    }
                }
            }
            InputPanelAction::MoveCategoryCursor(delta) => {
                let add_panel_total_len = self.input_panel.as_ref().map_or(0, |panel| {
                    let suggestion_len = panel.pending_suggestions.len();
                    let cat_len = self.input_panel_visible_category_row_indices().len();
                    cat_len + suggestion_len
                });
                if let Some(panel) = &mut self.input_panel {
                    if add_panel_total_len > 0 {
                        let current = panel.category_cursor as i64;
                        let len = add_panel_total_len as i64;
                        let new = ((current + delta as i64).rem_euclid(len)) as usize;
                        panel.category_cursor = new;
                    }
                }
            }
            InputPanelAction::Handled => {
                // If we're on Categories focus and the row is an assigned numeric,
                // route the key to the numeric buffer.
                if current_row_is_assigned_numeric {
                    let cat_id = self
                        .input_panel_selected_category_row()
                        .map(|selection| selection.row.id);
                    if let Some(cat_id) = cat_id {
                        let input_key = key;
                        if let Some(panel) = &mut self.input_panel {
                            if let Some(buf) = panel.numeric_buffers.get_mut(&cat_id) {
                                buf.handle_key_event(input_key, false);
                            }
                        }
                    }
                } else if matches!(
                    self.name_input_context,
                    Some(NameInputContext::WhenDateEdit)
                ) && self.status.starts_with("Could not parse")
                {
                    self.status.clear();
                }
            }
            InputPanelAction::ToggleType => {
                if let Some(panel) = &mut self.input_panel {
                    panel.value_kind = match panel.value_kind {
                        CategoryValueKind::Tag => CategoryValueKind::Numeric,
                        CategoryValueKind::Numeric => CategoryValueKind::Tag,
                    };
                    let label = match panel.value_kind {
                        CategoryValueKind::Tag => "Tag",
                        CategoryValueKind::Numeric => "Numeric",
                    };
                    self.status = format!("Type set to {label}");
                }
            }
            InputPanelAction::FocusNext
            | InputPanelAction::FocusPrev
            | InputPanelAction::Unhandled => {}
        }
        if let Some(panel) = &mut self.input_panel {
            if panel.focus != input_panel::InputPanelFocus::Categories {
                panel.category_filter_editing = false;
            }
        }
        Ok(false)
    }

    /// Save an InputPanel(AddItem) to the store.
    pub(crate) fn save_input_panel_add(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(panel) = &self.input_panel else {
            self.mode = Mode::Normal;
            return Ok(());
        };
        let text = panel.text.trimmed().to_string();
        if text.is_empty() {
            // Empty text on add: silently close (nothing to save)
            self.input_panel = None;
            self.mode = Mode::Normal;
            self.status = "Canceled".to_string();
            return Ok(());
        }
        let note_raw = panel.note.trimmed().to_string();
        let note = if note_raw.is_empty() {
            None
        } else {
            Some(note_raw)
        };
        let categories_to_assign: Vec<_> = panel.categories.iter().copied().collect();
        let when_text = panel.when_buffer.trimmed().to_string();
        let panel_recurrence_rule = panel.parsed_recurrence_rule.clone();

        // Create item (applies on_insert_assign via insert_into_context).
        let item = Item::new(text.clone());
        let reference_date = jiff::Zoned::now().date();
        let mut process_result =
            aglet.create_item_with(&item, SaveOptions::on(reference_date).without_semantic())?;

        // Parse and apply when-date + recurrence from panel buffer.
        let mut when_parse_error: Option<String> = None;
        if !when_text.is_empty() {
            match Self::parse_when_datetime_input(&when_text) {
                Ok(Some((dt, parsed_rule))) => {
                    aglet.set_item_when_date(
                        item.id,
                        Some(dt),
                        Some("manual:input_panel.add".to_string()),
                    )?;
                    // Prefer rule from recalculate (Tab/Enter) over re-parse,
                    // but fall back to re-parse for direct-save (capital S).
                    let rule = panel_recurrence_rule.or(parsed_rule);
                    if let Some(rule) = rule {
                        aglet.set_item_recurrence_rule(item.id, Some(rule))?;
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    // Buffer wasn't normalized (user never Tab'd out of When).
                    // Item was already created; skip the when-date but report it.
                    when_parse_error = Some(format!("When not saved: {e}"));
                }
            }
        }

        // Set note if provided.
        if note.is_some() {
            let mut loaded = aglet.store().get_item(item.id)?;
            loaded.note = note;
            loaded.modified_at = Timestamp::now();
            let note_update_result = aglet
                .update_item_with(&loaded, SaveOptions::on(reference_date).without_semantic())?;
            process_result
                .new_assignments
                .extend(note_update_result.new_assignments);
            process_result
                .deferred_removals
                .extend(note_update_result.deferred_removals);
            process_result.semantic_candidates_seen += note_update_result.semantic_candidates_seen;
            process_result.semantic_candidates_queued_review +=
                note_update_result.semantic_candidates_queued_review;
            process_result.semantic_candidates_skipped_already_assigned +=
                note_update_result.semantic_candidates_skipped_already_assigned;
            process_result.semantic_candidates_skipped_unavailable +=
                note_update_result.semantic_candidates_skipped_unavailable;
            process_result
                .semantic_debug_messages
                .extend(note_update_result.semantic_debug_messages);
        }

        // Assign explicitly selected categories.
        for cat_id in &categories_to_assign {
            let _ = aglet.assign_item_manual(
                item.id,
                *cat_id,
                Some("manual:input_panel.add".to_string()),
            );
        }

        // Apply numeric values for assigned numeric categories.
        for (cat_id, buf) in &panel.numeric_buffers {
            let trimmed = buf.trimmed();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(val) = trimmed.replace(',', "").parse::<rust_decimal::Decimal>() {
                let _ = aglet.assign_item_numeric_manual(
                    item.id,
                    *cat_id,
                    val,
                    Some("manual:input_panel.add".to_string()),
                );
            }
        }

        // Insert into section context (applies on_insert_assign rules).
        // Skip for datebook views: items land in sections by when_date, not
        // category assignment, and datebook views have no manual sections.
        let mut auto_assigned_names: Vec<String> = Vec::new();
        if let Some(view) = self.current_view().cloned() {
            if view.datebook_config.is_none() {
                if let Some(context) = self.current_slot().map(|slot| slot.context.clone()) {
                    let auto_assign_ids = match &context {
                        SlotContext::GeneratedSection {
                            on_insert_assign, ..
                        } => on_insert_assign.clone(),
                        SlotContext::Section { section_index } => view
                            .sections
                            .get(*section_index)
                            .map(|s| s.on_insert_assign.clone())
                            .unwrap_or_default(),
                        SlotContext::Unmatched => HashSet::new(),
                    };
                    auto_assigned_names = self.sorted_category_names(&auto_assign_ids);
                    self.insert_into_context(aglet, item.id, &view, &context)?;
                }
            }
        }

        let category_names: Vec<String> = aglet
            .store()
            .get_hierarchy()?
            .into_iter()
            .map(|c| c.name)
            .collect();
        let unknown_hashtags = unknown_hashtag_tokens(&text, &category_names);
        let created = aglet.store().get_item(item.id)?;

        self.push_undo(UndoEntry::ItemCreated { item_id: item.id });
        self.refresh(aglet.store())?;
        self.set_item_selection_by_id(item.id);
        self.input_panel = None;
        self.mode = Mode::Normal;
        self.status = add_capture_status_message(created.when_date, &when_text, &unknown_hashtags);
        if let Some(when_error) = when_parse_error {
            self.status = format!("{} | {when_error}", self.status);
        }
        if !auto_assigned_names.is_empty() {
            self.status = format!(
                "{} | Auto-assigned: {}",
                self.status,
                auto_assigned_names.join(", ")
            );
        }
        if let Some((suffix, show_review_hint)) =
            self.classification_feedback_for_saved_item(item.id, &process_result)
        {
            self.status = if show_review_hint {
                format!("{} | {suffix}. Press C to review.", self.status)
            } else {
                format!("{} | {suffix}.", self.status)
            };
        }
        // Submit background classification (Ollama) if enabled.
        let _ = self.submit_background_classification(aglet, item.id);
        Ok(())
    }

    /// Save an InputPanel(EditItem) to the store (text, note, when, suggestion decisions).
    pub(crate) fn save_input_panel_edit(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(panel) = &self.input_panel else {
            self.mode = Mode::Normal;
            return Ok(());
        };
        let Some(item_id) = panel.item_id else {
            self.input_panel = None;
            self.mode = Mode::Normal;
            self.status = "Edit failed: no item ID".to_string();
            return Ok(());
        };
        let updated_text = panel.text.trimmed().to_string();
        if updated_text.is_empty() {
            self.status = "Cannot save: text cannot be empty".to_string();
            return Ok(());
        }
        let updated_note = if panel.note.trimmed().is_empty() {
            None
        } else {
            Some(panel.note.text().to_string())
        };
        let mut item = aglet.store().get_item(item_id)?;
        let undo_old_text = item.text.clone();
        let undo_old_note = item.note.clone();

        let no_text_change = item.text == updated_text;
        let no_note_change = item.note == updated_note;
        let when_text = panel.when_buffer.trimmed().to_string();
        let no_when_change = when_text == panel.original_when;

        let has_suggestion_decisions = panel
            .pending_suggestions
            .iter()
            .any(|(_, d)| *d != SuggestionDecision::Pending);
        let pending_suggestions = panel.pending_suggestions.clone();
        let (categories_added, categories_removed) = panel.category_changes();
        let numeric_changes = panel.numeric_value_changes();

        if no_text_change
            && no_note_change
            && no_when_change
            && !has_suggestion_decisions
            && categories_added.is_empty()
            && categories_removed.is_empty()
            && numeric_changes.is_empty()
        {
            self.input_panel = None;
            self.mode = Mode::Normal;
            self.status = "Edit canceled: no changes".to_string();
            return Ok(());
        }

        let panel_recurrence_rule = panel.parsed_recurrence_rule.clone();

        // Validate when-date input before making any changes.
        let (parsed_when, recurrence_rule) = if !no_when_change {
            if when_text.is_empty() {
                (Some(None), None) // clear the when date and recurrence
            } else {
                match Self::parse_when_datetime_input(&when_text) {
                    Ok(Some((dt, parsed_rule))) => {
                        // Prefer rule from recalculate (Tab/Enter) over re-parse,
                        // but fall back to re-parse for direct-save (capital S).
                        let rule = panel_recurrence_rule.or(parsed_rule);
                        (Some(Some(dt)), rule)
                    }
                    Ok(None) => (Some(None), None),
                    Err(e) => {
                        self.status = format!("Could not parse when date: {e}");
                        return Ok(());
                    }
                }
            }
        } else {
            // When text unchanged, but recurrence may have been set via
            // recalculate_input_panel_when (e.g., "every monday" normalized to
            // the same date the item already had).
            (None, panel_recurrence_rule)
        };

        // Update text and note.
        item.text = updated_text;
        item.note = updated_note;
        item.modified_at = Timestamp::now();
        let reference_date = jiff::Zoned::now().date();
        let process_result =
            aglet.update_item_with(&item, SaveOptions::on(reference_date).without_semantic())?;

        // Apply when-date change.
        if let Some(new_when) = parsed_when {
            aglet.set_item_when_date(
                item_id,
                new_when,
                Some("manual:input_panel.edit".to_string()),
            )?;
        }

        // Apply recurrence rule change.
        if let Some(rule) = recurrence_rule {
            aglet.set_item_recurrence_rule(item_id, Some(rule))?;
        } else if !no_when_change && when_text.is_empty() {
            // Clearing the when field also clears recurrence.
            aglet.set_item_recurrence_rule(item_id, None)?;
        }

        // Apply suggestion decisions.
        let mut suggestion_accepted = 0usize;
        let mut suggestion_rejected = 0usize;
        for (suggestion, decision) in &pending_suggestions {
            match decision {
                SuggestionDecision::Accept => {
                    aglet.accept_classification_suggestion(suggestion.id)?;
                    suggestion_accepted += 1;
                }
                SuggestionDecision::Reject => {
                    aglet.reject_classification_suggestion(suggestion.id)?;
                    suggestion_rejected += 1;
                }
                SuggestionDecision::Pending => {}
            }
        }

        // Apply the inline category checklist diff (same effect as the full
        // picker: manual assign/unassign; rule-derived removals may be
        // re-applied by reprocessing, like everywhere else).
        for category_id in &categories_added {
            let _ = aglet.assign_item_manual(
                item_id,
                *category_id,
                Some("manual:input_panel.edit".to_string()),
            );
        }
        for category_id in &categories_removed {
            let _ = aglet.unassign_item_manual(item_id, *category_id);
        }
        for (category_id, value) in &numeric_changes {
            let _ = aglet.assign_item_numeric_manual(
                item_id,
                *category_id,
                *value,
                Some("manual:input_panel.edit".to_string()),
            );
        }

        self.push_undo(UndoEntry::ItemEdited {
            item_id,
            old_text: undo_old_text,
            old_note: undo_old_note,
        });
        self.refresh(aglet.store())?;
        self.set_item_selection_by_id(item_id);
        self.input_panel = None;
        self.mode = Mode::Normal;
        let mut status = "Item updated".to_string();
        if !categories_added.is_empty() || !categories_removed.is_empty() {
            let mut parts = Vec::new();
            if !categories_added.is_empty() {
                parts.push(format!("+{}", categories_added.len()));
            }
            if !categories_removed.is_empty() {
                parts.push(format!("-{}", categories_removed.len()));
            }
            status.push_str(&format!(" | Categories: {}", parts.join(" ")));
        }
        if !no_when_change {
            if when_text.is_empty() {
                status.push_str(" | When cleared");
            } else if let Some(Some(dt)) = parsed_when {
                status = format!("{status} | {}", when_saved_status(&when_text, dt));
            }
        }
        if suggestion_accepted + suggestion_rejected > 0 {
            status = format!(
                "{status} ({suggestion_accepted} accepted, {suggestion_rejected} rejected)"
            );
        }
        if let Some((suffix, show_review_hint)) =
            self.classification_feedback_for_saved_item(item_id, &process_result)
        {
            status = if show_review_hint {
                format!("{status} | {suffix}. Press C to review.")
            } else {
                format!("{status} | {suffix}.")
            };
        }
        self.status = status;
        // Submit background classification (Ollama) if enabled.
        let _ = self.submit_background_classification(aglet, item_id);
        Ok(())
    }

    /// Returns the mode to return to when a NameInput panel is canceled or completed.
    fn name_input_return_mode(&self) -> Mode {
        match self.name_input_context {
            Some(NameInputContext::ViewRename { picker_index, .. })
            | Some(NameInputContext::ViewClone { picker_index, .. }) => Mode::ViewPicker {
                index: picker_index,
            },
            Some(NameInputContext::NumericValueEdit) => Mode::Normal,
            Some(NameInputContext::WhenDateEdit) => Mode::Normal,
            Some(NameInputContext::CategoryCreate) => Mode::CategoryManager,
            Some(NameInputContext::OllamaBaseUrl)
            | Some(NameInputContext::OllamaModel)
            | Some(NameInputContext::OllamaTimeout)
            | Some(NameInputContext::OpenRouterModel)
            | Some(NameInputContext::OpenRouterTimeout)
            | Some(NameInputContext::OpenAiModel)
            | Some(NameInputContext::OpenAiTimeout) => Mode::GlobalSettings,
            None => Mode::Normal,
        }
    }

    pub(crate) fn parse_when_datetime_input_with_reference_date(
        input: &str,
        reference_date: Date,
    ) -> TuiResult<Option<(DateTime, Option<RecurrenceRule>)>> {
        use aglet_core::dates::DateParseResult;

        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }

        if let Ok(value) = trimmed.replace(' ', "T").parse::<DateTime>() {
            return Ok(Some((value, None)));
        }
        if let Ok(date_only) = trimmed.parse::<Date>() {
            return Ok(Some((date_only.at(0, 0, 0, 0), None)));
        }

        let parser = aglet_core::dates::BasicDateParser::default();
        if let Some(result) = parser.parse_with_recurrence(trimmed, reference_date) {
            return match result {
                DateParseResult::OneTime(parsed) => Ok(Some((parsed.datetime, None))),
                DateParseResult::Recurring { first_date, rule } => {
                    Ok(Some((first_date.datetime, Some(rule))))
                }
            };
        }

        Err(format!(
            "Could not parse '{}'. Try: today, tomorrow, next week, every monday, daily, YYYY-MM-DD",
            trimmed,
        ).into())
    }

    pub(crate) fn parse_when_datetime_input(
        input: &str,
    ) -> TuiResult<Option<(DateTime, Option<RecurrenceRule>)>> {
        Self::parse_when_datetime_input_with_reference_date(input, jiff::Zoned::now().date())
    }

    /// Save an InputPanel(NameInput) — dispatches on name_input_context.
    fn save_input_panel_name(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let input_text = self
            .input_panel
            .as_ref()
            .map(|p| p.text.trimmed().to_string())
            .unwrap_or_default();

        match self.name_input_context {
            Some(NameInputContext::ViewClone {
                view_id,
                picker_index,
            }) => {
                if input_text.is_empty() {
                    self.cancel_input_panel_with_status(input_panel::InputPanelKind::NameInput);
                    return Ok(());
                }
                let name = input_text.clone();
                if self
                    .views
                    .iter()
                    .any(|view| view.name.eq_ignore_ascii_case(&name))
                {
                    self.status = format!("View \"{name}\" already exists");
                    return Ok(());
                }
                self.input_panel = None;
                self.name_input_context = None;
                match aglet.store().clone_view(view_id, name.clone()) {
                    Ok(_cloned) => {
                        self.refresh(aglet.store())?;
                        self.set_view_selection_by_name(&name);
                        self.mode = Mode::ViewPicker {
                            index: self.view_index,
                        };
                        self.status = format!("Cloned view as '{name}'");
                    }
                    Err(err) => {
                        self.mode = Mode::ViewPicker {
                            index: picker_index,
                        };
                        self.status = format!("Clone failed: {err}");
                    }
                }
            }
            Some(NameInputContext::ViewRename {
                view_id,
                picker_index,
            }) => {
                if input_text.is_empty() {
                    self.cancel_input_panel_with_status(input_panel::InputPanelKind::NameInput);
                    return Ok(());
                }
                let name = input_text.clone();
                self.input_panel = None;
                self.name_input_context = None;
                self.mode = Mode::ViewPicker {
                    index: picker_index,
                };
                let Some(mut view) = self.views.iter().find(|v| v.id == view_id).cloned() else {
                    self.status = "View rename failed: selected view not found".to_string();
                    return Ok(());
                };
                if aglet_core::store::is_system_view_name(&view.name) {
                    self.status = format!("View rename failed: {} view is immutable", view.name);
                    return Ok(());
                }
                if view.name == name {
                    self.status = "View rename canceled (unchanged)".to_string();
                    return Ok(());
                }
                view.name = name.clone();
                match aglet.store().update_view(&view) {
                    Ok(()) => {
                        self.refresh(aglet.store())?;
                        self.set_view_selection_by_name(&name);
                        self.mode = Mode::ViewPicker {
                            index: self.view_index,
                        };
                        self.status = format!("Renamed view to {name}");
                    }
                    Err(err) => self.status = format!("View rename failed: {err}"),
                }
            }
            Some(NameInputContext::NumericValueEdit) => {
                let name = input_text;
                let Some(target) = self.numeric_edit_target.take() else {
                    self.input_panel = None;
                    self.name_input_context = None;
                    self.mode = Mode::Normal;
                    self.status = "Numeric edit: no target".to_string();
                    return Ok(());
                };

                if name.is_empty() {
                    self.input_panel = None;
                    self.name_input_context = None;
                    self.mode = Mode::Normal;
                    self.status = "Canceled".to_string();
                    return Ok(());
                }

                let normalized = name.replace(',', "");
                // Capture old numeric value for undo
                let old_numeric_value = self
                    .all_items
                    .iter()
                    .find(|i| i.id == target.item_id)
                    .and_then(|i| i.assignments.get(&target.category_id))
                    .and_then(|a| a.numeric_value);
                match normalized.parse::<rust_decimal::Decimal>() {
                    Ok(decimal_value) => {
                        match aglet.assign_item_numeric_manual(
                            target.item_id,
                            target.category_id,
                            decimal_value,
                            Some("manual:tui.numeric-edit".to_string()),
                        ) {
                            Ok(_result) => {
                                self.push_undo(UndoEntry::NumericValueSet {
                                    item_id: target.item_id,
                                    category_id: target.category_id,
                                    old_value: old_numeric_value,
                                });
                                self.refresh(aglet.store())?;
                                self.input_panel = None;
                                self.name_input_context = None;
                                self.mode = Mode::Normal;
                                self.status = format!("Set value to {}", decimal_value.normalize());
                            }
                            Err(err) => {
                                self.input_panel = None;
                                self.name_input_context = None;
                                self.mode = Mode::Normal;
                                self.status = format!("Numeric save failed: {err}");
                            }
                        }
                    }
                    Err(_) => {
                        // Keep the panel open so the user can fix the input.
                        self.numeric_edit_target = Some(target);
                        self.status = format!(
                            "Invalid number: '{}'. Edit the value or Esc to cancel.",
                            name
                        );
                        return Ok(());
                    }
                }
            }
            Some(NameInputContext::WhenDateEdit) => {
                let Some(target) = self.when_edit_target.take() else {
                    self.input_panel = None;
                    self.name_input_context = None;
                    self.mode = Mode::Normal;
                    self.status = "When edit: no target".to_string();
                    return Ok(());
                };

                let (parsed_when, inline_rule) = match Self::parse_when_datetime_input(&input_text)
                {
                    Ok(Some((dt, rule))) => (Some(dt), rule),
                    Ok(None) => (None, None),
                    Err(err) => {
                        self.when_edit_target = Some(target);
                        self.status = err.to_string();
                        return Ok(());
                    }
                };

                match aglet.set_item_when_date(
                    target.item_id,
                    parsed_when,
                    Some("manual:tui.when-edit".to_string()),
                ) {
                    Ok(_result) => {
                        // Apply recurrence rule if parsed from inline editor.
                        if inline_rule.is_some() || parsed_when.is_none() {
                            let _ = aglet.set_item_recurrence_rule(target.item_id, inline_rule);
                        }
                        self.refresh(aglet.store())?;
                        self.set_item_selection_by_id(target.item_id);
                        self.input_panel = None;
                        self.name_input_context = None;
                        self.mode = Mode::Normal;
                        self.status = match parsed_when {
                            Some(value) => {
                                format!("When set to {}", value.strftime("%Y-%m-%d %H:%M"))
                            }
                            None => "When cleared".to_string(),
                        };
                    }
                    Err(err) => {
                        self.input_panel = None;
                        self.name_input_context = None;
                        self.mode = Mode::Normal;
                        self.status = format!("When save failed: {err}");
                    }
                }
            }
            Some(NameInputContext::CategoryCreate) => {
                // Should not be reached — CategoryCreate has its own save function
                self.input_panel = None;
                self.name_input_context = None;
                self.mode = Mode::CategoryManager;
                self.status = "Unexpected save dispatch for CategoryCreate".to_string();
            }
            Some(NameInputContext::OllamaBaseUrl) => {
                if input_text.is_empty() {
                    self.status = "Ollama base URL cannot be empty".to_string();
                    return Ok(());
                }
                let mut config = self.classification.ui.config.clone();
                config.ollama.base_url = input_text.clone();
                aglet.store().set_classification_config(&config)?;
                self.refresh(aglet.store())?;
                self.input_panel = None;
                self.name_input_context = None;
                self.mode = Mode::GlobalSettings;
                self.status = format!("Ollama base URL set to '{}'", input_text);
            }
            Some(NameInputContext::OllamaModel) => {
                if input_text.is_empty() {
                    self.status = "Ollama model cannot be empty".to_string();
                    return Ok(());
                }
                let mut config = self.classification.ui.config.clone();
                config.ollama.model = input_text.clone();
                aglet.store().set_classification_config(&config)?;
                self.refresh(aglet.store())?;
                self.input_panel = None;
                self.name_input_context = None;
                self.mode = Mode::GlobalSettings;
                self.status = format!("Ollama model set to '{}'", input_text);
            }
            Some(NameInputContext::OllamaTimeout) => {
                let Ok(secs) = input_text.trim().parse::<u64>() else {
                    self.status = "Timeout must be a positive integer (seconds)".to_string();
                    return Ok(());
                };
                if secs == 0 {
                    self.status = "Timeout must be at least 1 second".to_string();
                    return Ok(());
                }
                let mut config = self.classification.ui.config.clone();
                config.ollama.timeout_secs = secs;
                aglet.store().set_classification_config(&config)?;
                self.refresh(aglet.store())?;
                self.input_panel = None;
                self.name_input_context = None;
                self.mode = Mode::GlobalSettings;
                self.status = format!("Ollama timeout set to {secs}s");
            }
            Some(NameInputContext::OpenRouterModel) => {
                if input_text.is_empty() {
                    self.status = "OpenRouter model cannot be empty".to_string();
                    return Ok(());
                }
                let mut config = self.classification.ui.config.clone();
                config.openrouter.model = input_text.clone();
                aglet.store().set_classification_config(&config)?;
                self.refresh(aglet.store())?;
                self.input_panel = None;
                self.name_input_context = None;
                self.mode = Mode::GlobalSettings;
                self.status = format!("OpenRouter model set to '{}'", input_text);
            }
            Some(NameInputContext::OpenRouterTimeout) => {
                let Ok(secs) = input_text.trim().parse::<u64>() else {
                    self.status = "Timeout must be a positive integer (seconds)".to_string();
                    return Ok(());
                };
                if secs == 0 {
                    self.status = "Timeout must be at least 1 second".to_string();
                    return Ok(());
                }
                let mut config = self.classification.ui.config.clone();
                config.openrouter.timeout_secs = secs;
                aglet.store().set_classification_config(&config)?;
                self.refresh(aglet.store())?;
                self.input_panel = None;
                self.name_input_context = None;
                self.mode = Mode::GlobalSettings;
                self.status = format!("OpenRouter timeout set to {secs}s");
            }
            Some(NameInputContext::OpenAiModel) => {
                if input_text.is_empty() {
                    self.status = "OpenAI model cannot be empty".to_string();
                    return Ok(());
                }
                let mut config = self.classification.ui.config.clone();
                config.openai.model = input_text.clone();
                aglet.store().set_classification_config(&config)?;
                self.refresh(aglet.store())?;
                self.input_panel = None;
                self.name_input_context = None;
                self.mode = Mode::GlobalSettings;
                self.status = format!("OpenAI model set to '{}'", input_text);
            }
            Some(NameInputContext::OpenAiTimeout) => {
                let Ok(secs) = input_text.trim().parse::<u64>() else {
                    self.status = "Timeout must be a positive integer (seconds)".to_string();
                    return Ok(());
                };
                if secs == 0 {
                    self.status = "Timeout must be at least 1 second".to_string();
                    return Ok(());
                }
                let mut config = self.classification.ui.config.clone();
                config.openai.timeout_secs = secs;
                aglet.store().set_classification_config(&config)?;
                self.refresh(aglet.store())?;
                self.input_panel = None;
                self.name_input_context = None;
                self.mode = Mode::GlobalSettings;
                self.status = format!("OpenAI timeout set to {secs}s");
            }
            None => {
                self.input_panel = None;
                self.name_input_context = None;
                self.mode = Mode::Normal;
                self.status = "NameInput save: no context".to_string();
            }
        }
        Ok(())
    }

    /// Save an InputPanel(CategoryCreate) — creates a new category.
    fn save_input_panel_category_create(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(panel) = &self.input_panel else {
            self.mode = self.name_input_return_mode();
            self.name_input_context = None;
            return Ok(());
        };
        let name = panel.text.trimmed().to_string();
        if name.is_empty() {
            self.cancel_input_panel_with_status(input_panel::InputPanelKind::CategoryCreate);
            return Ok(());
        }
        if is_reserved_category_name(&name) {
            self.status = format!(
                "Cannot create reserved category '{}'. Use a different name.",
                name
            );
            return Ok(());
        }
        if self.category_name_exists_elsewhere(&name, None) {
            self.status = format!(
                "Category '{}' already exists. Cannot create duplicate.",
                name
            );
            return Ok(());
        }

        let parent_id = panel.parent_id;
        let value_kind = panel.value_kind;
        let parent_label = panel.parent_label.clone();
        let kind_label = match value_kind {
            CategoryValueKind::Tag => "tag",
            CategoryValueKind::Numeric => "numeric",
        };

        let mut category = Category::new(name.clone());
        category.enable_implicit_string = true;
        category.parent = parent_id;
        category.value_kind = value_kind;

        match aglet.create_category(&category) {
            Ok(result) => {
                self.refresh(aglet.store())?;
                self.set_category_selection_by_id(category.id);
                self.input_panel = None;
                self.set_category_manager_inline_action(None);
                self.name_input_context = None;
                self.mode = Mode::CategoryManager;
                self.status = format!(
                    "Created {kind_label} category {name} under {parent_label} (processed_items={}, affected_items={})",
                    result.processed_items, result.affected_items
                );
            }
            Err(err) => {
                self.status = format!("Create failed: {err}");
            }
        }
        Ok(())
    }
}
