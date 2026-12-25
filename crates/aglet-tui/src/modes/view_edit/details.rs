use crate::modes::classification::cycle_value;
use crate::*;
use aglet_core::model::DatebookAnchor;

/// Rows of the view settings grid. Fields after `Criteria` belong to the
/// `Unmatched` region and are stored as `unmatched_field_index`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SettingsField {
    Name,
    ViewType,
    Criteria,
    DateInclude,
    DateExclude,
    DisplayMode,
    SectionFlow,
    EmptySections,
    Aliases,
    ShowUnmatched,
    HideDependent,
    UnmatchedLabel,
}

use SettingsField::*;

/// The settings grid, column by column, in render order. `h/j/k/l` move
/// through it; the details pane lists the columns one after the other.
pub(crate) const SETTINGS_COLUMNS: [&[SettingsField]; 2] = [
    &[Name, ViewType, Criteria, DateInclude, DateExclude],
    &[
        DisplayMode,
        SectionFlow,
        EmptySections,
        Aliases,
        ShowUnmatched,
        HideDependent,
        UnmatchedLabel,
    ],
];

/// `unmatched_field_index` of each `Unmatched`-region field is its position here.
const UNMATCHED_FIELDS: [SettingsField; 9] = [
    DateInclude,
    DateExclude,
    DisplayMode,
    SectionFlow,
    EmptySections,
    ShowUnmatched,
    HideDependent,
    UnmatchedLabel,
    Aliases,
];

impl SettingsField {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Name => "Name",
            ViewType => "View type",
            Criteria => "Filter criteria",
            DateInclude => "Date range (include)",
            DateExclude => "Date range (exclude)",
            DisplayMode => "Display mode",
            SectionFlow => "Section flow",
            EmptySections => "Empty sections",
            Aliases => "Aliases",
            ShowUnmatched => "Show unmatched",
            HideDependent => "Hide dependent",
            UnmatchedLabel => "Unmatched label",
        }
    }

    pub(crate) fn unmatched_index(self) -> Option<usize> {
        UNMATCHED_FIELDS.iter().position(|field| *field == self)
    }

    /// The field a settings-pane shortcut key focuses and activates.
    fn for_shortcut(c: char) -> Option<Self> {
        Some(match c {
            ']' => DateInclude,
            '[' => DateExclude,
            'm' | 'M' => DisplayMode,
            'w' | 'W' => SectionFlow,
            'e' | 'E' => EmptySections,
            'a' | 'A' => Aliases,
            'u' => ShowUnmatched,
            'd' => HideDependent,
            'L' => UnmatchedLabel,
            _ => return None,
        })
    }
}

impl App {
    pub(crate) fn view_edit_showing_view_details(state: &ViewEditState) -> bool {
        state.region != ViewEditRegion::Sections
            || state.sections_view_row_selected
            || (state.draft.datebook_config.is_none()
                && state.draft.sections.get(state.section_index).is_none())
    }

    /// Trimmed, lowercased filter text, or `None` when blank.
    fn view_edit_filter_query(buf: &text_buffer::TextBuffer) -> Option<String> {
        let q = buf.trimmed();
        (!q.is_empty()).then(|| q.to_ascii_lowercase())
    }

    pub(crate) fn view_edit_visible_section_indices(&self, state: &ViewEditState) -> Vec<usize> {
        let Some(filter) = Self::view_edit_filter_query(&state.sections_filter_buf) else {
            return (0..state.draft.sections.len()).collect();
        };
        if self.search_mode == SearchMode::Substring {
            return (0..state.draft.sections.len())
                .filter(|&i| {
                    state.draft.sections[i]
                        .title
                        .to_ascii_lowercase()
                        .contains(&filter)
                })
                .collect();
        }
        crate::fuzzy::ranked_indices_by_label(&state.draft.sections, &filter, |section| {
            section.title.clone()
        })
    }

    pub(crate) fn view_edit_filter_is_active(state: &ViewEditState) -> bool {
        Self::view_edit_filter_query(&state.sections_filter_buf).is_some()
    }

    pub(crate) fn view_edit_filtered_category_row_indices(
        &self,
        state: &ViewEditState,
    ) -> Vec<usize> {
        let is_column_picker = matches!(
            state.overlay,
            Some(ViewEditOverlay::CategoryPicker {
                target: CategoryEditTarget::SectionColumns,
            })
        );
        let filter = Self::view_edit_filter_query(&state.picker_filter_buf).unwrap_or_default();
        (0..self.category_rows.len())
            .filter(|&i| {
                self.category_rows[i]
                    .name
                    .to_ascii_lowercase()
                    .contains(&filter)
            })
            .filter(|&i| {
                !is_column_picker
                    || self
                        .categories
                        .iter()
                        .any(|c| c.id == self.category_rows[i].id)
            })
            .collect()
    }

