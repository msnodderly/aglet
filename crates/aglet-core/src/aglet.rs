use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use jiff::Timestamp;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::classification::{
    append_classification_debug_log, classification_providers, BackgroundClassificationJob,
    CandidateAssignment, ChatTransport, ClassificationCandidate, ClassificationConfig,
    ClassificationService, ClassificationSuggestion, LiteralClassificationMode,
    ReqwestChatTransport, SemanticClassificationMode, SemanticProvider, SuggestionStatus,
    WhenParserProvider, PROVIDER_ID_IMPLICIT_STRING, PROVIDER_ID_OLLAMA_OPENAI_COMPAT,
    PROVIDER_ID_OPENAI, PROVIDER_ID_OPENROUTER, PROVIDER_ID_WHEN_PARSER,
};
use crate::date_rules::{category_uses_date_conditions, EvaluationContext};
use crate::dates::BasicDateParser;
use crate::engine::{
    evaluate_all_items_with_options, process_item_with_options, reevaluate_all_items_with_options,
    AssignmentIntent, DeferredSpecial, EvaluateAllItemsResult, ProcessItemResult, ProcessOptions,
    SpecialActionKind,
};
use crate::error::{AgletError, Result};
use crate::matcher::Classifier;
use crate::model::{
    is_reserved_category_name, origin as origin_const, Action, Assignment, AssignmentActionKind,
    AssignmentEvent, AssignmentEventKind, AssignmentExplanation, AssignmentSource, Category,
    CategoryId, CategoryValue, CategoryValueKind, Item, ItemId, ItemLink, ItemLinkKind,
    ItemLinksForItem, RecurrenceRule, Section, View, RESERVED_CATEGORY_NAME_DONE,
    RESERVED_CATEGORY_NAME_ENTRY, RESERVED_CATEGORY_NAME_WHEN,
};
use crate::store::Store;
use crate::workflow::{
    claimability_for_item, resolve_workflow_config, workflow_setup_error_message, Claimability,
    ResolvedWorkflowConfig,
};

/// Synchronous integration layer that wires Store mutations to engine execution.
/// How `Aglet::create_item_with` and `update_item_with` classify the item.
#[derive(Clone, Copy, Debug)]
pub struct SaveOptions {
    /// Date that relative rules such as "today" resolve against.
    pub reference_date: jiff::civil::Date,
    /// Run the LLM provider during the save. Callers that classify in the
    /// background turn this off and submit the job themselves.
    pub include_semantic: bool,
}

impl SaveOptions {
    pub fn on(reference_date: jiff::civil::Date) -> Self {
        Self {
            reference_date,
            include_semantic: true,
        }
    }

    pub fn without_semantic(self) -> Self {
        Self {
            include_semantic: false,
            ..self
        }
    }
}

impl Default for SaveOptions {
    /// Today, with the LLM provider included.
    fn default() -> Self {
        Self::on(jiff::Zoned::now().date())
    }
}

pub struct Aglet<'a> {
    store: &'a Store,
    classifier: &'a dyn Classifier,
    date_parser: BasicDateParser,
    /// Sends LLM requests; tests substitute a fake.
    chat_transport: Arc<dyn ChatTransport>,
    debug: bool,
    /// Recursion depth for applying special action effects (SetWhen/MarkDone/
    /// Delete): each application reprocesses the item, which may produce more
    /// specials. Capped so cascades of specials terminate.
    specials_depth: std::cell::Cell<u8>,
    /// Next occurrences created without asking the LLM; see
    /// `take_unclassified_successors`.
    unclassified_successors: std::cell::RefCell<Vec<ItemId>>,
}

/// The net category changes that would result from a section-move operation,
/// as computed by [`Aglet::preview_section_move`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SectionMovePreview {
    /// Categories that would be assigned.
    pub to_assign: HashSet<CategoryId>,
    /// Categories that would be unassigned.
    pub to_unassign: HashSet<CategoryId>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LinkItemsResult {
    pub created: bool,
}

