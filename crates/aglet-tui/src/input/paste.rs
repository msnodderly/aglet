//! Bracketed paste. The terminal hands over pasted text in one piece, so it
//! never runs as commands: it goes into the text field being typed in, or
//! nowhere.

use crate::text_buffer::clean_paste;
use crate::*;
use input_panel::InputPanelFocus;

impl App {
    pub(crate) fn handle_paste(&mut self, text: &str, aglet: &Aglet<'_>) -> TuiResult<()> {
        self.transient.status = None;
        if self.mode == Mode::ItemPane {
            if self.paste_into_pane(text) {
                return Ok(());
            }
        } else if let (Mode::InputPanel, Some(panel)) = (&self.mode, &mut self.input_panel) {
            if panel.focus == InputPanelFocus::Text {
                panel.text.insert_text(text, false);
                return Ok(());
            }
        }
        // The other fields react to each key (filters narrow as you type), so
        // they get the text as key presses for as long as they have the focus.
        let Some(multiline) = self.key_driven_text_field() else {
            self.status = "Nothing to paste into. Open a field first".to_string();
            return Ok(());
        };
        for ch in clean_paste(text, multiline).chars() {
            if self.key_driven_text_field().is_none() {
                break;
            }
            let code = match ch {
                '\n' => KeyCode::Enter,
                ch => KeyCode::Char(ch),
            };
            self.handle_key_event(KeyEvent::new(code, KeyModifiers::NONE), aglet)?;
        }
        Ok(())
    }

    /// Whether plain characters are going into some other text field, and if
    /// so whether it takes several lines.
    fn key_driven_text_field(&self) -> Option<bool> {
        let single_line = match self.mode {
            Mode::SearchBarFocused => true,
            Mode::ItemAssignInput => self.item_assign_create_confirm.is_none(),
            Mode::BoardAddColumnPicker => self
                .board_add_column
                .as_ref()
                .is_some_and(|state| state.create_confirm_name.is_none()),
            Mode::LinkWizard => self.link_wizard.as_ref().is_some_and(|state| {
                state.focus == LinkWizardFocus::Target
                    && LinkWizardAction::from_index(state.action_index).requires_target()
            }),
            Mode::CategoryColumnPicker => self
                .category_column_picker
                .as_ref()
                .is_some_and(|state| state.focus == CategoryColumnPickerFocus::FilterInput),
            Mode::CategoryDirectEdit => self.category_direct_edit.as_ref().is_some_and(|state| {
                state.focus == CategoryDirectEditFocus::Input && state.create_confirm_name.is_none()
            }),
            Mode::ViewEdit => self
                .view_edit_state
                .as_ref()
                .is_some_and(|state| state.inline_input.is_some()),
            Mode::CategoryManager => return self.category_manager_text_field(),
            _ => false,
        };
        single_line.then_some(false)
    }

    /// `key_driven_text_field` for the category manager, in the order its key
    /// handler checks them.
    fn category_manager_text_field(&self) -> Option<bool> {
        let state = self.category_manager.as_ref()?;
        if let Some(action) = &state.inline_action {
            return matches!(action, CategoryInlineAction::Rename { .. }).then_some(false);
        }
        if state.discard_confirm
            || state.action_edit.is_some()
            || self.settings.workflow_role_picker.is_some()
        {
            return None;
        }
        if let Some(edit) = &state.condition_edit {
            return modes::category::date_input_focused(edit).then_some(false);
        }
        if state.details_inline_input.is_some() {
            return Some(false);
        }
        let editing = |text| state.draft(text).editing;
        if editing(DetailsText::Note) || editing(DetailsText::AlsoMatch) {
            return Some(true);
        }
        state.filter_editing.then_some(false)
    }
}