    pub(crate) fn clear_view_edit_section_filter(&mut self) {
        if let Some(state) = &mut self.view_edit_state {
            state.sections_filter_buf.clear();
            if matches!(
                state.inline_input,
                Some(ViewEditInlineInput::SectionsFilter)
            ) {
                state.inline_input = None;
            }
        }
        self.normalize_view_edit_sections_selection_for_filter();
        self.status = "Section filter cleared".to_string();
    }

    pub(crate) fn normalize_view_edit_sections_selection_for_filter(&mut self) {
        let state = self.view_edit_state.as_ref();
        let visible = state.map(|state| self.view_edit_visible_section_indices(state));
        let (Some(visible), Some(state)) = (visible, &mut self.view_edit_state) else {
            return;
        };
        if visible.is_empty() {
            state.sections_view_row_selected = true;
        } else if !state.sections_view_row_selected && !visible.contains(&state.section_index) {
            state.section_index = visible[0];
        } else {
            return;
        }
        if state.region == ViewEditRegion::Sections {
            state.section_details_field_index = 0;
        }
    }

    /// The rows of the Datebook region, in order.
    pub(crate) const DATEBOOK_FIELDS: [&'static str; 5] =
        ["Period", "Interval", "Anchor", "Date source", "End date"];

    /// The settings field that has focus.
    fn focused_settings_field(state: &ViewEditState) -> SettingsField {
        if state.name_focused {
            Name
        } else if state.view_type_focused {
            ViewType
        } else if state.region == ViewEditRegion::Unmatched {
            UNMATCHED_FIELDS
                .get(state.unmatched_field_index)
                .copied()
                .unwrap_or(Criteria)
        } else {
            Criteria
        }
    }

    fn focus_settings_field(&mut self, field: SettingsField) {
        let Some(state) = &mut self.view_edit_state else {
            return;
        };
        state.name_focused = field == Name;
        state.view_type_focused = field == ViewType;
        state.sections_view_row_selected = false;
        if let Some(index) = field.unmatched_index() {
            state.region = ViewEditRegion::Unmatched;
            state.unmatched_field_index = index;
        } else {
            state.region = ViewEditRegion::Criteria;
            state.criteria_index = if field == Criteria {
                state
                    .criteria_index
                    .min(state.draft.criteria.criteria.len().saturating_sub(1))
            } else {
                0
            };
        }
    }

    /// `h/j/k/l` and arrows move through `SETTINGS_COLUMNS`, clamping at edges.
    fn move_view_settings_focus(&mut self, code: KeyCode) -> bool {
        let Some(state) = self.view_edit_state.as_ref() else {
            return false;
        };
        let focused = Self::focused_settings_field(state);
        let (mut column, mut row) = SETTINGS_COLUMNS
            .iter()
            .enumerate()
            .find_map(|(c, fields)| Some((c, fields.iter().position(|f| *f == focused)?)))
            .unwrap_or((0, 0));
        match code {
            KeyCode::Char('j') | KeyCode::Down => row += 1,
            KeyCode::Char('k') | KeyCode::Up => row = row.saturating_sub(1),
            KeyCode::Char('l') | KeyCode::Right => column = 1,
            KeyCode::Char('h') | KeyCode::Left => column = 0,
            _ => return false,
        }
        let fields = SETTINGS_COLUMNS[column];
        self.focus_settings_field(fields[row.min(fields.len() - 1)]);
        true
    }

    /// What Enter (or Space) does on each settings field.
    fn activate_settings_field(&mut self, field: SettingsField, space: bool) {
        match field {
            Name => self.begin_view_edit_name_input(),
            ViewType => self.toggle_view_edit_view_type(),
            // Space cycles the selected criterion; with none, or on Enter, open the picker.
            Criteria => {
                if !(space && self.cycle_selected_view_criterion()) {
                    self.open_view_edit_view_criteria_picker();
                }
            }
            DateInclude => self.open_view_edit_bucket_picker(BucketEditTarget::ViewVirtualInclude),
            DateExclude => self.open_view_edit_bucket_picker(BucketEditTarget::ViewVirtualExclude),
            DisplayMode => self.edit_view_edit_draft(|view| {
                view.board_display_mode = match view.board_display_mode {
                    BoardDisplayMode::SingleLine => BoardDisplayMode::MultiLine,
                    BoardDisplayMode::MultiLine => BoardDisplayMode::SingleLine,
                }
            }),
            SectionFlow => self.edit_view_edit_draft(|view| {
                use crate::SectionFlow::{Horizontal, Vertical};
                view.section_flow = match view.section_flow {
                    Vertical => Horizontal,
                    Horizontal => Vertical,
                }
            }),
            EmptySections => {
                self.edit_view_edit_draft(|view| view.empty_sections = view.empty_sections.next())
            }
            Aliases => self.open_view_edit_alias_picker(),
            ShowUnmatched => {
                self.edit_view_edit_draft(|view| view.show_unmatched = !view.show_unmatched)
            }
            HideDependent => self.edit_view_edit_draft(|view| {
                view.hide_dependent_items = !view.hide_dependent_items
            }),
            UnmatchedLabel => self.begin_view_edit_unmatched_label_input(),
        }
    }

    /// Applies `edit` to the draft view and marks the editor dirty.
    fn edit_view_edit_draft(&mut self, edit: impl FnOnce(&mut View)) {
        if let Some(state) = &mut self.view_edit_state {
            edit(&mut state.draft);
            state.mark_dirty();
        }
    }

    pub(crate) fn open_view_edit_bucket_picker(&mut self, target: BucketEditTarget) {
        if let Some(state) = &mut self.view_edit_state {
            state.overlay = Some(ViewEditOverlay::BucketPicker { target });
            state.picker_index = 0;
        }
    }

    pub(crate) fn handle_view_edit_settings_key(&mut self, key: KeyEvent) -> TuiResult<bool> {
        let code = key.code;
        if self.move_view_settings_focus(code) {
            return Ok(true);
        }
        let Some(state) = self.view_edit_state.as_ref() else {
            return Ok(false);
        };
        let focused = Self::focused_settings_field(state);
        match code {
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.activate_settings_field(focused, code == KeyCode::Char(' '));
            }
            KeyCode::Char('r') | KeyCode::Char('R') => self.begin_view_edit_name_input(),
            KeyCode::Char('t') | KeyCode::Char('T') => self.toggle_view_edit_view_type(),
            KeyCode::Char('n') | KeyCode::Char('N') => self.open_view_edit_view_criteria_picker(),
            KeyCode::Char('x') if focused == Criteria => self.remove_selected_view_criterion(),
            KeyCode::Char(c) => {
                if let Some(field) = SettingsField::for_shortcut(c) {
                    self.focus_settings_field(field);
                    self.activate_settings_field(field, false);
                }
            }
            _ => {}
        }
        Ok(true)
    }

