use super::board::exclusive_siblings_to_clear;
use crate::text_buffer::TextBuffer;
use crate::*;
use aglet_core::model::RecurrenceRule;
use input_panel::{InputPanelAction, InputPanelFocus, InputPanelKind};

#[derive(Clone)]
pub(crate) struct InputPanelCategorySelection {
    pub(crate) row_index: usize,
    pub(crate) row: CategoryListRow,
}

impl App {
    fn cancel_input_panel_with_status(&mut self, kind: InputPanelKind) {
        self.input_panel = None;
        if kind.is_item_editor() {
            self.mode = Mode::Normal;
        } else {
            self.mode = self.name_input_return_mode();
            self.name_input_context = None;
            self.numeric_edit_target = None;
            self.when_edit_target = None;
        }
        self.status = "Canceled".to_string();
    }

    /// Kind of the open panel (`AddItem` when none is open).
    fn input_panel_kind(&self) -> InputPanelKind {
        self.input_panel
            .as_ref()
            .map_or(InputPanelKind::AddItem, |panel| panel.kind)
    }

    /// Saves the open panel with the save function for its kind.
    fn save_input_panel(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        match self.input_panel_kind() {
            InputPanelKind::AddItem => self.save_input_panel_add(aglet),
            InputPanelKind::EditItem => self.save_input_panel_edit(aglet),
            InputPanelKind::CategoryCreate => self.save_input_panel_category_create(aglet),
            _ => self.save_input_panel_name(aglet),
        }
    }

    fn handle_input_panel_discard_confirm_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        match key.code {
            KeyCode::Char('y') => self.save_input_panel(aglet)?,
            KeyCode::Char('n') => self.cancel_input_panel_with_status(self.input_panel_kind()),
            // Keep editing: clear confirm flag
            KeyCode::Esc => {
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
        // Hide reserved categories in AddItem/EditItem panels
        let hide_reserved = panel.kind.is_item_editor();
        let rows: Vec<usize> = self
            .category_rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !(hide_reserved && row.is_reserved))
            .map(|(idx, _)| idx)
            .collect();
        self.filter_category_row_indices_by_query(rows, panel.category_filter.text().trim())
    }

    pub(crate) fn input_panel_visible_category_row_indices(&self) -> Vec<usize> {
        self.input_panel
            .as_ref()
            .map(|panel| self.input_panel_visible_category_row_indices_for(panel))
            .unwrap_or_default()
    }

    /// Suggestions plus visible category rows: the categories pane's cursor range.
    fn input_panel_category_total_len(&self) -> usize {
        self.input_panel.as_ref().map_or(0, |panel| {
            panel.pending_suggestions.len()
                + self
                    .input_panel_visible_category_row_indices_for(panel)
                    .len()
        })
    }

    pub(crate) fn input_panel_selected_category_row_for(
        &self,
        panel: &input_panel::InputPanel,
    ) -> Option<InputPanelCategorySelection> {
        // Suggestions occupy indices 0..suggestion_len; categories start at suggestion_len.
        let visible_index = panel
            .category_cursor
            .checked_sub(panel.pending_suggestions.len())?;
        let row_index = *self
            .input_panel_visible_category_row_indices_for(panel)
            .get(visible_index)?;
        let row = self.category_rows.get(row_index)?.clone();
        Some(InputPanelCategorySelection { row_index, row })
    }

    pub(crate) fn input_panel_selected_category_row(&self) -> Option<InputPanelCategorySelection> {
        self.input_panel
            .as_ref()
            .and_then(|panel| self.input_panel_selected_category_row_for(panel))
    }

    fn clamp_input_panel_category_cursor(&mut self) {
        let total_len = self.input_panel_category_total_len();
        if let Some(panel) = &mut self.input_panel {
            panel.category_cursor = panel.category_cursor.min(total_len.saturating_sub(1));
        }
    }

