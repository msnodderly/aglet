use crate::*;

/// The draft criteria a criteria picker edits.
fn picker_query_mut(
    view: &mut View,
    target: CategoryEditTarget,
    section_index: usize,
) -> Option<&mut Query> {
    match target {
        CategoryEditTarget::ViewCriteria => Some(&mut view.criteria),
        CategoryEditTarget::SectionCriteria => view
            .sections
            .get_mut(section_index)
            .map(|section| &mut section.criteria),
        _ => None,
    }
}

impl App {
    fn toggle_criterion_mode(query: &mut Query, cat_id: CategoryId, mode: CriterionMode) {
        if query.mode_for(cat_id) == Some(mode) {
            query.remove_criterion(cat_id);
        } else {
            query.set_criterion(mode, cat_id);
        }
    }

    fn cycle_criterion_mode(query: &mut Query, cat_id: CategoryId) {
        let next = match query.mode_for(cat_id) {
            None => Some(CriterionMode::And),
            Some(CriterionMode::And) => Some(CriterionMode::Not),
            Some(CriterionMode::Not) => Some(CriterionMode::Or),
            Some(CriterionMode::Or) => None,
        };
        match next {
            Some(mode) => query.set_criterion(mode, cat_id),
            None => query.remove_criterion(cat_id),
        }
    }

    /// Bucket picker rows. Section pickers are limited to the view's include
    /// range when it is set.
    pub(crate) fn view_edit_bucket_options(
        state: &ViewEditState,
        target: BucketEditTarget,
    ) -> Vec<WhenBucket> {
        let view_include = &state.draft.criteria.virtual_include;
        when_bucket_options()
            .iter()
            .copied()
            .filter(|b| !target.is_section() || view_include.is_empty() || view_include.contains(b))
            .collect()
    }

    /// Applies `edit` to the criteria the picker targets, then marks the draft dirty.
    fn edit_view_edit_picker_query(
        &mut self,
        target: CategoryEditTarget,
        section_index: usize,
        edit: impl FnOnce(&mut Query),
    ) {
        if let Some(state) = &mut self.view_edit_state {
            if let Some(query) = picker_query_mut(&mut state.draft, target, section_index) {
                edit(query);
            }
        }
        self.set_view_edit_dirty();
        self.refresh_view_edit_preview();
    }

    /// Toggles a category in a section's columns or auto-assign sets.
    fn toggle_category_picker_selection(
        &mut self,
        target: CategoryEditTarget,
        section_index: usize,
        cat_id: CategoryId,
    ) {
        if let Some(section) = self
            .view_edit_state
            .as_mut()
            .and_then(|state| state.draft.sections.get_mut(section_index))
        {
            match target {
                CategoryEditTarget::SectionColumns => {
                    if let Some(existing_index) =
                        section.columns.iter().position(|col| col.heading == cat_id)
                    {
                        section.columns.remove(existing_index);
                    } else if let Some(cat) = self.categories.iter().find(|c| c.id == cat_id) {
                        if let Some(reason) = column_heading_ineligibility_reason(cat) {
                            self.status = format!(
                                "Cannot use \"{}\" as a column heading: {reason}",
                                cat.name
                            );
                            return;
                        }
                        section.columns.push(Column {
                            kind: column_kind_for_heading(cat),
                            heading: cat_id,
                            width: 12,
                            summary_fn: None,
                        });
                    }
                }
                CategoryEditTarget::SectionOnInsertAssign
                | CategoryEditTarget::SectionOnRemoveUnassign => {
                    let set = if target == CategoryEditTarget::SectionOnInsertAssign {
                        &mut section.on_insert_assign
                    } else {
                        &mut section.on_remove_unassign
                    };
                    if !set.remove(&cat_id) {
                        set.insert(cat_id);
                    }
                }
                _ => {}
            }
        }
        self.set_view_edit_dirty();
        self.refresh_view_edit_preview();
    }

