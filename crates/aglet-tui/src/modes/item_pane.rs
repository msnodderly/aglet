//! One item, shown in the side pane (`p`) or full screen (Enter), and edited
//! in place. Each field saves on its own when it is finished, as one undo
//! step. `render/item_pane.rs` draws both layouts.

use aglet_core::dates::{BasicDateParser, DateParseResult};
use aglet_core::error::AgletError;
use rust_decimal::Decimal;

use crate::modes::board::exclusive_siblings_to_clear;
use crate::text_buffer::{clean_paste, TextBuffer};
use crate::undo::{undo_key, ItemSnapshot};
use crate::*;

const SCROLL_STEP: usize = 5;
/// Status when a field is left as it was.
const NOT_CHANGED: &str = "Not changed";

/// The item open in `Mode::ItemPane`. With no `edit` it is being read, which
/// only happens full screen: the side pane shows the selected item without
/// leaving Normal mode.
#[derive(Clone, Debug)]
pub(crate) struct ItemPane {
    pub(crate) item_id: ItemId,
    /// A new item (`n`) while its title is typed. Saving the title stores it.
    pub(crate) draft: Option<Box<Item>>,
    pub(crate) full_screen: bool,
    pub(crate) edit: Option<FieldEdit>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PaneField {
    Title,
    When,
    Categories,
    Note,
}

/// The order Tab goes through.
const FIELDS: [PaneField; 4] = [
    PaneField::Title,
    PaneField::When,
    PaneField::Categories,
    PaneField::Note,
];

#[derive(Clone, Debug)]
pub(crate) struct FieldEdit {
    pub(crate) field: PaneField,
    pub(crate) buffer: TextBuffer,
    /// The buffer still holds the stored date: the first character typed
    /// replaces it.
    pub(crate) replace_on_type: bool,
    /// Highlighted row of `pane_category_matches`.
    pub(crate) match_index: Option<usize>,
}

impl FieldEdit {
    fn is_note(&self) -> bool {
        self.field == PaneField::Note
    }

    /// Typing or deleting replaces the stored date as a whole.
    fn drop_replaced_text(&mut self) {
        if std::mem::take(&mut self.replace_on_type) {
            self.buffer.clear();
        }
    }
}

/// A row under the category input, and what Enter does with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CategoryMatch {
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) action: MatchAction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MatchAction {
    /// Assign it, clearing these assigned siblings of an exclusive parent.
    Add {
        id: CategoryId,
        replaces: Vec<CategoryId>,
    },
    Remove(CategoryId),
    SetNumber(CategoryId, Decimal),
    NeedsNumber,
    SetDate(CategoryId, DateTime),
    NeedsDate,
    Create,
}

/// `2026-12-28, every Monday`, or nothing without a date.
fn when_label(item: &Item) -> Option<String> {
    let date = aglet_core::dates::format_human_datetime(item.when_date?);
    Some(match &item.recurrence_rule {
        Some(rule) => format!("{date}, {}", rule.display()),
        None => date,
    })
}

/// Splits `cost 300` into its name and number. `$` and `,` are ignored.
fn split_trailing_number(query: &str) -> Option<(&str, Decimal)> {
    let (name, number) = query.rsplit_once(' ')?;
    let digits: String = number.chars().filter(|c| !matches!(c, '$' | ',')).collect();
    Some((name.trim(), digits.parse().ok()?))
}

/// The typed title on one line, or why it cannot be saved.
fn pane_title(edit: &FieldEdit) -> Result<String, String> {
    let title = clean_paste(edit.buffer.text(), false).trim().to_string();
    if title.is_empty() {
        return Err("The title cannot be empty".to_string());
    }
    Ok(title)
}

impl App {
    /// The item the pane shows: the one being edited or read, else the selection.
    pub(crate) fn pane_item(&self) -> Option<&Item> {
        match &self.item_pane {
            Some(pane) => pane.draft.as_deref().or(self.item_by_id(pane.item_id)),
            None => self.selected_item(),
        }
    }

    pub(crate) fn pane_edit(&self) -> Option<&FieldEdit> {
        self.item_pane.as_ref()?.edit.as_ref()
    }

    /// `p`: shows or hides the side pane, also for the next session.
    pub(crate) fn toggle_side_pane(&mut self, store: &Store) -> TuiResult<()> {
        self.show_pane = !self.show_pane;
        self.pane_info = false;
        self.status = if self.show_pane {
            "Side pane shown. i for info".to_string()
        } else {
            "Side pane hidden".to_string()
        };
        self.persist_show_pane(store)
    }

    /// `i`: switches between the item and why it has its categories, showing
    /// the side pane if nothing shows the item yet.
    pub(crate) fn toggle_pane_info(&mut self, store: &Store) -> TuiResult<()> {
        if !self.show_pane && self.item_pane.is_none() {
            self.toggle_side_pane(store)?;
        }
        self.pane_info = !self.pane_info;
        self.pane_scroll = (None, 0);
        self.status.clear();
        Ok(())
    }

