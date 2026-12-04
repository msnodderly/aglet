use crate::*;

/// The sections-pane key each section details field (by
/// `section_details_field_index`) forwards Enter to; fields 6 to 8 act directly.
const SECTION_FIELD_KEYS: [char; 6] = ['e', 'f', 'c', 'm', 'a', 'r'];
const SECTION_FIELD_COUNT: usize = 9;

impl App {
    pub(crate) fn toggle_view_edit_section_show_children(&mut self, section_index: usize) {
        if let Some(state) = &mut self.view_edit_state {
            if let Some(section) = state.draft.sections.get_mut(section_index) {
                section.show_children = !section.show_children;
                state.dirty = true;
                state.discard_confirm = false;
            }
        }
    }

    pub(crate) fn view_edit_section_layout_value(&self, section: &Section) -> String {
        if !section.show_children {
            "Flat (single section)".to_string()
        } else if self
            .view_edit_section_split_unavailable_reason(section)
            .is_some()
        {
            "Split by direct child category (inactive)".to_string()
        } else {
            "Split by direct child category".to_string()
        }
    }

    pub(crate) fn view_edit_section_split_unavailable_reason(
        &self,
        section: &Section,
    ) -> Option<String> {
        if !section.criteria.virtual_include.is_empty()
            || !section.criteria.virtual_exclude.is_empty()
            || section.criteria.text_search.is_some()
        {
            return Some("Split unavailable: remove date/text filters.".to_string());
        }

        let and_ids: Vec<CategoryId> = section.criteria.and_category_ids().collect();
        if and_ids.len() != 1 {
            return Some("Split unavailable: requires exactly one Include category.".to_string());
        }

        if section.criteria.not_category_ids().count() > 0
            || section.criteria.or_category_ids().count() > 0
        {
            return Some("Split unavailable: remove Exclude/Match-any criteria.".to_string());
        }

        let parent_id = and_ids[0];
        let Some(parent) = self
            .categories
            .iter()
            .find(|category| category.id == parent_id)
        else {
            return Some("Split unavailable: selected category no longer exists.".to_string());
        };

        if parent.children.is_empty() {
            return Some(format!(
                "Split unavailable: \"{}\" has no child categories.",
                parent.name
            ));
        }

        None
    }

    fn begin_view_edit_section_title_input(&mut self, section_index: usize, is_new: bool) {
        if let Some(state) = &mut self.view_edit_state {
            if let Some(section) = state.draft.sections.get(section_index) {
                state.region = ViewEditRegion::Sections;
                state.pane_focus = ViewEditPaneFocus::Sections;
                state.section_index = section_index;
                state.sections_view_row_selected = false;
                state.section_details_field_index = 0;
                state.inline_input = Some(ViewEditInlineInput::SectionTitle {
                    section_index,
                    is_new,
                });
                state.inline_buf = text_buffer::TextBuffer::new(section.title.clone());
                state.discard_confirm = false;
                self.status = "Section title: type text  Enter:confirm  Esc:cancel".to_string();
            }
        }
    }

    /// Inserts a default section at `insert_index` (clamped) and starts
    /// editing its title.
    fn insert_view_edit_section(&mut self, insert_index: usize) {
        let Some(state) = &mut self.view_edit_state else {
            return;
        };
        let idx = insert_index.min(state.draft.sections.len());
        state.draft.sections.insert(
            idx,
            Self::view_edit_default_section(Self::DEFAULT_VIEW_EDIT_SECTION_TITLE),
        );
        state.section_index = idx;
        state.sections_view_row_selected = false;
        state.section_details_field_index = 0;
        self.set_view_edit_dirty();
        self.begin_view_edit_section_title_input(idx, true);
    }

    pub(crate) fn request_view_edit_section_delete(&mut self, section_index: usize) {
        if let Some(state) = &mut self.view_edit_state {
            if let Some(section) = state.draft.sections.get(section_index) {
                self.status = format!("Delete section \"{}\"? y/n", section.title);
                state.section_delete_confirm = Some(section_index);
                state.discard_confirm = false;
            }
        }
    }