    fn toggle_view_edit_view_type(&mut self) {
        if let Some(state) = &mut self.view_edit_state {
            state.name_focused = false;
            state.view_type_focused = true;
            if !state.is_new_view {
                self.status = "View type is locked after view creation".to_string();
                return;
            }
            if state.draft.datebook_config.is_some() {
                state.draft.datebook_config = None;
                if state.draft.sections.is_empty() {
                    state.draft.sections.push(Self::view_edit_default_section(
                        Self::DEFAULT_VIEW_EDIT_SECTION_TITLE,
                    ));
                }
                self.status = "View type set to Board".to_string();
            } else {
                state.draft.datebook_config = Some(DatebookConfig::default());
                self.status = "View type set to Datebook".to_string();
            }
            state.mark_dirty();
        }
    }

    fn remove_selected_view_criterion(&mut self) {
        let Some(state) = &mut self.view_edit_state else {
            return;
        };
        let criteria = &mut state.draft.criteria.criteria;
        if state.criteria_index < criteria.len() {
            criteria.remove(state.criteria_index);
            if state.criteria_index >= criteria.len() && !criteria.is_empty() {
                state.criteria_index = criteria.len() - 1;
            }
            self.set_view_edit_dirty();
        }
    }

    fn cycle_selected_view_criterion(&mut self) -> bool {
        let Some(state) = &mut self.view_edit_state else {
            return false;
        };
        let Some(criterion) = state.draft.criteria.criteria.get_mut(state.criteria_index) else {
            return false;
        };
        criterion.mode = match criterion.mode {
            CriterionMode::And => CriterionMode::Not,
            CriterionMode::Not => CriterionMode::Or,
            CriterionMode::Or => CriterionMode::And,
        };
        state.mark_dirty();
        true
    }

