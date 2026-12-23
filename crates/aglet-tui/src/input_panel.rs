use std::collections::{HashMap, HashSet};

use aglet_core::classification::ClassificationSuggestion;
use aglet_core::model::{CategoryId, CategoryValueKind, ItemId, RecurrenceRule};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use rust_decimal::Decimal;

use crate::text_buffer::TextBuffer;
use crate::{App, SuggestionDecision};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum InputPanelKind {
    /// New item in the current section context.
    #[default]
    AddItem,
    /// Edit an existing item.
    EditItem,
    /// Single text field for naming (views, categories).
    NameInput,
    /// Single text field for editing When datetime text.
    WhenDate,
    /// Single text field for editing a numeric value.
    NumericValue,
    /// Category creation: Name + Type picker.
    CategoryCreate,
}

impl InputPanelKind {
    /// Add/Edit Item: the full editors with When, Note, and Categories fields.
    pub(crate) fn is_item_editor(self) -> bool {
        matches!(self, Self::AddItem | Self::EditItem)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum InputPanelFocus {
    #[default]
    Text,
    When,
    Note,
    Categories,
    /// Tag/Numeric toggle (CategoryCreate only).
    TypePicker,
}

/// Action returned by InputPanel::handle_key. The caller interprets each action.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InputPanelAction {
    /// Focus moved forward (Tab).
    FocusNext,
    /// Focus moved backward (Shift-Tab).
    FocusPrev,
    /// Toggle the category at the current cursor position.
    ToggleCategory,
    /// Move the category cursor by a delta.
    MoveCategoryCursor(i32),
    /// Save / submit the panel contents.
    Save,
    /// Cancel / close the panel without saving.
    Cancel,
    /// Toggle the value kind between Tag/Numeric (CategoryCreate).
    ToggleType,
    /// A text key was consumed internally.
    Handled,
    /// The key was not consumed.
    Unhandled,
}

/// Unified input panel for add-item, edit-item, and name-input flows.
#[derive(Clone, Default)]
pub(crate) struct InputPanel {
    pub(crate) kind: InputPanelKind,
    pub(crate) text: TextBuffer,
    pub(crate) note: TextBuffer,
    /// Categories currently assigned/selected in the panel (draft state).
    pub(crate) categories: HashSet<CategoryId>,
    pub(crate) focus: InputPanelFocus,
    /// `Some` when editing an existing item, `None` when adding.
    pub(crate) item_id: Option<ItemId>,
    /// Descriptive context shown in a static panel row (section + auto-assign preview).
    pub(crate) preview_context: String,
    /// Cursor position within the category list.
    pub(crate) category_cursor: usize,
    /// Inline filter text for narrowing the categories list in add/edit panels.
    pub(crate) category_filter: TextBuffer,
    /// Whether category filter input is actively focused for typing.
    pub(crate) category_filter_editing: bool,
    /// Editing buffers for assigned numeric categories.
    /// Created when a numeric category is toggled on; removed when toggled off.
    pub(crate) numeric_buffers: HashMap<CategoryId, TextBuffer>,
    /// Original numeric values for change detection (populated when opening EditItem).
    pub(crate) numeric_originals: HashMap<CategoryId, Option<Decimal>>,
    /// Parent category for CategoryCreate (None = root).
    pub(crate) parent_id: Option<CategoryId>,
    /// Display name for the parent (cached for rendering).
    pub(crate) parent_label: String,
    /// Value kind selection for CategoryCreate.
    pub(crate) value_kind: CategoryValueKind,
    /// Pending classification suggestions for the item (edit panel only).
    /// Each entry pairs a suggestion with a three-state decision.
    pub(crate) pending_suggestions: Vec<(ClassificationSuggestion, SuggestionDecision)>,
    /// When-date editor buffer (AddItem/EditItem only).
    pub(crate) when_buffer: TextBuffer,
    /// Parsed recurrence rule from the When field (set by recalculate_input_panel_when).
    pub(crate) parsed_recurrence_rule: Option<RecurrenceRule>,
    /// Scroll offset for the EditItem details popup.
    pub(crate) details_scroll: usize,
    /// Whether the EditItem details popup is currently open.
    pub(crate) details_popup_open: bool,
    /// Whether a discard-confirm prompt is active (AddItem/EditItem only).
    pub(crate) discard_confirm: bool,
    // --- Original values for dirty tracking ---
    original_text: String,
    original_note: String,
    original_categories: HashSet<CategoryId>,
    pub(crate) original_when: String,
    pub(crate) original_recurrence_rule: Option<RecurrenceRule>,
}

impl InputPanel {
    /// A single-field panel (`kind`) prefilled with `value`, labelled by `label`.
    fn single_field(kind: InputPanelKind, value: &str, label: &str) -> Self {
        Self {
            kind,
            text: TextBuffer::new(value.to_string()),
            preview_context: label.to_string(),
            original_text: value.to_string(),
            ..Self::default()
        }
    }