    fn handle_input_panel_category_filter_key(&mut self, key: KeyEvent) -> bool {
        let Some(panel) = self.input_panel.as_mut() else {
            return false;
        };
        if panel.kind != InputPanelKind::AddItem || panel.focus != InputPanelFocus::Categories {
            return false;
        }
        let status = match key.code {
            KeyCode::Char('/') => {
                panel.category_filter_editing = true;
                "Type to filter categories, Enter to keep filter, Esc done"
            }
            _ if !panel.category_filter_editing => return false,
            KeyCode::Enter => {
                panel.category_filter_editing = false;
                "Category filter applied"
            }
            KeyCode::Esc => {
                panel.category_filter_editing = false;
                "Category filter exited"
            }
            KeyCode::Tab | KeyCode::BackTab => {
                panel.category_filter_editing = false;
                return false;
            }
            _ => {
                if panel.category_filter.handle_key_event(key, false) {
                    self.clamp_input_panel_category_cursor();
                    let matches = self.input_panel_visible_category_row_indices().len();
                    self.status = format!("Category filter matches: {matches}");
                }
                return true;
            }
        };
        self.status = status.to_string();
        true
    }

    /// Resolves category IDs to display names, sorted case-insensitively.
    fn sorted_category_names(&self, ids: &HashSet<CategoryId>) -> Vec<String> {
        let names = category_name_map(&self.categories);
        let mut resolved: Vec<String> =
            ids.iter().filter_map(|id| names.get(id).cloned()).collect();
        resolved.sort_by_key(|name| name.to_ascii_lowercase());
        resolved
    }

    /// Categories a slot assigns to items added in it (`on_insert_assign`).
    fn slot_on_insert_assign(&self, context: &SlotContext) -> HashSet<CategoryId> {
        match context {
            SlotContext::GeneratedSection {
                on_insert_assign, ..
            } => on_insert_assign.clone(),
            SlotContext::Section { section_index } => self
                .current_view()
                .and_then(|view| view.sections.get(*section_index))
                .map(|section| section.on_insert_assign.clone())
                .unwrap_or_default(),
            SlotContext::Unmatched => HashSet::new(),
        }
    }

