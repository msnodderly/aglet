use crate::*;
use aglet_core::model::RecurrenceRule;
use input_panel::{InputPanelAction, InputPanelFocus, InputPanelKind};

impl App {
    fn cancel_input_panel(&mut self) {
        self.input_panel = None;
        self.mode = self.name_input_return_mode();
        self.name_input_context = None;
        self.numeric_edit_target = None;
        self.when_edit_target = None;
        self.status = "Canceled".to_string();
    }

    /// Handle a key event while in Mode::InputPanel.
    pub(crate) fn handle_input_panel_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let Some(panel) = &mut self.input_panel else {
            self.mode = Mode::Normal;
            self.status = "InputPanel error: no panel state".to_string();
            return Ok(false);
        };

        // Ctrl+G: open the text in $EDITOR.
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('g' | 'G'))
            && panel.focus == InputPanelFocus::Text
        {
            self.transient.pending_external_edit = Some(ExternalEditorTarget::Text);
            return Ok(false);
        }

        match panel.handle_key_event(key) {
            InputPanelAction::Save if panel.kind == InputPanelKind::CategoryCreate => {
                self.save_input_panel_category_create(aglet)?;
            }
            InputPanelAction::Save => self.save_input_panel_name(aglet)?,
            InputPanelAction::Cancel => self.cancel_input_panel(),
            InputPanelAction::ToggleType => {
                panel.value_kind = panel.value_kind.next();
                self.status = format!("Type set to {}", panel.value_kind.label());
            }
            InputPanelAction::Handled => {
                if self.status.starts_with("Could not parse") {
                    self.status.clear();
                }
            }
        }
        Ok(false)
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
            Some(NumericValueEdit | ColumnWidth | WhenDateEdit) | None => Mode::Normal,
        }
    }

    pub(crate) fn parse_when_datetime_input_with_reference_date(
        input: &str,
        reference_date: Date,
    ) -> TuiResult<Option<(DateTime, Option<RecurrenceRule>)>> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        match aglet_core::dates::parse_when(trimmed, reference_date) {
            Some(parsed) => Ok(Some(parsed)),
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

    /// Sets the item's date under a date category, or clears it, as one undo
    /// step.
    fn set_category_date(
        &mut self,
        aglet: &Aglet<'_>,
        item_id: ItemId,
        category_id: CategoryId,
        date: Option<DateTime>,
    ) -> TuiResult<()> {
        let assigned = aglet
            .store()
            .get_assignments_for_item(item_id)?
            .contains_key(&category_id);
        self.edit_item_undoably(aglet, item_id, &[], || {
            if let Some(date) = date {
                let origin = Some("manual:tui.date-edit".to_string());
                let value = CategoryValue::Date(date);
                aglet.assign_item_value_manual(item_id, category_id, value, origin)?;
            } else if assigned {
                aglet.unassign_item_manual(item_id, category_id)?;
            }
            Ok(())
        })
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
            self.cancel_input_panel();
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
                let mode = Mode::ViewPicker {
                    index: picker_index,
                };
                self.finish_name_input(mode, String::new());
                match aglet.store().clone_view(view_id, name.clone()) {
                    Ok(_cloned) => {
                        let status = format!("Cloned view as '{name}'");
                        self.reopen_view_picker_at(aglet, &name, status)?;
                    }
                    Err(err) => self.status = format!("Clone failed: {err}"),
                }
            }
            Some(ViewRename {
                view_id,
                picker_index,
            }) => {
                let name = input_text;
                let mode = Mode::ViewPicker {
                    index: picker_index,
                };
                self.finish_name_input(mode, String::new());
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
                let status = match aglet.assign_item_numeric_manual(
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
                        format!("Set value to {}", decimal_value.normalize())
                    }
                    Err(err) => format!("Numeric save failed: {err}"),
                };
                self.finish_name_input(Mode::Normal, status);
            }
            Some(ColumnWidth) => {
                // Keep the panel open so the user can fix the input.
                if !self.save_column_width(aglet, &input_text)? {
                    self.status = format!(
                        "Invalid width: '{input_text}'. Type {MIN_COLUMN_WIDTH} or more, or nothing for automatic."
                    );
                    return Ok(());
                }
                let status = std::mem::take(&mut self.status);
                self.finish_name_input(Mode::Normal, status);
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
                let item_id = target.item_id;
                if let Some(category_id) = target.category_id {
                    if inline_rule.is_some() {
                        self.when_edit_target = Some(target);
                        self.status =
                            "Only When can repeat. Type one date, or Esc to cancel".to_string();
                        return Ok(());
                    }
                    let name = self
                        .category_name(category_id)
                        .unwrap_or("Date")
                        .to_string();
                    let saved = self.set_category_date(aglet, item_id, category_id, parsed_when);
                    self.refresh(aglet.store())?;
                    self.set_item_selection_by_id(item_id);
                    let status = match (saved, parsed_when) {
                        (Ok(()), Some(date)) => format!(
                            "{name} set to {}",
                            aglet_core::dates::format_human_datetime(date)
                        ),
                        (Ok(()), None) => format!("{name} cleared"),
                        (Err(err), _) => format!("{name} save failed: {err}"),
                    };
                    self.finish_name_input(Mode::Normal, status);
                    return Ok(());
                }
                let saved = self.edit_item_undoably(aglet, item_id, &[], || {
                    let origin = Some("manual:tui.when-edit".to_string());
                    aglet.set_item_when_date(item_id, parsed_when, origin)?;
                    // Clearing the date also clears the recurrence.
                    if inline_rule.is_some() || parsed_when.is_none() {
                        aglet.set_item_recurrence_rule(item_id, inline_rule)?;
                    }
                    Ok(())
                });
                let status = match saved {
                    Ok(()) => {
                        self.refresh(aglet.store())?;
                        self.set_item_selection_by_id(target.item_id);
                        match parsed_when {
                            Some(value) => {
                                format!(
                                    "When set to {}",
                                    aglet_core::dates::format_human_datetime(value)
                                )
                            }
                            None => "When cleared".to_string(),
                        }
                    }
                    Err(err) => format!("When save failed: {err}"),
                };
                self.finish_name_input(Mode::Normal, status);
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
            self.cancel_input_panel();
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
        let kind_label = category.value_kind.label().to_ascii_lowercase();

        match aglet.create_category(&category) {
            Ok(result) => {
                self.refresh(aglet.store())?;
                self.set_category_selection_by_id(category.id);
                self.show_selected_category_past_filter();
                self.set_category_manager_inline_action(None);
                self.finish_name_input(
                    Mode::CategoryManager,
                    format!(
                        "Created {kind_label} category {name} under {parent_label}{}",
                        super::category::items_changed(result.affected_items)
                    ),
                );
            }
            Err(err) => self.status = format!("Create failed: {err}"),
        }
        Ok(())
    }
}