    pub(crate) fn new_add_item(
        section_title: &str,
        on_insert_assign: &HashSet<CategoryId>,
        auto_assign_names: &[String],
    ) -> Self {
        Self {
            categories: on_insert_assign.clone(),
            preview_context: format_section_context(section_title, auto_assign_names),
            original_categories: on_insert_assign.clone(),
            ..Self::default()
        }
    }

    pub(crate) fn new_edit_item(
        item_id: ItemId,
        text: String,
        note: String,
        when_value: String,
        categories: HashSet<CategoryId>,
        numeric_buffers: HashMap<CategoryId, TextBuffer>,
        numeric_originals: HashMap<CategoryId, Option<Decimal>>,
    ) -> Self {
        Self {
            kind: InputPanelKind::EditItem,
            text: TextBuffer::new(text.clone()),
            note: TextBuffer::new(note.clone()),
            original_categories: categories.clone(),
            categories,
            item_id: Some(item_id),
            numeric_buffers,
            numeric_originals,
            when_buffer: TextBuffer::new(when_value.clone()),
            original_text: text,
            original_note: note,
            original_when: when_value,
            ..Self::default()
        }
    }

    pub(crate) fn new_name_input(current_name: &str, label: &str) -> Self {
        Self::single_field(InputPanelKind::NameInput, current_name, label)
    }

    pub(crate) fn new_numeric_value_input(current_value: &str, label: &str) -> Self {
        Self::single_field(InputPanelKind::NumericValue, current_value, label)
    }

    pub(crate) fn new_when_date_input(current_value: &str, label: &str) -> Self {
        Self::single_field(InputPanelKind::WhenDate, current_value, label)
    }

    pub(crate) fn new_category_create(parent_id: Option<CategoryId>, parent_label: &str) -> Self {
        Self {
            kind: InputPanelKind::CategoryCreate,
            parent_id,
            parent_label: parent_label.to_string(),
            ..Self::default()
        }
    }

    /// Whether the When field holds a different date than it opened with, or a
    /// recurrence.
    /// Compares parsed values, because leaving the field rewrites its text
    /// (`2026-12-25` becomes `2026-12-25 00:00`) without changing the date.
    pub(crate) fn when_changed(&self) -> bool {
        let current = self.when_buffer.trimmed();
        if current == self.original_when {
            return false;
        }
        match (
            App::parse_when_datetime_input(current),
            App::parse_when_datetime_input(&self.original_when),
        ) {
            // A typed rule ("every friday") counts even when it lands on the
            // same date.
            (Ok(Some((_, Some(_)))), _) => true,
            (Ok(current), Ok(original)) => {
                current.map(|(date, _)| date) != original.map(|(date, _)| date)
            }
            _ => true,
        }
    }

    /// Whether saving would write a recurrence rule the item did not have.
    fn recurrence_changed(&self) -> bool {
        self.parsed_recurrence_rule.is_some()
            && self.parsed_recurrence_rule != self.original_recurrence_rule
    }

