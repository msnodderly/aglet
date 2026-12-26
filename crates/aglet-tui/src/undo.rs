use std::collections::HashSet;
use std::time::{Duration, Instant};

use aglet_core::aglet::Aglet;
use aglet_core::classification::SuggestionStatus;
use aglet_core::error::AgletError;
use aglet_core::model::{CategoryId, CategoryValue, Item, ItemId, ItemLink, ItemLinkKind};
use aglet_core::store::Store;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::Timestamp;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::modes::board::exclusive_siblings_to_clear;
use crate::modes::confirm_delete::plural;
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

/// `Some(false)` for the undo key, `Some(true)` for redo. Many terminals send
/// Ctrl-Shift-Z as plain Ctrl-Z, so redo is Ctrl-Y too, as in text fields.
/// `key` must have Ctrl held.
pub(crate) fn undo_key(key: KeyEvent) -> Option<bool> {
    match key.code {
        KeyCode::Char('z') => Some(key.modifiers.contains(KeyModifiers::SHIFT)),
        KeyCode::Char('Z' | 'y') => Some(true),
        _ => None,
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

/// An item whose done state was switched, and what that changed around it.
#[derive(Clone, Debug)]
pub(crate) struct DoneToggle {
    before: Box<ItemSnapshot>,
    after: Box<ItemSnapshot>,
    /// Links from the items it blocked, removed when it was marked done.
    pub(crate) unblocked: Vec<ItemLink>,
    pub(crate) next: Option<NextOccurrence>,
}

/// The next occurrence that marking a repeating item done added.
#[derive(Clone, Debug)]
pub(crate) enum NextOccurrence {
    Added(Box<ItemSnapshot>),
    /// Deleted again by undo; the id of its deletion-log entry.
    Deleted(Uuid),
}

impl DoneToggle {
    /// Switches the item's done state, and removes the links that make the
    /// items in `unblock` wait for it.
    pub(crate) fn apply(aglet: &Aglet<'_>, item_id: ItemId, unblock: &[ItemId]) -> TuiResult<Self> {
        let store = aglet.store();
        aglet.transaction(|| -> TuiResult<Self> {
            let before = Box::new(ItemSnapshot::capture(store, item_id, &[])?);
            let next = match aglet.toggle_item_done(item_id)?.successor_item_id {
                Some(id) => Some(NextOccurrence::added(store, id)?),
                None => None,
            };
            let mut unblocked = store.list_item_links_for_item(item_id)?;
            unblocked.retain(|link| {
                link.kind == ItemLinkKind::DependsOn && unblock.contains(&link.item_id)
            });
            for link in &unblocked {
                store.delete_item_link(link.item_id, link.other_item_id, link.kind)?;
            }
            Ok(Self {
                before,
                after: Box::new(ItemSnapshot::capture(store, item_id, &[])?),
                unblocked,
                next,
            })
        })
    }
}

impl NextOccurrence {
    fn added(store: &Store, item_id: ItemId) -> TuiResult<Self> {
        Ok(Self::Added(Box::new(ItemSnapshot::capture(
            store,
            item_id,
            &[],
        )?)))
    }

    /// Deletes it unless it has been changed or deleted since it was added,
    /// or puts it back. `None` once it is the user's own.
    fn revert(&self, aglet: &Aglet<'_>) -> TuiResult<Option<Self>> {
        Ok(match self {
            Self::Added(next) => {
                let next_id = next.item.id;
                let unchanged = ItemSnapshot::capture(aglet.store(), next_id, &[])
                    .is_ok_and(|now| !next.differs_from(&now));
                if unchanged {
                    Some(Self::Deleted(aglet.delete_item(next_id, "undo")?))
                } else {
                    None
                }
            }
            Self::Deleted(log_entry_id) => {
                let restored = aglet.restore_deleted_item(*log_entry_id)?;
                Some(Self::added(aglet.store(), restored.item_id)?)
            }
        })
    }
}

/// Captures enough state to reverse a single TUI mutation.
#[derive(Clone, Debug)]
pub(crate) enum UndoEntry {
    ItemCreated {
        item_id: ItemId,
    },
    /// One or more items as they were before and after. Undo puts back
    /// whatever differs between the two; swapping them gives the redo.
    ItemsEdited(Vec<(ItemSnapshot, ItemSnapshot)>),
    /// The deletion-log entry holds everything needed to put it back.
    ItemDeleted {
        log_entry_id: Uuid,
        text: String,
    },
    ItemDoneToggled {
        toggle: DoneToggle,
        was_done: bool,
    },
    NumericValueSet {
        item_id: ItemId,
        category_id: CategoryId,
        old_value: Option<Decimal>,
    },
    BatchDone {
        toggles: Vec<DoneToggle>,
    },
}

impl UndoEntry {
    fn description(&self) -> String {
        match self {
            Self::ItemCreated { .. } => "item creation".to_string(),
            Self::ItemsEdited(edits) if edits.len() > 1 => {
                format!("change to {} items", edits.len())
            }
            Self::ItemsEdited(_) => "item edit".to_string(),
            Self::ItemDeleted { text, .. } => {
                format!("deletion of \"{}\"", truncate_str(text, 30))
            }
            Self::ItemDoneToggled { was_done: true, .. } => "mark undone".to_string(),
            Self::ItemDoneToggled {
                was_done: false, ..
            } => "mark done".to_string(),
            Self::NumericValueSet { .. } => "numeric value change".to_string(),
            Self::BatchDone { toggles } => {
                format!(
                    "batch done ({} item{})",
                    toggles.len(),
                    plural(toggles.len())
                )
            }
        }
    }
}

/// Re-applies a manual assignment, with its number or date if it has one,
/// ignoring failures, as undo/redo restores do.
fn restore_manual_assignment(
    aglet: &Aglet<'_>,
    item_id: ItemId,
    category_id: CategoryId,
    value: Option<CategoryValue>,
) {
    let origin = Some("undo:restore".to_string());
    let _ = match value {
        Some(value) => aglet.assign_item_value_manual(item_id, category_id, value, origin),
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
        self.push_items_edit(vec![(before, after)]);
        Ok(value)
    }

    /// Runs `change`, which edits any of `item_ids` and handles its own
    /// errors, in one transaction, and records what it changed as one undo
    /// step.
    pub(crate) fn edit_items_undoably<T>(
        &mut self,
        store: &Store,
        item_ids: &[ItemId],
        change: impl FnOnce() -> T,
    ) -> TuiResult<T> {
        let capture = || -> TuiResult<Vec<ItemSnapshot>> {
            item_ids
                .iter()
                .map(|id| ItemSnapshot::capture(store, *id, &[]))
                .collect()
        };
        let before = capture()?;
        let value = store.with_immediate_transaction(|_| -> TuiResult<T> { Ok(change()) })?;
        self.push_items_edit(before.into_iter().zip(capture()?).collect());
        Ok(value)
    }

    /// Records the edits that changed something, if any, as one undo step.
    fn push_items_edit(&mut self, mut edits: Vec<(ItemSnapshot, ItemSnapshot)>) {
        edits.retain(|(before, after)| before.differs_from(after));
        if !edits.is_empty() {
            self.push_undo(UndoEntry::ItemsEdited(edits));
        }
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

    /// Undoes a done switch, or redoes it.
    fn revert_done(&self, aglet: &Aglet<'_>, toggle: &DoneToggle) -> TuiResult<DoneToggle> {
        let DoneToggle {
            before,
            after,
            unblocked,
            next,
        } = toggle;
        aglet.transaction(|| -> TuiResult<DoneToggle> {
            self.revert_item_edit(aglet, before, after)?;
            if before.item.is_done {
                for link in unblocked {
                    let store = aglet.store();
                    store.delete_item_link(link.item_id, link.other_item_id, link.kind)?;
                }
            } else {
                aglet.restore_links(unblocked)?;
            }
            Ok(DoneToggle {
                before: after.clone(),
                after: before.clone(),
                unblocked: unblocked.clone(),
                next: match next {
                    Some(next) => next.revert(aglet)?,
                    None => None,
                },
            })
        })
    }

    /// Apply an undo/redo entry, returning the inverse entry that can reverse it.
    fn apply_entry(&mut self, entry: UndoEntry, aglet: &Aglet<'_>) -> TuiResult<UndoEntry> {
        // The item to select afterwards; undo can move it to another section.
        let mut select = None;
        let inverse = match entry {
            UndoEntry::ItemCreated { item_id } => {
                let text = aglet.store().get_item(item_id)?.text;
                UndoEntry::ItemDeleted {
                    log_entry_id: aglet.delete_item(item_id, "undo")?,
                    text,
                }
            }
            UndoEntry::ItemsEdited(edits) => {
                aglet.transaction(|| -> TuiResult<()> {
                    for (before, after) in &edits {
                        self.revert_item_edit(aglet, before, after)?;
                    }
                    Ok(())
                })?;
                select = edits.first().map(|(before, _)| before.item.id);
                UndoEntry::ItemsEdited(
                    edits
                        .into_iter()
                        .map(|(before, after)| (after, before))
                        .collect(),
                )
            }
            UndoEntry::ItemDeleted { log_entry_id, .. } => {
                let item_id = aglet.restore_deleted_item(log_entry_id)?.item_id;
                select = Some(item_id);
                UndoEntry::ItemCreated { item_id }
            }
            UndoEntry::ItemDoneToggled { toggle, was_done } => {
                select = Some(toggle.before.item.id);
                UndoEntry::ItemDoneToggled {
                    toggle: self.revert_done(aglet, &toggle)?,
                    was_done: !was_done,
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
                    let value = old_value.map(CategoryValue::Number);
                    restore_manual_assignment(aglet, item_id, category_id, value);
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
            UndoEntry::BatchDone { toggles } => UndoEntry::BatchDone {
                // An item deleted since is skipped.
                toggles: aglet.transaction(|| -> TuiResult<_> {
                    let reverted = toggles
                        .iter()
                        .filter_map(|toggle| self.revert_done(aglet, toggle).ok());
                    Ok(reverted.collect())
                })?,
            },
        };
        self.refresh(aglet.store())?;
        if let Some(item_id) = select {
            self.set_item_selection_by_id(item_id);
        }
        Ok(inverse)
    }

    /// Pops the newest undo (or redo) entry, applies it, and files its
    /// inverse on the opposite stack.
    pub(crate) fn apply_history(&mut self, aglet: &Aglet<'_>, redo: bool) -> TuiResult<()> {
        let (popped, empty_status, verb) = if redo {
            (self.undo.redo_stack.pop(), "Nothing to redo", "Redid")
        } else {
            (self.undo.undo_stack.pop(), "Nothing to undo", "Undid")
        };
        let Some(entry) = popped else {
            self.status = empty_status.to_string();
            return Ok(());
        };
        let undone = entry.description();
        let inverse = self.apply_entry(entry, aglet)?;
        // Both name the action itself, not its reverse.
        let desc = if redo { inverse.description() } else { undone };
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