    /// Enter on an item.
    pub(crate) fn open_item_full_screen(&mut self) {
        if let Some(item_id) = self.selected_item_id() {
            self.pane_info = false;
            self.item_pane = Some(ItemPane {
                item_id,
                draft: None,
                full_screen: true,
                edit: None,
            });
            self.mode = Mode::ItemPane;
            self.status.clear();
        }
    }

    /// `n`: types the title of a new item in the pane, which shows the date
    /// and categories the item will get.
    pub(crate) fn begin_new_item(&mut self) {
        let mut draft = Item::new(String::new());
        let mut categories: Vec<(CategoryId, Option<DateTime>)> = self
            .new_item_categories()
            .into_iter()
            .map(|category_id| (category_id, None))
            .collect();
        match self.datebook_slot_date() {
            Some((DateSource::Category(category_id), date)) => {
                categories.push((category_id, Some(date)));
            }
            Some((_, date)) => draft.when_date = Some(date),
            None => {}
        }
        for (category_id, date_value) in categories {
            let assignment = Assignment {
                assigned_at: draft.created_at,
                sticky: true,
                origin: None,
                explanation: AssignmentExplanation::Manual { origin: None },
                numeric_value: None,
                date_value,
            };
            draft.assignments.insert(category_id, assignment);
        }
        let section = self
            .current_slot()
            .map(|slot| format!(" in {}", slot.title))
            .unwrap_or_default();
        self.status = format!("New item{section}. Dates in the title count: friday, every monday");
        self.item_pane = Some(ItemPane {
            item_id: draft.id,
            draft: Some(Box::new(draft)),
            full_screen: false,
            edit: Some(FieldEdit {
                field: PaneField::Title,
                replace_on_type: false,
                buffer: TextBuffer::empty(),
                match_index: None,
            }),
        });
        self.mode = Mode::ItemPane;
    }

    /// Categories the current section gives an item added to it. A datebook
    /// places items by date and gives none.
    fn new_item_categories(&self) -> HashSet<CategoryId> {
        let mut targets = self.section_insert_categories();
        targets.retain(|id| {
            self.categories
                .iter()
                .any(|c| c.id == *id && c.value_kind != CategoryValueKind::Date)
        });
        targets
    }

    fn section_insert_categories(&self) -> HashSet<CategoryId> {
        let Some(view) = self.current_view() else {
            return HashSet::new();
        };
        if view.datebook_config.is_some() {
            return HashSet::new();
        }
        let section = self
            .current_slot()
            .and_then(|slot| Self::section_for_context(view, &slot.context).ok()?);
        match section {
            Some(section) => Aglet::section_insert_targets(view, &section),
            None => view.criteria.and_category_ids().collect(),
        }
    }

    /// Shows the date typed in a new item's title, as saving will read it.
    fn update_draft_date(&mut self) {
        let config = &self.classification.ui.config;
        let reads_dates = config.should_run_continuously() && config.run_on_item_save;
        let default_date = match self.datebook_slot_date() {
            Some((DateSource::When, date)) => Some(date),
            _ => None,
        };
        let Some(pane) = &mut self.item_pane else {
            return;
        };
        let (Some(draft), Some(edit)) = (&mut pane.draft, &pane.edit) else {
            return;
        };
        let found = BasicDateParser::default()
            .parse_title(edit.buffer.text(), jiff::Zoned::now().date())
            .filter(|_| reads_dates);
        (draft.when_date, draft.recurrence_rule) = match found {
            Some(DateParseResult::OneTime(date)) => (Some(date.datetime), None),
            Some(DateParseResult::Recurring { first_date, rule }) => {
                (Some(first_date.datetime), Some(rule))
            }
            None => (default_date, None),
        };
    }