    /// Open an InputPanel for adding a new item in the current section.
    pub(crate) fn open_input_panel_add_item(&mut self) {
        let (section_title, on_insert_assign) = self
            .current_slot()
            .map(|slot| {
                (
                    slot.title.clone(),
                    self.slot_on_insert_assign(&slot.context),
                )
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
            panel.when_buffer = TextBuffer::new(date_str.clone());
            panel.original_when = date_str;
        }

        self.input_panel = Some(panel);
        self.mode = Mode::InputPanel;
        self.status = "Add item: type text, Tab for note/categories, Esc to close".to_string();
    }

    /// Open an InputPanel for editing the currently selected item.
    pub(crate) fn open_input_panel_edit_item(&mut self) {
        let Some(item) = self.selected_item() else {
            self.status = "No selected item to edit".to_string();
            return;
        };
        // Collect all assigned category IDs for the draft so Edit view
        // mirrors Assign/Column picker check states (manual + derived).
        let categories = item.assignments.keys().copied().collect();
        // Collect numeric buffers and originals for assigned numeric categories.
        let mut numeric_buffers = HashMap::new();
        let mut numeric_originals = HashMap::new();
        for (cat_id, assignment) in &item.assignments {
            if self
                .categories
                .iter()
                .any(|c| c.id == *cat_id && c.value_kind == CategoryValueKind::Numeric)
            {
                let value = assignment.numeric_value;
                let text = value.map(|v| v.normalize().to_string());
                numeric_buffers.insert(*cat_id, TextBuffer::new(text.unwrap_or_default()));
                numeric_originals.insert(*cat_id, value);
            }
        }
        let item_id = item.id;
        let mut panel = input_panel::InputPanel::new_edit_item(
            item_id,
            item.text.clone(),
            item.note.clone().unwrap_or_default(),
            item.when_date
                .map(aglet_core::dates::format_human_datetime)
                .unwrap_or_default(),
            categories,
            numeric_buffers,
            numeric_originals,
        );
        panel.parsed_recurrence_rule = item.recurrence_rule.clone();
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
    }

    fn recalculate_input_panel_when(&mut self) -> TuiResult<bool> {
        let Some(panel) = self.input_panel.as_mut() else {
            return Ok(false);
        };
        if !panel.kind.is_item_editor() || panel.focus != InputPanelFocus::When {
            return Ok(false);
        }

        let raw = panel.when_buffer.trimmed().to_string();
        match Self::parse_when_datetime_input(&raw) {
            Ok(Some((dt, rule))) => {
                let normalized = dt.strftime("%Y-%m-%d %H:%M").to_string();
                // If the user typed new text (not the already-normalized value),
                // always update the rule — including clearing it when the new
                // input is a plain one-time date like "tomorrow at 2pm".
                // Only preserve the existing rule when re-parsing the normalized
                // buffer itself (second Tab/Enter on the same value).
                if rule.is_some() || raw != normalized {
                    panel.parsed_recurrence_rule = rule;
                }
                panel.when_buffer.set(normalized.clone());
                let rule_display = panel
                    .parsed_recurrence_rule
                    .as_ref()
                    .map(|r| format!(" ({})", r.display()));
                self.status = format!(
                    "When set to {normalized}{}",
                    rule_display.unwrap_or_default()
                );
                Ok(true)
            }
            // Only an empty buffer parses to nothing.
            Ok(None) => {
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
        self.input_panel.as_ref().is_some_and(|panel| {
            panel.focus == InputPanelFocus::Categories
                && self
                    .input_panel_selected_category_row()
                    .is_some_and(|selection| {
                        panel.categories.contains(&selection.row.id)
                            && selection.row.value_kind == CategoryValueKind::Numeric
                    })
        })
    }

    /// Handle a key event while in Mode::InputPanel.
    pub(crate) fn handle_input_panel_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        let Some(panel) = &self.input_panel else {
            self.mode = Mode::Normal;
            self.status = "InputPanel error: no panel state".to_string();
            return Ok(false);
        };
        let (kind, focus, filter_editing) =
            (panel.kind, panel.focus, panel.category_filter_editing);
        let in_text_field = matches!(
            focus,
            InputPanelFocus::Text | InputPanelFocus::Note | InputPanelFocus::When
        );

        if kind == InputPanelKind::EditItem && panel.details_popup_open {
            let last_line = self
                .input_panel_edit_details_line_count(panel)
                .saturating_sub(1);
            let panel = self
                .input_panel
                .as_mut()
                .expect("input panel checked above");
            let scroll = panel.details_scroll;
            match code {
                KeyCode::Char('i' | 'I') | KeyCode::Esc => {
                    panel.details_popup_open = false;
                    self.status = "Closed item details".to_string();
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    panel.details_scroll = scroll.saturating_add(1).min(last_line)
                }
                KeyCode::Up | KeyCode::Char('k') => panel.details_scroll = scroll.saturating_sub(1),
                KeyCode::PageDown => panel.details_scroll = scroll.saturating_add(8).min(last_line),
                KeyCode::PageUp => panel.details_scroll = scroll.saturating_sub(8),
                KeyCode::Home => panel.details_scroll = 0,
                KeyCode::End => panel.details_scroll = last_line,
                _ => {}
            }
            return Ok(false);
        }

        // Ctrl+G: open the focused text buffer in $EDITOR.
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(code, KeyCode::Char('g' | 'G'))
            && (kind.is_item_editor() || focus == InputPanelFocus::Text)
        {
            self.transient.pending_external_edit = Some(if focus == InputPanelFocus::Note {
                ExternalEditorTarget::Note
            } else {
                ExternalEditorTarget::Text
            });
            return Ok(false);
        }

        if matches!(code, KeyCode::Char('i' | 'I'))
            && kind == InputPanelKind::EditItem
            && !filter_editing
            && !in_text_field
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
        if code == KeyCode::Char('a')
            && kind == InputPanelKind::EditItem
            && focus == InputPanelFocus::Categories
            && !filter_editing
        {
            self.open_item_assign_from_edit_panel(aglet);
            return Ok(false);
        }

        if self.handle_input_panel_category_filter_key(key) {
            return Ok(false);
        }

        if focus == InputPanelFocus::When && kind.is_item_editor() {
            match code {
                KeyCode::Enter => {
                    self.recalculate_input_panel_when()?;
                    return Ok(false);
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    if self.recalculate_input_panel_when()? {
                        if let Some(panel) = &mut self.input_panel {
                            if code == KeyCode::Tab {
                                panel.cycle_focus_forward();
                            } else {
                                panel.cycle_focus_backward();
                            }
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
        let action = self
            .input_panel
            .as_mut()
            .expect("input panel checked above")
            .handle_key_event(key, current_row_is_assigned_numeric);

        match action {
            InputPanelAction::Save => self.save_input_panel(aglet)?,
            InputPanelAction::Cancel => {
                let kind = self.input_panel_kind();
                // Complex editors dirty-confirm if changes exist; simple
                // single-field editors cancel immediately.
                if kind.is_item_editor() && self.input_panel.as_ref().is_some_and(|p| p.is_dirty())
                {
                    if let Some(panel) = &mut self.input_panel {
                        panel.discard_confirm = true;
                    }
                    self.status = "Save changes? y:save  n:discard  Esc:keep editing".to_string();
                } else {
                    self.cancel_input_panel_with_status(kind);
                }
            }
            InputPanelAction::ToggleCategory => self.toggle_input_panel_category_at_cursor(),
            InputPanelAction::MoveCategoryCursor(delta) => {
                let len = self.input_panel_category_total_len() as i64;
                if let Some(panel) = self.input_panel.as_mut().filter(|_| len > 0) {
                    let next = (panel.category_cursor as i64 + delta as i64).rem_euclid(len);
                    panel.category_cursor = next as usize;
                }
            }
            InputPanelAction::Handled => {
                // On an assigned numeric row, route the key to its value buffer.
                if current_row_is_assigned_numeric {
                    let cat_id = self.input_panel_selected_category_row().map(|s| s.row.id);
                    if let Some(buf) = cat_id
                        .and_then(|id| self.input_panel.as_mut()?.numeric_buffers.get_mut(&id))
                    {
                        buf.handle_key_event(key, false);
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
                    let (value_kind, label) = match panel.value_kind {
                        CategoryValueKind::Tag => (CategoryValueKind::Numeric, "Numeric"),
                        CategoryValueKind::Numeric => (CategoryValueKind::Tag, "Tag"),
                    };
                    panel.value_kind = value_kind;
                    self.status = format!("Type set to {label}");
                }
            }
            InputPanelAction::FocusNext
            | InputPanelAction::FocusPrev
            | InputPanelAction::Unhandled => {}
        }
        if let Some(panel) = &mut self.input_panel {
            if panel.focus != InputPanelFocus::Categories {
                panel.category_filter_editing = false;
            }
        }
        Ok(false)
    }

    /// Space/Enter in the categories pane: cycle the decision of the
    /// suggestion under the cursor, or toggle the category row under it.
    fn toggle_input_panel_category_at_cursor(&mut self) {
        let selection = self.input_panel_selected_category_row();
        let Some(panel) = self.input_panel.as_mut() else {
            return;
        };
        // Suggestions occupy indices 0..suggestion_len; categories start after.
        if let Some(entry) = panel.pending_suggestions.get_mut(panel.category_cursor) {
            // Toggle suggestion decision: Pending → Accept → Reject → Pending
            entry.1 = entry.1.next();
            let cat_names = category_name_map(&self.categories);
            let cat_name = candidate_assignment_label(&entry.0.assignment, &cat_names);
            let decision = match entry.1 {
                SuggestionDecision::Pending => "pending",
                SuggestionDecision::Accept => "accept",
                SuggestionDecision::Reject => "reject",
            };
            self.status = format!("Suggestion '{cat_name}': {decision}");
            return;
        }
        let Some(InputPanelCategorySelection { row_index, row }) = selection else {
            return;
        };
        if row.is_reserved {
            self.status = format!("'{}' cannot be assigned here", row.name);
            return;
        }
        let is_adding = !panel.categories.contains(&row.id);
        // If adding into an exclusive parent group, clear siblings first.
        if is_adding {
            for sibling_id in exclusive_siblings_to_clear(&self.category_rows, row_index) {
                panel.categories.remove(&sibling_id);
                panel.numeric_buffers.remove(&sibling_id);
            }
        }
        panel.toggle_category(row.id);
        // Manage numeric buffer — keep buffer on toggle-off
        // so the value is preserved if user toggles back on.
        if is_adding && row.value_kind == CategoryValueKind::Numeric {
            panel
                .numeric_buffers
                .entry(row.id)
                .or_insert_with(TextBuffer::empty);
        }
        self.status = format!(
            "Category '{}' toggled — {} selected",
            row.name,
            panel.categories.len()
        );
    }

    /// Appends the classification follow-up for a just-saved item to `status`.
    fn with_classification_feedback(
        &mut self,
        status: String,
        item_id: ItemId,
        result: &aglet_core::engine::ProcessItemResult,
    ) -> String {
        match self.classification_feedback_for_saved_item(item_id, result) {
            Some((suffix, true)) => format!("{status} | {suffix}. Press C to review."),
            Some((suffix, false)) => format!("{status} | {suffix}."),
            None => status,
        }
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
            self.cancel_input_panel_with_status(InputPanelKind::AddItem);
            return Ok(());
        }
        let note = Some(panel.note.trimmed().to_string()).filter(|note| !note.is_empty());
        let when_text = panel.when_buffer.trimmed().to_string();
        let origin = || Some("manual:input_panel.add".to_string());

        // Create item (applies on_insert_assign via insert_into_context).
        let item = Item::new(text.clone());
        let reference_date = jiff::Zoned::now().date();
        let mut process_result =
            aglet.create_item_with(&item, SaveOptions::on(reference_date).without_semantic())?;

        // Parse and apply when-date + recurrence from panel buffer.
        let mut when_parse_error = None;
        match Self::parse_when_datetime_input(&when_text) {
            Ok(Some((dt, parsed_rule))) => {
                aglet.set_item_when_date(item.id, Some(dt), origin())?;
                // Prefer rule from recalculate (Tab/Enter) over re-parse,
                // but fall back to re-parse for direct-save (capital S).
                if let Some(rule) = panel.parsed_recurrence_rule.clone().or(parsed_rule) {
                    aglet.set_item_recurrence_rule(item.id, Some(rule))?;
                }
            }
            Ok(None) => {}
            // Buffer wasn't normalized (user never Tab'd out of When).
            // Item was already created; skip the when-date but report it.
            Err(e) => when_parse_error = Some(format!("When not saved: {e}")),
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

        // Assign explicitly selected categories, then numeric values for
        // assigned numeric categories.
        for cat_id in &panel.categories {
            let _ = aglet.assign_item_manual(item.id, *cat_id, origin());
        }
        for (cat_id, buf) in &panel.numeric_buffers {
            if let Ok(val) = buf
                .trimmed()
                .replace(',', "")
                .parse::<rust_decimal::Decimal>()
            {
                let _ = aglet.assign_item_numeric_manual(item.id, *cat_id, val, origin());
            }
        }

        // Insert into section context (applies on_insert_assign rules).
        // Skip for datebook views: items land in sections by when_date, not
        // category assignment, and datebook views have no manual sections.
        let mut auto_assigned_names = Vec::new();
        if let Some(view) = self
            .current_view()
            .filter(|view| view.datebook_config.is_none())
            .cloned()
        {
            if let Some(context) = self.current_slot().map(|slot| slot.context.clone()) {
                auto_assigned_names =
                    self.sorted_category_names(&self.slot_on_insert_assign(&context));
                self.insert_into_context(aglet, item.id, &view, &context)?;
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
        let mut status =
            add_capture_status_message(created.when_date, &when_text, &unknown_hashtags);
        if let Some(when_error) = when_parse_error {
            status = format!("{status} | {when_error}");
        }
        if !auto_assigned_names.is_empty() {
            status = format!(
                "{status} | Auto-assigned: {}",
                auto_assigned_names.join(", ")
            );
        }
        self.status = self.with_classification_feedback(status, item.id, &process_result);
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
        let updated_note =
            (!panel.note.trimmed().is_empty()).then(|| panel.note.text().to_string());
        let mut item = aglet.store().get_item(item_id)?;
        let when_text = panel.when_buffer.trimmed().to_string();
        let when_changed = when_text != panel.original_when;
        let pending_suggestions = panel.pending_suggestions.clone();
        let (categories_added, categories_removed) = panel.category_changes();
        let numeric_changes = panel.numeric_value_changes();

        if item.text == updated_text
            && item.note == updated_note
            && !when_changed
            && pending_suggestions
                .iter()
                .all(|(_, d)| *d == SuggestionDecision::Pending)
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
        let (parsed_when, recurrence_rule) = if when_changed {
            match Self::parse_when_datetime_input(&when_text) {
                // Prefer rule from recalculate (Tab/Enter) over re-parse,
                // but fall back to re-parse for direct-save (capital S).
                Ok(Some((dt, parsed_rule))) => {
                    (Some(Some(dt)), panel_recurrence_rule.or(parsed_rule))
                }
                // Empty input clears the when date and recurrence.
                Ok(None) => (Some(None), None),
                Err(e) => {
                    self.status = format!("Could not parse when date: {e}");
                    return Ok(());
                }
            }
        } else {
            // When text unchanged, but recurrence may have been set via
            // recalculate_input_panel_when (e.g., "every monday" normalized to
            // the same date the item already had).
            (None, panel_recurrence_rule)
        };

        // Update text and note.
        let undo_old_text = std::mem::replace(&mut item.text, updated_text);
        let undo_old_note = std::mem::replace(&mut item.note, updated_note);
        item.modified_at = Timestamp::now();
        let reference_date = jiff::Zoned::now().date();
        let process_result =
            aglet.update_item_with(&item, SaveOptions::on(reference_date).without_semantic())?;
        let origin = || Some("manual:input_panel.edit".to_string());

        // Apply when-date change.
        if let Some(new_when) = parsed_when {
            aglet.set_item_when_date(item_id, new_when, origin())?;
        }

        // Apply recurrence rule change.
        if let Some(rule) = recurrence_rule {
            aglet.set_item_recurrence_rule(item_id, Some(rule))?;
        } else if when_changed && when_text.is_empty() {
            // Clearing the when field also clears recurrence.
            aglet.set_item_recurrence_rule(item_id, None)?;
        }

        // Apply suggestion decisions.
        let (mut suggestion_accepted, mut suggestion_rejected) = (0usize, 0usize);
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
            let _ = aglet.assign_item_manual(item_id, *category_id, origin());
        }
        for category_id in &categories_removed {
            let _ = aglet.unassign_item_manual(item_id, *category_id);
        }
        for (category_id, value) in &numeric_changes {
            let _ = aglet.assign_item_numeric_manual(item_id, *category_id, *value, origin());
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
        let category_counts: Vec<String> = [("+", &categories_added), ("-", &categories_removed)]
            .into_iter()
            .filter(|(_, ids)| !ids.is_empty())
            .map(|(sign, ids)| format!("{sign}{}", ids.len()))
            .collect();
        if !category_counts.is_empty() {
            status.push_str(&format!(" | Categories: {}", category_counts.join(" ")));
        }
        if when_changed {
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
        self.status = self.with_classification_feedback(status, item_id, &process_result);
        // Submit background classification (Ollama) if enabled.
        let _ = self.submit_background_classification(aglet, item_id);
        Ok(())
    }

    /// Returns the mode to return to when a NameInput panel is canceled or completed.
    fn name_input_return_mode(&self) -> Mode {
        use NameInputContext::*;
        match self.name_input_context {
            Some(ViewRename { picker_index, .. } | ViewClone { picker_index, .. }) => {
                Mode::ViewPicker {
                    index: picker_index,
                }
            }
            Some(CategoryCreate) => Mode::CategoryManager,
            Some(
                OllamaBaseUrl | OllamaModel | OllamaTimeout | OpenRouterModel | OpenRouterTimeout
                | OpenAiModel | OpenAiTimeout,
            ) => Mode::GlobalSettings,
            Some(NumericValueEdit | WhenDateEdit) | None => Mode::Normal,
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
        match parser.parse_with_recurrence(trimmed, reference_date) {
            Some(DateParseResult::OneTime(parsed)) => Ok(Some((parsed.datetime, None))),
            Some(DateParseResult::Recurring { first_date, rule }) => {
                Ok(Some((first_date.datetime, Some(rule))))
            }
            None => Err(format!(
                "Could not parse '{trimmed}'. Try: today, tomorrow, next week, every monday, daily, YYYY-MM-DD",
            )
            .into()),
        }
    }

    pub(crate) fn parse_when_datetime_input(
        input: &str,
    ) -> TuiResult<Option<(DateTime, Option<RecurrenceRule>)>> {
        Self::parse_when_datetime_input_with_reference_date(input, jiff::Zoned::now().date())
    }

    /// Closes a name-input panel, returning to `mode` with `status`.
    fn finish_name_input(&mut self, mode: Mode, status: impl Into<String>) {
        self.input_panel = None;
        self.name_input_context = None;
        self.mode = mode;
        self.status = status.into();
    }

    /// After a view clone/rename: reload, select view `name`, and show it in the picker.
    fn reopen_view_picker_at(
        &mut self,
        aglet: &Aglet<'_>,
        name: &str,
        status: String,
    ) -> TuiResult<()> {
        self.refresh(aglet.store())?;
        self.set_view_selection_by_name(name);
        self.mode = Mode::ViewPicker {
            index: self.view_index,
        };
        self.status = status;
        Ok(())
    }

    /// Save an InputPanel(NameInput) — dispatches on name_input_context.
    fn save_input_panel_name(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        use NameInputContext::*;
        let input_text = self
            .input_panel
            .as_ref()
            .map(|p| p.text.trimmed().to_string())
            .unwrap_or_default();
        let view_context = matches!(
            self.name_input_context,
            Some(ViewClone { .. } | ViewRename { .. })
        );
        if view_context && input_text.is_empty() {
            self.cancel_input_panel_with_status(InputPanelKind::NameInput);
            return Ok(());
        }

        match self.name_input_context {
            Some(ViewClone {
                view_id,
                picker_index,
            }) => {
                let name = input_text;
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
                        let status = format!("Cloned view as '{name}'");
                        self.reopen_view_picker_at(aglet, &name, status)?;
                    }
                    Err(err) => {
                        self.mode = Mode::ViewPicker {
                            index: picker_index,
                        };
                        self.status = format!("Clone failed: {err}");
                    }
                }
            }
            Some(ViewRename {
                view_id,
                picker_index,
            }) => {
                let name = input_text;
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
                        let status = format!("Renamed view to {name}");
                        self.reopen_view_picker_at(aglet, &name, status)?;
                    }
                    Err(err) => self.status = format!("View rename failed: {err}"),
                }
            }
            Some(NumericValueEdit) => {
                let Some(target) = self.numeric_edit_target.take() else {
                    self.finish_name_input(Mode::Normal, "Numeric edit: no target");
                    return Ok(());
                };
                if input_text.is_empty() {
                    self.finish_name_input(Mode::Normal, "Canceled");
                    return Ok(());
                }
                let Ok(decimal_value) =
                    input_text.replace(',', "").parse::<rust_decimal::Decimal>()
                else {
                    // Keep the panel open so the user can fix the input.
                    self.numeric_edit_target = Some(target);
                    self.status =
                        format!("Invalid number: '{input_text}'. Edit the value or Esc to cancel.");
                    return Ok(());
                };
                // Capture old numeric value for undo
                let old_value = self
                    .all_items
                    .iter()
                    .find(|i| i.id == target.item_id)
                    .and_then(|i| i.assignments.get(&target.category_id))
                    .and_then(|a| a.numeric_value);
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
                            old_value,
                        });
                        self.refresh(aglet.store())?;
                        let status = format!("Set value to {}", decimal_value.normalize());
                        self.finish_name_input(Mode::Normal, status);
                    }
                    Err(err) => {
                        self.finish_name_input(Mode::Normal, format!("Numeric save failed: {err}"))
                    }
                }
            }
            Some(WhenDateEdit) => {
                let Some(target) = self.when_edit_target.take() else {
                    self.finish_name_input(Mode::Normal, "When edit: no target");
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
                        let status = match parsed_when {
                            Some(value) => {
                                format!("When set to {}", value.strftime("%Y-%m-%d %H:%M"))
                            }
                            None => "When cleared".to_string(),
                        };
                        self.finish_name_input(Mode::Normal, status);
                    }
                    Err(err) => {
                        self.finish_name_input(Mode::Normal, format!("When save failed: {err}"))
                    }
                }
            }
            // Should not be reached — CategoryCreate has its own save function
            Some(CategoryCreate) => self.finish_name_input(
                Mode::CategoryManager,
                "Unexpected save dispatch for CategoryCreate",
            ),
            Some(context @ (OllamaBaseUrl | OllamaModel | OpenRouterModel | OpenAiModel)) => {
                let mut config = self.classification.ui.config.clone();
                let (label, field) = match context {
                    OllamaBaseUrl => ("Ollama base URL", &mut config.ollama.base_url),
                    OllamaModel => ("Ollama model", &mut config.ollama.model),
                    OpenRouterModel => ("OpenRouter model", &mut config.openrouter.model),
                    _ => ("OpenAI model", &mut config.openai.model),
                };
                if input_text.is_empty() {
                    self.status = format!("{label} cannot be empty");
                    return Ok(());
                }
                *field = input_text.clone();
                let status = format!("{label} set to '{input_text}'");
                aglet.store().set_classification_config(&config)?;
                self.refresh(aglet.store())?;
                self.finish_name_input(Mode::GlobalSettings, status);
            }
            Some(context @ (OllamaTimeout | OpenRouterTimeout | OpenAiTimeout)) => {
                let mut config = self.classification.ui.config.clone();
                let (label, field) = match context {
                    OllamaTimeout => ("Ollama", &mut config.ollama.timeout_secs),
                    OpenRouterTimeout => ("OpenRouter", &mut config.openrouter.timeout_secs),
                    _ => ("OpenAI", &mut config.openai.timeout_secs),
                };
                let Ok(secs) = input_text.trim().parse::<u64>() else {
                    self.status = "Timeout must be a positive integer (seconds)".to_string();
                    return Ok(());
                };
                if secs == 0 {
                    self.status = "Timeout must be at least 1 second".to_string();
                    return Ok(());
                }
                *field = secs;
                let status = format!("{label} timeout set to {secs}s");
                aglet.store().set_classification_config(&config)?;
                self.refresh(aglet.store())?;
                self.finish_name_input(Mode::GlobalSettings, status);
            }
            None => self.finish_name_input(Mode::Normal, "NameInput save: no context"),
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
            self.cancel_input_panel_with_status(InputPanelKind::CategoryCreate);
            return Ok(());
        }
        if is_reserved_category_name(&name) {
            self.status =
                format!("Cannot create reserved category '{name}'. Use a different name.");
            return Ok(());
        }
        if self.category_name_exists_elsewhere(&name, None) {
            self.status = format!("Category '{name}' already exists. Cannot create duplicate.");
            return Ok(());
        }

        let parent_label = panel.parent_label.clone();
        let mut category = Category::new(name.clone());
        category.enable_implicit_string = true;
        category.parent = panel.parent_id;
        category.value_kind = panel.value_kind;
        let kind_label = match category.value_kind {
            CategoryValueKind::Tag => "tag",
            CategoryValueKind::Numeric => "numeric",
        };

        match aglet.create_category(&category) {
            Ok(result) => {
                self.refresh(aglet.store())?;
                self.set_category_selection_by_id(category.id);
                self.set_category_manager_inline_action(None);
                self.finish_name_input(
                    Mode::CategoryManager,
                    format!(
                        "Created {kind_label} category {name} under {parent_label} (processed_items={}, affected_items={})",
                        result.processed_items, result.affected_items
                    ),
                );
            }
            Err(err) => self.status = format!("Create failed: {err}"),
        }
        Ok(())
    }
}