/// What `Aglet::restore_deleted_item` put back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestoredItem {
    pub item_id: ItemId,
    /// Links not put back, mostly because the other item is deleted too.
    pub missing_links: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CandidateDisposition {
    Skip,
    AutoApply,
    QueueReview,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct ReviewQueueResult {
    queued: usize,
    semantic_queued: usize,
    semantic_skipped_already_assigned: usize,
    semantic_skipped_unavailable: usize,
}

struct ReviewQueueChoice {
    suggestion: ClassificationSuggestion,
    exclusive_parent: Option<CategoryId>,
    exclusive_child_index: usize,
    is_semantic: bool,
}

fn invalid(message: impl Into<String>) -> AgletError {
    AgletError::InvalidOperation {
        message: message.into(),
    }
}

/// An item can be done unless its categories are all non-actionable. Having
/// none, or only reserved ones such as `When`, does not prevent it.
pub fn can_be_marked_done(item: &Item, categories: &[Category]) -> bool {
    let mut assigned = categories
        .iter()
        .filter(|category| {
            item.assignments.contains_key(&category.id)
                && !is_reserved_category_name(&category.name)
        })
        .peekable();
    assigned.peek().is_none() || assigned.any(|category| category.is_actionable)
}

impl<'a> Aglet<'a> {
    pub fn new(store: &'a Store, classifier: &'a dyn Classifier) -> Self {
        Self::with_chat_transport(store, classifier, Arc::new(ReqwestChatTransport))
    }

    pub fn with_debug(store: &'a Store, classifier: &'a dyn Classifier, debug: bool) -> Self {
        let mut aglet = Self::new(store, classifier);
        aglet.debug = debug;
        aglet
    }

    pub fn with_chat_transport(
        store: &'a Store,
        classifier: &'a dyn Classifier,
        chat_transport: Arc<dyn ChatTransport>,
    ) -> Self {
        Self {
            store,
            classifier,
            date_parser: BasicDateParser::default(),
            chat_transport,
            debug: false,
            specials_depth: std::cell::Cell::new(0),
            unclassified_successors: std::cell::RefCell::default(),
        }
    }

    pub fn store(&self) -> &Store {
        self.store
    }

    pub fn has_date_conditions(&self) -> Result<bool> {
        Ok(self
            .store
            .get_hierarchy()?
            .iter()
            .any(|category| category_uses_date_conditions(&category.conditions)))
    }

    /// Bring date rules up to date. The first call of a local day, and the
    /// first after a category change, runs the rules on every item. Later
    /// ones run them only on items written since their last run, and write
    /// nothing when there are none.
    pub fn reevaluate_temporal_conditions(&self) -> Result<()> {
        self.reevaluate_temporal_conditions_at(EvaluationContext::now())
    }

    fn reevaluate_temporal_conditions_at(&self, context: EvaluationContext) -> Result<()> {
        let inputs = self.rule_run_inputs(&context)?;
        // Not "older than": a clock or time zone moved back counts too.
        let is_current =
            || -> Result<bool> { Ok(self.store.rules_checked_for()?.as_ref() == Some(&inputs)) };
        if is_current()? && !self.store.has_items_to_recheck()? {
            return Ok(());
        }
        self.transaction(|| {
            // Before the run, so that an item the run itself writes is listed
            // again: its new state can match more rules.
            let written_items = self.store.take_items_to_recheck()?;
            // Asked again under the write lock, since another process may have
            // just done the full run.
            if !is_current()? {
                self.store.set_rules_checked_for(&inputs)?;
                self.bulk_evaluate(None, false, context)?;
                return Ok(());
            }
            for item_id in written_items {
                // An earlier item's actions can delete it.
                if !self.item_exists(item_id)? {
                    continue;
                }
                self.reprocess_with_options(
                    item_id,
                    false,
                    context.clone(),
                    HashSet::new(),
                    Vec::new(),
                )?;
            }
            Ok(())
        })
    }

    /// Everything besides the items and categories that decides what a run of
    /// the rules does. The version stands for the rules' own code.
    fn rule_run_inputs(&self, context: &EvaluationContext) -> Result<String> {
        Ok(format!(
            "{} aglet={} all_needs_text={}",
            context.day_and_zone(),
            env!("CARGO_PKG_VERSION"),
            self.all_mode_needs_text()?
        ))
    }

    /// Run `f` as one atomic unit: all of its writes commit together, or none
    /// do if it returns an error. Use this around loops that create or change
    /// many items; without it each item is its own durable commit, which is
    /// slow on real disks and leaves partial results behind on failure.
    /// Nests safely inside itself.
    pub fn transaction<T, E>(
        &self,
        f: impl FnOnce() -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E>
    where
        E: From<AgletError>,
    {
        self.store.with_immediate_transaction(|_| f())
    }

    pub fn debug_enabled(&self) -> bool {
        self.debug
    }

    pub fn create_item(&self, item: &Item) -> Result<ProcessItemResult> {
        self.create_item_with(item, SaveOptions::default())
    }

    pub fn create_item_with(&self, item: &Item, options: SaveOptions) -> Result<ProcessItemResult> {
        self.store.create_item(item)?;
        self.sync_when_assignment(item.id, item.when_date, None)?;
        self.process_item_save(item.id, true, options)
    }

    pub fn update_item(&self, item: &Item) -> Result<ProcessItemResult> {
        self.update_item_with(item, SaveOptions::default())
    }

    pub fn update_item_with(&self, item: &Item, options: SaveOptions) -> Result<ProcessItemResult> {
        let existing = self.store.get_item(item.id)?;
        let text_changed = item.text != existing.text;
        self.store.update_item(item)?;
        self.sync_when_assignment(item.id, item.when_date, None)?;
        self.process_item_save(item.id, text_changed, options)
    }

    pub fn set_item_when_date(
        &self,
        item_id: ItemId,
        when_date: Option<jiff::civil::DateTime>,
        origin: Option<String>,
    ) -> Result<ProcessItemResult> {
        self.edit_stored_item(item_id, |item| item.when_date = when_date)?;
        let when_assignment = when_date.map(|_| Assignment {
            assigned_at: Timestamp::now(),
            sticky: true,
            origin: Some(
                origin
                    .clone()
                    .unwrap_or_else(|| origin_const::MANUAL_WHEN.to_string()),
            ),
            explanation: AssignmentExplanation::Manual { origin },
            numeric_value: None,
            date_value: None,
        });
        self.sync_when_assignment(item_id, when_date, when_assignment)?;
        self.reprocess_existing_item(item_id)
    }

    pub fn set_item_recurrence_rule(
        &self,
        item_id: ItemId,
        rule: Option<RecurrenceRule>,
    ) -> Result<()> {
        self.edit_stored_item(item_id, |item| item.recurrence_rule = rule)
    }

    /// Load an item, apply `edit`, stamp `modified_at`, and save it, without
    /// reprocessing.
    fn edit_stored_item(&self, item_id: ItemId, edit: impl FnOnce(&mut Item)) -> Result<()> {
        let mut item = self.store.get_item(item_id)?;
        edit(&mut item);
        item.modified_at = Timestamp::now();
        self.store.update_item(&item)
    }

    /// Create a category and re-evaluate every item against it. Both happen
    /// in one transaction: if any item fails, the category is not created.
    pub fn create_category(&self, category: &Category) -> Result<EvaluateAllItemsResult> {
        self.transaction(|| {
            self.store.create_category(category)?;
            self.process_category_change(category.id)
        })
    }

    /// Save a category and re-evaluate every item against it, in one
    /// transaction: a failure keeps the old definition and old assignments.
    pub fn update_category(&self, category: &Category) -> Result<EvaluateAllItemsResult> {
        self.transaction(|| {
            self.store.update_category(category)?;
            self.process_category_change(category.id)
        })
    }

    pub fn add_category_action(
        &self,
        category_id: CategoryId,
        action: Action,
    ) -> Result<(usize, EvaluateAllItemsResult)> {
        let mut category = self.store.get_category(category_id)?;
        self.validate_category_action(&category, &action)?;
        category.actions.push(action);
        let action_index = category.actions.len() - 1;
        let result = self.update_category(&category)?;
        Ok((action_index, result))
    }

    pub fn update_category_action(
        &self,
        category_id: CategoryId,
        action_index: usize,
        action: Action,
    ) -> Result<EvaluateAllItemsResult> {
        let mut category = self.store.get_category(category_id)?;
        Self::check_action_index(&category, action_index)?;
        self.validate_category_action(&category, &action)?;
        category.actions[action_index] = action;
        self.update_category(&category)
    }

    pub fn remove_category_action(
        &self,
        category_id: CategoryId,
        action_index: usize,
    ) -> Result<(Action, EvaluateAllItemsResult)> {
        let mut category = self.store.get_category(category_id)?;
        Self::check_action_index(&category, action_index)?;
        let removed = category.actions.remove(action_index);
        let result = self.update_category(&category)?;
        Ok((removed, result))
    }

    fn check_action_index(category: &Category, action_index: usize) -> Result<()> {
        if action_index < category.actions.len() {
            return Ok(());
        }
        Err(invalid(format!(
            "action index {} out of range for category '{}' (has {} action(s))",
            action_index + 1,
            category.name,
            category.actions.len()
        )))
    }

    fn validate_category_action(&self, category: &Category, action: &Action) -> Result<()> {
        let targets = action.category_targets();
        if targets.is_some_and(HashSet::is_empty) {
            return Err(invalid(
                "category actions must target at least one category",
            ));
        }
        let numeric_target = match action {
            Action::AssignNumeric { target, .. } => Some(*target),
            _ => None,
        };
        if targets.is_some_and(|targets| targets.contains(&category.id))
            || numeric_target == Some(category.id)
        {
            return Err(invalid(format!(
                "category '{}' cannot target itself in an action",
                category.name
            )));
        }
        if let Some(target) = numeric_target {
            let target_category = self.store.get_category(target)?;
            if target_category.value_kind != CategoryValueKind::Numeric {
                return Err(invalid(format!(
                    "numeric action target '{}' is not a Numeric category",
                    target_category.name
                )));
            }
        }
        if let Action::Assign { targets } = action {
            for target in targets {
                let target_category = self.store.get_category(*target)?;
                if target_category.value_kind == CategoryValueKind::Date {
                    return Err(invalid(format!(
                        "category '{}' needs a date, so an action cannot assign it",
                        target_category.name
                    )));
                }
            }
        }
        if matches!(action, Action::Delete) && !category.allow_delete_action {
            return Err(invalid(format!(
                "category '{}' must have allow_delete_action enabled before a Delete action can be attached",
                category.name
            )));
        }
        Ok(())
    }

    pub fn move_category_within_parent(&self, category_id: CategoryId, delta: i32) -> Result<()> {
        self.store.move_category_within_parent(category_id, delta)
    }

    pub fn move_category_to_parent(
        &self,
        category_id: CategoryId,
        new_parent_id: Option<CategoryId>,
        insert_index: Option<usize>,
    ) -> Result<EvaluateAllItemsResult> {
        self.store
            .move_category_to_parent(category_id, new_parent_id, insert_index)?;
        self.process_category_change(category_id)
    }

    /// Build the intent for a sticky Manual assignment; the engine executes
    /// it (veto clear, exclusivity, subsumption, action firing) as the single
    /// assignment write path.
    ///
    /// `upgrade_existing` selects the two manual-write semantics: direct
    /// assignment upserts (re-assigning an auto-matched category upgrades it
    /// to sticky Manual, numeric assignment updates the value); edit-through
    /// paths skip categories that are already assigned so a section insert
    /// never rewrites existing provenance.
    fn manual_intent(
        category_id: CategoryId,
        origin: Option<String>,
        default_origin: &str,
        value: Option<CategoryValue>,
        upgrade_existing: bool,
    ) -> AssignmentIntent {
        AssignmentIntent {
            category_id,
            origin: Some(origin.clone().unwrap_or_else(|| default_origin.to_string())),
            explanation: AssignmentExplanation::Manual { origin },
            value,
            upgrade_existing,
            clears_veto: true,
            override_exclusive: true,
        }
    }

    /// Execute one direct manual assignment and debug-log it under `context`.
    fn assign_with_intent(
        &self,
        item_id: ItemId,
        intent: AssignmentIntent,
        context: &str,
    ) -> Result<ProcessItemResult> {
        let result = self.reprocess_existing_item_with_intents(item_id, vec![intent])?;
        self.debug_log_process_result(context, item_id, &result);
        Ok(result)
    }

    pub fn assign_item_manual(
        &self,
        item_id: ItemId,
        category_id: CategoryId,
        origin: Option<String>,
    ) -> Result<ProcessItemResult> {
        let category = self.store.get_category(category_id)?;
        if category.value_kind == CategoryValueKind::Date {
            return Err(invalid(format!(
                "category '{}' needs a date",
                category.name
            )));
        }
        let intent = Self::manual_intent(category_id, origin, origin_const::MANUAL, None, true);
        self.assign_with_intent(item_id, intent, "assign.manual")
    }

    pub fn claim_item_manual(
        &self,
        item_id: ItemId,
        category_id: CategoryId,
        must_not_have_category_ids: &[CategoryId],
        origin: Option<String>,
    ) -> Result<ProcessItemResult> {
        self.store.with_immediate_transaction(|store| {
            let _ = store.get_item(item_id)?;
            let assignments = store.get_assignments_for_item(item_id)?;
            for blocked_category_id in must_not_have_category_ids {
                if assignments.contains_key(blocked_category_id) {
                    return Err(invalid(format!(
                        "claim precondition failed: item {item_id} already has category '{}'",
                        self.category_name(*blocked_category_id)
                    )));
                }
            }
            self.assign_item_manual(item_id, category_id, origin.clone())
        })
    }

    fn workflow(&self) -> Result<ResolvedWorkflowConfig> {
        resolve_workflow_config(self.store)?.ok_or_else(|| invalid(workflow_setup_error_message()))
    }

    pub fn claim_item_workflow(&self, item_id: ItemId) -> Result<ProcessItemResult> {
        let workflow = self.workflow()?;
        self.store.with_immediate_transaction(|store| {
            let item = store.get_item(item_id)?;
            match claimability_for_item(store, &item, workflow)? {
                Claimability::Claimable => self.assign_item_manual(
                    item_id,
                    workflow.claim_category_id,
                    Some("manual:cli.claim".to_string()),
                ),
                outcome => Err(invalid(
                    outcome
                        .error_message()
                        .unwrap_or("claim precondition failed"),
                )),
            }
        })
    }

    pub fn release_item_claim(&self, item_id: ItemId) -> Result<ProcessItemResult> {
        let workflow = self.workflow()?;
        let item = self.store.get_item(item_id)?;
        if !item.assignments.contains_key(&workflow.claim_category_id) {
            return Err(invalid(
                "release precondition failed: item is not currently claimed",
            ));
        }
        self.store
            .unassign_item(item_id, workflow.claim_category_id)?;
        self.reprocess_existing_item(item_id)
    }

    pub fn assign_item_numeric_manual(
        &self,
        item_id: ItemId,
        category_id: CategoryId,
        numeric_value: Decimal,
        origin: Option<String>,
    ) -> Result<ProcessItemResult> {
        let value = CategoryValue::Number(numeric_value);
        self.assign_item_value_manual(item_id, category_id, value, origin)
    }

    /// Set the item's number or date under a category of that type.
    pub fn assign_item_value_manual(
        &self,
        item_id: ItemId,
        category_id: CategoryId,
        value: CategoryValue,
        origin: Option<String>,
    ) -> Result<ProcessItemResult> {
        let category = self.store.get_category(category_id)?;
        let (kind, default_origin, context) = match value {
            CategoryValue::Number(_) => (
                CategoryValueKind::Numeric,
                origin_const::MANUAL_NUMERIC,
                "assign.manual.numeric",
            ),
            CategoryValue::Date(_) => (
                CategoryValueKind::Date,
                origin_const::MANUAL_DATE,
                "assign.manual.date",
            ),
        };
        if category.value_kind != kind {
            return Err(invalid(format!(
                "category '{}' is not {}",
                category.name,
                kind.label()
            )));
        }
        let intent = Self::manual_intent(category_id, origin, default_origin, Some(value), true);
        self.assign_with_intent(item_id, intent, context)
    }

    pub fn unassign_item_manual(
        &self,
        item_id: ItemId,
        category_id: CategoryId,
    ) -> Result<ProcessItemResult> {
        let assignments = self.store.get_assignments_for_item(item_id)?;
        if let Some(descendant_id) = self.first_assigned_descendant(&assignments, category_id)? {
            return Err(invalid(format!(
                "cannot remove category '{}' while descendant '{}' is assigned; remove descendant first",
                self.category_name(category_id),
                self.category_name(descendant_id)
            )));
        }
        // Manually removing a machine-made assignment is Agenda's negative
        // assignment (`-`): record a veto so the engine never re-assigns it.
        // Removing one's own manual assignment stays a plain removal.
        if assignments
            .get(&category_id)
            .is_some_and(|assignment| assignment.source() != AssignmentSource::Manual)
        {
            self.store
                .add_assignment_veto(item_id, category_id, Some("manual:unassign"))?;
        }
        self.store.unassign_item(item_id, category_id)?;
        let mut result = self.reprocess_existing_item(item_id)?;
        result.assignment_events.insert(
            0,
            AssignmentEvent {
                kind: AssignmentEventKind::Removed,
                category_id,
                category_name: self.category_name(category_id),
                summary: "Removed manually".to_string(),
            },
        );
        self.debug_log_process_result("remove.manual", item_id, &result);
        Ok(result)
    }

    pub fn insert_item_in_section(
        &self,
        item_id: ItemId,
        view: &View,
        section: &Section,
    ) -> Result<ProcessItemResult> {
        let targets = Self::section_insert_targets(view, section);
        let intents = Self::manual_category_intents(&targets, "edit:section.insert");
        self.reprocess_existing_item_with_intents(item_id, intents)
    }

    pub fn insert_item_in_unmatched(
        &self,
        item_id: ItemId,
        view: &View,
    ) -> Result<ProcessItemResult> {
        let view_include: HashSet<CategoryId> = view.criteria.and_category_ids().collect();
        let intents = Self::manual_category_intents(&view_include, "edit:view.insert");
        self.reprocess_existing_item_with_intents(item_id, intents)
    }

    pub fn remove_item_from_section(
        &self,
        item_id: ItemId,
        view: &View,
        section: &Section,
    ) -> Result<ProcessItemResult> {
        let targets = Self::section_remove_targets(view, section);
        self.unassign_categories(item_id, &targets)?;
        self.reprocess_existing_item(item_id)
    }

    pub fn move_item_between_sections(
        &self,
        item_id: ItemId,
        view: &View,
        from_section: &Section,
        to_section: &Section,
    ) -> Result<ProcessItemResult> {
        let to_assign = Self::section_insert_targets(view, to_section);
        let to_unassign = Self::section_leave_targets(from_section, &to_assign);
        self.unassign_categories(item_id, &to_unassign)?;
        let intents = Self::manual_category_intents(&to_assign, "edit:section.move");
        self.reprocess_existing_item_with_intents(item_id, intents)
    }

    /// Compute the net category changes that would result from moving an item
    /// to a different view placement, without touching the store.
    ///
    /// * `from_section` — the section the item currently occupies in `view`,
    ///   or `None` if the item is unmatched / not present in the view.
    /// * `to_section`   — the target section, or `None` for the unmatched slot.
    ///
    /// Returns a [`SectionMovePreview`] describing which categories would be
    /// assigned and which would be unassigned. Categories that appear in both
    /// sets cancel out and are excluded from the result.
    pub fn preview_section_move(
        view: &View,
        from_section: Option<&Section>,
        to_section: Option<&Section>,
    ) -> SectionMovePreview {
        let (mut to_assign, mut to_unassign) = match (from_section, to_section) {
            (Some(from), Some(to)) => {
                let assign = Self::section_insert_targets(view, to);
                let unassign = Self::section_leave_targets(from, &assign);
                (assign, unassign)
            }
            (None, Some(to)) => (Self::section_insert_targets(view, to), HashSet::new()),
            (Some(from), None) => (HashSet::new(), Self::section_remove_targets(view, from)),
            (None, None) => (HashSet::new(), HashSet::new()),
        };

        // Categories that are both assigned and unassigned cancel out.
        let overlap: HashSet<_> = to_assign.intersection(&to_unassign).copied().collect();
        to_assign.retain(|id| !overlap.contains(id));
        to_unassign.retain(|id| !overlap.contains(id));

        SectionMovePreview {
            to_assign,
            to_unassign,
        }
    }

    pub fn remove_item_from_view(&self, item_id: ItemId, view: &View) -> Result<ProcessItemResult> {
        self.unassign_categories(item_id, &view.remove_from_view_unassign)?;
        self.reprocess_existing_item(item_id)
    }

    /// Run several previews against one rolled-back transaction, waiting at
    /// most `PREVIEW_LOCK_WAIT` for the write lock. Returns
    /// `AgletError::Busy` when another process is writing.
    pub fn preview<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.store
            .with_rolled_back_transaction_waiting(crate::store::PREVIEW_LOCK_WAIT, |_| f())
    }

    /// The item as it would look after a manual toggle of `category_id`,
    /// with rules and actions applied. Runs on the real store inside a
    /// transaction that is rolled back, so nothing is kept.
    pub fn preview_manual_category_toggle(
        &self,
        item_id: ItemId,
        category_id: CategoryId,
    ) -> Result<Item> {
        self.store.with_rolled_back_transaction(|store| {
            if store
                .get_item(item_id)?
                .assignments
                .contains_key(&category_id)
            {
                self.unassign_item_manual(item_id, category_id)?;
            } else {
                self.assign_item_manual(
                    item_id,
                    category_id,
                    Some("preview:tui.assign".to_string()),
                )?;
            }
            store.get_item(item_id)
        })
    }

    pub fn remove_item_from_unmatched(
        &self,
        item_id: ItemId,
        view: &View,
    ) -> Result<ProcessItemResult> {
        self.remove_item_from_view(item_id, view)
    }

    pub fn mark_item_done(&self, item_id: ItemId) -> Result<ProcessItemResult> {
        let mut item = self.store.get_item(item_id)?;
        if !can_be_marked_done(&item, &self.store.get_hierarchy()?) {
            return Err(invalid(
                "none of the item's categories is marked actionable",
            ));
        }
        let now = Timestamp::now();
        // Local time, as `when_date` is: date rules and datebooks compare both
        // with local dates.
        let now_local = now.to_zoned(jiff::tz::TimeZone::system()).datetime();
        let done_at = now_local.round(jiff::Unit::Second).unwrap_or(now_local);
        item.is_done = true;
        item.done_date = Some(done_at);
        item.modified_at = now;
        self.store.update_item(&item)?;

        let done_category_id = self.category_id_by_name(RESERVED_CATEGORY_NAME_DONE)?;
        let intent = Self::manual_intent(
            done_category_id,
            Some(origin_const::MANUAL_DONE.to_string()),
            origin_const::MANUAL_DONE,
            None,
            true,
        );
        if let Some(workflow) = resolve_workflow_config(self.store)? {
            self.store
                .unassign_item(item_id, workflow.claim_category_id)?;
        }
        let mut result = self.reprocess_existing_item_with_intents(item_id, vec![intent])?;

        // Succession: generate next instance for recurring items, unless this
        // one was done before and reopened, and its successor is still there.
        if let Some(rule) = &item.recurrence_rule {
            if self.store.has_recurrence_successor(item_id)? {
                return Ok(result);
            }
            let successor_id = self.generate_recurrence_successor(&item, rule, done_at)?;
            result.successor_item_id = Some(successor_id);
        }

        Ok(result)
    }

    /// Generate the next recurrence instance from a completed item.
    ///
    /// The successor gets the same text, note, recurrence rule, and sticky non-reserved
    /// assignments. Its `when_date` is advanced per the rule, and its dates under Date
    /// categories move by as many days. The completed and successor items share the same
    /// `recurrence_series_id`.
    fn generate_recurrence_successor(
        &self,
        completed: &Item,
        rule: &RecurrenceRule,
        done_at: jiff::civil::DateTime,
    ) -> Result<ItemId> {
        let now = Timestamp::now();
        let anchor = completed.when_date.unwrap_or(done_at);
        let next_when = rule.next_date(anchor);
        let moved_by = next_when.date() - anchor.date();

        // Ensure series_id exists; create and backfill if needed
        let series_id = match completed.recurrence_series_id {
            Some(id) => id,
            None => {
                let new_series_id = Uuid::new_v4();
                // Backfill series_id on the completed item
                let mut updated = completed.clone();
                updated.recurrence_series_id = Some(new_series_id);
                updated.modified_at = now;
                self.store.update_item(&updated)?;
                new_series_id
            }
        };

        let successor = Item {
            note: completed.note.clone(),
            created_at: now,
            modified_at: now,
            when_date: Some(next_when),
            recurrence_rule: Some(rule.clone()),
            recurrence_series_id: Some(series_id),
            recurrence_parent_item_id: Some(completed.id),
            ..Item::new(completed.text.clone())
        };

        self.store.create_item(&successor)?;
        self.sync_when_assignment(successor.id, successor.when_date, None)?;

        // Copy sticky non-reserved assignments from the completed item
        let reserved = [
            self.category_id_by_name(RESERVED_CATEGORY_NAME_DONE)?,
            self.category_id_by_name(RESERVED_CATEGORY_NAME_WHEN)?,
            self.category_id_by_name(RESERVED_CATEGORY_NAME_ENTRY)?,
        ];

        for (cat_id, assignment) in &completed.assignments {
            // Only carry sticky assignments (Manual, SuggestionAccepted, Action)
            if reserved.contains(cat_id) || !assignment.sticky {
                continue;
            }
            let carry = Assignment {
                assigned_at: now,
                sticky: true,
                origin: Some(origin_const::RECURRENCE_CARRY.to_string()),
                explanation: assignment.explanation.clone(),
                numeric_value: assignment.numeric_value,
                date_value: assignment
                    .date_value
                    .map(|date| date.saturating_add(moved_by)),
            };
            self.store.assign_item(successor.id, *cat_id, &carry)?;
        }

        // Text counts as unchanged, so a date phrase in the title does not
        // replace the date just computed from the rule. The caller asks the
        // LLM later: this runs inside its write transaction.
        self.process_item_save(
            successor.id,
            false,
            SaveOptions::default().without_semantic(),
        )?;
        self.unclassified_successors.borrow_mut().push(successor.id);

        Ok(successor.id)
    }

    pub fn mark_item_not_done(&self, item_id: ItemId) -> Result<ProcessItemResult> {
        self.edit_stored_item(item_id, |item| {
            item.is_done = false;
            item.done_date = None;
        })?;
        let done_category_id = self.category_id_by_name(RESERVED_CATEGORY_NAME_DONE)?;
        self.store.unassign_item(item_id, done_category_id)?;
        self.reprocess_existing_item(item_id)
    }

    pub fn toggle_item_done(&self, item_id: ItemId) -> Result<ProcessItemResult> {
        if self.store.get_item(item_id)?.is_done {
            self.mark_item_not_done(item_id)
        } else {
            self.mark_item_done(item_id)
        }
    }

    /// Returns the id of the deletion-log entry, for `restore_deleted_item`.
    pub fn delete_item(&self, item_id: ItemId, deleted_by: &str) -> Result<Uuid> {
        // The log entry and the deletion together, or neither.
        self.transaction(|| self.store.delete_item(item_id, deleted_by))
    }

    /// Put a deleted item back as it was. A link to another deleted item
    /// comes back when that one is restored too.
    pub fn restore_deleted_item(&self, log_entry_id: Uuid) -> Result<RestoredItem> {
        self.transaction(|| {
            let links = self.store.get_deleted_item(log_entry_id)?.links;
            let item_id = self.store.restore_deleted_item(log_entry_id)?;
            let missing_links = links.len() - self.restore_links(&links)?;
            for link in &links {
                let other = link.other_end(item_id);
                if !self.item_exists(other)? {
                    self.store.add_link_to_deleted_item(other, link)?;
                }
            }
            Ok(RestoredItem {
                item_id,
                missing_links,
            })
        })
    }

    /// Put removed links back, skipping any whose item is gone or that would
    /// now close a dependency cycle. Returns how many are in place.
    pub fn restore_links(&self, links: &[ItemLink]) -> Result<usize> {
        let mut in_place = 0;
        for link in links {
            let (a, b) = (link.item_id, link.other_item_id);
            if !self.item_exists(a)? || !self.item_exists(b)? {
                continue;
            }
            if !self.store.item_link_exists(a, b, link.kind)? {
                if link.kind == ItemLinkKind::DependsOn
                    && self.ensure_depends_on_no_cycle(a, b).is_err()
                {
                    continue;
                }
                self.store.create_item_link(link)?;
            }
            in_place += 1;
        }
        Ok(in_place)
    }

    pub fn link_items_depends_on(
        &self,
        dependent_id: ItemId,
        dependency_id: ItemId,
    ) -> Result<LinkItemsResult> {
        self.link_items(dependent_id, dependency_id, ItemLinkKind::DependsOn)
    }

    pub fn link_items_blocks(
        &self,
        blocker_id: ItemId,
        blocked_id: ItemId,
    ) -> Result<LinkItemsResult> {
        self.link_items_depends_on(blocked_id, blocker_id)
    }

    pub fn link_items_related(&self, a: ItemId, b: ItemId) -> Result<LinkItemsResult> {
        self.link_items(a, b, ItemLinkKind::Related)
    }

    pub fn unlink_items_depends_on(
        &self,
        dependent_id: ItemId,
        dependency_id: ItemId,
    ) -> Result<()> {
        self.unlink_items(dependent_id, dependency_id, ItemLinkKind::DependsOn)
    }

    pub fn unlink_items_blocks(&self, blocker_id: ItemId, blocked_id: ItemId) -> Result<()> {
        self.unlink_items_depends_on(blocked_id, blocker_id)
    }

    pub fn unlink_items_related(&self, a: ItemId, b: ItemId) -> Result<()> {
        self.unlink_items(a, b, ItemLinkKind::Related)
    }

    /// Create a link unless it already exists. Depends-on links are directed
    /// (`a` depends on `b`) and must not close a cycle; related links are
    /// symmetric and stored once, in normalized order.
    fn link_items(&self, a: ItemId, b: ItemId, kind: ItemLinkKind) -> Result<LinkItemsResult> {
        self.ensure_not_self_link(a, b, kind.as_str())?;
        self.store.get_item(a)?;
        self.store.get_item(b)?;

        let (item_id, other_item_id) = Self::stored_link_pair(a, b, kind);
        if self.store.item_link_exists(item_id, other_item_id, kind)? {
            return Ok(LinkItemsResult { created: false });
        }
        if kind == ItemLinkKind::DependsOn {
            self.ensure_depends_on_no_cycle(item_id, other_item_id)?;
        }
        self.store.create_item_link(&ItemLink {
            item_id,
            other_item_id,
            kind,
            created_at: Timestamp::now(),
            origin: Some(origin_const::MANUAL_LINK.to_string()),
        })?;
        self.debug_log_link_event("link.created", item_id, other_item_id, kind);
        Ok(LinkItemsResult { created: true })
    }

    fn unlink_items(&self, a: ItemId, b: ItemId, kind: ItemLinkKind) -> Result<()> {
        let (item_id, other_item_id) = Self::stored_link_pair(a, b, kind);
        self.store.delete_item_link(item_id, other_item_id, kind)?;
        self.debug_log_link_event("link.removed", item_id, other_item_id, kind);
        Ok(())
    }

    fn stored_link_pair(a: ItemId, b: ItemId, kind: ItemLinkKind) -> (ItemId, ItemId) {
        match kind {
            ItemLinkKind::DependsOn => (a, b),
            ItemLinkKind::Related => Self::normalize_related_pair(a, b),
        }
    }

    pub fn immediate_prereq_ids(&self, item_id: ItemId) -> Result<Vec<ItemId>> {
        self.store.list_dependency_ids_for_item(item_id)
    }

    pub fn immediate_dependent_ids(&self, item_id: ItemId) -> Result<Vec<ItemId>> {
        self.store.list_dependent_ids_for_item(item_id)
    }

    pub fn immediate_related_ids(&self, item_id: ItemId) -> Result<Vec<ItemId>> {
        self.store.list_related_ids_for_item(item_id)
    }

    pub fn immediate_links_for_item(&self, item_id: ItemId) -> Result<ItemLinksForItem> {
        Ok(ItemLinksForItem {
            depends_on: self.immediate_prereq_ids(item_id)?,
            blocks: self.immediate_dependent_ids(item_id)?,
            related: self.immediate_related_ids(item_id)?,
        })
    }

    pub fn list_pending_classification_suggestions_for_item(
        &self,
        item_id: ItemId,
    ) -> Result<Vec<ClassificationSuggestion>> {
        self.store.list_pending_suggestions_for_item(item_id)
    }

    pub fn accept_classification_suggestion(
        &self,
        suggestion_id: Uuid,
    ) -> Result<ProcessItemResult> {
        let suggestion = self
            .store
            .get_classification_suggestion(suggestion_id)?
            .ok_or(AgletError::NotFound {
                entity: "ClassificationSuggestion",
                id: suggestion_id,
            })?;

        let (mut result, intent) = self.accepted_suggestion_work(
            suggestion.item_id,
            &suggestion.assignment,
            &suggestion.provider_id,
            suggestion.model.clone(),
            suggestion.rationale.clone(),
        )?;
        self.store
            .set_suggestion_status(suggestion_id, SuggestionStatus::Accepted)?;
        let triggers = result.new_assignments.clone();
        merge_process_results(
            &mut result,
            self.reprocess_with_options(
                suggestion.item_id,
                false,
                EvaluationContext::now(),
                triggers,
                intent.into_iter().collect(),
            )?,
        );
        self.debug_log_process_result("suggestion.accept", suggestion.item_id, &result);
        Ok(result)
    }

    pub fn reject_classification_suggestion(&self, suggestion_id: Uuid) -> Result<()> {
        // Rejection is the user saying "no" to this category for this item;
        // record the veto so no machine path (including literal auto-apply)
        // re-assigns it. Accepting a suggestion or assigning manually clears
        // the veto again (product decision #46).
        if let Some(suggestion) = self.store.get_classification_suggestion(suggestion_id)? {
            if let CandidateAssignment::Category(category_id) = suggestion.assignment {
                self.store.add_assignment_veto(
                    suggestion.item_id,
                    category_id,
                    Some("suggestion:rejected"),
                )?;
            }
        }
        self.store
            .set_suggestion_status(suggestion_id, SuggestionStatus::Rejected)
    }

    /// The next occurrences created since the last call that still need the
    /// LLM half of their save, for `classify_item_semantic_after_save` or
    /// `prepare_background_semantic`. Any change can create one, through a
    /// Mark Done action, so callers take them after every change rather than
    /// only after marking an item done. Empty when saves do not use the LLM.
    /// Call it outside any transaction: it leaves out items that were rolled
    /// back or deleted.
    pub fn take_unclassified_successors(&self) -> Result<Vec<ItemId>> {
        let item_ids = self.unclassified_successors.take();
        if item_ids.is_empty() {
            return Ok(item_ids);
        }
        let cfg = self.store.get_classification_config()?;
        if !cfg.should_run_continuously()
            || !cfg.run_on_item_save
            || cfg.semantic_mode == SemanticClassificationMode::Off
        {
            return Ok(Vec::new());
        }
        let mut existing = Vec::new();
        for item_id in item_ids {
            if self.item_exists(item_id)? {
                existing.push(item_id);
            }
        }
        Ok(existing)
    }

    /// The LLM half of an item save, for callers that saved with
    /// `SaveOptions::without_semantic`: runs only the semantic provider, under
    /// the same config gates as a full save. Call it outside any transaction, since it makes a network
    /// request. Returns the number of suggestions queued for review, or `None`
    /// when there was nothing to ask. Unlike a full save, it fails with
    /// `AgletError::LlmUnavailable` so a caller with many items can stop.
    pub fn classify_item_semantic_after_save(&self, item_id: ItemId) -> Result<Option<usize>> {
        let cfg = self.store.get_classification_config()?;
        if !cfg.should_run_continuously() || !cfg.run_on_item_save {
            return Ok(None);
        }
        let Some(provider) = self.semantic_provider(&cfg) else {
            return Ok(None);
        };
        let (_item, request, item_revision_hash) =
            ClassificationService::new(self.store, Vec::new()).prepare_request(item_id)?;
        let mut candidates = provider.ask(&request)?.candidates;
        candidates.sort_by_key(|candidate| candidate.assignment.stable_key());
        let queued =
            self.apply_classification_results(item_id, &item_revision_hash, &candidates)?;
        Ok((!request.semantic_candidate_categories.is_empty()).then_some(queued))
    }

    /// Apply pre-computed classification candidates for an item.
    /// Supersedes old suggestions for this revision, then upserts new ones
    /// based on the current classification config disposition.
    /// Returns the number of new pending suggestions created.
    pub fn apply_classification_results(
        &self,
        item_id: ItemId,
        item_revision_hash: &str,
        candidates: &[ClassificationCandidate],
    ) -> Result<usize> {
        let cfg = self.store.get_classification_config()?;
        self.store
            .supersede_suggestions_for_item_revision(item_id, item_revision_hash)?;
        let (_, intents) =
            self.auto_apply_candidates(item_id, item_revision_hash, candidates, &cfg)?;
        if !intents.is_empty() {
            // On-demand/background classification previously wrote rows with
            // no follow-up run, so auto-applied assignments never fired their
            // actions here; routing intents through the engine closes that.
            self.reprocess_existing_item_with_intents(item_id, intents)?;
        }
        Ok(self
            .queue_review_candidates(item_id, item_revision_hash, candidates, &cfg)?
            .queued)
    }

    /// Prepare a background classification job for an item. Returns `None`
    /// if no expensive (semantic) providers are enabled.
    /// The returned job contains everything needed to run classification
    /// on a background thread without Store access.
    pub fn prepare_background_classification(
        &self,
        item_id: ItemId,
        reference_date: jiff::civil::Date,
    ) -> Result<Option<BackgroundClassificationJob>> {
        let cfg = self.store.get_classification_config()?;
        self.prepare_background_job(item_id, reference_date, cfg)
    }

    /// `classify_item_semantic_after_save` as a background job: only the LLM
    /// runs, so a date phrase in the title cannot change the item's date.
    pub fn prepare_background_semantic(
        &self,
        item_id: ItemId,
    ) -> Result<Option<BackgroundClassificationJob>> {
        let cfg = ClassificationConfig {
            literal_mode: LiteralClassificationMode::Off,
            ..self.store.get_classification_config()?
        };
        self.prepare_background_job(item_id, jiff::Zoned::now().date(), cfg)
    }

    fn prepare_background_job(
        &self,
        item_id: ItemId,
        reference_date: jiff::civil::Date,
        cfg: ClassificationConfig,
    ) -> Result<Option<BackgroundClassificationJob>> {
        self.debug_log(&format!(
            "prepare_background_classification: item_id={item_id} semantic_mode={:?} semantic_provider={:?}",
            cfg.semantic_mode, cfg.semantic_provider
        ));
        if cfg.semantic_mode == SemanticClassificationMode::Off {
            self.debug_log(&format!(
                "prepare_background_classification: skip item_id={item_id} reason=semantic_mode_off"
            ));
            return Ok(None);
        }

        let service = self.classification_service(reference_date, &cfg, true, true);
        if !service.has_providers() {
            self.debug_log(&format!(
                "prepare_background_classification: skip item_id={item_id} reason=no_providers"
            ));
            return Ok(None);
        }
        let (_item, request, revision_hash) = service.prepare_request(item_id)?;
        drop(service);
        self.debug_log(&format!(
            "prepare_background_classification: queued item_id={item_id} literal_candidates={} semantic_candidates={}",
            request.literal_candidate_categories.len(),
            request.semantic_candidate_categories.len()
        ));
        Ok(Some(BackgroundClassificationJob {
            item_id,
            item_revision_hash: revision_hash,
            request,
            config: cfg,
            transport: Arc::clone(&self.chat_transport),
            reference_date,
            debug: self.debug,
        }))
    }

    fn process_item_save(
        &self,
        item_id: ItemId,
        text_changed: bool,
        options: SaveOptions,
    ) -> Result<ProcessItemResult> {
        let SaveOptions {
            reference_date,
            include_semantic,
        } = options;
        let evaluation_context = EvaluationContext::for_date(reference_date);
        let cfg = self.store.get_classification_config()?;
        let service = (cfg.should_run_continuously() && cfg.run_on_item_save)
            .then(|| {
                self.classification_service(reference_date, &cfg, text_changed, include_semantic)
            })
            .filter(ClassificationService::has_providers);
        let Some(service) = service else {
            let result = self.reprocess_with_options(
                item_id,
                false,
                evaluation_context,
                HashSet::new(),
                Vec::new(),
            )?;
            self.debug_log_process_result("item.process", item_id, &result);
            return Ok(result);
        };

        let (_item, item_revision_hash, candidates, debug_summaries) =
            service.collect_candidates(item_id)?;
        self.store
            .supersede_suggestions_for_item_revision(item_id, &item_revision_hash)?;
        let (mut result, intents) =
            self.auto_apply_candidates(item_id, &item_revision_hash, &candidates, &cfg)?;
        result.semantic_debug_messages.extend(debug_summaries);
        result.semantic_candidates_seen += candidates
            .iter()
            .filter(|candidate| Self::is_semantic_provider(&candidate.provider))
            .count();

        // Apply the collected intents (and fire When triggers) before queueing
        // review candidates, so the already-assigned check sees the final
        // assignment state.
        let triggers = result.new_assignments.clone();
        merge_process_results(
            &mut result,
            self.reprocess_with_options(item_id, false, evaluation_context, triggers, intents)?,
        );

        let review_result =
            self.queue_review_candidates(item_id, &item_revision_hash, &candidates, &cfg)?;
        result.semantic_candidates_queued_review += review_result.semantic_queued;
        result.semantic_candidates_skipped_already_assigned +=
            review_result.semantic_skipped_already_assigned;
        result.semantic_candidates_skipped_unavailable +=
            review_result.semantic_skipped_unavailable;
        self.debug_log_process_result("item.process", item_id, &result);
        Ok(result)
    }

    /// Record every auto-applied candidate (When candidates always, others
    /// per the config) as an accepted suggestion, skipping ones the user
    /// rejected, and turn it into work: the intents for the engine to run,
    /// plus the effects of When candidates, which apply immediately.
    fn auto_apply_candidates(
        &self,
        item_id: ItemId,
        item_revision_hash: &str,
        candidates: &[ClassificationCandidate],
        cfg: &ClassificationConfig,
    ) -> Result<(ProcessItemResult, Vec<AssignmentIntent>)> {
        let mut result = ProcessItemResult::default();
        let mut intents = Vec::new();
        for candidate in candidates {
            if !matches!(candidate.assignment, CandidateAssignment::When(_))
                && Self::candidate_disposition(cfg, candidate) != CandidateDisposition::AutoApply
            {
                continue;
            }
            let suggestion = ClassificationSuggestion::from_candidate(
                candidate,
                item_revision_hash.to_string(),
                SuggestionStatus::Accepted,
            );
            if self
                .store
                .get_classification_suggestion(suggestion.id)?
                .is_some_and(|existing| existing.status == SuggestionStatus::Rejected)
            {
                continue;
            }
            self.store.upsert_suggestion(&suggestion)?;

            let origin = match candidate.assignment {
                CandidateAssignment::Category(category_id) => {
                    format!("cat:{}", self.store.get_category(category_id)?.name)
                }
                CandidateAssignment::When(_) if candidate.provider == PROVIDER_ID_WHEN_PARSER => {
                    origin_const::NLP_DATE.to_string()
                }
                CandidateAssignment::When(_) => {
                    format!("classification:auto:{}", candidate.provider)
                }
            };
            let explanation = AssignmentExplanation::AutoClassified {
                provider_id: candidate.provider.clone(),
                model: candidate.model.clone(),
                rationale: candidate.rationale.clone(),
            };
            let (when_result, intent) = self.classified_assignment_work(
                item_id,
                &candidate.assignment,
                Some(origin),
                explanation,
                false,
            )?;
            merge_process_results(&mut result, when_result);
            intents.extend(intent);
            if candidate.recurrence.is_some() {
                self.set_item_recurrence_rule(item_id, candidate.recurrence.clone())?;
            }
        }
        Ok((result, intents))
    }

    fn queue_review_candidates(
        &self,
        item_id: ItemId,
        item_revision_hash: &str,
        candidates: &[ClassificationCandidate],
        cfg: &ClassificationConfig,
    ) -> Result<ReviewQueueResult> {
        let mut result = ReviewQueueResult::default();
        let mut choices: Vec<ReviewQueueChoice> = Vec::new();
        let mut winning_choice_by_exclusive_parent: HashMap<CategoryId, usize> = HashMap::new();
        let vetoes = self.store.get_vetoes_for_item(item_id)?;

        for candidate in candidates {
            let CandidateAssignment::Category(category_id) = candidate.assignment else {
                continue;
            };
            if Self::candidate_disposition(cfg, candidate) != CandidateDisposition::QueueReview
                || vetoes.contains(&category_id)
            {
                continue;
            }

            let is_semantic = Self::is_semantic_provider(&candidate.provider);
            let assignments = self.store.get_assignments_for_item(item_id)?;
            if assignments.contains_key(&category_id) {
                result.semantic_skipped_already_assigned += usize::from(is_semantic);
                continue;
            }
            let exclusive_parent = self.exclusive_parent(category_id)?;
            let sibling_assigned = exclusive_parent.as_ref().is_some_and(|parent| {
                parent.children.iter().any(|sibling_id| {
                    *sibling_id != category_id && assignments.contains_key(sibling_id)
                })
            });
            if sibling_assigned
                || !self.preview_suggestion_assignment_would_change_effective_state(
                    item_id,
                    category_id,
                )?
            {
                result.semantic_skipped_unavailable += usize::from(is_semantic);
                continue;
            }

            let suggestion = ClassificationSuggestion::from_candidate(
                candidate,
                item_revision_hash.to_string(),
                SuggestionStatus::Pending,
            );
            if self
                .store
                .get_classification_suggestion(suggestion.id)?
                .is_some_and(|existing| {
                    matches!(
                        existing.status,
                        SuggestionStatus::Rejected | SuggestionStatus::Accepted
                    )
                })
            {
                continue;
            }

            let exclusive_child_index = exclusive_parent.as_ref().map_or(usize::MAX, |parent| {
                parent
                    .children
                    .iter()
                    .position(|child_id| *child_id == category_id)
                    .unwrap_or(parent.children.len())
            });
            let choice = ReviewQueueChoice {
                suggestion,
                exclusive_parent: exclusive_parent.map(|parent| parent.id),
                exclusive_child_index,
                is_semantic,
            };
            if let Some(parent_id) = choice.exclusive_parent {
                if winning_choice_by_exclusive_parent
                    .get(&parent_id)
                    .is_none_or(|winner| Self::review_choice_wins(&choice, &choices[*winner]))
                {
                    winning_choice_by_exclusive_parent.insert(parent_id, choices.len());
                }
            }
            choices.push(choice);
        }

        for (choice_index, choice) in choices.into_iter().enumerate() {
            let outranked = choice.exclusive_parent.is_some_and(|parent_id| {
                winning_choice_by_exclusive_parent.get(&parent_id) != Some(&choice_index)
            });
            if outranked {
                result.semantic_skipped_unavailable += usize::from(choice.is_semantic);
                continue;
            }
            self.store.upsert_suggestion(&choice.suggestion)?;
            result.queued += 1;
            result.semantic_queued += usize::from(choice.is_semantic);
        }

        Ok(result)
    }

    /// The parent of `category_id`, when that parent is exclusive.
    fn exclusive_parent(&self, category_id: CategoryId) -> Result<Option<Category>> {
        let Some(parent_id) = self.store.get_category(category_id)?.parent else {
            return Ok(None);
        };
        let parent = self.store.get_category(parent_id)?;
        Ok(parent.is_exclusive.then_some(parent))
    }

    /// Higher confidence wins; ties go to the earlier exclusive sibling.
    fn review_choice_wins(candidate: &ReviewQueueChoice, incumbent: &ReviewQueueChoice) -> bool {
        let confidence = |choice: &ReviewQueueChoice| {
            choice
                .suggestion
                .confidence
                .filter(|value| value.is_finite())
                .unwrap_or(0.0)
        };
        match confidence(candidate).partial_cmp(&confidence(incumbent)) {
            Some(std::cmp::Ordering::Greater) => true,
            Some(std::cmp::Ordering::Less) => false,
            _ => candidate.exclusive_child_index < incumbent.exclusive_child_index,
        }
    }

    fn is_semantic_provider(provider_id: &str) -> bool {
        matches!(
            provider_id,
            PROVIDER_ID_OLLAMA_OPENAI_COMPAT | PROVIDER_ID_OPENROUTER | PROVIDER_ID_OPENAI
        )
    }

    fn preview_suggestion_assignment_would_change_effective_state(
        &self,
        item_id: ItemId,
        category_id: CategoryId,
    ) -> Result<bool> {
        let source_item = self.store.get_item(item_id)?;
        let current_assignments: HashSet<CategoryId> =
            source_item.assignments.keys().copied().collect();
        let preview_item = self.preview_suggestion_assignment(item_id, category_id)?;
        let preview_assignments: HashSet<CategoryId> =
            preview_item.assignments.keys().copied().collect();
        Ok(preview_assignments != current_assignments)
    }

    /// The item as it would look after accepting a suggestion for
    /// `category_id`. Rolled back like `preview_manual_category_toggle`.
    fn preview_suggestion_assignment(
        &self,
        item_id: ItemId,
        category_id: CategoryId,
    ) -> Result<Item> {
        self.store.with_rolled_back_transaction(|store| {
            let assignment = CandidateAssignment::Category(category_id);
            let (_, intent) =
                self.accepted_suggestion_work(item_id, &assignment, "preview", None, None)?;
            self.reprocess_existing_item_with_intents(item_id, intent.into_iter().collect())?;
            store.get_item(item_id)
        })
    }

    /// Whether a category that needs all its conditions also needs its name in
    /// the text: always, unless text matching is off for the whole file.
    fn all_mode_needs_text(&self) -> Result<bool> {
        let cfg = self.store.get_classification_config()?;
        Ok(cfg.literal_mode != LiteralClassificationMode::Off)
    }

    fn process_category_change(&self, category_id: CategoryId) -> Result<EvaluateAllItemsResult> {
        let cfg = self.store.get_classification_config()?;
        let enable_implicit_string = cfg.should_run_continuously()
            && cfg.run_on_category_change
            && cfg.literal_mode == LiteralClassificationMode::AutoApply;
        self.bulk_evaluate(
            Some(category_id),
            enable_implicit_string,
            EvaluationContext::now(),
        )
    }

    /// Re-evaluate every item, then apply the special-action effects that
    /// produced. One transaction for the whole run: a failure on any item
    /// leaves every item as it was. `changed_category`, when given, must
    /// exist.
    fn bulk_evaluate(
        &self,
        changed_category: Option<CategoryId>,
        enable_implicit_string: bool,
        evaluation_context: EvaluationContext,
    ) -> Result<EvaluateAllItemsResult> {
        self.transaction(|| {
            let options = ProcessOptions {
                enable_implicit_string,
                all_needs_text: self.all_mode_needs_text()?,
                evaluation_context: evaluation_context.clone(),
                ..ProcessOptions::default()
            };
            let mut result = match changed_category {
                Some(category_id) => evaluate_all_items_with_options(
                    self.store,
                    self.classifier,
                    category_id,
                    options,
                ),
                None => reevaluate_all_items_with_options(self.store, self.classifier, options),
            }?;
            self.apply_bulk_deferred_specials(&mut result, &evaluation_context)?;
            Ok(result)
        })
    }

    /// Apply the special-action effects a bulk evaluation produced, item by
    /// item — the bulk counterpart of the specials application that
    /// single-item reprocessing performs. Items may have been deleted by an
    /// earlier item's cascade; those are skipped.
    fn apply_bulk_deferred_specials(
        &self,
        result: &mut EvaluateAllItemsResult,
        evaluation_context: &EvaluationContext,
    ) -> Result<()> {
        let mut grouped: HashMap<ItemId, Vec<DeferredSpecial>> = HashMap::new();
        for (item_id, special) in std::mem::take(&mut result.deferred_specials) {
            grouped.entry(item_id).or_default().push(special);
        }
        for (item_id, specials) in grouped {
            if !self.item_exists(item_id)? {
                continue;
            }
            let mut item_result = ProcessItemResult::default();
            self.apply_deferred_specials(item_id, &specials, evaluation_context, &mut item_result)?;
            result.warnings.extend(
                item_result
                    .warnings
                    .into_iter()
                    .map(|warning| format!("item {item_id}: {warning}")),
            );
        }
        Ok(())
    }

    fn classification_service<'b>(
        &'b self,
        reference_date: jiff::civil::Date,
        cfg: &'b ClassificationConfig,
        allow_when_parser: bool,
        include_semantic: bool,
    ) -> ClassificationService<'b> {
        let providers = classification_providers(
            cfg,
            self.classifier,
            allow_when_parser.then_some(WhenParserProvider {
                parser: self.date_parser,
                reference_date,
            }),
            include_semantic.then_some(self.chat_transport.as_ref()),
            self.debug,
        );
        ClassificationService::new(self.store, providers)
    }

    /// The configured LLM provider, or `None` when semantic mode is off.
    fn semantic_provider(&self, cfg: &ClassificationConfig) -> Option<SemanticProvider<'_>> {
        (cfg.semantic_mode == SemanticClassificationMode::SuggestReview).then(|| SemanticProvider {
            endpoint: cfg.semantic_endpoint(),
            transport: self.chat_transport.as_ref(),
            debug: self.debug,
        })
    }

    fn debug_log(&self, message: &str) {
        if self.debug {
            append_classification_debug_log(message);
        }
    }

    fn reprocess_existing_item(&self, item_id: ItemId) -> Result<ProcessItemResult> {
        self.reprocess_existing_item_with_intents(item_id, Vec::new())
    }

    /// Reprocess while submitting assignment intents for the engine to
    /// execute — the single write path for assignments.
    fn reprocess_existing_item_with_intents(
        &self,
        item_id: ItemId,
        intents: Vec<AssignmentIntent>,
    ) -> Result<ProcessItemResult> {
        let cfg = self.store.get_classification_config()?;
        let enable_implicit_string = cfg.should_run_continuously()
            && cfg.literal_mode == LiteralClassificationMode::AutoApply;
        self.reprocess_with_options(
            item_id,
            enable_implicit_string,
            EvaluationContext::now(),
            HashSet::new(),
            intents,
        )
    }

    /// Run the engine on one item. `pending_action_triggers` names categories
    /// whose assignment the caller just created; the engine fires their
    /// actions as assignment events.
    fn reprocess_with_options(
        &self,
        item_id: ItemId,
        enable_implicit_string: bool,
        evaluation_context: EvaluationContext,
        pending_action_triggers: HashSet<CategoryId>,
        pending_intents: Vec<AssignmentIntent>,
    ) -> Result<ProcessItemResult> {
        let mut result = process_item_with_options(
            self.store,
            self.classifier,
            item_id,
            ProcessOptions {
                enable_implicit_string,
                all_needs_text: self.all_mode_needs_text()?,
                evaluation_context: evaluation_context.clone(),
                pending_action_triggers,
                pending_intents,
            },
        )?;
        if !result.deferred_specials.is_empty() {
            let specials = std::mem::take(&mut result.deferred_specials);
            self.apply_deferred_specials(item_id, &specials, &evaluation_context, &mut result)?;
        }
        Ok(result)
    }

    /// Apply the item-mutating effects of special actions (SetWhen, MarkDone,
    /// Delete) after an engine run. Order: dates first, done second, delete
    /// last — a deletion ends processing. Each application reprocesses the
    /// item, which can produce further specials; `specials_depth` caps that
    /// recursion so cascades terminate.
    fn apply_deferred_specials(
        &self,
        item_id: ItemId,
        specials: &[DeferredSpecial],
        evaluation_context: &EvaluationContext,
        result: &mut ProcessItemResult,
    ) -> Result<()> {
        const MAX_SPECIALS_DEPTH: u8 = 3;
        let depth = self.specials_depth.get();
        if depth >= MAX_SPECIALS_DEPTH {
            let warning = format!(
                "rule cascade cut short: {} special effect(s) dropped at depth {} for item {item_id}",
                specials.len(),
                depth
            );
            self.debug_log(&format!("specials: {warning}"));
            result.warnings.push(warning);
            return Ok(());
        }
        self.specials_depth.set(depth + 1);
        let applied =
            self.apply_deferred_specials_inner(item_id, specials, evaluation_context, result);
        self.specials_depth.set(depth);
        applied
    }

    fn item_exists(&self, item_id: ItemId) -> Result<bool> {
        match self.store.get_item(item_id) {
            Ok(_) => Ok(true),
            Err(AgletError::NotFound { .. }) => Ok(false),
            Err(err) => Err(err),
        }
    }

    fn apply_deferred_specials_inner(
        &self,
        item_id: ItemId,
        specials: &[DeferredSpecial],
        evaluation_context: &EvaluationContext,
        result: &mut ProcessItemResult,
    ) -> Result<()> {
        let mut mark_done_by: Option<CategoryId> = None;
        let mut delete_by: Option<CategoryId> = None;
        let mut when_changed = false;

        for special in specials {
            match &special.kind {
                SpecialActionKind::SetWhen(expr) => {
                    let when = crate::date_rules::resolve_date_value_expr(expr, evaluation_context);
                    let name = self.category_name(special.triggered_by);
                    when_changed |= self.apply_when_assignment(
                        item_id,
                        when,
                        Some(format!("action:{name}")),
                        AssignmentExplanation::Action {
                            trigger_category_name: name,
                            kind: AssignmentActionKind::Assign,
                        },
                    )?;
                }
                SpecialActionKind::MarkDone => {
                    mark_done_by.get_or_insert(special.triggered_by);
                }
                SpecialActionKind::Delete => {
                    delete_by.get_or_insert(special.triggered_by);
                }
            }
        }

        if when_changed {
            // The item changed outside the engine run; re-enter processing so
            // date conditions see the new When value (target.md §2.5 step 7).
            let cascade = self.reprocess_with_options(
                item_id,
                false,
                evaluation_context.clone(),
                HashSet::new(),
                Vec::new(),
            )?;
            merge_process_results(result, cascade);
            // That cascade runs nested specials at depth+1 and may have
            // deleted the item (e.g. a date condition now matches a category
            // carrying a Delete action). Nothing left to apply if so.
            if !self.item_exists(item_id)? {
                return Ok(());
            }
        }

        if let Some(trigger) = mark_done_by {
            let item = self.store.get_item(item_id)?;
            if !item.is_done {
                self.debug_log(&format!(
                    "specials: MarkDone on item {item_id} triggered by {}",
                    self.category_name(trigger)
                ));
                let done = self.mark_item_done(item_id)?;
                merge_process_results(result, done);
                // mark_item_done reprocesses; a nested Delete may have fired.
                if !self.item_exists(item_id)? {
                    return Ok(());
                }
            }
        }

        if let Some(trigger) = delete_by {
            // allow_delete_action was checked at fire time; the deletion log
            // records the triggering category via deleted_by.
            let name = self.category_name(trigger);
            self.store.delete_item(item_id, &format!("action:{name}"))?;
            self.debug_log(&format!(
                "specials: Delete on item {item_id} triggered by {name} (logged to deletion log)"
            ));
        }

        Ok(())
    }

    fn candidate_disposition(
        cfg: &ClassificationConfig,
        candidate: &ClassificationCandidate,
    ) -> CandidateDisposition {
        match candidate.provider.as_str() {
            PROVIDER_ID_IMPLICIT_STRING => match cfg.literal_mode {
                LiteralClassificationMode::Off => CandidateDisposition::Skip,
                LiteralClassificationMode::AutoApply => CandidateDisposition::AutoApply,
                LiteralClassificationMode::SuggestReview => CandidateDisposition::QueueReview,
            },
            provider
                if Self::is_semantic_provider(provider)
                    && cfg.semantic_mode == SemanticClassificationMode::SuggestReview =>
            {
                CandidateDisposition::QueueReview
            }
            _ => CandidateDisposition::Skip,
        }
    }

    /// Turn a classifier decision into work. Category decisions become
    /// assignment intents the engine executes (single write path, with veto
    /// and exclusivity handling); a `user_choice` clears the veto and may
    /// kick exclusive siblings. When decisions are applied immediately
    /// because they sync the typed `when_date` field.
    fn classified_assignment_work(
        &self,
        item_id: ItemId,
        assignment: &CandidateAssignment,
        origin: Option<String>,
        explanation: AssignmentExplanation,
        user_choice: bool,
    ) -> Result<(ProcessItemResult, Option<AssignmentIntent>)> {
        let mut result = ProcessItemResult::default();
        match *assignment {
            CandidateAssignment::Category(category_id) => {
                let intent = AssignmentIntent {
                    category_id,
                    origin,
                    explanation,
                    value: None,
                    upgrade_existing: false,
                    clears_veto: user_choice,
                    override_exclusive: user_choice,
                };
                Ok((result, Some(intent)))
            }
            CandidateAssignment::When(when_date) => {
                let summary = explanation.summary();
                if self.apply_when_assignment(item_id, when_date, origin, explanation)? {
                    let when_category_id = self.category_id_by_name(RESERVED_CATEGORY_NAME_WHEN)?;
                    result.new_assignments.insert(when_category_id);
                    result.assignment_events.push(AssignmentEvent {
                        kind: AssignmentEventKind::Assigned,
                        category_id: when_category_id,
                        category_name: RESERVED_CATEGORY_NAME_WHEN.to_string(),
                        summary,
                    });
                }
                Ok((result, None))
            }
        }
    }

    /// The work for accepting a suggestion: explicit user intent.
    fn accepted_suggestion_work(
        &self,
        item_id: ItemId,
        assignment: &CandidateAssignment,
        provider_id: &str,
        model: Option<String>,
        rationale: Option<String>,
    ) -> Result<(ProcessItemResult, Option<AssignmentIntent>)> {
        let explanation = AssignmentExplanation::SuggestionAccepted {
            provider_id: provider_id.to_string(),
            model,
            rationale,
        };
        let origin = Some(format!("suggestion:accepted:{provider_id}"));
        self.classified_assignment_work(item_id, assignment, origin, explanation, true)
    }

    fn apply_when_assignment(
        &self,
        item_id: ItemId,
        when_date: jiff::civil::DateTime,
        origin: Option<String>,
        explanation: AssignmentExplanation,
    ) -> Result<bool> {
        let mut item = self.store.get_item(item_id)?;
        if item.when_date == Some(when_date) {
            return Ok(false);
        }

        item.when_date = Some(when_date);
        item.modified_at = Timestamp::now();
        self.store.update_item(&item)?;
        let assignment = Assignment {
            assigned_at: Timestamp::now(),
            sticky: true,
            origin,
            explanation,
            numeric_value: None,
            date_value: None,
        };
        self.sync_when_assignment(item_id, Some(when_date), Some(assignment))?;
        Ok(true)
    }

    /// Intents for edit-through assignment (section insert/move): idempotent
    /// for categories that are already assigned.
    fn manual_category_intents(
        targets: &HashSet<CategoryId>,
        origin: &str,
    ) -> Vec<AssignmentIntent> {
        targets
            .iter()
            .map(|category_id| {
                Self::manual_intent(*category_id, Some(origin.to_string()), origin, None, false)
            })
            .collect()
    }

    fn unassign_categories(&self, item_id: ItemId, targets: &HashSet<CategoryId>) -> Result<()> {
        for category_id in targets {
            self.store.unassign_item(item_id, *category_id)?;
        }
        Ok(())
    }

    pub fn section_insert_targets(view: &View, section: &Section) -> HashSet<CategoryId> {
        let mut targets = section.on_insert_assign.clone();
        targets.extend(section.criteria.and_category_ids());
        targets.extend(view.criteria.and_category_ids());
        targets
    }

    pub fn section_remove_targets(view: &View, section: &Section) -> HashSet<CategoryId> {
        let preserve: HashSet<CategoryId> = view.criteria.and_category_ids().collect();
        Self::section_leave_targets(section, &preserve)
    }

    /// What leaving `section` unassigns: its structural categories except
    /// those in `preserve`, plus its explicit on-remove list.
    fn section_leave_targets(
        section: &Section,
        preserve: &HashSet<CategoryId>,
    ) -> HashSet<CategoryId> {
        let mut targets = Self::section_structural_targets(section);
        targets.retain(|category_id| !preserve.contains(category_id));
        targets.extend(section.on_remove_unassign.iter().copied());
        targets
    }

    fn section_structural_targets(section: &Section) -> HashSet<CategoryId> {
        if section.criteria.or_category_ids().next().is_some() {
            return HashSet::new();
        }

        let mut targets = section.on_insert_assign.clone();
        targets.extend(section.criteria.and_category_ids());
        targets
    }

    fn debug_log_process_result(&self, context: &str, item_id: ItemId, result: &ProcessItemResult) {
        if !self.debug {
            return;
        }
        for event in &result.assignment_events {
            eprintln!(
                "[aglet.debug] context={context} item={item_id} event={:?} category={} summary={}",
                event.kind, event.category_name, event.summary
            );
        }
        for message in &result.semantic_debug_messages {
            eprintln!("[aglet.debug] context={context} item={item_id} semantic={message}");
        }
    }

    fn debug_log_link_event(
        &self,
        family: &str,
        item_id: ItemId,
        other_item_id: ItemId,
        kind: ItemLinkKind,
    ) {
        if self.debug {
            eprintln!(
                "[aglet.debug] event={family} kind={kind:?} item={item_id} other={other_item_id}"
            );
        }
    }

    /// A descendant of `category_id` that is assigned, when `category_id`
    /// itself is.
    fn first_assigned_descendant(
        &self,
        assignments: &HashMap<CategoryId, Assignment>,
        category_id: CategoryId,
    ) -> Result<Option<CategoryId>> {
        if !assignments.contains_key(&category_id) {
            return Ok(None);
        }

        let hierarchy = self.store.get_hierarchy()?;
        let children = |id: CategoryId| {
            hierarchy
                .iter()
                .find(|category| category.id == id)
                .map(|category| category.children.clone())
                .unwrap_or_default()
        };
        let mut stack = children(category_id);
        let mut visited = HashSet::new();
        while let Some(current_id) = stack.pop() {
            if !visited.insert(current_id) {
                continue;
            }
            if assignments.contains_key(&current_id) {
                return Ok(Some(current_id));
            }
            stack.extend(children(current_id));
        }
        Ok(None)
    }

    fn normalize_related_pair(a: ItemId, b: ItemId) -> (ItemId, ItemId) {
        if a.to_string() < b.to_string() {
            (a, b)
        } else {
            (b, a)
        }
    }

    fn ensure_not_self_link(&self, a: ItemId, b: ItemId, relation: &str) -> Result<()> {
        if a == b {
            return Err(invalid(format!("cannot create self-link for {relation}")));
        }
        Ok(())
    }

    fn ensure_depends_on_no_cycle(
        &self,
        dependent_id: ItemId,
        dependency_id: ItemId,
    ) -> Result<()> {
        let mut stack = vec![dependency_id];
        let mut visited = HashSet::new();

        while let Some(current) = stack.pop() {
            if !visited.insert(current) {
                continue;
            }
            if current == dependent_id {
                return Err(invalid(format!(
                    "cannot create depends-on link {dependent_id} -> {dependency_id}: cycle detected"
                )));
            }
            stack.extend(self.store.list_dependency_ids_for_item(current)?);
        }

        Ok(())
    }

    /// Keep the reserved When assignment in step with `when_date`:
    /// `assignment_override` replaces the row; otherwise a missing row gets
    /// the default date-parser provenance.
    fn sync_when_assignment(
        &self,
        item_id: ItemId,
        when_date: Option<jiff::civil::DateTime>,
        assignment_override: Option<Assignment>,
    ) -> Result<()> {
        let when_category_id = self.category_id_by_name(RESERVED_CATEGORY_NAME_WHEN)?;
        let assigned = self
            .store
            .get_assignments_for_item(item_id)?
            .contains_key(&when_category_id);
        let assignment = match (when_date, assignment_override) {
            (None, _) if assigned => return self.store.unassign_item(item_id, when_category_id),
            (Some(_), Some(assignment)) => assignment,
            (Some(_), None) if !assigned => Assignment {
                assigned_at: Timestamp::now(),
                sticky: true,
                origin: Some(origin_const::NLP_DATE.to_string()),
                explanation: AssignmentExplanation::AutoClassified {
                    provider_id: PROVIDER_ID_WHEN_PARSER.to_string(),
                    model: None,
                    rationale: None,
                },
                numeric_value: None,
                date_value: None,
            },
            _ => return Ok(()),
        };
        self.store
            .assign_item(item_id, when_category_id, &assignment)
    }

    /// The category's name, or its id when it cannot be loaded.
    fn category_name(&self, category_id: CategoryId) -> String {
        self.store
            .get_category(category_id)
            .map(|category| category.name)
            .unwrap_or_else(|_| category_id.to_string())
    }

    fn category_id_by_name(&self, category_name: &str) -> Result<CategoryId> {
        self.store
            .get_hierarchy()?
            .into_iter()
            .find(|category| category.name.eq_ignore_ascii_case(category_name))
            .map(|category| category.id)
            .ok_or_else(|| AgletError::StorageError {
                source: Box::new(std::io::Error::other(format!(
                    "missing category: {category_name}"
                ))),
            })
    }
}

fn merge_process_results(target: &mut ProcessItemResult, incoming: ProcessItemResult) {
    target.new_assignments.extend(incoming.new_assignments);
    target
        .removed_assignments
        .extend(incoming.removed_assignments);
    target.assignment_events.extend(incoming.assignment_events);
    target.deferred_removals.extend(incoming.deferred_removals);
    target.semantic_candidates_seen += incoming.semantic_candidates_seen;
    target.semantic_candidates_queued_review += incoming.semantic_candidates_queued_review;
    target.semantic_candidates_skipped_already_assigned +=
        incoming.semantic_candidates_skipped_already_assigned;
    target.semantic_candidates_skipped_unavailable +=
        incoming.semantic_candidates_skipped_unavailable;
    target
        .semantic_debug_messages
        .extend(incoming.semantic_debug_messages);
    target.warnings.extend(incoming.warnings);
}

#[cfg(test)]
#[path = "aglet_tests.rs"]
mod tests;
