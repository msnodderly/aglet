use crate::*;

impl App {
    pub(crate) const DEFAULT_VIEW_EDIT_SECTION_TITLE: &'static str = "New section";

    pub(crate) fn cycle_view_board_display_mode(mode: BoardDisplayMode) -> BoardDisplayMode {
        match mode {
            BoardDisplayMode::SingleLine => BoardDisplayMode::MultiLine,
            BoardDisplayMode::MultiLine => BoardDisplayMode::SingleLine,
        }
    }

    pub(crate) fn cycle_view_section_flow(flow: SectionFlow) -> SectionFlow {
        match flow {
            SectionFlow::Vertical => SectionFlow::Horizontal,
            SectionFlow::Horizontal => SectionFlow::Vertical,
        }
    }

    pub(crate) fn cycle_section_board_display_mode_override(
        current: Option<BoardDisplayMode>,
    ) -> Option<BoardDisplayMode> {
        match current {
            None => Some(BoardDisplayMode::SingleLine),
            Some(BoardDisplayMode::SingleLine) => Some(BoardDisplayMode::MultiLine),
            Some(BoardDisplayMode::MultiLine) => None,
        }
    }

    pub(crate) fn view_edit_default_section(title: &str) -> Section {
        Section {
            title: title.to_string(),
            criteria: Query::default(),
            columns: Vec::new(),
            item_column_index: 0,
            on_insert_assign: HashSet::new(),
            on_remove_unassign: HashSet::new(),
            show_children: false,
            board_display_mode_override: None,
        }
    }

    pub(crate) fn view_edit_default_status() -> String {
        "View editor".to_string()
    }

    pub(crate) fn view_edit_alias_picker_status() -> String {
        "Aliases: j/k select  A/Enter:edit alias  Esc:done".to_string()
    }

    pub(crate) fn set_view_edit_dirty(&mut self) {
        if let Some(state) = &mut self.view_edit_state {
            state.dirty = true;
            state.discard_confirm = false;
            state.section_delete_confirm = None;
        }
    }

    fn open_view_edit_with_mode(
        &mut self,
        view: View,
        is_new_view: bool,
        return_picker_index: usize,
    ) {
        let preview_count = self.preview_count_for_query(&view.criteria);
        self.view_edit_state = Some(ViewEditState {
            return_picker_index,
            draft: view,
            is_new_view,
            region: ViewEditRegion::Criteria,
            pane_focus: ViewEditPaneFocus::Details,
            criteria_index: 0,
            unmatched_field_index: 0,
            section_index: 0,
            sections_view_row_selected: false,
            section_details_field_index: 0,
            overlay: None,
            inline_input: None,
            inline_buf: text_buffer::TextBuffer::empty(),
            picker_index: 0,
            overlay_filter_buf: text_buffer::TextBuffer::empty(),
            preview_count,
            preview_visible: true,
            preview_scroll: 0,
            sections_filter_buf: text_buffer::TextBuffer::empty(),
            dirty: false,
            discard_confirm: false,
            section_delete_confirm: None,
            datebook_field_index: 0,
            name_focused: false,
            view_type_focused: false,
        });
        self.mode = Mode::ViewEdit;
        self.status = Self::view_edit_default_status();
    }

    pub(crate) fn open_view_edit(&mut self, view: View, return_picker_index: usize) {
        self.open_view_edit_with_mode(view, false, return_picker_index);
    }

    /// Closes the editor without saving and returns to the view picker row it
    /// came from.
    fn close_view_edit(&mut self, new_view_status: &str, edit_status: &str) {
        let state = self.view_edit_state.take();
        self.mode = Mode::ViewPicker {
            index: state
                .as_ref()
                .map_or(self.view_index, |s| s.return_picker_index),
        };
        self.status = if state.is_some_and(|s| s.is_new_view) {
            new_view_status
        } else {
            edit_status
        }
        .to_string();
    }

    pub(crate) fn open_view_edit_new_view_focus_name(
        &mut self,
        view: View,
        return_picker_index: usize,
    ) {
        self.open_view_edit_with_mode(view, true, return_picker_index);
        if let Some(state) = &mut self.view_edit_state {
            state.sections_view_row_selected = true;
            state.inline_input = Some(ViewEditInlineInput::ViewName);
            state.inline_buf = text_buffer::TextBuffer::new(String::new());
        }
        self.status = "New view: type name, Enter to confirm, Esc to cancel".to_string();
    }

