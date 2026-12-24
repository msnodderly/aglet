use aglet_core::model::{CategoryId, CategoryValueKind};
use crossterm::event::{KeyCode, KeyEvent};

use crate::input::is_ctrl_s;
use crate::text_buffer::TextBuffer;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum InputPanelKind {
    /// Single text field for naming (views, categories).
    #[default]
    NameInput,
    /// Single text field for editing When datetime text.
    WhenDate,
    /// Single text field for editing a numeric value.
    NumericValue,
    /// Category creation: Name + Type picker.
    CategoryCreate,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum InputPanelFocus {
    #[default]
    Text,
    /// Tag/Numeric toggle (CategoryCreate only).
    TypePicker,
}

/// Action returned by InputPanel::handle_key_event. The caller interprets each action.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InputPanelAction {
    /// Save / submit the panel contents.
    Save,
    /// Close the panel without saving.
    Cancel,
    /// Toggle the value kind between Tag, Numeric, and Date (CategoryCreate).
    ToggleType,
    /// The panel used the key itself, or ignored it.
    Handled,
}

/// Popup with one text field: a name, date, or number.
#[derive(Clone, Default)]
pub(crate) struct InputPanel {
    pub(crate) kind: InputPanelKind,
    pub(crate) text: TextBuffer,
    pub(crate) focus: InputPanelFocus,
    /// What the value is for, shown above the field.
    pub(crate) preview_context: String,
    /// Which date WhenDate sets.
    pub(crate) date_name: String,
    /// Parent category for CategoryCreate (None = root).
    pub(crate) parent_id: Option<CategoryId>,
    /// Display name for the parent (cached for rendering).
    pub(crate) parent_label: String,
    /// Value kind selection for CategoryCreate.
    pub(crate) value_kind: CategoryValueKind,
    original_text: String,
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

    pub(crate) fn new_name_input(current_name: &str, label: &str) -> Self {
        Self::single_field(InputPanelKind::NameInput, current_name, label)
    }

    pub(crate) fn new_numeric_value_input(current_value: &str, label: &str) -> Self {
        Self::single_field(InputPanelKind::NumericValue, current_value, label)
    }

    /// `name` is When or the date category being set.
    pub(crate) fn new_date_input(current_value: &str, label: &str, name: &str) -> Self {
        Self {
            date_name: name.to_string(),
            ..Self::single_field(InputPanelKind::WhenDate, current_value, label)
        }
    }

    pub(crate) fn new_category_create(parent_id: Option<CategoryId>, parent_label: &str) -> Self {
        Self {
            kind: InputPanelKind::CategoryCreate,
            parent_id,
            parent_label: parent_label.to_string(),
            ..Self::default()
        }
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.text.text() != self.original_text
    }

    /// Handle a key event. Returns the action the caller should perform.
    pub(crate) fn handle_key_event(&mut self, key: KeyEvent) -> InputPanelAction {
        use InputPanelAction::*;
        let on_type = self.focus == InputPanelFocus::TypePicker;
        match key.code {
            _ if is_ctrl_s(key) => Save,
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = if self.kind == InputPanelKind::CategoryCreate && !on_type {
                    InputPanelFocus::TypePicker
                } else {
                    InputPanelFocus::Text
                };
                Handled
            }
            KeyCode::Esc => Cancel,
            KeyCode::Enter => Save,
            KeyCode::Char('S') if on_type => Save,
            KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right if on_type => ToggleType,
            _ if on_type => Handled,
            _ => {
                self.text.handle_key_event(key, false);
                Handled
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    #[test]
    fn only_the_category_panel_has_a_second_field() {
        let tab = KeyEvent::from(KeyCode::Tab);
        let mut name = InputPanel::new_name_input("Old", "View name");
        name.handle_key_event(tab);
        assert_eq!(name.focus, InputPanelFocus::Text);

        let mut category = InputPanel::new_category_create(None, "top level");
        category.handle_key_event(tab);
        assert_eq!(category.focus, InputPanelFocus::TypePicker);
        assert_eq!(
            category.handle_key_event(KeyCode::Char(' ').into()),
            InputPanelAction::ToggleType
        );
        category.handle_key_event(tab);
        assert_eq!(category.focus, InputPanelFocus::Text);
    }

    #[test]
    fn typing_edits_the_text_and_enter_or_ctrl_s_saves() {
        let mut panel = InputPanel::new_numeric_value_input("12", "Cost");
        assert!(!panel.is_dirty());
        panel.handle_key_event(KeyCode::Char('5').into());
        assert_eq!(panel.text.text(), "125");
        assert!(panel.is_dirty());
        for key in [
            KeyEvent::from(KeyCode::Enter),
            KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
        ] {
            assert_eq!(panel.handle_key_event(key), InputPanelAction::Save);
        }
        let esc = KeyCode::Esc.into();
        assert_eq!(panel.handle_key_event(esc), InputPanelAction::Cancel);
    }
}
