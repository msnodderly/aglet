use std::time::{Duration, Instant};

use aglet_core::aglet::{Aglet, SaveOptions};
use aglet_core::model::{
    Assignment, AssignmentExplanation, AssignmentSource, CategoryId, Item, ItemId,
};
use jiff::Timestamp;
use rust_decimal::Decimal;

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

/// Captures enough state to reverse a single TUI mutation.
#[derive(Clone, Debug)]
pub(crate) enum UndoEntry {
    ItemCreated {
        item_id: ItemId,
    },
    ItemEdited {
        item_id: ItemId,
        old_text: String,
        old_note: Option<String>,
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

    /// Apply an undo/redo entry, returning the inverse entry that can reverse it.
    fn apply_entry(&mut self, entry: UndoEntry, aglet: &Aglet<'_>) -> TuiResult<UndoEntry> {
        let reference_date = jiff::Zoned::now().date();
        // The item to select once the entry is applied (before the refresh).
        let mut select = None;
        let inverse = match entry {
            UndoEntry::ItemCreated { item_id } => {
                let item = aglet.store().get_item(item_id)?;
                aglet.delete_item(item_id, "undo")?;
                UndoEntry::ItemDeleted {
                    item: Box::new(item),
                }
            }
            UndoEntry::ItemEdited {
                item_id,
                old_text,
                old_note,
            } => {
                let mut item = aglet.store().get_item(item_id)?;
                let inverse = UndoEntry::ItemEdited {
                    item_id,
                    old_text: std::mem::replace(&mut item.text, old_text),
                    old_note: std::mem::replace(&mut item.note, old_note),
                };
                item.modified_at = Timestamp::now();
                aglet.update_item_with(&item, SaveOptions::on(reference_date))?;
                inverse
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
        if let Some(item_id) = select {
            self.set_item_selection_by_id(item_id);
        }
        self.refresh(aglet.store())?;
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