    /// Tab order: view details, sections list, section details. Preview, when
    /// focused, sits between section details and view details.
    pub(crate) fn cycle_view_edit_pane_focus(&mut self, forward: bool) {
        let Some(state) = &mut self.view_edit_state else {
            return;
        };
        let (next_forward, next_back) = match (state.pane_focus, state.region) {
            (ViewEditPaneFocus::Preview, _) => (0, 2),
            (ViewEditPaneFocus::Details, ViewEditRegion::Sections) => (0, 1),
            (ViewEditPaneFocus::Details, _) => (1, 2),
            (ViewEditPaneFocus::Sections, _) => (2, 0),
        };
        let next = if forward { next_forward } else { next_back };

        state.name_focused = false;
        state.view_type_focused = false;
        state.sections_view_row_selected = false;
        if next == 0 {
            state.pane_focus = ViewEditPaneFocus::Details;
            if matches!(
                state.region,
                ViewEditRegion::Sections | ViewEditRegion::Datebook
            ) {
                state.region = ViewEditRegion::Criteria;
            }
        } else if next == 1 && state.draft.datebook_config.is_some() {
            state.pane_focus = ViewEditPaneFocus::Sections;
            state.region = ViewEditRegion::Datebook;
            state.datebook_field_index = state
                .datebook_field_index
                .min(Self::DATEBOOK_FIELD_COUNT - 1);
        } else {
            state.region = ViewEditRegion::Sections;
            if state.section_index >= state.draft.sections.len() {
                state.section_index = state.draft.sections.len().saturating_sub(1);
            }
            if next == 1 {
                state.pane_focus = ViewEditPaneFocus::Sections;
            } else {
                state.pane_focus = ViewEditPaneFocus::Details;
                state.section_details_field_index = 0;
            }
        }
    }

    pub(crate) fn toggle_view_edit_preview_visible(&mut self) {
        if let Some(state) = &mut self.view_edit_state {
            state.preview_visible = !state.preview_visible;
            if !state.preview_visible && state.pane_focus == ViewEditPaneFocus::Preview {
                state.pane_focus = ViewEditPaneFocus::Sections;
            }
            state.preview_scroll = 0;
            self.status = if state.preview_visible {
                "Preview pane shown".to_string()
            } else {
                "Preview pane hidden".to_string()
            };
        }
    }

    pub(crate) fn refresh_view_edit_preview(&mut self) {
        if let Some(state) = &self.view_edit_state {
            let count = self.preview_count_for_query(&state.draft.criteria);
            if let Some(state) = &mut self.view_edit_state {
                state.preview_count = count;
            }
        }
    }

    pub(crate) fn close_view_edit_overlay(&mut self) {
        if let Some(state) = &mut self.view_edit_state {
            state.overlay = None;
            state.picker_index = 0;
            state.overlay_filter_buf.clear();
        }
        self.status = Self::view_edit_default_status();
    }