    /// Stores the new item, in the section it was started in. An empty title
    /// cancels.
    fn commit_new_item(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let title = self.pane_edit().and_then(|edit| pane_title(edit).ok());
        let (Some(title), Some(pane)) = (title, &self.item_pane) else {
            self.close_item_pane();
            self.status = "Canceled".to_string();
            return Ok(());
        };
        let item_id = pane.item_id;
        let item = Item {
            id: item_id,
            ..Item::new(title)
        };
        let slot_date = self.datebook_slot_date();
        let place = self
            .current_view()
            .filter(|view| view.datebook_config.is_none())
            .zip(self.current_slot());
        let added = aglet.transaction(|| -> TuiResult<_> {
            let options = SaveOptions::on(jiff::Zoned::now().date()).without_semantic();
            let result = aglet.create_item_with(&item, options)?;
            let origin = Some("manual:tui.add".to_string());
            match slot_date {
                Some((DateSource::Category(category_id), date)) => {
                    let value = CategoryValue::Date(date);
                    aglet.assign_item_value_manual(item_id, category_id, value, origin)?;
                }
                // A date in the title wins over the datebook section's.
                Some((_, date)) if aglet.store().get_item(item_id)?.when_date.is_none() => {
                    aglet.set_item_when_date(item_id, Some(date), origin)?;
                }
                _ => {}
            }
            if let Some((view, slot)) = place {
                self.insert_into_context(aglet, item_id, view, &slot.context)?;
            }
            Ok(result)
        });
        let result = match added {
            Ok(result) => result,
            Err(err) => {
                self.status = format!("Not added: {err}");
                return Ok(());
            }
        };
        let categories: Vec<CategoryId> = self.new_item_categories().into_iter().collect();
        self.push_undo(UndoEntry::ItemCreated { item_id });
        self.refresh(aglet.store())?;
        self.set_item_selection_by_id(item_id);
        // The cursor may be on the column edited for the item before.
        self.column_index = self.current_slot_item_column_index();
        self.close_item_pane();

        let mut status = "Item added.".to_string();
        if let Some(date) = self.item_by_id(item_id).and_then(when_label) {
            status.push_str(&format!(" When {date}."));
        }
        if let Some((source @ DateSource::Category(_), date)) = slot_date {
            let date = aglet_core::dates::format_human_datetime(date);
            status.push_str(&format!(" {} {date}.", self.date_source_name(source)));
        }
        if !categories.is_empty() {
            let names = self.category_names_joined(&categories);
            status.push_str(&format!(" Categories: {names}."));
        }
        let known: Vec<String> = self.categories.iter().map(|c| c.name.clone()).collect();
        let unknown = unknown_hashtag_tokens(&item.text, &known);
        if !unknown.is_empty() {
            status.push_str(&format!(" No category named {}.", unknown.join(", ")));
        }
        if self.selected_item_id() != Some(item_id) {
            status.push_str(" It is not in this view.");
        }
        self.status = match self.classification_feedback_for_saved_item(item_id, &result) {
            Some((suffix, true)) => format!("{status} {suffix}. Press C to review."),
            Some((suffix, false)) => format!("{status} {suffix}."),
            None => format!("{status}  Ctrl-Z undo"),
        };
        let _ = self.submit_background_classification(aglet, item_id);
        Ok(())
    }

    pub(crate) fn begin_pane_edit(&mut self, field: PaneField) {
        let Some(item_id) = self.pane_item().map(|item| item.id) else {
            self.status = "No selected item to edit".to_string();
            return;
        };
        self.open_pane_field(item_id, field, self.item_open_full_screen());
    }

    fn open_pane_field(&mut self, item_id: ItemId, field: PaneField, full_screen: bool) {
        let Some(item) = self.item_by_id(item_id) else {
            return;
        };
        let text = match field {
            PaneField::Title => item.text.clone(),
            PaneField::When => item
                .when_date
                .map(aglet_core::dates::format_human_datetime)
                .unwrap_or_default(),
            PaneField::Categories => String::new(),
            PaneField::Note => match item.note.as_deref().map(str::trim_end) {
                Some(note) if !note.is_empty() => format!("{note}\n"),
                _ => String::new(),
            },
        };
        self.status = match field {
            PaneField::Title => "Edit title",
            PaneField::When => "Type a date: tomorrow, next friday, every monday. Empty clears it",
            PaneField::Categories => "Type part of a category name, or Down to browse",
            PaneField::Note => "Write in the note. Esc saves",
        }
        .to_string();
        let edit = FieldEdit {
            field,
            replace_on_type: field == PaneField::When && !text.is_empty(),
            buffer: TextBuffer::new(text),
            match_index: None,
        };
        self.item_pane = Some(ItemPane {
            item_id,
            draft: None,
            full_screen,
            edit: Some(edit),
        });
        self.mode = Mode::ItemPane;
    }

    /// Ctrl-G: opens the title or note being edited, else the note, in
    /// $EDITOR once this key has been handled.
    pub(crate) fn edit_pane_externally(&mut self) {
        if self.pane_edit().is_none() {
            self.begin_pane_edit(PaneField::Note);
        }
        if self.pane_edit().is_some() {
            self.transient.pending_external_edit = Some(ExternalEditorTarget::Pane);
        }
    }

    /// Pastes into the field being edited. False if there is none.
    pub(crate) fn paste_into_pane(&mut self, text: &str) -> bool {
        let Some(edit) = self.item_pane.as_mut().and_then(|pane| pane.edit.as_mut()) else {
            return false;
        };
        edit.drop_replaced_text();
        edit.buffer.insert_text(text, edit.is_note());
        if edit.field == PaneField::Categories {
            self.preselect_category_match();
        }
        self.update_draft_date();
        true
    }

    /// Stops editing the field: back to the item in full screen, to the list
    /// from the side pane.
    fn end_pane_edit(&mut self) {
        match &mut self.item_pane {
            Some(pane) if pane.full_screen => pane.edit = None,
            _ => self.close_item_pane(),
        }
    }