    fn begin_view_edit_unmatched_label_input(&mut self) {
        if let Some(state) = &mut self.view_edit_state {
            let current = state.draft.unmatched_label.clone();
            state.region = ViewEditRegion::Unmatched;
            state.unmatched_field_index = UnmatchedLabel.unmatched_index().unwrap_or_default();
            state.inline_input = Some(ViewEditInlineInput::UnmatchedLabel);
            state.inline_buf = text_buffer::TextBuffer::new(current);
        }
        self.status = "Unmatched label: type text  Enter:confirm  Esc:cancel".to_string();
    }

    pub(crate) fn handle_view_edit_datebook_key(&mut self, key: KeyEvent) -> TuiResult<bool> {
        let sources = DateSource::available(&self.categories);
        let Some(state) = &mut self.view_edit_state else {
            return Ok(true);
        };
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                state.datebook_field_index =
                    (state.datebook_field_index + 1).min(Self::DATEBOOK_FIELDS.len() - 1);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                state.datebook_field_index = state.datebook_field_index.saturating_sub(1);
            }
            KeyCode::Char(' ') | KeyCode::Enter => {
                if let Some(config) = &mut state.draft.datebook_config {
                    match state.datebook_field_index {
                        0 => {
                            // An anchor nobody changed follows the period.
                            let follows =
                                config.anchor == DatebookAnchor::for_period(config.period);
                            config.period = config.period.next();
                            if follows {
                                config.anchor = DatebookAnchor::for_period(config.period);
                            }
                        }
                        1 => config.interval = config.interval.next(),
                        2 => config.anchor = config.anchor.next(),
                        3 => config.date_source = cycle_value(&sources, config.date_source, true),
                        4 => {
                            let ends = sources.iter().filter(|end| **end != config.date_source);
                            let ends: Vec<_> = std::iter::once(None)
                                .chain(ends.copied().map(Some))
                                .collect();
                            config.end_source = cycle_value(&ends, config.end_source, true);
                        }
                        _ => {}
                    }
                    // Auto-fix invalid combos
                    while !config.is_valid() {
                        config.interval = config.interval.next();
                    }
                    state.mark_dirty();
                }
            }
            KeyCode::Char('r') | KeyCode::Char('R') => self.begin_view_edit_name_input(),
            _ => {}
        }
        Ok(true)
    }

    /// Opens the category picker for `target` with the first selectable row
    /// highlighted.
    pub(crate) fn open_view_edit_category_picker(&mut self, target: CategoryEditTarget) {
        let first = first_non_reserved_category_index(&self.category_rows);
        if let Some(state) = &mut self.view_edit_state {
            state.overlay = Some(ViewEditOverlay::CategoryPicker { target });
            state.picker_index = first;
            state.picker_filter_buf.clear();
        }
    }

    /// Moves the picker cursor to the category whose whole name was typed, or to
    /// the first match when the filter hides its row.
    pub(crate) fn keep_view_edit_picker_row_visible(&mut self) {
        let Some(state) = &self.view_edit_state else {
            return;
        };
        let visible = self.view_edit_filtered_category_row_indices(state);
        let filter = state.picker_filter_buf.trimmed();
        let exact = visible
            .iter()
            .find(|&&i| self.category_rows[i].name.eq_ignore_ascii_case(filter));
        let hidden = !visible.contains(&state.picker_index);
        let target = exact.or(visible.first().filter(|_| hidden)).copied();
        if let (Some(state), Some(target)) = (&mut self.view_edit_state, target) {
            state.picker_index = target;
        }
    }

    pub(crate) fn open_view_edit_view_criteria_picker(&mut self) {
        self.open_view_edit_category_picker(CategoryEditTarget::ViewCriteria);
        self.status =
            "Criteria: Space:cycle  +/1:require  -/2:exclude  3:or  0:clear  Enter/Tab:done"
                .to_string();
    }

    fn open_view_edit_alias_picker(&mut self) {
        if let Some(state) = &mut self.view_edit_state {
            state.region = ViewEditRegion::Unmatched;
            state.unmatched_field_index = Aliases.unmatched_index().unwrap_or_default();
        }
        self.open_view_edit_category_picker(CategoryEditTarget::ViewAliases);
        self.status = Self::VIEW_EDIT_ALIAS_STATUS.to_string();
    }

    pub(crate) fn handle_view_edit_preview_key(&mut self, key: KeyEvent) -> TuiResult<bool> {
        if let Some(state) = &mut self.view_edit_state {
            match key.code {
                KeyCode::Char('j') | KeyCode::Down => {
                    state.preview_scroll = state.preview_scroll.saturating_add(1);
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    state.preview_scroll = state.preview_scroll.saturating_sub(1);
                }
                _ => {}
            }
        }
        Ok(true)
    }
}