    pub(crate) fn handle_view_edit_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let state = self.view_edit_state.as_ref();
        if state.is_some_and(|s| s.inline_input.is_some()) {
            self.handle_view_edit_inline_key(key)?;
        } else if state.is_some_and(|s| s.overlay.is_some()) {
            self.handle_view_edit_overlay_key(key)?;
        } else if state.is_some_and(|s| s.section_delete_confirm.is_some()) {
            match key.code {
                KeyCode::Char('y') => self.confirm_view_edit_section_delete(),
                KeyCode::Esc => {
                    if let Some(state) = &mut self.view_edit_state {
                        state.section_delete_confirm = None;
                    }
                    self.status = Self::view_edit_default_status();
                }
                _ => {}
            }
        } else if state.is_some_and(|s| s.discard_confirm) {
            match key.code {
                KeyCode::Char('y') => {
                    self.handle_view_edit_save(aglet)?;
                }
                KeyCode::Char('n') => self.close_view_edit(
                    "View creation canceled; unsaved draft discarded",
                    "View edit canceled; unsaved changes discarded",
                ),
                KeyCode::Esc => {
                    if let Some(state) = &mut self.view_edit_state {
                        state.discard_confirm = false;
                    }
                    self.status = Self::view_edit_default_status();
                }
                _ => {}
            }
        } else {
            self.handle_view_edit_region_key(key, aglet)?;
        }
        Ok(false)
    }

    fn handle_view_edit_region_key(&mut self, key: KeyEvent, aglet: &Aglet<'_>) -> TuiResult<bool> {
        let code = key.code;
        let Some(state) = &mut self.view_edit_state else {
            return Ok(false);
        };
        match code {
            KeyCode::Esc => {
                if Self::view_edit_filter_is_active(state) {
                    self.clear_view_edit_section_filter();
                } else if state.dirty {
                    state.discard_confirm = true;
                    self.status =
                        "Save changes? y:save and close  n:discard  Esc:keep editing".to_string();
                } else {
                    self.close_view_edit("View creation canceled", "View edit closed");
                }
                return Ok(true);
            }
            KeyCode::Tab | KeyCode::BackTab => {
                self.cycle_view_edit_pane_focus(code == KeyCode::Tab);
                return Ok(true);
            }
            _ if code == KeyCode::Char('S') || is_ctrl_s(key) => {
                return self.handle_view_edit_save(aglet);
            }
            KeyCode::Char('p') => {
                self.toggle_view_edit_preview_visible();
                return Ok(true);
            }
            KeyCode::Char('P') => {
                state.preview_visible = true;
                state.pane_focus = ViewEditPaneFocus::Preview;
                return Ok(true);
            }
            KeyCode::Char('/') => {
                state.pane_focus = ViewEditPaneFocus::Sections;
                state.inline_input = Some(ViewEditInlineInput::SectionsFilter);
                state.sections_view_row_selected =
                    state.sections_view_row_selected || state.region != ViewEditRegion::Sections;
                self.status = "Section filter: type to filter  Enter:done  Esc:close".to_string();
                return Ok(true);
            }
            _ => {}
        }

        match state.pane_focus {
            ViewEditPaneFocus::Sections if state.draft.datebook_config.is_some() => {
                self.handle_view_edit_datebook_key(key)
            }
            ViewEditPaneFocus::Sections => self.handle_view_edit_sections_key(key),
            ViewEditPaneFocus::Details => {
                if state.draft.datebook_config.is_some() && state.region == ViewEditRegion::Sections
                {
                    self.handle_view_edit_preview_key(key)
                } else if Self::view_edit_showing_view_details(state) {
                    self.handle_view_edit_settings_key(key)
                } else {
                    self.handle_view_edit_section_details_key(key)
                }
            }
            ViewEditPaneFocus::Preview => self.handle_view_edit_preview_key(key),
        }
    }

    fn handle_view_edit_save(&mut self, aglet: &Aglet<'_>) -> TuiResult<bool> {
        let Some((draft, is_new_view)) = self
            .view_edit_state
            .as_ref()
            .map(|s| (s.draft.clone(), s.is_new_view))
        else {
            self.status = "View edit failed: no draft".to_string();
            return Ok(false);
        };
        let view_name = draft.name.clone();
        let save_result = if is_new_view {
            aglet.store().create_view(&draft)
        } else {
            aglet.store().update_view(&draft)
        };
        match save_result {
            Ok(()) => {
                self.refresh(aglet.store())?;
                self.set_view_selection_by_name(&view_name);
                self.reset_section_filters();
                self.view_edit_state = None;
                self.mode = if is_new_view {
                    Mode::Normal
                } else {
                    // Saving selected the edited view; the picker follows it.
                    Mode::ViewPicker {
                        index: self.view_index,
                    }
                };
                self.status = if is_new_view {
                    format!("Created and switched to view \"{view_name}\"")
                } else {
                    format!("Saved view \"{view_name}\"")
                };
            }
            Err(err) => {
                self.status = format!("View save failed: {err}");
            }
        }
        Ok(true)
    }

    pub(crate) fn preview_count_for_query(&self, query: &Query) -> usize {
        let reference_date = jiff::Zoned::now().date();
        evaluate_query(query, &self.all_items, reference_date).len()
    }
}