    /// Returns true if closing the panel without saving would lose an edit.
    pub(crate) fn is_dirty(&self) -> bool {
        self.text.text() != self.original_text
            || self.note.text() != self.original_note
            || self.when_changed()
            || self.recurrence_changed()
            || self
                .pending_suggestions
                .iter()
                .any(|(_, decision)| *decision != SuggestionDecision::Pending)
            || self.categories != self.original_categories
            || self.numeric_buffers.iter().any(|(cat_id, buf)| {
                let current: Option<Decimal> = buf.text().trim().parse().ok();
                current != self.numeric_originals.get(cat_id).copied().flatten()
            })
    }

    /// Category additions/removals relative to the panel's original state
    /// (Edit Item inline checklist diff, applied on save).
    pub(crate) fn category_changes(&self) -> (Vec<CategoryId>, Vec<CategoryId>) {
        let added = self
            .categories
            .difference(&self.original_categories)
            .copied()
            .collect();
        let removed = self
            .original_categories
            .difference(&self.categories)
            .copied()
            .collect();
        (added, removed)
    }

    /// Numeric value edits among assigned numeric categories: `(id, value)`
    /// for buffers whose parsed value differs from the original. Empty or
    /// unparseable buffers are skipped (no change).
    pub(crate) fn numeric_value_changes(&self) -> Vec<(CategoryId, Decimal)> {
        self.numeric_buffers
            .iter()
            .filter(|(cat_id, _)| self.categories.contains(cat_id))
            .filter_map(|(cat_id, buf)| {
                let parsed: Decimal = buf.trimmed().replace(',', "").parse().ok()?;
                let original = self.numeric_originals.get(cat_id).copied().flatten();
                (Some(parsed) != original).then_some((*cat_id, parsed))
            })
            .collect()
    }

    /// Toggles `category_id` in the panel's category set.
    pub(crate) fn toggle_category(&mut self, category_id: CategoryId) {
        if !self.categories.remove(&category_id) {
            self.categories.insert(category_id);
        }
    }

    /// Handle a key event. Returns the action the caller should perform.
    /// `current_row_is_assigned_numeric` tells whether the
    /// category row at the cursor is an assigned numeric category (for key routing).
    pub(crate) fn handle_key_event(
        &mut self,
        key: KeyEvent,
        current_row_is_assigned_numeric: bool,
    ) -> InputPanelAction {
        use InputPanelAction::*;
        use InputPanelFocus::*;
        let in_text_field = matches!(self.focus, Text | Note | When);
        match key.code {
            KeyCode::Char('s' | 'S') if key.modifiers.contains(KeyModifiers::CONTROL) => Save,
            KeyCode::Tab => {
                self.cycle_focus_forward();
                FocusNext
            }
            KeyCode::BackTab => {
                self.cycle_focus_backward();
                FocusPrev
            }
            // Esc cancels (caller decides whether to prompt dirty-confirm)
            KeyCode::Esc => Cancel,
            // Capital S saves only when not editing text fields or numeric value buffers
            KeyCode::Char('S')
                if !(in_text_field
                    || self.focus == Categories && current_row_is_assigned_numeric) =>
            {
                Save
            }
            // Single-value editors: Enter from text field saves directly.
            // The When field is handled separately so Enter can recalculate in place.
            KeyCode::Enter if self.focus == Text => Save,
            _ if in_text_field => {
                let multiline = self.focus == Note;
                let buffer = match self.focus {
                    Note => &mut self.note,
                    When => &mut self.when_buffer,
                    _ => &mut self.text,
                };
                if buffer.handle_key_event(key, multiline) {
                    Handled
                } else {
                    Unhandled
                }
            }
            KeyCode::Down | KeyCode::Char('j') if self.focus == Categories => MoveCategoryCursor(1),
            KeyCode::Up | KeyCode::Char('k') if self.focus == Categories => MoveCategoryCursor(-1),
            KeyCode::Char(' ') if self.focus == Categories => ToggleCategory,
            // Enter toggles a tag row; on a numeric row it is a no-op to avoid
            // an accidental save.
            KeyCode::Enter if self.focus == Categories => {
                if current_row_is_assigned_numeric {
                    Handled
                } else {
                    ToggleCategory
                }
            }
            // Printable chars and editing keys on an assigned numeric row are
            // routed by the caller to that row's TextBuffer.
            KeyCode::Char(_)
            | KeyCode::Backspace
            | KeyCode::Delete
            | KeyCode::Left
            | KeyCode::Right
            | KeyCode::Home
            | KeyCode::End
                if self.focus == Categories && current_row_is_assigned_numeric =>
            {
                Handled
            }
            KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right
                if self.focus == TypePicker =>
            {
                ToggleType
            }
            _ => Unhandled,
        }
    }

