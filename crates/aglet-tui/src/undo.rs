use std::collections::HashSet;
use std::time::{Duration, Instant};

use aglet_core::aglet::{Aglet, SaveOptions};
use aglet_core::classification::SuggestionStatus;
use aglet_core::error::AgletError;
use aglet_core::model::{
    Assignment, AssignmentExplanation, AssignmentSource, CategoryId, Item, ItemId,
};
use aglet_core::store::Store;
use jiff::Timestamp;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::modes::board::exclusive_siblings_to_clear;
use crate::{truncate_str, App, TransientStatus, TuiResult};

const UNDO_STACK_MAX: usize = 50;

#[derive(Default)]
pub(crate) struct UndoState {
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
}

/// Pushes `entry`, dropping the oldest entry once the stack exceeds `UNDO_STACK_MAX`.
fn push_capped(stack: &mut Vec<UndoEntry>, entry: UndoEntry) {
    stack.push(entry);
    if stack.len() > UNDO_STACK_MAX {
        stack.remove(0);
    }
}

impl UndoState {
    /// Records a new user action; this invalidates the redo history.
    pub(crate) fn push(&mut self, entry: UndoEntry) {
        self.redo_stack.clear();
        push_capped(&mut self.undo_stack, entry);
    }

    pub(crate) fn has_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub(crate) fn has_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
}

/// Everything one edit can change on an item.
#[derive(Clone, Debug)]
pub(crate) struct ItemSnapshot {
    pub(crate) item: Item,
    vetoes: HashSet<CategoryId>,
    /// Status of the suggestions the edit decided.
    suggestions: Vec<(Uuid, SuggestionStatus)>,
}

impl ItemSnapshot {
    pub(crate) fn capture(
        store: &Store,
        item_id: ItemId,
        suggestion_ids: &[Uuid],
    ) -> TuiResult<Self> {
        let mut suggestions = Vec::new();
        for id in suggestion_ids {
            if let Some(suggestion) = store.get_classification_suggestion(*id)? {
                suggestions.push((*id, suggestion.status));
            }
        }
        Ok(Self {
            item: store.get_item(item_id)?,
            vetoes: store.get_vetoes_for_item(item_id)?,
            suggestions,
        })
    }

    /// Whether undoing from `after` to `self` would change anything.
    fn differs_from(&self, after: &Self) -> bool {
        let (old, new) = (&self.item, &after.item);
        old.text != new.text
            || old.note != new.note
            || old.when_date != new.when_date
            || old.is_done != new.is_done
            || old.done_date != new.done_date
            || old.recurrence_rule != new.recurrence_rule
            || old.assignments != new.assignments
            || self.vetoes != after.vetoes
            || self.suggestions != after.suggestions
    }
}

/// Sets `current` back to `before` if the edit changed it.
fn revert_field<T: Clone + PartialEq>(current: &mut T, before: &T, after: &T) {
    if before != after {
        current.clone_from(before);
    }
}

/// Captures enough state to reverse a single TUI mutation.
#[derive(Clone, Debug)]
pub(crate) enum UndoEntry {
    ItemCreated {
        item_id: ItemId,
    },
    /// Undo puts back whatever differs between the two snapshots; swapping
    /// them gives the redo.
    ItemEdited {
        before: Box<ItemSnapshot>,
        after: Box<ItemSnapshot>,
    },
    ItemDeleted {
        item: Box<Item>,
    },
    ItemDoneToggled {
        item_id: ItemId,
        was_done: bool,
    },
    CategoryAssigned {
        item_id: ItemId,
        category_id: CategoryId,
    },
    CategoryUnassigned {
        item_id: ItemId,
        category_id: CategoryId,
        old_assignment: Assignment,
    },
    NumericValueSet {
        item_id: ItemId,
        category_id: CategoryId,
        old_value: Option<Decimal>,
    },
    BatchDone {
        item_ids: Vec<ItemId>,
    },
}

impl UndoEntry {
    fn description(&self) -> String {
        match self {
            Self::ItemCreated { .. } => "item creation".to_string(),
            Self::ItemEdited { .. } => "item edit".to_string(),
            Self::ItemDeleted { item } => {
                format!("deletion of \"{}\"", truncate_str(&item.text, 30))
            }
            Self::ItemDoneToggled { was_done: true, .. } => "mark undone".to_string(),
            Self::ItemDoneToggled {
                was_done: false, ..
            } => "mark done".to_string(),
            Self::CategoryAssigned { .. } => "category assignment".to_string(),
            Self::CategoryUnassigned { .. } => "category unassignment".to_string(),
            Self::NumericValueSet { .. } => "numeric value change".to_string(),
            Self::BatchDone { item_ids } => format!("batch done ({} items)", item_ids.len()),
        }
    }
}