    pub(crate) fn handle_view_edit_overlay_key(&mut self, key: KeyEvent) -> TuiResult<bool> {
        let code = key.code;
        let Some(state) = &self.view_edit_state else {
            return Ok(false);
        };
        let picker_index = state.picker_index;
        let section_index = state.section_index;

        match state.overlay.clone() {
            Some(ViewEditOverlay::CategoryPicker { target }) => {
                let is_criteria_picker = matches!(
                    target,
                    CategoryEditTarget::ViewCriteria | CategoryEditTarget::SectionCriteria
                );
                let filtered_indices = self.view_edit_filtered_category_row_indices(state);
                let current_visible_pos = filtered_indices
                    .iter()
                    .position(|&actual_idx| actual_idx == picker_index)
                    .unwrap_or(0);
                let row_id = filtered_indices
                    .get(current_visible_pos)
                    .and_then(|&actual_idx| self.category_rows.get(actual_idx))
                    .map(|row| row.id);
                let move_to = match code {
                    KeyCode::Char('j') | KeyCode::Down => Some(
                        (current_visible_pos + 1).min(filtered_indices.len().saturating_sub(1)),
                    ),
                    KeyCode::Char('k') | KeyCode::Up => Some(current_visible_pos.saturating_sub(1)),
                    _ => None,
                };
                if let Some(pos) = move_to {
                    if let (Some(state), Some(&actual_idx)) =
                        (&mut self.view_edit_state, filtered_indices.get(pos))
                    {
                        state.picker_index = actual_idx;
                    }
                    return Ok(true);
                }
                match code {
                    KeyCode::Tab | KeyCode::BackTab => {
                        self.close_view_edit_overlay();
                        self.cycle_view_edit_pane_focus(code == KeyCode::Tab);
                    }
                    KeyCode::Enter if is_criteria_picker => self.close_view_edit_overlay(),
                    KeyCode::Char('a' | 'A' | ' ') | KeyCode::Enter
                        if target == CategoryEditTarget::ViewAliases =>
                    {
                        if let Some(id) = row_id {
                            self.begin_view_edit_alias_input(id);
                        }
                    }
                    KeyCode::Char(' ') if is_criteria_picker => {
                        if let Some(id) = row_id {
                            self.edit_view_edit_picker_query(target, section_index, |query| {
                                Self::cycle_criterion_mode(query, id)
                            });
                        }
                    }
                    KeyCode::Char(' ') | KeyCode::Enter => {
                        if let Some(id) = row_id {
                            self.toggle_category_picker_selection(target, section_index, id);
                        }
                    }
                    KeyCode::Char(c @ ('1' | '+' | '2' | '-' | '3')) if is_criteria_picker => {
                        let mode = match c {
                            '1' | '+' => CriterionMode::And,
                            '2' | '-' => CriterionMode::Not,
                            _ => CriterionMode::Or,
                        };
                        if let Some(id) = row_id {
                            self.edit_view_edit_picker_query(target, section_index, |query| {
                                Self::toggle_criterion_mode(query, id, mode)
                            });
                        }
                    }
                    KeyCode::Char('0') if is_criteria_picker => {
                        if let Some(id) = row_id {
                            self.edit_view_edit_picker_query(target, section_index, |query| {
                                query.remove_criterion(id)
                            });
                        }
                    }
                    KeyCode::Esc => self.close_view_edit_overlay(),
                    _ => {}
                }
            }
            Some(ViewEditOverlay::BucketPicker { target }) => {
                let options = Self::view_edit_bucket_options(state, target);
                let Some(state) = &mut self.view_edit_state else {
                    return Ok(false);
                };
                match code {
                    KeyCode::Char('j') | KeyCode::Down => {
                        state.picker_index = next_index_clamped(picker_index, options.len(), 1);
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        state.picker_index = next_index_clamped(picker_index, options.len(), -1);
                    }
                    KeyCode::Char('c') | KeyCode::Char('C') => {
                        if let Some(set) =
                            bucket_target_set_mut(&mut state.draft, target, Some(section_index))
                        {
                            set.clear();
                        }
                        self.set_view_edit_dirty();
                        self.refresh_view_edit_preview();
                    }
                    KeyCode::Char(' ') | KeyCode::Enter | KeyCode::Esc => {
                        let bucket = options.get(picker_index).copied();
                        if let (Some(bucket), false) = (bucket, code == KeyCode::Esc) {
                            if let Some(set) =
                                bucket_target_set_mut(&mut state.draft, target, Some(section_index))
                            {
                                if !set.remove(&bucket) {
                                    set.insert(bucket);
                                }
                            }
                            self.set_view_edit_dirty();
                            self.refresh_view_edit_preview();
                        }
                        if let Some(state) = &mut self.view_edit_state {
                            state.overlay = None;
                            state.picker_index = 0;
                        }
                        self.status = Self::view_edit_default_status();
                    }
                    _ => {}
                }
            }
            None => {}
        }
        Ok(true)
    }
}