    #[cfg(test)]
    pub(crate) fn handle_key(
        &mut self,
        code: KeyCode,
        current_row_is_assigned_numeric: bool,
    ) -> InputPanelAction {
        self.handle_key_event(
            KeyEvent::new(code, KeyModifiers::NONE),
            current_row_is_assigned_numeric,
        )
    }

    pub(crate) fn cycle_focus_forward(&mut self) {
        self.focus = match (self.focus, self.kind) {
            (InputPanelFocus::Text, InputPanelKind::CategoryCreate) => InputPanelFocus::TypePicker,
            (InputPanelFocus::Text, kind) if kind.is_item_editor() => InputPanelFocus::When,
            (InputPanelFocus::When, _) => InputPanelFocus::Note,
            (InputPanelFocus::Note, _) => InputPanelFocus::Categories,
            // Single-field panels stay on Text; Categories/TypePicker wrap to Text.
            _ => InputPanelFocus::Text,
        };
    }

    pub(crate) fn cycle_focus_backward(&mut self) {
        self.focus = match (self.focus, self.kind) {
            (InputPanelFocus::Text, InputPanelKind::CategoryCreate) => InputPanelFocus::TypePicker,
            (InputPanelFocus::Text, kind) if kind.is_item_editor() => InputPanelFocus::Categories,
            (InputPanelFocus::Note, _) => InputPanelFocus::When,
            (InputPanelFocus::Categories, _) => InputPanelFocus::Note,
            // Single-field panels stay on Text; When/TypePicker go back to Text.
            _ => InputPanelFocus::Text,
        };
    }
}

/// Number of auto-assign category names spelled out in the add-item context
/// row before collapsing the rest into `+N more`.
const SECTION_CONTEXT_MAX_NAMES: usize = 3;

fn format_section_context(section_title: &str, auto_assign_names: &[String]) -> String {
    if auto_assign_names.is_empty() {
        return format!("Adding to \"{section_title}\"");
    }
    let shown =
        auto_assign_names[..auto_assign_names.len().min(SECTION_CONTEXT_MAX_NAMES)].join(", ");
    let more = match auto_assign_names
        .len()
        .saturating_sub(SECTION_CONTEXT_MAX_NAMES)
    {
        0 => String::new(),
        extra => format!(" +{extra} more"),
    };
    format!("Adding to \"{section_title}\" — will assign: {shown}{more}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_panel() -> InputPanel {
        InputPanel::new_add_item("Open", &HashSet::new(), &[])
    }

    fn name_panel() -> InputPanel {
        InputPanel::new_name_input("", "View name")
    }

    fn numeric_value_panel() -> InputPanel {
        InputPanel::new_numeric_value_input("12.50", "Cost")
    }

    // --- Focus cycling ---

    #[test]
    fn tab_cycles_add_panel_forward() {
        let mut p = add_panel();
        assert_eq!(p.focus, InputPanelFocus::Text);
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::When);
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::Note);
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::Categories);
        // Categories wraps back to Text (no Save/Cancel buttons)
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::Text);
    }

    #[test]
    fn backtab_cycles_add_panel_backward() {
        let mut p = add_panel();
        // Text wraps to Categories (no Save/Cancel buttons)
        p.handle_key(KeyCode::BackTab, false);
        assert_eq!(p.focus, InputPanelFocus::Categories);
        p.handle_key(KeyCode::BackTab, false);
        assert_eq!(p.focus, InputPanelFocus::Note);
        p.handle_key(KeyCode::BackTab, false);
        assert_eq!(p.focus, InputPanelFocus::When);
        p.handle_key(KeyCode::BackTab, false);
        assert_eq!(p.focus, InputPanelFocus::Text);
    }

    #[test]
    fn name_panel_tab_stays_on_text() {
        let mut p = name_panel();
        // Single-field panel: Tab is a no-op
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::Text);
    }

    #[test]
    fn name_panel_backtab_stays_on_text() {
        let mut p = name_panel();
        p.handle_key(KeyCode::BackTab, false);
        assert_eq!(p.focus, InputPanelFocus::Text);
    }

    #[test]
    fn numeric_value_panel_tab_stays_on_text() {
        let mut p = numeric_value_panel();
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::Text);
    }

    // --- Esc cancels from any focus ---

    #[test]
    fn esc_returns_cancel_from_any_focus() {
        let mut p = add_panel();
        for focus in [
            InputPanelFocus::Text,
            InputPanelFocus::Note,
            InputPanelFocus::Categories,
        ] {
            p.focus = focus;
            assert_eq!(
                p.handle_key(KeyCode::Esc, false),
                InputPanelAction::Cancel,
                "expected Cancel at focus {:?}",
                focus
            );
        }
    }

    // --- Categories focus ---

    #[test]
    fn space_on_categories_returns_toggle() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Categories;
        assert_eq!(
            p.handle_key(KeyCode::Char(' '), false),
            InputPanelAction::ToggleCategory
        );
    }

    #[test]
    fn j_k_on_categories_returns_cursor_move() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Categories;
        assert_eq!(
            p.handle_key(KeyCode::Char('j'), false),
            InputPanelAction::MoveCategoryCursor(1)
        );
        assert_eq!(
            p.handle_key(KeyCode::Char('k'), false),
            InputPanelAction::MoveCategoryCursor(-1)
        );
    }

    #[test]
    fn enter_on_tag_row_toggles() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Categories;
        assert_eq!(
            p.handle_key(KeyCode::Enter, false),
            InputPanelAction::ToggleCategory
        );
    }

    #[test]
    fn enter_on_numeric_row_is_handled_noop() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Categories;
        assert_eq!(
            p.handle_key(KeyCode::Enter, true),
            InputPanelAction::Handled
        );
    }

    #[test]
    fn typing_on_numeric_row_is_handled() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Categories;
        assert_eq!(
            p.handle_key(KeyCode::Char('5'), true),
            InputPanelAction::Handled
        );
    }

    #[test]
    fn typing_on_tag_row_is_unhandled() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Categories;
        assert_eq!(
            p.handle_key(KeyCode::Char('5'), false),
            InputPanelAction::Unhandled
        );
    }

    #[test]
    fn capital_s_saves_from_categories_when_not_numeric() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Categories;
        assert_eq!(
            p.handle_key(KeyCode::Char('S'), false),
            InputPanelAction::Save
        );
    }

    #[test]
    fn capital_s_does_not_save_from_numeric_row() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Categories;
        // When on assigned numeric row, S should be routed as text input (Handled)
        assert_eq!(
            p.handle_key(KeyCode::Char('S'), true),
            InputPanelAction::Handled
        );
    }

    #[test]
    fn ctrl_s_saves_from_text_when_note_and_numeric_category() {
        for focus in [
            InputPanelFocus::Text,
            InputPanelFocus::When,
            InputPanelFocus::Note,
            InputPanelFocus::Categories,
        ] {
            let mut p = add_panel();
            p.focus = focus;
            assert_eq!(
                p.handle_key_event(
                    KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
                    true,
                ),
                InputPanelAction::Save,
                "Ctrl-S should save from {focus:?}"
            );
            assert_eq!(p.text.text(), "");
            assert_eq!(p.when_buffer.text(), "");
            assert_eq!(p.note.text(), "");
        }
    }

    // --- Text input routing ---

    #[test]
    fn char_consumed_in_text_focus() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Text;
        assert_eq!(
            p.handle_key(KeyCode::Char('x'), false),
            InputPanelAction::Handled
        );
        assert_eq!(p.text.text(), "x");
    }

    #[test]
    fn char_consumed_in_note_focus() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Note;
        assert_eq!(
            p.handle_key(KeyCode::Char('y'), false),
            InputPanelAction::Handled
        );
        assert_eq!(p.note.text(), "y");
    }

    #[test]
    fn enter_in_text_focus_saves() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Text;
        let action = p.handle_key(KeyCode::Enter, false);
        assert_eq!(action, InputPanelAction::Save);
    }

    #[test]
    fn enter_in_numeric_value_text_focus_saves() {
        let mut p = numeric_value_panel();
        p.focus = InputPanelFocus::Text;
        assert_eq!(p.handle_key(KeyCode::Enter, false), InputPanelAction::Save);
    }

    #[test]
    fn enter_in_name_input_text_focus_saves() {
        let mut p = name_panel();
        p.focus = InputPanelFocus::Text;
        assert_eq!(p.handle_key(KeyCode::Enter, false), InputPanelAction::Save);
    }

    #[test]
    fn enter_in_note_focus_inserts_newline() {
        let mut p = add_panel();
        p.focus = InputPanelFocus::Note;
        p.handle_key(KeyCode::Char('a'), false);
        let action = p.handle_key(KeyCode::Enter, false);
        assert_eq!(action, InputPanelAction::Handled);
        assert_eq!(p.note.text(), "a\n");
    }

    // --- Category toggle ---

    #[test]
    fn toggle_category_adds_and_removes() {
        let mut p = add_panel();
        let cat_id = CategoryId::new_v4();
        assert!(!p.categories.contains(&cat_id));
        p.toggle_category(cat_id);
        assert!(p.categories.contains(&cat_id));
        p.toggle_category(cat_id);
        assert!(!p.categories.contains(&cat_id));
    }

    // --- Numeric buffer management ---

    #[test]
    fn numeric_buffer_toggle_on_creates_buffer() {
        let mut p = add_panel();
        let cat_id = CategoryId::new_v4();
        p.categories.insert(cat_id);
        p.numeric_buffers.insert(cat_id, TextBuffer::empty());
        assert!(p.numeric_buffers.contains_key(&cat_id));
    }

    #[test]
    fn numeric_buffer_toggle_off_removes_buffer() {
        let mut p = add_panel();
        let cat_id = CategoryId::new_v4();
        p.categories.insert(cat_id);
        p.numeric_buffers.insert(cat_id, TextBuffer::empty());
        p.categories.remove(&cat_id);
        p.numeric_buffers.remove(&cat_id);
        assert!(!p.numeric_buffers.contains_key(&cat_id));
    }

    // --- Constructor checks ---

    #[test]
    fn new_add_item_has_empty_fields() {
        let p = InputPanel::new_add_item("Open", &HashSet::new(), &[]);
        assert_eq!(p.kind, InputPanelKind::AddItem);
        assert!(p.text.is_empty());
        assert!(p.note.is_empty());
        assert!(p.categories.is_empty());
        assert!(p.item_id.is_none());
        assert_eq!(p.preview_context, "Adding to \"Open\"");
    }

    #[test]
    fn new_add_item_context_names_auto_assign_categories() {
        let mut cats = HashSet::new();
        cats.insert(CategoryId::new_v4());
        let p = InputPanel::new_add_item("Backlog", &cats, &["Overdue".to_string()]);
        assert_eq!(
            p.preview_context,
            "Adding to \"Backlog\" — will assign: Overdue"
        );
    }

    #[test]
    fn new_add_item_context_truncates_long_auto_assign_lists() {
        let names: Vec<String> = ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let p = InputPanel::new_add_item("Backlog", &HashSet::new(), &names);
        assert_eq!(
            p.preview_context,
            "Adding to \"Backlog\" — will assign: Alpha, Beta, Gamma +2 more"
        );
    }

    #[test]
    fn new_edit_item_prefills_fields() {
        let id = ItemId::new_v4();
        let mut cats = HashSet::new();
        cats.insert(CategoryId::new_v4());
        let p = InputPanel::new_edit_item(
            id,
            "My item".into(),
            "My note".into(),
            String::new(),
            cats.clone(),
            HashMap::new(),
            HashMap::new(),
        );
        assert_eq!(p.kind, InputPanelKind::EditItem);
        assert_eq!(p.text.text(), "My item");
        assert_eq!(p.note.text(), "My note");
        assert_eq!(p.categories, cats);
        assert_eq!(p.item_id, Some(id));
        assert_eq!(p.details_scroll, 0);
        assert!(!p.details_popup_open);
    }

    #[test]
    fn edit_item_tab_cycle_matches_add_item() {
        let mut p = InputPanel::new_edit_item(
            ItemId::new_v4(),
            "My item".into(),
            "My note".into(),
            String::new(),
            HashSet::new(),
            HashMap::new(),
            HashMap::new(),
        );

        // UX audit P2-7: Edit Item uses the same inline-categories focus
        // cycle as Add Item (no separate Actions pane).
        assert_eq!(p.focus, InputPanelFocus::Text);
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::When);
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::Note);
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::Categories);
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::Text);
    }

    #[test]
    fn edit_item_backtab_returns_from_categories_to_note() {
        let mut p = InputPanel::new_edit_item(
            ItemId::new_v4(),
            "My item".into(),
            "My note".into(),
            String::new(),
            HashSet::new(),
            HashMap::new(),
            HashMap::new(),
        );
        p.focus = InputPanelFocus::Categories;
        p.handle_key(KeyCode::BackTab, false);
        assert_eq!(p.focus, InputPanelFocus::Note);
    }

    #[test]
    fn edit_item_cycle_is_stable_with_pending_suggestions() {
        let mut p = InputPanel::new_edit_item(
            ItemId::new_v4(),
            "My item".into(),
            "My note".into(),
            String::new(),
            HashSet::new(),
            HashMap::new(),
            HashMap::new(),
        );
        p.pending_suggestions.push((
            ClassificationSuggestion {
                id: uuid::Uuid::new_v4(),
                item_id: ItemId::new_v4(),
                assignment: aglet_core::classification::CandidateAssignment::Category(
                    CategoryId::new_v4(),
                ),
                provider_id: "test".into(),
                model: None,
                confidence: None,
                rationale: None,
                status: aglet_core::classification::SuggestionStatus::Pending,
                context_hash: "ctx".into(),
                item_revision_hash: "rev".into(),
                created_at: crate::Timestamp::now(),
                decided_at: None,
            },
            SuggestionDecision::Pending,
        ));

        p.focus = InputPanelFocus::Note;
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(
            p.focus,
            InputPanelFocus::Categories,
            "suggestions render inside the categories pane; the cycle is unchanged"
        );
        p.handle_key(KeyCode::BackTab, false);
        assert_eq!(p.focus, InputPanelFocus::Note);
    }

    #[test]
    fn new_name_input_prefills_text() {
        let p = InputPanel::new_name_input("Old Name", "View name");
        assert_eq!(p.kind, InputPanelKind::NameInput);
        assert_eq!(p.text.text(), "Old Name");
        assert_eq!(p.preview_context, "View name");
    }

    #[test]
    fn new_numeric_value_input_prefills_text() {
        let p = InputPanel::new_numeric_value_input("12.5", "Cost");
        assert_eq!(p.kind, InputPanelKind::NumericValue);
        assert_eq!(p.text.text(), "12.5");
        assert_eq!(p.preview_context, "Cost");
    }

    #[test]
    fn new_when_date_input_prefills_text() {
        let p = InputPanel::new_when_date_input("tomorrow 3pm", "When date for: Demo");
        assert_eq!(p.kind, InputPanelKind::WhenDate);
        assert_eq!(p.text.text(), "tomorrow 3pm");
        assert_eq!(p.preview_context, "When date for: Demo");
    }

    #[test]
    fn is_dirty_detects_text_change() {
        let mut p = InputPanel::new_name_input("Hello", "label");
        assert!(!p.is_dirty());
        p.text.set("Hello!".to_string());
        assert!(p.is_dirty());
    }

    #[test]
    fn is_dirty_detects_category_change() {
        let cat_id = CategoryId::new_v4();
        let mut cats = std::collections::HashSet::new();
        cats.insert(cat_id);
        let p = InputPanel::new_edit_item(
            ItemId::new_v4(),
            "text".to_string(),
            String::new(),
            String::new(),
            cats,
            std::collections::HashMap::new(),
            std::collections::HashMap::new(),
        );
        assert!(!p.is_dirty());
        let mut p2 = p.clone();
        p2.categories.remove(&cat_id);
        assert!(p2.is_dirty());
    }

    #[test]
    fn add_item_dirty_on_any_input() {
        let p = InputPanel::new_add_item("Section", &std::collections::HashSet::new(), &[]);
        assert!(!p.is_dirty());
        let mut p2 = p.clone();
        p2.text.set("something".to_string());
        assert!(p2.is_dirty());
    }

    // --- CategoryCreate focus cycling ---

    fn cat_create_panel() -> InputPanel {
        InputPanel::new_category_create(None, "top level")
    }

    #[test]
    fn category_create_tab_cycles_forward() {
        let mut p = cat_create_panel();
        assert_eq!(p.focus, InputPanelFocus::Text);
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::TypePicker);
        // TypePicker wraps back to Text (no buttons)
        p.handle_key(KeyCode::Tab, false);
        assert_eq!(p.focus, InputPanelFocus::Text);
    }

    #[test]
    fn category_create_backtab_cycles_backward() {
        let mut p = cat_create_panel();
        // Text wraps to TypePicker (no buttons)
        p.handle_key(KeyCode::BackTab, false);
        assert_eq!(p.focus, InputPanelFocus::TypePicker);
        p.handle_key(KeyCode::BackTab, false);
        assert_eq!(p.focus, InputPanelFocus::Text);
    }

    #[test]
    fn category_create_space_on_type_picker_toggles() {
        let mut p = cat_create_panel();
        p.focus = InputPanelFocus::TypePicker;
        assert_eq!(
            p.handle_key(KeyCode::Char(' '), false),
            InputPanelAction::ToggleType
        );
    }

    #[test]
    fn category_create_arrows_on_type_picker_toggle() {
        let mut p = cat_create_panel();
        p.focus = InputPanelFocus::TypePicker;
        assert_eq!(
            p.handle_key(KeyCode::Left, false),
            InputPanelAction::ToggleType
        );
        assert_eq!(
            p.handle_key(KeyCode::Right, false),
            InputPanelAction::ToggleType
        );
    }

    #[test]
    fn new_category_create_defaults() {
        let p = InputPanel::new_category_create(Some(CategoryId::new_v4()), "Parent");
        assert_eq!(p.kind, InputPanelKind::CategoryCreate);
        assert!(p.text.is_empty());
        assert_eq!(p.parent_label, "Parent");
        assert_eq!(p.value_kind, CategoryValueKind::Tag);
    }
}