/// Re-applies a manual assignment (numeric when `numeric_value` is set),
/// ignoring failures, as undo/redo restores do.
fn restore_manual_assignment(
    aglet: &Aglet<'_>,
    item_id: ItemId,
    category_id: CategoryId,
    numeric_value: Option<Decimal>,
) {
    let origin = Some("undo:restore".to_string());
    let _ = match numeric_value {
        Some(value) => aglet.assign_item_numeric_manual(item_id, category_id, value, origin),
        None => aglet.assign_item_manual(item_id, category_id, origin),
    };
}

impl App {
    pub(crate) fn push_undo(&mut self, entry: UndoEntry) {
        self.undo.push(entry);
    }

    /// Runs `change`, which edits `item_id` and may decide `suggestion_ids`, in
    /// one transaction and records it as one undo step. An error rolls it back
    /// and records nothing.
    pub(crate) fn edit_item_undoably<T>(
        &mut self,
        aglet: &Aglet<'_>,
        item_id: ItemId,
        suggestion_ids: &[Uuid],
        change: impl FnOnce() -> TuiResult<T>,
    ) -> TuiResult<T> {
        let before = ItemSnapshot::capture(aglet.store(), item_id, suggestion_ids)?;
        let value = aglet.transaction(change)?;
        let after = ItemSnapshot::capture(aglet.store(), item_id, suggestion_ids)?;
        if before.differs_from(&after) {
            self.push_undo(UndoEntry::ItemEdited {
                before: Box::new(before),
                after: Box::new(after),
            });
        }
        Ok(value)
    }

