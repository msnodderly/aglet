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

/// The mode a criteria-picker key gives a category whose mode is `current`
/// (`None` removes it): Space cycles Require, Exclude, Or, none; `0` clears;
/// `1`/`+`, `2`/`-` and `3` toggle Require, Exclude and Or.
fn picker_criterion_mode(key: char, current: Option<CriterionMode>) -> Option<CriterionMode> {
    use CriterionMode::{And, Not, Or};
    let toggle = |mode| (current != Some(mode)).then_some(mode);
    match key {
        ' ' => match current {
            None => Some(And),
            Some(And) => Some(Not),
            Some(Not) => Some(Or),
            Some(Or) => None,
        },
        '1' | '+' => toggle(And),
        '2' | '-' => toggle(Not),
        '3' => toggle(Or),
        _ => None,
    }
}

impl App {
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
                        section.remove_column(existing_index);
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
                            width: Column::DEFAULT_WIDTH,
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
    }

    /// A section still called "New section" takes the name of the category
    /// its filter includes.
    fn name_untitled_section_after(&mut self, section_index: usize, id: CategoryId) {
        let Some(name) = self.category_name(id).map(str::to_string) else {
            return;
        };
        if let Some(section) = self
            .view_edit_state
            .as_mut()
            .and_then(|state| state.draft.sections.get_mut(section_index))
        {
            if section.title == Self::DEFAULT_VIEW_EDIT_SECTION_TITLE
                && section.criteria.and_category_ids().any(|and| and == id)
            {
                section.title = name;
            }
        }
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
                let delta = match code {
                    KeyCode::Char('j') | KeyCode::Down => 1,
                    KeyCode::Char('k') | KeyCode::Up => -1,
                    _ => 0,
                };
                if delta != 0 {
                    let pos =
                        next_index_clamped(current_visible_pos, filtered_indices.len(), delta);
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
                    KeyCode::Char(c @ (' ' | '0' | '1' | '+' | '2' | '-' | '3'))
                        if is_criteria_picker =>
                    {
                        if let Some(id) = row_id {
                            self.edit_view_edit_picker_query(target, section_index, |query| {
                                match picker_criterion_mode(c, query.mode_for(id)) {
                                    Some(mode) => query.set_criterion(mode, id),
                                    None => query.remove_criterion(id),
                                }
                            });
                            if target == CategoryEditTarget::SectionCriteria {
                                self.name_untitled_section_after(section_index, id);
                            }
                        }
                    }
                    KeyCode::Char(' ') | KeyCode::Enter => {
                        if let Some(id) = row_id {
                            self.toggle_category_picker_selection(target, section_index, id);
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
                        }
                        self.close_view_edit_overlay();
                    }
                    _ => {}
                }
            }
            None => {}
        }
        Ok(true)
    }
}
