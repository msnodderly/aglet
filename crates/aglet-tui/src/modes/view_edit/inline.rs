use crate::*;
use ViewEditInlineInput::*;

/// Sets `slot` to `text`, returning whether that changed it.
fn set_text(slot: &mut String, text: String) -> bool {
    let changed = *slot != text;
    *slot = text;
    changed
}

impl App {
    pub(crate) fn begin_view_edit_name_input(&mut self) {
        if let Some(state) = &mut self.view_edit_state {
            let current = state.draft.name.clone();
            state.sections_view_row_selected = true;
            if state.region == ViewEditRegion::Sections {
                state.region = ViewEditRegion::Criteria;
            }
            state.pane_focus = ViewEditPaneFocus::Details;
            state.inline_input = Some(ViewName);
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
            state.inline_input = Some(CategoryAlias { category_id });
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
        let editing_filter = matches!(inline, Some(SectionsFilter));
        if matches!(inline, Some(PickerFilter)) {
            match code {
                KeyCode::Enter => state.inline_input = None,
                KeyCode::Esc => {
                    state.inline_input = None;
                    state.picker_filter_buf.clear();
                }
                _ => {
                    state.picker_filter_buf.handle_key_event(key, false);
                }
            }
            self.keep_view_edit_picker_row_visible();
            return Ok(true);
        }
        match code {
            KeyCode::Esc => {
                state.inline_input = None;
                if !editing_filter {
                    state.inline_buf.clear();
                }
                self.status = if matches!(inline, Some(CategoryAlias { .. })) {
                    Self::VIEW_EDIT_ALIAS_STATUS.to_string()
                } else {
                    Self::VIEW_EDIT_STATUS.to_string()
                };
            }
            KeyCode::Tab | KeyCode::BackTab if matches!(inline, Some(ViewName)) => {
                let text = state.inline_buf.trimmed().to_string();
                if set_text(&mut state.draft.name, text) {
                    state.mark_dirty();
                }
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
                self.status = Self::VIEW_EDIT_STATUS.to_string();
            }
            KeyCode::Enter => {
                let text = state.inline_buf.trimmed().to_string();
                state.inline_input = None;
                state.inline_buf.clear();
                let default = Self::VIEW_EDIT_STATUS.to_string();
                let (changed, status) = match inline {
                    // Handled above.
                    Some(PickerFilter) => (false, default),
                    Some(SectionsFilter) => {
                        let status = Self::view_edit_filter_status(state, default);
                        self.normalize_view_edit_sections_selection_for_filter();
                        self.status = status;
                        return Ok(true);
                    }
                    Some(ViewName) => (set_text(&mut state.draft.name, text), default),
                    Some(SectionTitle {
                        section_index,
                        is_new,
                    }) => {
                        let section = state.draft.sections.get_mut(section_index);
                        let changed = !text.is_empty()
                            && section.is_some_and(|s| set_text(&mut s.title, text));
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
                    Some(UnmatchedLabel) => {
                        (set_text(&mut state.draft.unmatched_label, text), default)
                    }
                    Some(CategoryAlias { category_id }) => {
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
                    state.mark_dirty();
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