    /// Puts back what an edit changed, and only that: anything changed since
    /// by another process (a CLI `claim`, background classification) stays.
    /// Rows are restored as they were, provenance included, so category rules
    /// and actions do not run again.
    fn revert_item_edit(
        &self,
        aglet: &Aglet<'_>,
        before: &ItemSnapshot,
        after: &ItemSnapshot,
    ) -> TuiResult<()> {
        let store = aglet.store();
        let item_id = before.item.id;
        aglet.transaction(|| -> Result<(), AgletError> {
            let mut item = store.get_item(item_id)?;
            let (old, new) = (&before.item, &after.item);
            revert_field(&mut item.text, &old.text, &new.text);
            revert_field(&mut item.note, &old.note, &new.note);
            revert_field(&mut item.when_date, &old.when_date, &new.when_date);
            revert_field(&mut item.is_done, &old.is_done, &new.is_done);
            revert_field(&mut item.done_date, &old.done_date, &new.done_date);
            revert_field(
                &mut item.recurrence_rule,
                &old.recurrence_rule,
                &new.recurrence_rule,
            );
            item.modified_at = Timestamp::now();
            store.update_item(&item)?;

            for category_id in new.assignments.keys() {
                if !old.assignments.contains_key(category_id) {
                    store.unassign_item(item_id, *category_id)?;
                }
            }
            for (category_id, assignment) in &old.assignments {
                if new.assignments.get(category_id) == Some(assignment) {
                    continue;
                }
                // Skip a category deleted since the edit.
                let Some(row) = self
                    .category_rows
                    .iter()
                    .position(|row| row.id == *category_id)
                else {
                    continue;
                };
                for sibling_id in exclusive_siblings_to_clear(&self.category_rows, row) {
                    store.unassign_item(item_id, sibling_id)?;
                }
                store.assign_item(item_id, *category_id, assignment)?;
            }

            for category_id in after.vetoes.difference(&before.vetoes) {
                store.remove_assignment_veto(item_id, *category_id)?;
            }
            for category_id in before.vetoes.difference(&after.vetoes) {
                store.add_assignment_veto(item_id, *category_id, Some("undo:restore"))?;
            }
            for (id, status) in &before.suggestions {
                if !after.suggestions.contains(&(*id, *status)) {
                    store.set_suggestion_status(*id, *status)?;
                }
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Apply an undo/redo entry, returning the inverse entry that can reverse it.
    fn apply_entry(&mut self, entry: UndoEntry, aglet: &Aglet<'_>) -> TuiResult<UndoEntry> {
        let reference_date = jiff::Zoned::now().date();
        // The item to select afterwards; undo can move it to another section.
        let mut select = None;
        let inverse = match entry {
            UndoEntry::ItemCreated { item_id } => {
                let item = aglet.store().get_item(item_id)?;
                aglet.delete_item(item_id, "undo")?;
                UndoEntry::ItemDeleted {
                    item: Box::new(item),
                }
            }
            UndoEntry::ItemEdited { before, after } => {
                self.revert_item_edit(aglet, &before, &after)?;
                select = Some(before.item.id);
                UndoEntry::ItemEdited {
                    before: after,
                    after: before,
                }
            }
            UndoEntry::ItemDeleted { item } => {
                aglet.create_item_with(&item, SaveOptions::on(reference_date))?;
                let mut restored = aglet.store().get_item(item.id)?;
                restored.note = item.note.clone();
                restored.is_done = item.is_done;
                restored.done_date = item.done_date;
                restored.modified_at = Timestamp::now();
                aglet.update_item_with(&restored, SaveOptions::on(reference_date))?;
                for (cat_id, assignment) in &item.assignments {
                    if assignment.source() == AssignmentSource::Manual {
                        restore_manual_assignment(
                            aglet,
                            item.id,
                            *cat_id,
                            assignment.numeric_value,
                        );
                    }
                }
                select = Some(item.id);
                UndoEntry::ItemCreated { item_id: item.id }
            }
            UndoEntry::ItemDoneToggled { item_id, was_done } => {
                aglet.toggle_item_done(item_id)?;
                select = Some(item_id);
                UndoEntry::ItemDoneToggled {
                    item_id,
                    was_done: !was_done,
                }
            }
            UndoEntry::CategoryAssigned {
                item_id,
                category_id,
            } => {
                let old_assignment = aglet
                    .store()
                    .get_item(item_id)
                    .ok()
                    .and_then(|item| item.assignments.get(&category_id).cloned())
                    .unwrap_or(Assignment {
                        assigned_at: Timestamp::now(),
                        sticky: false,
                        origin: None,
                        explanation: AssignmentExplanation::Manual { origin: None },
                        numeric_value: None,
                    });
                let _ = aglet.unassign_item_manual(item_id, category_id);
                select = Some(item_id);
                UndoEntry::CategoryUnassigned {
                    item_id,
                    category_id,
                    old_assignment,
                }
            }
            UndoEntry::CategoryUnassigned {
                item_id,
                category_id,
                old_assignment,
            } => {
                restore_manual_assignment(
                    aglet,
                    item_id,
                    category_id,
                    old_assignment.numeric_value,
                );
                select = Some(item_id);
                UndoEntry::CategoryAssigned {
                    item_id,
                    category_id,
                }
            }
            UndoEntry::NumericValueSet {
                item_id,
                category_id,
                old_value,
            } => {
                let current_value = aglet.store().get_item(item_id).ok().and_then(|item| {
                    item.assignments
                        .get(&category_id)
                        .and_then(|assignment| assignment.numeric_value)
                });
                if old_value.is_some() {
                    restore_manual_assignment(aglet, item_id, category_id, old_value);
                } else {
                    let _ = aglet.unassign_item_manual(item_id, category_id);
                }
                select = Some(item_id);
                UndoEntry::NumericValueSet {
                    item_id,
                    category_id,
                    old_value: current_value,
                }
            }
            UndoEntry::BatchDone { item_ids } => {
                for item_id in &item_ids {
                    let _ = aglet.toggle_item_done(*item_id);
                }
                UndoEntry::BatchDone { item_ids }
            }
        };
        self.refresh(aglet.store())?;
        if let Some(item_id) = select {
            self.set_item_selection_by_id(item_id);
        }
        Ok(inverse)
    }

    pub(crate) fn apply_undo(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        self.apply_history(aglet, false)
    }

    pub(crate) fn apply_redo(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        self.apply_history(aglet, true)
    }

    /// Pops the newest undo (or redo) entry, applies it, and files its
    /// inverse on the opposite stack.
    fn apply_history(&mut self, aglet: &Aglet<'_>, redo: bool) -> TuiResult<()> {
        let (popped, empty_status, verb) = if redo {
            (self.undo.redo_stack.pop(), "Nothing to redo", "Redid")
        } else {
            (self.undo.undo_stack.pop(), "Nothing to undo", "Undid")
        };
        let Some(entry) = popped else {
            self.status = empty_status.to_string();
            return Ok(());
        };
        let desc = entry.description();
        let inverse = self.apply_entry(entry, aglet)?;
        let opposite = if redo {
            &mut self.undo.undo_stack
        } else {
            &mut self.undo.redo_stack
        };
        push_capped(opposite, inverse);
        self.transient.status = Some(TransientStatus {
            message: format!("{verb} {desc}"),
            expires_at: Instant::now() + Duration::from_secs(3),
        });
        Ok(())
    }
}