    fn close_item_pane(&mut self) {
        self.item_pane = None;
        self.mode = Mode::Normal;
    }

    pub(crate) fn handle_item_pane_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        match self.pane_edit().map(|edit| edit.field) {
            None => self.handle_item_reading_key(key, aglet)?,
            Some(field) => self.handle_pane_field_key(field, key, aglet)?,
        }
        Ok(false)
    }

    /// Keys while an item is open full screen and no field is being edited.
    fn handle_item_reading_key(&mut self, key: KeyEvent, aglet: &Aglet<'_>) -> TuiResult<()> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('g') if ctrl => self.edit_pane_externally(),
            _ if ctrl => {
                if let Some(redo) = undo_key(key) {
                    self.apply_history(aglet, redo)?;
                    self.follow_selection();
                }
            }
            KeyCode::Esc => {
                self.close_item_pane();
                self.status.clear();
            }
            KeyCode::Down | KeyCode::Char('j') => self.step_pane_item(1),
            KeyCode::Up | KeyCode::Char('k') => self.step_pane_item(-1),
            KeyCode::PageDown => self.scroll_pane(true),
            KeyCode::PageUp => self.scroll_pane(false),
            KeyCode::Char('e') => self.begin_pane_edit(PaneField::Title),
            KeyCode::Char('w') => self.begin_pane_edit(PaneField::When),
            KeyCode::Char('a') => self.begin_pane_edit(PaneField::Categories),
            KeyCode::Char('o') | KeyCode::Enter => self.begin_pane_edit(PaneField::Note),
            KeyCode::Char('d') => {
                if let Some(item_id) = self.pane_item().map(|item| item.id) {
                    let origin = DoneToggleOrigin::ItemPane;
                    self.begin_done_toggle_or_confirm(aglet, item_id, origin)?;
                }
            }
            KeyCode::Char('i') => self.toggle_pane_info(aglet.store())?,
            KeyCode::Char('?') => self.mode = Mode::HelpPanel { scroll: 0 },
            _ => {}
        }
        Ok(())
    }

    /// Undo and redo select the item they changed; show that one.
    fn follow_selection(&mut self) {
        match (&mut self.item_pane, self.slots.get(self.slot_index)) {
            (Some(pane), Some(slot)) if !slot.items.is_empty() => {
                let index = self.item_index.min(slot.items.len() - 1);
                pane.item_id = slot.items[index].id;
            }
            _ => self.close_item_pane(),
        }
    }

    /// Opens the next or previous item of the view, across sections.
    fn step_pane_item(&mut self, delta: i32) {
        let positions: Vec<(usize, usize)> = self
            .slots
            .iter()
            .enumerate()
            .flat_map(|(slot, s)| (0..s.items.len()).map(move |item| (slot, item)))
            .collect();
        let current = positions
            .iter()
            .position(|at| *at == (self.slot_index, self.item_index))
            .unwrap_or(0);
        let next = next_index_clamped(current, positions.len(), delta);
        if let Some(&(slot, item)) = positions.get(next) {
            self.set_item_selection_by_id(self.slots[slot].items[item].id);
            // An item can be in several sections; stay in the one stepped to.
            self.slot_index = slot;
            self.item_index = item;
            self.follow_selection();
            self.status.clear();
        }
    }

    /// Lines scrolled down in the pane. Showing another item starts at its top.
    pub(crate) fn pane_scroll_offset(&self) -> usize {
        let (scrolled_id, offset) = self.pane_scroll;
        if scrolled_id == self.pane_item().map(|item| item.id) {
            offset.min(self.pane_scroll_max.get())
        } else {
            0
        }
    }

    pub(crate) fn scroll_pane(&mut self, down: bool) {
        let offset = self.pane_scroll_offset();
        let offset = if down {
            (offset + SCROLL_STEP).min(self.pane_scroll_max.get())
        } else {
            offset.saturating_sub(SCROLL_STEP)
        };
        self.pane_scroll = (self.pane_item().map(|item| item.id), offset);
    }

    fn handle_pane_field_key(
        &mut self,
        field: PaneField,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let is_note = field == PaneField::Note;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => return self.leave_pane_field(field, aglet),
            KeyCode::Enter if !is_note => return self.commit_pane_field(aglet),
            _ if is_ctrl_s(key) => return self.commit_pane_field(aglet),
            // In the note, Tab types a tab.
            KeyCode::Tab if !is_note => return self.step_pane_field(field, 1, aglet),
            KeyCode::BackTab => return self.step_pane_field(field, -1, aglet),
            KeyCode::Char('g') if ctrl => {
                if is_note || field == PaneField::Title {
                    self.edit_pane_externally();
                }
                return Ok(());
            }
            KeyCode::Down | KeyCode::Up if field == PaneField::Categories => {
                self.move_category_match(key.code == KeyCode::Down);
                return Ok(());
            }
            _ => {}
        }
        let Some(edit) = self.item_pane.as_mut().and_then(|pane| pane.edit.as_mut()) else {
            return Ok(());
        };
        let types = matches!(key.code, KeyCode::Char(c) if !ctrl || matches!(c, 'v' | 'u'));
        if types || matches!(key.code, KeyCode::Backspace | KeyCode::Delete) {
            edit.drop_replaced_text();
        }
        edit.replace_on_type = false;
        let before = edit.buffer.text().to_string();
        edit.buffer.handle_key_event(key, is_note);
        if edit.buffer.text() != before {
            match field {
                PaneField::Categories => self.preselect_category_match(),
                PaneField::Title => self.update_draft_date(),
                PaneField::When | PaneField::Note => {}
            }
        }
        Ok(())
    }

    /// Tab and Shift-Tab: saves the field and opens the next or previous one.
    /// If it cannot be saved it stays open. An empty category search has
    /// nothing to save.
    fn step_pane_field(
        &mut self,
        field: PaneField,
        delta: i32,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let (Some(pane), Some(edit)) = (&self.item_pane, self.pane_edit()) else {
            return Ok(());
        };
        let (item_id, full_screen) = (pane.item_id, pane.full_screen);
        let mut saved = None;
        if field != PaneField::Categories || !edit.buffer.trimmed().is_empty() {
            self.commit_pane_field(aglet)?;
            if self.pane_edit().is_some() {
                return Ok(());
            }
            // An empty title canceled the new item.
            if self.item_by_id(item_id).is_none() {
                return Ok(());
            }
            saved = Some(std::mem::take(&mut self.status)).filter(|status| status != NOT_CHANGED);
        }
        let index = FIELDS.iter().position(|f| *f == field).unwrap_or(0);
        self.open_pane_field(
            item_id,
            FIELDS[next_index(index, FIELDS.len(), delta)],
            full_screen,
        );
        if let Some(saved) = saved {
            self.status = saved;
        }
        Ok(())
    }

    /// Saves the field being edited: Enter, Ctrl-S, or a return from $EDITOR.
    /// If it cannot be saved the status says why and the field stays open.
    pub(crate) fn commit_pane_field(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        match self.pane_edit().map(|edit| edit.field) {
            Some(PaneField::Title) => self.commit_pane_title(aglet),
            Some(PaneField::When) => self.commit_pane_when(aglet),
            Some(PaneField::Categories) => self.commit_pane_category(aglet),
            Some(PaneField::Note) => self.commit_pane_note(aglet),
            None => Ok(()),
        }
    }

    /// Esc: saves what was typed, except for the category field, whose text is
    /// only a search. A title or date that is not valid is dropped, so Esc
    /// always leaves.
    fn leave_pane_field(&mut self, field: PaneField, aglet: &Aglet<'_>) -> TuiResult<()> {
        if self.adding_item() {
            return self.commit_new_item(aglet);
        }
        let invalid = match self.pane_edit() {
            Some(edit) if field == PaneField::Title => pane_title(edit).err(),
            Some(edit) if field == PaneField::When => {
                App::parse_when_datetime_input(edit.buffer.text())
                    .err()
                    .map(|err| err.to_string())
            }
            _ => None,
        };
        if let Some(reason) = invalid {
            self.end_pane_edit();
            self.status = format!("Not changed. {reason}");
            return Ok(());
        }
        if field == PaneField::Categories {
            return self.end_unchanged_pane_edit();
        }
        self.commit_pane_field(aglet)
    }

    fn end_unchanged_pane_edit(&mut self) -> TuiResult<()> {
        self.end_pane_edit();
        self.status = NOT_CHANGED.to_string();
        Ok(())
    }

    /// The pane holds a new item whose title is being typed.
    pub(crate) fn adding_item(&self) -> bool {
        self.item_pane
            .as_ref()
            .is_some_and(|pane| pane.draft.is_some())
    }

    fn commit_pane_title(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        if self.adding_item() {
            return self.commit_new_item(aglet);
        }
        let (Some(item), Some(edit)) = (self.pane_item(), self.pane_edit()) else {
            return self.end_unchanged_pane_edit();
        };
        let title = match pane_title(edit) {
            Ok(title) => title,
            Err(reason) => {
                self.status = reason;
                return Ok(());
            }
        };
        if title == item.text {
            return self.end_unchanged_pane_edit();
        }
        self.save_item_text(aglet, "Title changed", |item| item.text = title)
    }

    fn commit_pane_note(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let (Some(item), Some(edit)) = (self.pane_item(), self.pane_edit()) else {
            return self.end_unchanged_pane_edit();
        };
        let note = edit.buffer.text().trim_end().to_string();
        if note == item.note.as_deref().unwrap_or_default().trim_end() {
            return self.end_unchanged_pane_edit();
        }
        self.save_item_text(aglet, "Note changed", |item| {
            item.note = (!note.is_empty()).then_some(note);
        })
    }

    /// Saves a title or note change, then queues background classification,
    /// which only reads those two fields.
    fn save_item_text(
        &mut self,
        aglet: &Aglet<'_>,
        what: &str,
        change: impl FnOnce(&mut Item),
    ) -> TuiResult<()> {
        let Some(item_id) = self.pane_item().map(|item| item.id) else {
            return Ok(());
        };
        let saved = self.save_pane_change(aglet, item_id, what, &[], || {
            let mut item = aglet.store().get_item(item_id)?;
            change(&mut item);
            item.modified_at = Timestamp::now();
            let options = SaveOptions::on(jiff::Zoned::now().date()).without_semantic();
            aglet.update_item_with(&item, options)?;
            Ok(())
        })?;
        if saved {
            let _ = self.submit_background_classification(aglet, item_id);
        }
        Ok(())
    }

    fn commit_pane_when(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let (Some(item), Some(edit)) = (self.pane_item(), self.pane_edit()) else {
            return self.end_unchanged_pane_edit();
        };
        if edit.replace_on_type {
            return self.end_unchanged_pane_edit();
        }
        let parsed = match Self::parse_when_datetime_input(edit.buffer.text()) {
            Ok(parsed) => parsed,
            Err(err) => {
                self.status = err.to_string();
                return Ok(());
            }
        };
        let (item_id, old) = (item.id, item.when_date);
        let (new, rule) = match parsed {
            Some((date, rule)) => (Some(date), rule),
            None => (None, None),
        };
        if new == old && rule.is_none() {
            return self.end_unchanged_pane_edit();
        }
        let label = |date: Option<DateTime>| {
            date.map_or("none".to_string(), aglet_core::dates::format_human_datetime)
        };
        let what = format!("When {} to {}", label(old), label(new));
        self.save_pane_change(aglet, item_id, &what, &[], || {
            let origin = Some("manual:tui.pane".to_string());
            aglet.set_item_when_date(item_id, new, origin)?;
            // A new one-time date keeps the item's recurrence; clearing the
            // date clears it.
            if rule.is_some() || new.is_none() {
                aglet.set_item_recurrence_rule(item_id, rule)?;
            }
            Ok(())
        })?;
        Ok(())
    }

    fn move_category_match(&mut self, down: bool) {
        let len = self.pane_category_matches().len();
        let Some(edit) = self.item_pane.as_mut().and_then(|pane| pane.edit.as_mut()) else {
            return;
        };
        edit.match_index = match edit.match_index {
            _ if len == 0 => None,
            None => Some(0),
            Some(index) => Some(next_index_clamped(index, len, if down { 1 } else { -1 })),
        };
    }

    /// After typing: highlights the first match, but never the create row, so
    /// a typo and Enter cannot create a category.
    fn preselect_category_match(&mut self) {
        let first = self
            .pane_category_matches()
            .first()
            .is_some_and(|first| first.action != MatchAction::Create);
        if let Some(edit) = self.item_pane.as_mut().and_then(|pane| pane.edit.as_mut()) {
            edit.match_index = (first && !edit.buffer.trimmed().is_empty()).then_some(0);
        }
    }

    /// Indices of category rows an item can be given by hand: everything but
    /// the reserved categories and their children.
    fn assignable_category_rows(&self) -> Vec<usize> {
        let mut in_reserved = false;
        let mut rows = Vec::new();
        for (index, row) in self.category_rows.iter().enumerate() {
            if row.depth == 0 {
                in_reserved = row.is_reserved;
            }
            if !in_reserved {
                rows.push(index);
            }
        }
        rows
    }

    /// Rows under the category input. Empty input lists what is assigned, then
    /// the rest; text narrows all of them by name. `cost 300` sets a number and
    /// `due friday` a date.
    pub(crate) fn pane_category_matches(&self) -> Vec<CategoryMatch> {
        let (Some(item), Some(edit)) = (self.pane_item(), self.pane_edit()) else {
            return Vec::new();
        };
        let query = edit.buffer.trimmed();
        let assignable = self.assignable_category_rows();
        if query.is_empty() {
            let direct = aglet_core::query::display_category_ids(item, &self.categories);
            let id = |index: &usize| self.category_rows[*index].id;
            let assigned = assignable
                .iter()
                .filter(|index| direct.contains(&id(index)))
                .map(|index| CategoryMatch {
                    name: self.category_rows[*index].name.clone(),
                    detail: self.match_detail(*index, "remove"),
                    action: MatchAction::Remove(id(index)),
                });
            let rest = assignable
                .iter()
                .filter(|index| !item.assignments.contains_key(&id(index)))
                .map(|index| self.category_match(item, *index));
            return assigned.chain(rest).collect();
        }

        let mut rows = self.filter_category_row_indices_by_query(assignable.clone(), query);
        rows.sort_by_key(|index| {
            let name = self.category_rows[*index].name.to_lowercase();
            let query = query.to_lowercase();
            (name != query, !name.starts_with(&query))
        });
        let mut matches: Vec<CategoryMatch> = rows
            .into_iter()
            .map(|index| self.category_match(item, index))
            .collect();
        // The longest name first, so `due date friday` is not read as `due`.
        for (space, _) in query.rmatch_indices(' ') {
            let today = jiff::Zoned::now().date();
            let phrase = &query[space + 1..];
            let Some((date, None)) = aglet_core::dates::parse_when(phrase, today) else {
                continue;
            };
            for index in
                self.filter_category_row_indices_by_query(assignable.clone(), &query[..space])
            {
                let row = &self.category_rows[index];
                let action = MatchAction::SetDate(row.id, date);
                if row.value_kind == CategoryValueKind::Date
                    && !matches.iter().any(|m| m.name == row.name)
                {
                    let date = aglet_core::dates::format_human_datetime(date);
                    matches.push(CategoryMatch {
                        name: row.name.clone(),
                        detail: format!("set to {date}"),
                        action,
                    });
                }
            }
        }
        if let Some((name, value)) = split_trailing_number(query) {
            let numeric = self
                .filter_category_row_indices_by_query(assignable, name)
                .into_iter()
                .filter(|index| self.category_rows[*index].value_kind == CategoryValueKind::Numeric)
                .map(|index| CategoryMatch {
                    name: self.category_rows[index].name.clone(),
                    detail: format!("set to {value}"),
                    action: MatchAction::SetNumber(self.category_rows[index].id, value),
                });
            matches.extend(numeric);
        }
        let sets_value = matches.iter().any(|m| {
            matches!(
                m.action,
                MatchAction::SetNumber(..) | MatchAction::SetDate(..)
            )
        });
        if !sets_value && !self.category_name_exists_elsewhere(query, None) {
            matches.push(CategoryMatch {
                name: format!("create \"{query}\""),
                detail: String::new(),
                action: MatchAction::Create,
            });
        }
        matches
    }

    /// `Priority, replaces High`: the row's parent, then the effect of Enter.
    fn match_detail(&self, row_index: usize, effect: &str) -> String {
        let parent = self
            .category_by_id(self.category_rows[row_index].id)
            .and_then(|category| self.category_name(category.parent?));
        [parent.unwrap_or_default(), effect]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn category_match(&self, item: &Item, row_index: usize) -> CategoryMatch {
        let row = &self.category_rows[row_index];
        let assigned = item.assignments.get(&row.id);
        let (effect, action) = if row.value_kind == CategoryValueKind::Numeric {
            let current = assigned.and_then(|assignment| assignment.numeric_value);
            let effect = match current {
                Some(value) => format!("{value}, type a number to change it"),
                None => "type a number".to_string(),
            };
            (effect, MatchAction::NeedsNumber)
        } else if row.value_kind == CategoryValueKind::Date {
            let current = assigned.and_then(|assignment| assignment.date_value);
            let effect = match current.map(aglet_core::dates::format_human_datetime) {
                Some(date) => format!("{date}, type a date to change it"),
                None => "type a date".to_string(),
            };
            (effect, MatchAction::NeedsDate)
        } else if assigned.is_some() {
            ("remove".to_string(), MatchAction::Remove(row.id))
        } else {
            let replaces: Vec<CategoryId> =
                exclusive_siblings_to_clear(&self.category_rows, row_index)
                    .into_iter()
                    .filter(|id| item.assignments.contains_key(id))
                    .collect();
            let effect = if replaces.is_empty() {
                String::new()
            } else {
                format!("replaces {}", self.category_names_joined(&replaces))
            };
            let id = row.id;
            (effect, MatchAction::Add { id, replaces })
        };
        CategoryMatch {
            name: row.name.clone(),
            detail: self.match_detail(row_index, &effect),
            action,
        }
    }

    fn category_names_joined(&self, ids: &[CategoryId]) -> String {
        let names: Vec<&str> = ids
            .iter()
            .filter_map(|id| self.category_name(*id))
            .collect();
        names.join(", ")
    }

    fn commit_pane_category(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(item_id) = self.pane_item().map(|item| item.id) else {
            return self.end_unchanged_pane_edit();
        };
        let Some(edit) = self.pane_edit() else {
            return Ok(());
        };
        let query = edit.buffer.trimmed().to_string();
        let chosen = edit
            .match_index
            .and_then(|index| self.pane_category_matches().into_iter().nth(index));
        let Some(chosen) = chosen else {
            if query.is_empty() {
                return self.end_unchanged_pane_edit();
            }
            self.status = format!("No category matches. Down then Enter creates \"{query}\"");
            return Ok(());
        };
        let name = chosen.name;
        let origin = || Some("manual:tui.pane".to_string());
        match chosen.action {
            MatchAction::Add { id, replaces } => {
                let parent = self
                    .category_by_id(id)
                    .and_then(|category| self.category_name(category.parent?));
                let what = match parent {
                    Some(parent) if !replaces.is_empty() => {
                        format!(
                            "{parent} {} to {name}",
                            self.category_names_joined(&replaces)
                        )
                    }
                    _ => format!("Added {name}"),
                };
                let mut expected = replaces;
                expected.push(id);
                self.save_pane_change(aglet, item_id, &what, &expected, || {
                    aglet.assign_item_manual(item_id, id, origin()).map(|_| ())
                })?;
            }
            MatchAction::Remove(id) => {
                let what = format!("Removed {name}");
                self.save_pane_change(aglet, item_id, &what, &[id], || {
                    aglet.unassign_item_manual(item_id, id).map(|_| ())
                })?;
            }
            MatchAction::SetNumber(id, value) => {
                let what = format!("{name} set to {value}");
                self.save_pane_change(aglet, item_id, &what, &[id], || {
                    aglet
                        .assign_item_numeric_manual(item_id, id, value, origin())
                        .map(|_| ())
                })?;
            }
            MatchAction::NeedsNumber => {
                if let Some(edit) = self.item_pane.as_mut().and_then(|pane| pane.edit.as_mut()) {
                    edit.buffer.set(format!("{name} "));
                }
                self.preselect_category_match();
                self.status = format!("Type a number for {name}");
            }
            MatchAction::SetDate(id, date) => {
                let label = aglet_core::dates::format_human_datetime(date);
                let what = format!("{name} set to {label}");
                let value = CategoryValue::Date(date);
                self.save_pane_change(aglet, item_id, &what, &[id], || {
                    aglet
                        .assign_item_value_manual(item_id, id, value, origin())
                        .map(|_| ())
                })?;
            }
            MatchAction::NeedsDate => {
                if let Some(edit) = self.item_pane.as_mut().and_then(|pane| pane.edit.as_mut()) {
                    edit.buffer.set(format!("{name} "));
                }
                self.preselect_category_match();
                self.status = format!("Type a date for {name}: tomorrow, next friday, 2027-01-29");
            }
            MatchAction::Create => {
                let mut category = Category::new(query.clone());
                category.enable_implicit_string = true;
                let id = category.id;
                let what = format!("Created and added {query}");
                self.save_pane_change(aglet, item_id, &what, &[id], || {
                    aglet.store().create_category(&category)?;
                    aglet.assign_item_manual(item_id, id, origin()).map(|_| ())
                })?;
            }
        }
        Ok(())
    }

    /// Runs one field's `change` as a single transaction and undo step, then
    /// leaves the field. The status says `what` changed and names categories
    /// that rules added or removed beyond the `expected` ones. If the change
    /// is refused nothing is written, the field stays open, and this returns
    /// false.
    fn save_pane_change(
        &mut self,
        aglet: &Aglet<'_>,
        item_id: ItemId,
        what: &str,
        expected: &[CategoryId],
        change: impl FnOnce() -> Result<(), AgletError>,
    ) -> TuiResult<bool> {
        let title_edited = self
            .pane_edit()
            .is_some_and(|edit| edit.field == PaneField::Title);
        let before = ItemSnapshot::capture(aglet.store(), item_id, &[])?;
        if let Err(err) = aglet.transaction(change) {
            self.status = format!("Not saved: {err}");
            return Ok(false);
        }
        let after = ItemSnapshot::capture(aglet.store(), item_id, &[])?;
        self.refresh(aglet.store())?;
        self.set_item_selection_by_id(item_id);
        self.end_pane_edit();

        let shown = |snapshot: &ItemSnapshot| {
            aglet_core::query::display_category_ids(&snapshot.item, &self.categories)
        };
        let (old, new) = (shown(&before), shown(&after));
        let only_in = |a: &[CategoryId], b: &[CategoryId]| -> Vec<CategoryId> {
            a.iter()
                .filter(|id| !b.contains(id) && !expected.contains(id))
                .copied()
                .collect()
        };
        let mut status = format!("Saved. {what}.");
        let (old_when, new_when) = (when_label(&before.item), when_label(&after.item));
        if title_edited && old_when != new_when {
            let date = new_when.unwrap_or("none".to_string());
            status.push_str(&format!(" When {date}."));
        }
        for (verb, ids) in [
            ("added", only_in(&new, &old)),
            ("removed", only_in(&old, &new)),
        ] {
            if !ids.is_empty() {
                let names = self.category_names_joined(&ids);
                status.push_str(&format!(" Rules {verb} {names}."));
            }
        }
        if self.selected_item_id() != Some(item_id) {
            status.push_str(" The item is no longer in this view.");
        }
        self.status = format!("{status}  Ctrl-Z undo");
        self.push_undo(UndoEntry::ItemsEdited(vec![(before, after)]));
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trailing_number_is_split_from_the_category_name() {
        assert_eq!(
            split_trailing_number("unit cost $1,250.50"),
            Some(("unit cost", "1250.50".parse().unwrap()))
        );
        assert_eq!(split_trailing_number("phase two"), None);
        assert_eq!(split_trailing_number("300"), None);
    }
}