    pub(crate) fn confirm_view_edit_section_delete(&mut self) {
        let Some(state) = &mut self.view_edit_state else {
            return;
        };
        let Some(idx) = state.section_delete_confirm.take() else {
            return;
        };
        if idx < state.draft.sections.len() {
            state.draft.sections.remove(idx);
            let new_len = state.draft.sections.len();
            if state.section_index >= new_len && new_len > 0 {
                state.section_index = new_len - 1;
            }
            if new_len == 0 {
                state.sections_view_row_selected = true;
                state.section_details_field_index = 0;
            }
            state.dirty = true;
            state.discard_confirm = false;
        }
        self.status = Self::view_edit_default_status();
    }

    pub(crate) fn handle_view_edit_section_details_key(
        &mut self,
        key: KeyEvent,
    ) -> TuiResult<bool> {
        let Some(state) = &mut self.view_edit_state else {
            return self.handle_view_edit_sections_key(key);
        };
        let current = state
            .section_details_field_index
            .min(SECTION_FIELD_COUNT - 1);
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                state.section_details_field_index = (current + 1).min(SECTION_FIELD_COUNT - 1);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                state.section_details_field_index = current.saturating_sub(1);
            }
            KeyCode::Char(' ') | KeyCode::Enter => match current {
                6 => {
                    let section_index = state.section_index;
                    self.toggle_view_edit_section_show_children(section_index);
                }
                7 => self.open_view_edit_bucket_picker(BucketEditTarget::SectionVirtualInclude),
                8 => self.open_view_edit_bucket_picker(BucketEditTarget::SectionVirtualExclude),
                _ => {
                    let key = KeyCode::Char(SECTION_FIELD_KEYS[current]);
                    return self.handle_view_edit_sections_key(key.into());
                }
            },
            _ => return self.handle_view_edit_sections_key(key),
        }
        Ok(true)
    }

    /// Opens a category picker for the selected section, if there is one.
    fn open_view_edit_section_picker(&mut self, target: CategoryEditTarget, status: &str) {
        let has_section = self
            .view_edit_state
            .as_ref()
            .is_some_and(|state| state.section_index < state.draft.sections.len());
        if has_section {
            self.open_view_edit_category_picker(target);
            self.status = status.to_string();
        }
    }

    pub(crate) fn handle_view_edit_sections_key(&mut self, key: KeyEvent) -> TuiResult<bool> {
        let code = key.code;
        let Some(state) = &self.view_edit_state else {
            return Ok(false);
        };
        let is_datebook = state.draft.datebook_config.is_some();
        let len = state.draft.sections.len();
        let idx = state.section_index;
        let selecting_view_row = state.sections_view_row_selected;
        let visible_indices = self.view_edit_visible_section_indices(state);
        let current_visible_pos = visible_indices.iter().position(|&i| i == idx);

        // Section-only keys do nothing while the view row is selected.
        let section_key = matches!(
            code,
            KeyCode::Char(
                'x' | '[' | 'K' | ']' | 'J' | 't' | 'e' | 'f' | 'a' | 'c' | 'C' | 'm' | 'M'
            )
        );
        if selecting_view_row && section_key {
            return Ok(true);
        }

        match code {
            KeyCode::Char('j') | KeyCode::Down => {
                if let Some(state) = &mut self.view_edit_state {
                    if state.sections_view_row_selected {
                        if let Some(&first_visible) = visible_indices.first() {
                            state.sections_view_row_selected = false;
                            state.region = ViewEditRegion::Sections;
                            state.section_index = first_visible;
                            state.section_details_field_index = 0;
                        }
                    } else {
                        state.region = ViewEditRegion::Sections;
                        if let Some(pos) = current_visible_pos {
                            let next_pos = (pos + 1).min(visible_indices.len().saturating_sub(1));
                            state.section_index = visible_indices[next_pos];
                        } else if let Some(&first_visible) = visible_indices.first() {
                            state.section_index = first_visible;
                        } else if len > 0 {
                            state.section_index = next_index_clamped(idx, len, 1);
                        }
                        state.section_details_field_index = 0;
                    }
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if let Some(state) = &mut self.view_edit_state {
                    if !state.sections_view_row_selected {
                        match current_visible_pos {
                            Some(pos) if pos > 0 => {
                                state.region = ViewEditRegion::Sections;
                                state.section_index = visible_indices[pos - 1];
                                state.section_details_field_index = 0;
                            }
                            _ => {
                                state.region = ViewEditRegion::Criteria;
                                state.pane_focus = ViewEditPaneFocus::Details;
                            }
                        }
                    }
                }
            }
            KeyCode::Char('n') | KeyCode::Char('N') if is_datebook => {
                self.status =
                    "Datebook sections are auto-generated; edit Period/Interval in details"
                        .to_string();
            }
            KeyCode::Char(c @ ('n' | 'N')) => {
                if Self::view_edit_filter_is_active(state) {
                    self.clear_view_edit_section_filter();
                }
                let insert_index = if selecting_view_row || len == 0 {
                    0
                } else if c == 'n' {
                    (idx + 1).min(len)
                } else {
                    idx.min(len)
                };
                self.insert_view_edit_section(insert_index);
            }
            KeyCode::Char('x' | '[' | 'K' | ']' | 'J') if is_datebook => {}
            KeyCode::Char('x') => self.request_view_edit_section_delete(idx),
            KeyCode::Char(c @ ('[' | 'K' | ']' | 'J')) => {
                let target = if matches!(c, '[' | 'K') {
                    idx.checked_sub(1)
                } else {
                    Some(idx + 1)
                };
                if let (Some(state), Some(target)) = (&mut self.view_edit_state, target) {
                    if idx < len && target < len {
                        state.draft.sections.swap(idx, target);
                        state.section_index = target;
                        state.dirty = true;
                        state.discard_confirm = false;
                    }
                }
            }
            KeyCode::Enter => {
                if let Some(state) = &mut self.view_edit_state {
                    if selecting_view_row {
                        state.region = ViewEditRegion::Criteria;
                        state.pane_focus = ViewEditPaneFocus::Details;
                    } else if idx < len {
                        state.pane_focus = ViewEditPaneFocus::Details;
                        state.section_details_field_index = 0;
                    }
                }
            }
            KeyCode::Char('t') | KeyCode::Char('e') => {
                if let Some(state) = &mut self.view_edit_state {
                    state.section_details_field_index = 0;
                }
                self.begin_view_edit_section_title_input(idx, false);
            }
            KeyCode::Char('f') => self.open_view_edit_section_picker(
                CategoryEditTarget::SectionCriteria,
                "Section criteria: Space:cycle  +/1:require  -/2:exclude  3:or  0:clear  Enter/Tab:done",
            ),
            KeyCode::Char('a') => self.open_view_edit_section_picker(
                CategoryEditTarget::SectionOnInsertAssign,
                "Edit on-insert assign: j/k select  Space/Enter:toggle  Esc:done",
            ),
            KeyCode::Char('c') | KeyCode::Char('C') => self.open_view_edit_section_picker(
                CategoryEditTarget::SectionColumns,
                "Edit section columns: j/k select  Space/Enter:toggle  Esc:done",
            ),
            KeyCode::Char('r') | KeyCode::Char('R') if selecting_view_row => {
                self.begin_view_edit_name_input();
            }
            KeyCode::Char('r') | KeyCode::Char('R') => self.open_view_edit_section_picker(
                CategoryEditTarget::SectionOnRemoveUnassign,
                "Edit on-remove unassign: j/k select  Space/Enter:toggle  Esc:done",
            ),
            KeyCode::Char('m') | KeyCode::Char('M') => {
                if let Some(state) = &mut self.view_edit_state {
                    if let Some(section) = state.draft.sections.get_mut(idx) {
                        section.board_display_mode_override =
                            Self::cycle_section_board_display_mode_override(
                                section.board_display_mode_override,
                            );
                        state.dirty = true;
                        state.discard_confirm = false;
                    }
                }
            }
            _ => {}
        }
        Ok(true)
    }
}
