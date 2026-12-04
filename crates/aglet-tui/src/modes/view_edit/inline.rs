use crate::*;

impl App {
    pub(crate) fn begin_view_edit_name_input(&mut self) {
        if let Some(state) = &mut self.view_edit_state {
            let current = state.draft.name.clone();
            state.sections_view_row_selected = true;
            if state.region == ViewEditRegion::Sections {
                state.region = ViewEditRegion::Criteria;
            }
            state.pane_focus = ViewEditPaneFocus::Details;
            state.inline_input = Some(ViewEditInlineInput::ViewName);
            state.inline_buf = text_buffer::TextBuffer::new(current);
            state.discard_confirm = false;
            state.section_delete_confirm = None;
            self.status = "View name: type text  Enter:confirm  Esc:cancel".to_string();
        }
    }

    pub(crate) fn begin_view_edit_alias_input(&mut self, category_id: CategoryId) {
        let Some(row) = self.category_rows.iter().find(|row| row.id == category_id) else {
            return;
        };
        if let Some(state) = &mut self.view_edit_state {
            let current = state
                .draft
                .category_aliases
                .get(&category_id)
                .cloned()
                .unwrap_or_default();
            state.inline_input = Some(ViewEditInlineInput::CategoryAlias { category_id });
            state.inline_buf = text_buffer::TextBuffer::new(current);
            state.discard_confirm = false;
            state.section_delete_confirm = None;
        }
        self.status = format!("Alias for {}: type text  Enter:save  Esc:cancel", row.name);
    }

    /// Status line while the sections filter is open.
    fn view_edit_filter_status(state: &ViewEditState, inactive: String) -> String {
        if Self::view_edit_filter_is_active(state) {
            format!("Section filter: {}", state.sections_filter_buf.text())
        } else {
            inactive
        }
    }

    pub(crate) fn handle_view_edit_inline_key(&mut self, key: KeyEvent) -> TuiResult<bool> {
        let code = key.code;
        let Some(state) = &mut self.view_edit_state else {
            return Ok(false);
        };
        let inline = state.inline_input.clone();
        let editing_filter = matches!(inline, Some(ViewEditInlineInput::SectionsFilter));
        match code {
            KeyCode::Esc => {
                state.inline_input = None;
                if !editing_filter {
                    state.inline_buf.clear();
                }
                self.status = if matches!(inline, Some(ViewEditInlineInput::CategoryAlias { .. })) {
                    Self::view_edit_alias_picker_status()
                } else {
                    Self::view_edit_default_status()
                };
            }
            KeyCode::Tab | KeyCode::BackTab
                if matches!(inline, Some(ViewEditInlineInput::ViewName)) =>
            {
                let text = state.inline_buf.trimmed().to_string();
                if state.draft.name != text {
                    state.dirty = true;
                    state.discard_confirm = false;
                }
                state.draft.name = text;
                state.inline_input = None;
                state.inline_buf.clear();
                state.pane_focus = ViewEditPaneFocus::Details;
                state.region = ViewEditRegion::Criteria;
                state.sections_view_row_selected = false;
                state.name_focused = false;
                state.view_type_focused = code == KeyCode::Tab;
                if code == KeyCode::BackTab {
                    self.cycle_view_edit_pane_focus(false);
                }
                self.status = Self::view_edit_default_status();
            }
            KeyCode::Enter => {
                let text = state.inline_buf.trimmed().to_string();
                state.inline_input = None;
                state.inline_buf.clear();
                let default = Self::view_edit_default_status();
                let (changed, status) = match inline {
                    Some(ViewEditInlineInput::SectionsFilter) => {
                        let status = Self::view_edit_filter_status(state, default);
                        self.normalize_view_edit_sections_selection_for_filter();
                        self.status = status;
                        return Ok(true);
                    }
                    Some(ViewEditInlineInput::ViewName) => {
                        let changed = state.draft.name != text;
                        state.draft.name = text;
                        (changed, default)
                    }
                    Some(ViewEditInlineInput::SectionTitle {
                        section_index,
                        is_new,
                    }) => {
                        let mut changed = false;
                        if let Some(section) = state.draft.sections.get_mut(section_index) {
                            changed = section.title != text;
                            section.title = text;
                        }
                        if is_new {
                            state.pane_focus = ViewEditPaneFocus::Details;
                            state.region = ViewEditRegion::Sections;
                            state.section_details_field_index = 1;
                            let status =
                                "Section created — configure filter below, or Tab to go back";
                            (changed, status.to_string())
                        } else {
                            (changed, default)
                        }
                    }
                    Some(ViewEditInlineInput::UnmatchedLabel) => {
                        let changed = state.draft.unmatched_label != text;
                        state.draft.unmatched_label = text;
                        (changed, default)
                    }
                    Some(ViewEditInlineInput::CategoryAlias { category_id }) => {
                        let aliases = &mut state.draft.category_aliases;
                        if text.is_empty() {
                            (
                                aliases.remove(&category_id).is_some(),
                                "Alias cleared".to_string(),
                            )
                        } else {
                            let changed = aliases.get(&category_id) != Some(&text);
                            aliases.insert(category_id, text);
                            (changed, "Alias saved".to_string())
                        }
                    }
                    None => (false, default),
                };
                if changed {
                    state.dirty = true;
                    state.discard_confirm = false;
                }
                self.status = status;
            }
            _ if editing_filter => {
                state.sections_filter_buf.handle_key_event(key, false);
                let status = Self::view_edit_filter_status(state, "Section filter".to_string());
                self.normalize_view_edit_sections_selection_for_filter();
                self.status = status;
            }
            _ => {
                state.inline_buf.handle_key_event(key, false);
            }
        }
        Ok(true)
    }
}
