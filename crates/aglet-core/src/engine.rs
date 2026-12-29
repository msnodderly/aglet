use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use rust_decimal::Decimal;

use crate::date_rules::{item_matches_date_condition, EvaluationContext};
use crate::error::{AgletError, Result};
use crate::matcher::{Classifier, ImplicitMatch, MatchText};
use crate::model::{
    Action, Assignment, AssignmentActionKind, AssignmentEvent, AssignmentEventKind,
    AssignmentExplanation, AssignmentSource, Category, CategoryId, CategoryValue,
    CategoryValueKind, Condition, ConditionMatchMode, Item, ItemId, Query,
};
use crate::store::Store;

const MAX_PASSES: usize = 10;
const PROCESS_ITEM_SAVEPOINT: &str = "process_item_run";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeferredRemoval {
    pub target: CategoryId,
    pub triggered_by: CategoryId,
}

/// Item-mutating action effects (SetWhen / MarkDone / Delete) collected during
/// the cascade and applied by the Aglet layer once the engine run completes,
/// mirroring how Remove actions are deferred. Keeping the engine's passes
/// monotonic over assignments preserves the termination guarantees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeferredSpecial {
    pub triggered_by: CategoryId,
    pub kind: SpecialActionKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecialActionKind {
    SetWhen(crate::model::DateValueExpr),
    MarkDone,
    Delete,
}

#[derive(Debug, Default)]
pub struct ProcessItemResult {
    pub new_assignments: HashSet<CategoryId>,
    pub removed_assignments: HashSet<CategoryId>,
    pub assignment_events: Vec<AssignmentEvent>,
    pub deferred_removals: Vec<DeferredRemoval>,
    pub deferred_specials: Vec<DeferredSpecial>,
    /// Human-readable warnings about effects that could not be applied (e.g.
    /// special-action recursion hitting its depth cap). Surfaced by the CLI
    /// and TUI so rule authors see when a cascade was cut short.
    pub warnings: Vec<String>,
    pub semantic_candidates_seen: usize,
    pub semantic_candidates_queued_review: usize,
    pub semantic_candidates_skipped_already_assigned: usize,
    pub semantic_candidates_skipped_unavailable: usize,
    pub semantic_debug_messages: Vec<String>,
    /// When a recurring item is marked done, this holds the successor item's ID.
    pub successor_item_id: Option<ItemId>,
}

#[derive(Debug, Default)]
pub struct EvaluateAllItemsResult {
    pub processed_items: usize,
    pub affected_items: usize,
    pub total_new_assignments: usize,
    pub total_removed_assignments: usize,
    pub total_deferred_removals: usize,
    /// Special-action effects (SetWhen/MarkDone/Delete) produced per item.
    /// The engine cannot apply these itself; the Aglet layer must apply them
    /// after the bulk run, exactly as it does for single-item processing.
    pub deferred_specials: Vec<(ItemId, DeferredSpecial)>,
    /// Warnings from applying those effects (e.g. depth-capped cascades),
    /// filled in by the Aglet layer so bulk rule edits surface them too.
    pub warnings: Vec<String>,
}

#[derive(Debug, Default)]
struct PassResult {
    new_assignments: HashSet<CategoryId>,
    assignment_events: Vec<AssignmentEvent>,
    deferred_removals: Vec<DeferredRemoval>,
    deferred_specials: Vec<DeferredSpecial>,
    changed: bool,
}

/// The category tree a run reads, in hierarchy order and by id. Processing
/// items never changes categories, so a run over every item loads it once.
struct Categories<'a> {
    ordered: &'a [Category],
    by_id: HashMap<CategoryId, &'a Category>,
}

impl<'a> Categories<'a> {
    fn new(ordered: &'a [Category]) -> Self {
        Self {
            ordered,
            by_id: ordered
                .iter()
                .map(|category| (category.id, category))
                .collect(),
        }
    }
}

/// One processing run of one item: what it reads, and the assignment state
/// it builds up across passes.
struct Run<'a> {
    classifier: &'a dyn Classifier,
    item: &'a Item,
    item_text: &'a MatchText,
    categories: &'a Categories<'a>,
    original_assignments: &'a HashMap<CategoryId, Assignment>,
    options: ProcessOptions,
    /// Categories the user has negatively assigned (Agenda's `-`): the engine
    /// never auto-assigns these, whether by condition match or by action.
    /// Subsumption is exempt — an assigned descendant still implies its
    /// ancestors, matching the hierarchy invariant that an ancestor cannot be
    /// unassigned while a descendant remains.
    vetoes: HashSet<CategoryId>,
    /// The assignments the item will hold when the run ends.
    assignments: HashMap<CategoryId, Assignment>,
    /// Categories already decided this run; the engine never re-assigns them.
    seen: HashSet<CategoryId>,
    firing: ActionFiring,
}

/// A rule- or action-made assignment, as [`Run::assign_derived`] writes it.
struct DerivedAssignment {
    sticky: bool,
    explanation: AssignmentExplanation,
    numeric_value: Option<Decimal>,
    /// Event summary, used when the assignment is new to the store.
    summary: String,
}

/// An assignment decision made outside the engine (by the user or a
/// classifier) that the engine executes with uniform veto, exclusivity, and
/// subsumption handling — the single write path for assignments. New-to-store
/// intents are assignment events and fire the category's actions.
#[derive(Debug, Clone)]
pub struct AssignmentIntent {
    pub category_id: CategoryId,
    /// `None` derives the origin from the explanation.
    pub origin: Option<String>,
    pub explanation: AssignmentExplanation,
    pub value: Option<CategoryValue>,
    /// Upsert semantics: re-assigning an existing category replaces its
    /// provenance (manual re-assign upgrades an auto-match to sticky Manual;
    /// numeric re-assign updates the value). `false` skips already-assigned
    /// categories, which keeps edit-through inserts idempotent.
    pub upgrade_existing: bool,
    /// Explicit user intent clears any veto; machine intents respect it.
    pub clears_veto: bool,
    /// Whether the intent may kick assigned exclusive siblings (user wins);
    /// otherwise a blocking sibling makes the intent a no-op.
    pub override_exclusive: bool,
}

#[derive(Debug, Clone)]
pub struct ProcessOptions {
    /// Whether text may assign a category in this run.
    pub enable_implicit_string: bool,
    /// Whether a category in All mode needs its text condition to hold. That
    /// is a requirement on its other conditions, so it applies in every run.
    pub all_needs_text: bool,
    pub evaluation_context: EvaluationContext,
    /// Categories whose assignment was just created by the caller (e.g. the
    /// When-date sync, which owns its typed field) before this processing
    /// run. The engine treats each as a fresh assignment event and fires that
    /// category's actions, mirroring Agenda's rule that actions fire on any
    /// assignment "including an explicit assignment by the user".
    pub pending_action_triggers: HashSet<CategoryId>,
    /// Assignments for the engine to perform this run. Prefer this over
    /// writing rows externally: intents go through the same veto,
    /// exclusivity, and subsumption handling as engine-derived assignments.
    pub pending_intents: Vec<AssignmentIntent>,
}

impl Default for ProcessOptions {
    fn default() -> Self {
        Self {
            enable_implicit_string: true,
            all_needs_text: true,
            evaluation_context: EvaluationContext::now(),
            pending_action_triggers: HashSet::new(),
            pending_intents: Vec::new(),
        }
    }
}

/// Run-scoped queue of assignment events whose actions still need to fire.
///
/// Actions fire on the *event* of an assignment becoming new-to-store, no matter
/// who created it: a condition match, another category's Assign action (chaining),
/// or an external write seeded via [`ProcessOptions::pending_action_triggers`].
/// Each category's actions fire at most once per processing run, which bounds
/// cascades independently of the pass cap.
#[derive(Debug, Default)]
struct ActionFiring {
    queue: Vec<CategoryId>,
    fired: HashSet<CategoryId>,
}

impl ActionFiring {
    fn enqueue(&mut self, category_id: CategoryId) {
        if !self.fired.contains(&category_id) && !self.queue.contains(&category_id) {
            self.queue.push(category_id);
        }
    }
}

/// Process one item through fixed-point category evaluation.
///
/// The engine performs repeated hierarchy passes until a pass yields no new
/// assignments, or returns an error if it would require more than MAX_PASSES.
/// Remove actions are deferred during the cascade and applied once at the end.
pub fn process_item(
    store: &Store,
    classifier: &dyn Classifier,
    item_id: ItemId,
) -> Result<ProcessItemResult> {
    process_item_with_options(store, classifier, item_id, ProcessOptions::default())
}

pub fn process_item_with_options(
    store: &Store,
    classifier: &dyn Classifier,
    item_id: ItemId,
    options: ProcessOptions,
) -> Result<ProcessItemResult> {
    run_in_savepoint(store, || {
        let item = store.get_item(item_id)?;
        let vetoes = store.get_vetoes_for_item(item_id)?;
        let hierarchy = store.get_hierarchy()?;
        let categories = Categories::new(&hierarchy);
        process_loaded_item(store, classifier, &item, vetoes, &categories, options)
    })
}

/// Evaluate all items in the store against the current hierarchy.
///
/// Error strategy for MVP: fail fast. If one item processing run fails,
/// return that error immediately rather than skipping it and continuing.
pub fn evaluate_all_items(
    store: &Store,
    classifier: &dyn Classifier,
    category_id: CategoryId,
) -> Result<EvaluateAllItemsResult> {
    evaluate_all_items_with_options(store, classifier, category_id, ProcessOptions::default())
}

/// Re-run every item through the engine, failing fast like
/// [`evaluate_all_items`].
///
/// Items, vetoes, and categories are loaded once, up front: processing an
/// item writes only that item's own assignments and vetoes. Call it inside a
/// transaction, so that no other process writes between the load and the end.
pub fn reevaluate_all_items_with_options(
    store: &Store,
    classifier: &dyn Classifier,
    options: ProcessOptions,
) -> Result<EvaluateAllItemsResult> {
    let mut result = EvaluateAllItemsResult::default();
    let hierarchy = store.get_hierarchy()?;
    let categories = Categories::new(&hierarchy);
    let mut vetoes_by_item = store.list_assignment_vetoes()?;
    for item in store.list_items()? {
        let vetoes = vetoes_by_item.remove(&item.id).unwrap_or_default();
        let options = options.clone();
        let process_result = run_in_savepoint(store, || {
            process_loaded_item(store, classifier, &item, vetoes, &categories, options)
        })?;
        result.processed_items += 1;
        result.total_new_assignments += process_result.new_assignments.len();
        result.total_removed_assignments += process_result.removed_assignments.len();
        result.total_deferred_removals += process_result.deferred_removals.len();
        if !process_result.new_assignments.is_empty()
            || !process_result.removed_assignments.is_empty()
            || !process_result.deferred_removals.is_empty()
        {
            result.affected_items += 1;
        }
        let specials = process_result.deferred_specials.into_iter();
        result
            .deferred_specials
            .extend(specials.map(|special| (item.id, special)));
    }
    Ok(result)
}

pub fn evaluate_all_items_with_options(
    store: &Store,
    classifier: &dyn Classifier,
    category_id: CategoryId,
    options: ProcessOptions,
) -> Result<EvaluateAllItemsResult> {
    // Validate the target category exists before beginning retroactive work.
    store.get_category(category_id)?;
    reevaluate_all_items_with_options(store, classifier, options)
}

/// Process an item whose stored state the caller has read. Run it in a
/// savepoint: an error can leave some of its writes behind.
fn process_loaded_item(
    store: &Store,
    classifier: &dyn Classifier,
    item: &Item,
    vetoes: HashSet<CategoryId>,
    categories: &Categories<'_>,
    options: ProcessOptions,
) -> Result<ProcessItemResult> {
    let item_id = item.id;
    let match_text = item_match_text(item);

    // Live (non-sticky) rule and subsumption assignments are re-derived on
    // every run. A name match is kept only while the text still matches.
    // Everything else is kept as-is.
    let original_assignments = &item.assignments;
    let assignments: HashMap<CategoryId, Assignment> = original_assignments
        .iter()
        .filter(|(category_id, assignment)| {
            if assignment.is_name_match() {
                return categories.by_id.get(category_id).is_some_and(|category| {
                    name_match_holds(classifier, &match_text, category, assignment)
                });
            }
            assignment.sticky
                || !matches!(
                    assignment.source(),
                    AssignmentSource::AutoMatch | AssignmentSource::Subsumption
                )
        })
        .map(|(&category_id, assignment)| (category_id, assignment.clone()))
        .collect();
    let mut run = Run {
        classifier,
        item,
        item_text: &match_text,
        categories,
        original_assignments,
        options,
        vetoes,
        seen: assignments.keys().copied().collect(),
        assignments,
        firing: ActionFiring::default(),
    };
    run.rebuild_live_subsumption_assignments();

    // Externally-submitted assignment decisions execute first, through the
    // same veto/exclusivity/subsumption machinery as engine matches.
    let mut result = ProcessItemResult::default();
    let intents = std::mem::take(&mut run.options.pending_intents);
    run.apply_assignment_intents(store, item_id, &intents, &mut result)?;

    for category_id in &run.options.pending_action_triggers {
        // Only categories actually assigned right now count as assignment events.
        if run.assignments.contains_key(category_id) {
            run.firing.enqueue(*category_id);
        }
    }

    for _ in 0..MAX_PASSES {
        let pass = run_hierarchy_pass(&mut run)?;
        result.new_assignments.extend(pass.new_assignments);
        result.assignment_events.extend(pass.assignment_events);
        result.deferred_removals.extend(pass.deferred_removals);
        result.deferred_specials.extend(pass.deferred_specials);
        if pass.changed {
            continue;
        }

        for removal in &result.deferred_removals {
            run.assignments.remove(&removal.target);
        }
        run.assignments.retain(|_, assignment| {
            assignment.source() != AssignmentSource::Subsumption || assignment.sticky
        });
        run.seen = run.assignments.keys().copied().collect();
        run.rebuild_live_subsumption_assignments();
        sync_assignments(
            store,
            item_id,
            original_assignments,
            &run.assignments,
            &mut result,
        )?;
        return Ok(result);
    }

    Err(AgletError::InvalidOperation {
        message: format!(
            "rule processing exceeded {MAX_PASSES} passes for item {item_id}; possible cycle"
        ),
    })
}

/// Whether `text` still gives the item this name match: by the category's
/// terms now, or by the name it had when it matched, so that renaming a
/// category keeps its items.
fn name_match_holds(
    classifier: &dyn Classifier,
    text: &MatchText,
    category: &Category,
    assignment: &Assignment,
) -> bool {
    let by_name = category.match_category_name;
    let matches = |name: &str, also_match: &[String]| {
        classifier
            .classify(text, name, by_name, also_match)
            .is_some()
    };
    // With other conditions to meet, the text alone does not keep it.
    category.enable_implicit_string
        && !category.needs_all_conditions()
        && (matches(&category.name, &category.also_match)
            || assignment
                .matched_category_name()
                .is_some_and(|name| matches(name, &[])))
}

fn item_match_text(item: &Item) -> MatchText {
    match item.note.as_deref() {
        Some(note) if !note.trim().is_empty() => MatchText::new(&format!("{} {}", item.text, note)),
        _ => MatchText::new(&item.text),
    }
}

fn run_hierarchy_pass(run: &mut Run<'_>) -> Result<PassResult> {
    let mut pass = PassResult::default();

    // Fire actions for assignment events seeded before this pass (external
    // writes on the first pass, or events left over from a previous pass).
    run.fire_queued_actions(&mut pass);

    for category in run.categories.ordered {
        let Some(explanation) = run.evaluate_category_match(category) else {
            continue;
        };
        let derived = DerivedAssignment {
            sticky: false,
            summary: explanation.summary(),
            explanation,
            numeric_value: None,
        };
        if run.assign_derived(category.id, derived, &mut pass) {
            run.fire_queued_actions(&mut pass);
        }
    }

    Ok(pass)
}

impl<'a> Run<'a> {
    fn category_name(&self, category_id: CategoryId) -> String {
        self.categories
            .by_id
            .get(&category_id)
            .map(|category| category.name.clone())
            .unwrap_or_else(|| category_id.to_string())
    }

    fn assigned_event(&self, category_id: CategoryId, summary: String) -> AssignmentEvent {
        AssignmentEvent {
            kind: AssignmentEventKind::Assigned,
            category_id,
            category_name: self.category_name(category_id),
            summary,
        }
    }

    /// Execute externally-submitted assignment intents (see [`AssignmentIntent`]).
    /// Runs before the hierarchy passes so the resulting assignment events fire
    /// actions and participate in the cascade exactly like engine matches.
    fn apply_assignment_intents(
        &mut self,
        store: &Store,
        item_id: ItemId,
        intents: &[AssignmentIntent],
        result: &mut ProcessItemResult,
    ) -> Result<()> {
        for intent in intents {
            let category_id = intent.category_id;
            let (numeric_value, date_value) = match intent.value {
                Some(CategoryValue::Number(number)) => (Some(number), None),
                Some(CategoryValue::Date(date)) => (None, Some(date)),
                None => (None, None),
            };
            if self.is_date_category(category_id) && date_value.is_none() {
                continue;
            }
            if intent.clears_veto {
                store.remove_assignment_veto(item_id, category_id)?;
                self.vetoes.remove(&category_id);
            } else if self.vetoes.contains(&category_id) {
                continue;
            }

            let already_assigned = self.assignments.contains_key(&category_id);
            if already_assigned && !intent.upgrade_existing {
                self.seen.insert(category_id);
                continue;
            }

            if !already_assigned {
                if !intent.override_exclusive && self.has_blocking_exclusive_sibling(category_id) {
                    continue;
                }
                self.enforce_mutual_exclusion(category_id);
            }

            let assignment = Assignment {
                assigned_at: Timestamp::now(),
                sticky: true,
                origin: intent
                    .origin
                    .clone()
                    .or_else(|| intent.explanation.origin()),
                explanation: intent.explanation.clone(),
                numeric_value,
                date_value,
            };
            if intent.upgrade_existing && self.original_assignments.contains_key(&category_id) {
                // Provenance/value upgrade of an existing assignment, including
                // a live one set aside for this run: sync only diffs key sets,
                // so write the changed row directly.
                store.assign_item(item_id, category_id, &assignment)?;
            }
            self.assignments.insert(category_id, assignment);
            self.seen.insert(category_id);
            self.assign_subsumption_ancestors(category_id);

            if !self.original_assignments.contains_key(&category_id) {
                result.new_assignments.insert(category_id);
                let event = self.assigned_event(category_id, intent.explanation.summary());
                result.assignment_events.push(event);
                self.firing.enqueue(category_id);
            }
        }
        Ok(())
    }

    /// Only the user can give an item a date under a Date category, so no rule,
    /// action, or section can assign one.
    fn is_date_category(&self, category_id: CategoryId) -> bool {
        self.categories
            .by_id
            .get(&category_id)
            .is_some_and(|category| category.value_kind == CategoryValueKind::Date)
    }

    /// Write a rule- or action-made assignment unless the category is a Date
    /// category, vetoed,
    /// already decided this run, or blocked by an exclusive sibling. An
    /// assignment new to the store is an assignment event: it is recorded and
    /// its category's actions are queued. Returns whether that happened.
    fn assign_derived(
        &mut self,
        category_id: CategoryId,
        derived: DerivedAssignment,
        pass: &mut PassResult,
    ) -> bool {
        if self.vetoes.contains(&category_id)
            || self.is_date_category(category_id)
            || !self.can_assign(category_id)
            || self.has_blocking_exclusive_sibling(category_id)
        {
            return false;
        }
        self.enforce_mutual_exclusion(category_id);

        // A category the item had before this run keeps its stored row.
        let original = self.original_assignments.get(&category_id);
        let new_to_store = original.is_none();
        let assignment = original.cloned().unwrap_or_else(|| Assignment {
            assigned_at: Timestamp::now(),
            sticky: derived.sticky,
            origin: derived.explanation.origin(),
            explanation: derived.explanation,
            numeric_value: derived.numeric_value,
            date_value: None,
        });
        self.assignments.insert(category_id, assignment);
        self.seen.insert(category_id);
        pass.changed = true;
        self.assign_subsumption_ancestors(category_id);
        if new_to_store {
            pass.new_assignments.insert(category_id);
            let event = self.assigned_event(category_id, derived.summary);
            pass.assignment_events.push(event);
            self.firing.enqueue(category_id);
        }
        new_to_store
    }

    fn evaluate_category_match(&self, category: &Category) -> Option<AssignmentExplanation> {
        let text_counts = if category.needs_all_conditions() {
            self.options.all_needs_text
        } else {
            self.options.enable_implicit_string
        };
        let implicit_enabled = text_counts && category.enable_implicit_string;
        let implicit_match = implicit_enabled
            .then(|| {
                self.classifier.classify(
                    self.item_text,
                    &category.name,
                    category.match_category_name,
                    &category.also_match,
                )
            })
            .flatten();
        let text_match = |matched: ImplicitMatch| AssignmentExplanation::ImplicitMatch {
            matched_term: matched.matched_term,
            matched_source: matched.source,
            owner_category_name: category.name.clone(),
        };
        let holds = |condition: &Condition| self.condition_matches(condition);
        let render = |condition: &Condition| {
            condition.render(&|category_id| self.category_name(category_id))
        };

        // `condition_match_mode` governs how all of a category's matching signals
        // combine, the implicit text condition included: Any ORs the text match
        // with each explicit condition; All requires text (when enabled) AND every
        // explicit condition — Agenda's "combine text and assignment conditions"
        // setting.
        match category.condition_match_mode {
            ConditionMatchMode::Any => {
                if let Some(matched) = implicit_match {
                    return Some(text_match(matched));
                }
                let (condition_index, condition) = category
                    .conditions
                    .iter()
                    .enumerate()
                    .find(|(_, condition)| holds(condition))?;
                let owner_category_name = category.name.clone();
                let rendered_rule = render(condition);
                match condition {
                    Condition::Profile { .. } => Some(AssignmentExplanation::ProfileCondition {
                        owner_category_name,
                        condition_index,
                        rendered_rule,
                    }),
                    Condition::Date { .. } => Some(AssignmentExplanation::DateCondition {
                        owner_category_name,
                        condition_index,
                        rendered_rule,
                    }),
                    Condition::Numeric { .. } => Some(AssignmentExplanation::NumericCondition {
                        owner_category_name,
                        condition_index,
                        rendered_rule,
                    }),
                    // Never holds, so `find` above cannot return it.
                    Condition::ImplicitString => None,
                }
            }
            ConditionMatchMode::All => {
                let explicit_conditions: Vec<_> = category
                    .conditions
                    .iter()
                    .filter(|condition| !matches!(condition, Condition::ImplicitString))
                    .collect();
                let mut rendered_rules = Vec::new();
                if implicit_enabled {
                    // Text is a required conjunct in this run.
                    let matched = implicit_match?;
                    if explicit_conditions.is_empty() {
                        // Conjunction of one: a plain text match.
                        return Some(text_match(matched));
                    }
                    rendered_rules.push(format!("text ~ \"{}\"", matched.matched_term));
                }
                if explicit_conditions.is_empty()
                    || !explicit_conditions.iter().all(|condition| holds(condition))
                {
                    return None;
                }
                rendered_rules.extend(
                    explicit_conditions
                        .iter()
                        .map(|condition| render(condition)),
                );
                Some(AssignmentExplanation::ConditionGroup {
                    owner_category_name: category.name.clone(),
                    match_mode: ConditionMatchMode::All,
                    rendered_rules,
                })
            }
        }
    }

    fn condition_matches(&self, condition: &Condition) -> bool {
        match condition {
            Condition::Profile { criteria } => profile_matches(criteria, &self.assignments),
            Condition::Date { source, matcher } => item_matches_date_condition(
                self.item,
                &self.assignments,
                *source,
                matcher,
                &self.options.evaluation_context,
            ),
            Condition::Numeric {
                category_id,
                min,
                max,
                outside,
            } => numeric_condition_matches(*category_id, *min, *max, *outside, &self.assignments),
            Condition::ImplicitString => false,
        }
    }

    /// Drain the assignment-event queue, firing each queued category's actions.
    ///
    /// Assign actions that create new-to-store assignments enqueue their targets in
    /// turn, so chains (A's action assigns B, B's action assigns C) resolve here in
    /// one drain. The `fired` set guarantees each category's actions run at most
    /// once per processing run.
    fn fire_queued_actions(&mut self, pass: &mut PassResult) {
        while let Some(category_id) = self.firing.queue.pop() {
            if !self.firing.fired.insert(category_id) {
                continue;
            }
            let Some(category) = self.categories.by_id.get(&category_id).copied() else {
                continue;
            };

            for action in &category.actions {
                let mut assign_targets: Vec<(CategoryId, Option<Decimal>)> = Vec::new();
                let mut special = None;
                match action {
                    Action::Assign { targets } => {
                        assign_targets.extend(targets.iter().map(|target| (*target, None)));
                    }
                    Action::Remove { targets } => {
                        pass.deferred_removals.extend(targets.iter().map(|target| {
                            DeferredRemoval {
                                target: *target,
                                triggered_by: category.id,
                            }
                        }));
                    }
                    Action::AssignNumeric { target, value } => {
                        // Only meaningful for numeric targets; skip quietly if the
                        // target category changed kind after the action was authored.
                        if self
                            .categories
                            .by_id
                            .get(target)
                            .is_some_and(|target| target.value_kind == CategoryValueKind::Numeric)
                        {
                            assign_targets.push((*target, Some(*value)));
                        }
                    }
                    Action::SetWhen { value } => {
                        special = Some(SpecialActionKind::SetWhen(value.clone()));
                    }
                    Action::MarkDone => special = Some(SpecialActionKind::MarkDone),
                    // Guardrail: the flag is checked at fire time, so revoking
                    // it disarms existing Delete actions immediately.
                    Action::Delete => {
                        special = category
                            .allow_delete_action
                            .then_some(SpecialActionKind::Delete);
                    }
                }
                pass.deferred_specials
                    .extend(special.map(|kind| DeferredSpecial {
                        triggered_by: category.id,
                        kind,
                    }));

                for (target_id, numeric_value) in assign_targets {
                    let summary = match numeric_value {
                        Some(value) => {
                            format!("Assigned with value {value} by action on {}", category.name)
                        }
                        None => format!("Assigned by action on {}", category.name),
                    };
                    let derived = DerivedAssignment {
                        sticky: true,
                        explanation: AssignmentExplanation::Action {
                            trigger_category_name: category.name.clone(),
                            kind: AssignmentActionKind::Assign,
                        },
                        numeric_value,
                        summary,
                    };
                    self.assign_derived(target_id, derived, pass);
                }
            }
        }
    }

    /// Whether `category_id` is still open this run; an assigned category is
    /// marked as decided.
    fn can_assign(&mut self, category_id: CategoryId) -> bool {
        if self.assignments.contains_key(&category_id) {
            self.seen.insert(category_id);
            return false;
        }
        !self.seen.contains(&category_id)
    }

    /// The parent of `category_id`, when that parent is exclusive.
    fn exclusive_parent(&self, category_id: CategoryId) -> Option<&'a Category> {
        let categories_by_id = &self.categories.by_id;
        let parent_id = categories_by_id.get(&category_id)?.parent?;
        categories_by_id
            .get(&parent_id)
            .copied()
            .filter(|parent| parent.is_exclusive)
    }

    fn enforce_mutual_exclusion(&mut self, category_id: CategoryId) {
        let Some(parent) = self.exclusive_parent(category_id) else {
            return;
        };
        for sibling_id in parent.children.iter().filter(|id| **id != category_id) {
            self.assignments.remove(sibling_id);
        }
    }

    fn has_blocking_exclusive_sibling(&self, category_id: CategoryId) -> bool {
        let Some(parent) = self.exclusive_parent(category_id) else {
            return false;
        };
        let current_index = parent
            .children
            .iter()
            .position(|child_id| *child_id == category_id)
            .unwrap_or(parent.children.len());

        parent
            .children
            .iter()
            .enumerate()
            .any(|(sibling_index, sibling_id)| {
                *sibling_id != category_id
                    && self.assignments.get(sibling_id).is_some_and(|assignment| {
                        matches!(
                            assignment.source(),
                            AssignmentSource::Manual | AssignmentSource::SuggestionAccepted
                        ) || sibling_index < current_index
                    })
            })
    }

    fn assign_subsumption_ancestors(&mut self, category_id: CategoryId) {
        let Some(category) = self.categories.by_id.get(&category_id).copied() else {
            return;
        };

        let mut current_parent = category.parent;
        let mut visited = HashSet::new();

        while let Some(ancestor_id) = current_parent {
            if !visited.insert(ancestor_id) {
                break;
            }

            let newly_seen = self.seen.insert(ancestor_id);
            if newly_seen && !self.assignments.contains_key(&ancestor_id) {
                let assignment = self
                    .original_assignments
                    .get(&ancestor_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        let explanation = AssignmentExplanation::Subsumption {
                            parent_category_name: self.category_name(ancestor_id),
                            via_child_category_name: category.name.clone(),
                        };
                        Assignment {
                            assigned_at: Timestamp::now(),
                            sticky: false,
                            origin: explanation.origin(),
                            explanation,
                            numeric_value: None,
                            date_value: None,
                        }
                    });
                self.assignments.insert(ancestor_id, assignment);
            }

            current_parent = self
                .categories
                .by_id
                .get(&ancestor_id)
                .and_then(|ancestor| ancestor.parent);
        }
    }

    fn rebuild_live_subsumption_assignments(&mut self) {
        let direct_assignment_ids: Vec<CategoryId> = self
            .assignments
            .iter()
            .filter(|(_, assignment)| assignment.source() != AssignmentSource::Subsumption)
            .map(|(&category_id, _)| category_id)
            .collect();

        for category_id in direct_assignment_ids {
            self.assign_subsumption_ancestors(category_id);
        }
    }
}

/// Agenda's numeric condition. The item must be assigned to the numeric
/// category; with bounds, its value must fall inside [min, max] (or outside,
/// when `outside` is set). An assignment without a value only satisfies the
/// bare "assigned" form (no bounds, not `outside`).
fn numeric_condition_matches(
    category_id: CategoryId,
    min: Option<Decimal>,
    max: Option<Decimal>,
    outside: bool,
    assignments: &HashMap<CategoryId, Assignment>,
) -> bool {
    let Some(assignment) = assignments.get(&category_id) else {
        return false;
    };
    let Some(value) = assignment.numeric_value else {
        return min.is_none() && max.is_none() && !outside;
    };
    if min.is_none() && max.is_none() {
        // A plain assignment test; "outside" of an unbounded range is empty.
        return !outside;
    }
    let inside = min.is_none_or(|bound| value >= bound) && max.is_none_or(|bound| value <= bound);
    inside != outside
}

fn profile_matches(criteria: &Query, assignments: &HashMap<CategoryId, Assignment>) -> bool {
    let assigned = |category_id: CategoryId| assignments.contains_key(&category_id);
    criteria.and_category_ids().all(assigned)
        && !criteria.not_category_ids().any(assigned)
        && (criteria.or_category_ids().next().is_none() || criteria.or_category_ids().any(assigned))
}

fn sync_assignments(
    store: &Store,
    item_id: ItemId,
    original_assignments: &HashMap<CategoryId, Assignment>,
    desired_assignments: &HashMap<CategoryId, Assignment>,
    result: &mut ProcessItemResult,
) -> Result<()> {
    let original_ids: HashSet<CategoryId> = original_assignments.keys().copied().collect();
    let desired_ids: HashSet<CategoryId> = desired_assignments.keys().copied().collect();

    for category_id in original_ids.difference(&desired_ids) {
        let category_name = store
            .get_category(*category_id)
            .map(|category| category.name)
            .unwrap_or_else(|_| category_id.to_string());
        let summary = original_assignments
            .get(category_id)
            .and_then(Assignment::recorded_explanation)
            .map(AssignmentExplanation::removal_summary)
            .unwrap_or_else(|| "Assignment removed".to_string());
        store.unassign_item(item_id, *category_id)?;
        result.removed_assignments.insert(*category_id);
        result.assignment_events.push(AssignmentEvent {
            kind: AssignmentEventKind::Removed,
            category_id: *category_id,
            category_name,
            summary,
        });
    }

    for category_id in desired_ids.difference(&original_ids) {
        store.assign_item(item_id, *category_id, &desired_assignments[category_id])?;
    }

    Ok(())
}

/// Run `f` inside a savepoint: released on success, rolled back on error.
fn run_in_savepoint<T>(store: &Store, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let connection = store.conn();
    connection.execute_batch(&format!("SAVEPOINT {PROCESS_ITEM_SAVEPOINT}"))?;
    let result = f();
    if result.is_ok() {
        connection.execute_batch(&format!("RELEASE SAVEPOINT {PROCESS_ITEM_SAVEPOINT}"))?;
    } else {
        let _ = connection.execute_batch(&format!(
            "ROLLBACK TO SAVEPOINT {PROCESS_ITEM_SAVEPOINT}; RELEASE SAVEPOINT {PROCESS_ITEM_SAVEPOINT};"
        ));
    }
    result
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use jiff::{Timestamp, Zoned};

    use super::{
        evaluate_all_items, item_match_text, process_item, process_item_with_options,
        run_hierarchy_pass, Categories, ProcessOptions, Run,
    };
    use crate::date_rules::EvaluationContext;
    use crate::error::AgletError;
    use crate::matcher::SubstringClassifier;
    use crate::model::{
        Action, Assignment, AssignmentExplanation, AssignmentSource, Category, CategoryId,
        Condition, ConditionMatchMode, CriterionMode, DateCompareOp, DateMatcher, DateSource,
        DateValueExpr, Item, ItemId, Query,
    };
    use crate::store::Store;

    fn create_category(store: &Store, category: &Category) {
        store.create_category(category).unwrap();
    }

    fn create_item(store: &Store, text: &str) -> Item {
        let item = Item::new(text.to_string());
        store.create_item(&item).unwrap();
        item
    }

    fn create_item_with_created_at(store: &Store, text: &str, created_at: Timestamp) -> Item {
        let mut item = Item::new(text.to_string());
        item.created_at = created_at;
        item.modified_at = created_at;
        store.create_item(&item).unwrap();
        item
    }

    fn set_item_text(store: &Store, item_id: ItemId, text: &str) {
        let mut item = store.get_item(item_id).unwrap();
        item.text = text.to_string();
        item.modified_at = Timestamp::now();
        store.update_item(&item).unwrap();
    }

    fn set_item_note(store: &Store, item_id: ItemId, note: Option<&str>) {
        let mut item = store.get_item(item_id).unwrap();
        item.note = note.map(str::to_string);
        item.modified_at = Timestamp::now();
        store.update_item(&item).unwrap();
    }

    fn manual_assignment() -> Assignment {
        Assignment {
            assigned_at: Timestamp::now(),
            sticky: true,
            origin: Some("manual:test".to_string()),
            explanation: AssignmentExplanation::Manual { origin: None },
            numeric_value: None,
            date_value: None,
        }
    }

    fn category(name: &str, implicit: bool) -> Category {
        let mut category = Category::new(name.to_string());
        category.enable_implicit_string = implicit;
        category
    }

    fn category_with_profile(
        name: &str,
        include: &[CategoryId],
        exclude: &[CategoryId],
    ) -> Category {
        let mut category = category(name, false);
        let mut criteria = Query::default();
        for &id in include {
            criteria.set_criterion(CriterionMode::And, id);
        }
        for &id in exclude {
            criteria.set_criterion(CriterionMode::Not, id);
        }
        category.conditions.push(Condition::Profile {
            criteria: Box::new(criteria),
        });
        category
    }

    fn category_with_date(name: &str, source: DateSource, matcher: DateMatcher) -> Category {
        let mut category = category(name, false);
        category
            .conditions
            .push(Condition::Date { source, matcher });
        category
    }

    fn child_category(name: &str, parent: CategoryId, implicit: bool) -> Category {
        let mut category = category(name, implicit);
        category.parent = Some(parent);
        category
    }

    fn set_item_when(store: &Store, item_id: ItemId, when_date: Option<jiff::civil::DateTime>) {
        let mut item = store.get_item(item_id).unwrap();
        item.when_date = when_date;
        item.modified_at = Timestamp::now();
        store.update_item(&item).unwrap();
    }

    fn set_item_done(store: &Store, item_id: ItemId, done_date: Option<jiff::civil::DateTime>) {
        let mut item = store.get_item(item_id).unwrap();
        item.done_date = done_date;
        item.is_done = done_date.is_some();
        item.modified_at = Timestamp::now();
        store.update_item(&item).unwrap();
    }

    fn evaluation_context_at(zoned: &str) -> EvaluationContext {
        EvaluationContext::from_zoned(zoned.parse::<Zoned>().unwrap())
    }

    #[test]
    fn all_mode_requires_text_and_explicit_conditions() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let bug = category("Bug", true);
        create_category(&store, &bug);

        let mut escalated = category("Escalated", true);
        escalated.condition_match_mode = ConditionMatchMode::All;
        let mut criteria = Query::default();
        criteria.set_criterion(CriterionMode::And, bug.id);
        escalated.conditions.push(Condition::Profile {
            criteria: Box::new(criteria),
        });
        create_category(&store, &escalated);

        // Text matches "escalated" but the Bug condition does not hold.
        let text_only = create_item(&store, "escalated paperwork");
        process_item(&store, &classifier, text_only.id).unwrap();
        let assignments = store.get_assignments_for_item(text_only.id).unwrap();
        assert!(
            !assignments.contains_key(&escalated.id),
            "All mode: text match alone must not assign"
        );

        // Bug condition holds but the text does not match.
        let condition_only = create_item(&store, "bug in parser");
        process_item(&store, &classifier, condition_only.id).unwrap();
        let assignments = store.get_assignments_for_item(condition_only.id).unwrap();
        assert!(assignments.contains_key(&bug.id));
        assert!(
            !assignments.contains_key(&escalated.id),
            "All mode: conditions alone must not assign when text matching is enabled"
        );

        // Both hold.
        let both = create_item(&store, "escalated bug in parser");
        process_item(&store, &classifier, both.id).unwrap();
        let assignments = store.get_assignments_for_item(both.id).unwrap();
        assert!(
            assignments.contains_key(&escalated.id),
            "All mode: text AND conditions assign"
        );
    }

    #[test]
    fn all_mode_without_implicit_uses_explicit_conditions_only() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let bug = category("Bug", true);
        create_category(&store, &bug);

        let mut escalated = category("Escalated", false);
        escalated.condition_match_mode = ConditionMatchMode::All;
        let mut criteria = Query::default();
        criteria.set_criterion(CriterionMode::And, bug.id);
        escalated.conditions.push(Condition::Profile {
            criteria: Box::new(criteria),
        });
        create_category(&store, &escalated);

        let item = create_item(&store, "bug in parser");
        process_item(&store, &classifier, item.id).unwrap();
        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(
            assignments.contains_key(&escalated.id),
            "text matching disabled: All mode is the conjunction of explicit conditions"
        );
    }

    #[test]
    fn all_mode_with_no_explicit_conditions_is_plain_text_match() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut meetings = category("Meetings", true);
        meetings.condition_match_mode = ConditionMatchMode::All;
        create_category(&store, &meetings);

        let item = create_item(&store, "Team meetings tomorrow");
        process_item(&store, &classifier, item.id).unwrap();
        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(
            assignments.contains_key(&meetings.id),
            "All mode with no explicit conditions degenerates to the text condition"
        );
    }

    #[test]
    fn numeric_condition_matches_value_in_range() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut cost = category("Cost", false);
        cost.value_kind = crate::model::CategoryValueKind::Numeric;
        create_category(&store, &cost);

        let mut big_ticket = category("Big ticket", false);
        big_ticket.conditions.push(Condition::Numeric {
            category_id: cost.id,
            min: Some(rust_decimal::Decimal::new(100, 0)),
            max: None,
            outside: false,
        });
        create_category(&store, &big_ticket);

        let expensive = create_item(&store, "buy a boat");
        store
            .assign_item(
                expensive.id,
                cost.id,
                &Assignment {
                    assigned_at: Timestamp::now(),
                    sticky: true,
                    origin: None,
                    explanation: AssignmentExplanation::Manual { origin: None },
                    numeric_value: Some(rust_decimal::Decimal::new(500, 0)),
                    date_value: None,
                },
            )
            .unwrap();
        process_item(&store, &classifier, expensive.id).unwrap();
        let assignments = store.get_assignments_for_item(expensive.id).unwrap();
        assert!(
            assignments.contains_key(&big_ticket.id),
            "value 500 >= 100 should assign Big ticket"
        );
        let explanation = assignments
            .get(&big_ticket.id)
            .unwrap()
            .explanation
            .summary();
        assert!(
            explanation.contains("Cost >= 100"),
            "explanation should render the rule: {explanation}"
        );

        let cheap = create_item(&store, "buy a coffee");
        store
            .assign_item(
                cheap.id,
                cost.id,
                &Assignment {
                    assigned_at: Timestamp::now(),
                    sticky: true,
                    origin: None,
                    explanation: AssignmentExplanation::Manual { origin: None },
                    numeric_value: Some(rust_decimal::Decimal::new(5, 0)),
                    date_value: None,
                },
            )
            .unwrap();
        process_item(&store, &classifier, cheap.id).unwrap();
        let assignments = store.get_assignments_for_item(cheap.id).unwrap();
        assert!(
            !assignments.contains_key(&big_ticket.id),
            "value 5 must not match Cost >= 100"
        );
    }

    #[test]
    fn numeric_condition_outside_range_and_auto_break() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut qty = category("Qty", false);
        qty.value_kind = crate::model::CategoryValueKind::Numeric;
        create_category(&store, &qty);

        let mut unusual = category("Unusual", false);
        unusual.conditions.push(Condition::Numeric {
            category_id: qty.id,
            min: Some(rust_decimal::Decimal::new(1, 0)),
            max: Some(rust_decimal::Decimal::new(10, 0)),
            outside: true,
        });
        create_category(&store, &unusual);

        let item = create_item(&store, "order widgets");
        store
            .assign_item(
                item.id,
                qty.id,
                &Assignment {
                    assigned_at: Timestamp::now(),
                    sticky: true,
                    origin: None,
                    explanation: AssignmentExplanation::Manual { origin: None },
                    numeric_value: Some(rust_decimal::Decimal::new(50, 0)),
                    date_value: None,
                },
            )
            .unwrap();
        process_item(&store, &classifier, item.id).unwrap();
        assert!(store
            .get_assignments_for_item(item.id)
            .unwrap()
            .contains_key(&unusual.id));

        // Bring the value into range; the derived assignment auto-breaks.
        store
            .assign_item(
                item.id,
                qty.id,
                &Assignment {
                    assigned_at: Timestamp::now(),
                    sticky: true,
                    origin: None,
                    explanation: AssignmentExplanation::Manual { origin: None },
                    numeric_value: Some(rust_decimal::Decimal::new(5, 0)),
                    date_value: None,
                },
            )
            .unwrap();
        process_item(&store, &classifier, item.id).unwrap();
        assert!(
            !store
                .get_assignments_for_item(item.id)
                .unwrap()
                .contains_key(&unusual.id),
            "numeric-condition assignments are live: they break when the value moves in range"
        );
    }

    #[test]
    fn numeric_condition_bare_assignment_test() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut cost = category("Cost", false);
        cost.value_kind = crate::model::CategoryValueKind::Numeric;
        create_category(&store, &cost);

        let mut priced = category("Priced", false);
        priced.conditions.push(Condition::Numeric {
            category_id: cost.id,
            min: None,
            max: None,
            outside: false,
        });
        create_category(&store, &priced);

        let no_value = create_item(&store, "no cost here");
        process_item(&store, &classifier, no_value.id).unwrap();
        assert!(!store
            .get_assignments_for_item(no_value.id)
            .unwrap()
            .contains_key(&priced.id));

        let valued = create_item(&store, "priced thing");
        store
            .assign_item(
                valued.id,
                cost.id,
                &Assignment {
                    assigned_at: Timestamp::now(),
                    sticky: true,
                    origin: None,
                    explanation: AssignmentExplanation::Manual { origin: None },
                    numeric_value: Some(rust_decimal::Decimal::new(1, 0)),
                    date_value: None,
                },
            )
            .unwrap();
        process_item(&store, &classifier, valued.id).unwrap();
        assert!(store
            .get_assignments_for_item(valued.id)
            .unwrap()
            .contains_key(&priced.id));
    }

    #[test]
    fn process_item_single_pass_convergence() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let sarah = Category::new("Sarah".to_string());
        create_category(&store, &sarah);

        let item = create_item(&store, "Call Sarah tomorrow");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&sarah.id));
        assert!(result.deferred_removals.is_empty());
    }

    #[test]
    fn process_item_implicit_match_uses_note_text() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let sarah = Category::new("Sarah".to_string());
        create_category(&store, &sarah);

        let item = create_item(&store, "Call someone tomorrow");
        set_item_note(&store, item.id, Some("Follow up with Sarah after lunch"));

        let result = process_item(&store, &classifier, item.id).unwrap();
        assert!(result.new_assignments.contains(&sarah.id));

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert_eq!(
            assignments.get(&sarah.id).unwrap().source(),
            AssignmentSource::AutoMatch
        );
    }

    #[test]
    fn process_item_two_pass_cascade_assign_action() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let calendar = category("Calendar", false);
        create_category(&store, &calendar);

        let mut meetings = Category::new("Meetings".to_string());
        meetings.actions.push(Action::Assign {
            targets: HashSet::from([calendar.id]),
        });
        create_category(&store, &meetings);

        let item = create_item(&store, "Meetings with design");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&meetings.id));
        assert!(result.new_assignments.contains(&calendar.id));

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert_eq!(
            assignments.get(&meetings.id).unwrap().source(),
            AssignmentSource::AutoMatch
        );
        assert_eq!(
            assignments.get(&calendar.id).unwrap().source(),
            AssignmentSource::Action
        );
    }

    #[test]
    fn process_item_profile_cascade_across_passes() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let calendar = category("Calendar", false);
        let reminders = category_with_profile("Reminders", &[calendar.id], &[]);

        create_category(&store, &reminders);
        create_category(&store, &calendar);

        let mut meetings = Category::new("Meetings".to_string());
        meetings.actions.push(Action::Assign {
            targets: HashSet::from([calendar.id]),
        });
        create_category(&store, &meetings);

        let item = create_item(&store, "Meetings tomorrow");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&meetings.id));
        assert!(result.new_assignments.contains(&calendar.id));
        assert!(result.new_assignments.contains(&reminders.id));

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(assignments.contains_key(&meetings.id));
        assert!(assignments.contains_key(&calendar.id));
        assert!(assignments.contains_key(&reminders.id));
    }

    #[test]
    fn process_item_with_options_can_disable_implicit_matching_but_keep_profile_cascades() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let calendar = category("Calendar", false);
        create_category(&store, &calendar);
        let reminders = category_with_profile("Reminders", &[calendar.id], &[]);
        create_category(&store, &reminders);

        let item = create_item(&store, "Calendar");
        store
            .assign_item(item.id, calendar.id, &manual_assignment())
            .unwrap();

        let result = process_item_with_options(
            &store,
            &classifier,
            item.id,
            ProcessOptions {
                enable_implicit_string: false,
                evaluation_context: EvaluationContext::now(),
                ..ProcessOptions::default()
            },
        )
        .unwrap();

        assert!(result.new_assignments.contains(&reminders.id));
        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(assignments.contains_key(&calendar.id));
        assert!(assignments.contains_key(&reminders.id));
    }

    #[test]
    fn process_item_date_condition_when_before_today_matches() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let overdue = category_with_date(
            "Overdue",
            DateSource::When,
            DateMatcher::Compare {
                op: DateCompareOp::Before,
                value: DateValueExpr::Today,
            },
        );
        create_category(&store, &overdue);

        let item = create_item(&store, "Finish report");
        set_item_when(
            &store,
            item.id,
            Some(jiff::civil::DateTime::new(2026, 2, 15, 9, 0, 0, 0).unwrap()),
        );

        let result = process_item_with_options(
            &store,
            &classifier,
            item.id,
            ProcessOptions {
                enable_implicit_string: true,
                evaluation_context: EvaluationContext::for_date(
                    jiff::civil::Date::new(2026, 2, 16).unwrap(),
                ),
                ..ProcessOptions::default()
            },
        )
        .unwrap();

        assert!(result.new_assignments.contains(&overdue.id));
        let assignments = store.get_assignments_for_item(item.id).unwrap();
        let assignment = assignments.get(&overdue.id).unwrap();
        assert_eq!(assignment.source(), AssignmentSource::AutoMatch);
        assert!(matches!(
            assignment.explanation,
            AssignmentExplanation::DateCondition { .. }
        ));
    }

    #[test]
    fn process_item_date_condition_entry_uses_evaluation_timezone() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let inbox = category_with_date(
            "Inbox",
            DateSource::Entry,
            DateMatcher::Compare {
                op: DateCompareOp::On,
                value: DateValueExpr::DaysAgo(1),
            },
        );
        create_category(&store, &inbox);

        let item = create_item_with_created_at(
            &store,
            "Capture idea",
            "2026-02-16T07:30:00Z".parse::<Timestamp>().unwrap(),
        );

        let result = process_item_with_options(
            &store,
            &classifier,
            item.id,
            ProcessOptions {
                enable_implicit_string: true,
                evaluation_context: evaluation_context_at(
                    "2026-02-16T12:00:00-08:00[America/Los_Angeles]",
                ),
                ..ProcessOptions::default()
            },
        )
        .unwrap();

        assert!(result.new_assignments.contains(&inbox.id));
    }

    #[test]
    fn process_item_date_condition_done_recent_window_matches() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let wins = category_with_date(
            "Wins",
            DateSource::Done,
            DateMatcher::Compare {
                op: DateCompareOp::AtOrAfter,
                value: DateValueExpr::DaysAgo(2),
            },
        );
        create_category(&store, &wins);

        let item = create_item(&store, "Ship feature");
        set_item_done(
            &store,
            item.id,
            Some(jiff::civil::DateTime::new(2026, 2, 15, 14, 0, 0, 0).unwrap()),
        );

        let result = process_item_with_options(
            &store,
            &classifier,
            item.id,
            ProcessOptions {
                enable_implicit_string: true,
                evaluation_context: EvaluationContext::for_date(
                    jiff::civil::Date::new(2026, 2, 16).unwrap(),
                ),
                ..ProcessOptions::default()
            },
        )
        .unwrap();

        assert!(result.new_assignments.contains(&wins.id));
    }

    #[test]
    fn process_item_subsumption_assigns_ancestors() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let projects = category("Projects", false);
        create_category(&store, &projects);

        let alpha = child_category("Project Alpha", projects.id, true);
        create_category(&store, &alpha);

        let item = create_item(&store, "Project Alpha kickoff");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&alpha.id));
        assert!(!result.new_assignments.contains(&projects.id));

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert_eq!(
            assignments.get(&alpha.id).unwrap().source(),
            AssignmentSource::AutoMatch
        );
        assert_eq!(
            assignments.get(&projects.id).unwrap().source(),
            AssignmentSource::Subsumption
        );
        assert_eq!(
            assignments.get(&projects.id).unwrap().origin.as_deref(),
            Some("subsumption:Project Alpha")
        );
    }

    #[test]
    fn process_item_subsumption_walks_multi_level_parent_chain() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let work = category("Work", false);
        create_category(&store, &work);

        let projects = child_category("Projects", work.id, false);
        create_category(&store, &projects);

        let alpha = child_category("Project Alpha", projects.id, true);
        create_category(&store, &alpha);

        let item = create_item(&store, "Project Alpha sync");
        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert_eq!(
            assignments.get(&projects.id).unwrap().source(),
            AssignmentSource::Subsumption
        );
        assert_eq!(
            assignments.get(&work.id).unwrap().source(),
            AssignmentSource::Subsumption
        );
    }

    #[test]
    fn process_item_subsumption_does_not_overwrite_existing_assignment() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let projects = category("Projects", false);
        create_category(&store, &projects);

        let alpha = child_category("Project Alpha", projects.id, true);
        create_category(&store, &alpha);

        let item = create_item(&store, "Project Alpha backlog");
        store
            .assign_item(item.id, projects.id, &manual_assignment())
            .unwrap();

        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert_eq!(
            assignments.get(&projects.id).unwrap().source(),
            AssignmentSource::Manual
        );
        assert_eq!(
            assignments.get(&projects.id).unwrap().origin.as_deref(),
            Some("manual:test")
        );
        assert_eq!(
            assignments.get(&alpha.id).unwrap().source(),
            AssignmentSource::AutoMatch
        );
    }

    #[test]
    fn process_item_subsumption_does_not_fire_ancestor_actions() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let dashboard = category("Dashboard", false);
        create_category(&store, &dashboard);

        let mut projects = category("Projects", false);
        projects.actions.push(Action::Assign {
            targets: HashSet::from([dashboard.id]),
        });
        create_category(&store, &projects);

        let alpha = child_category("Project Alpha", projects.id, true);
        create_category(&store, &alpha);

        let item = create_item(&store, "Project Alpha review");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(!result.new_assignments.contains(&dashboard.id));

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(assignments.contains_key(&alpha.id));
        assert!(assignments.contains_key(&projects.id));
        assert!(!assignments.contains_key(&dashboard.id));
    }

    #[test]
    fn hierarchy_pass_subsumption_not_counted_as_new_assignment() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let projects = category("Projects", false);
        create_category(&store, &projects);

        let alpha = child_category("Project Alpha", projects.id, true);
        create_category(&store, &alpha);

        let item = create_item(&store, "Project Alpha planning");
        let categories = store.get_hierarchy().unwrap();
        let mut run = Run {
            classifier: &classifier,
            item: &item,
            item_text: &item_match_text(&item),
            categories: &Categories::new(&categories),
            original_assignments: &HashMap::new(),
            options: ProcessOptions::default(),
            vetoes: HashSet::new(),
            assignments: HashMap::new(),
            seen: HashSet::new(),
            firing: super::ActionFiring::default(),
        };

        let pass_result = run_hierarchy_pass(&mut run).unwrap();

        assert!(pass_result.new_assignments.contains(&alpha.id));
        assert!(!pass_result.new_assignments.contains(&projects.id));
        assert_eq!(
            run.assignments.get(&projects.id).unwrap().source(),
            AssignmentSource::Subsumption
        );
    }

    #[test]
    fn process_item_action_assignment_triggers_subsumption() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let events = category("Events", false);
        create_category(&store, &events);

        let calendar = child_category("Calendar", events.id, false);
        create_category(&store, &calendar);

        let mut meetings = category("Meetings", true);
        meetings.actions.push(Action::Assign {
            targets: HashSet::from([calendar.id]),
        });
        create_category(&store, &meetings);

        let item = create_item(&store, "Meetings tomorrow");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&meetings.id));
        assert!(result.new_assignments.contains(&calendar.id));
        assert!(!result.new_assignments.contains(&events.id));

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert_eq!(
            assignments.get(&meetings.id).unwrap().source(),
            AssignmentSource::AutoMatch
        );
        assert_eq!(
            assignments.get(&calendar.id).unwrap().source(),
            AssignmentSource::Action
        );
        assert_eq!(
            assignments.get(&events.id).unwrap().source(),
            AssignmentSource::Subsumption
        );
    }

    #[test]
    fn process_item_mutual_exclusion_basic_switch_between_siblings() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut status = category("Status", false);
        status.is_exclusive = true;
        create_category(&store, &status);

        let todo = child_category("Todo", status.id, true);
        create_category(&store, &todo);

        let in_progress = child_category("InProgress", status.id, true);
        create_category(&store, &in_progress);

        let item = create_item(&store, "Todo");
        process_item(&store, &classifier, item.id).unwrap();

        set_item_text(&store, item.id, "InProgress");
        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(assignments.contains_key(&in_progress.id));
        assert!(!assignments.contains_key(&todo.id));
    }

    #[test]
    fn process_item_mutual_exclusion_non_exclusive_parent_keeps_siblings() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let tags = category("Tags", false);
        create_category(&store, &tags);

        let urgent = child_category("Urgent", tags.id, true);
        create_category(&store, &urgent);

        let important = child_category("Important", tags.id, true);
        create_category(&store, &important);

        let item = create_item(&store, "Urgent and Important");
        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(assignments.contains_key(&urgent.id));
        assert!(assignments.contains_key(&important.id));
    }

    #[test]
    fn process_item_mutual_exclusion_engine_match_leaves_one_child() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut priority = category("Priority", false);
        priority.is_exclusive = true;
        create_category(&store, &priority);

        let high = child_category("High", priority.id, true);
        create_category(&store, &high);

        let low = child_category("Low", priority.id, true);
        create_category(&store, &low);

        let item = create_item(&store, "High priority and Low cost");
        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        let high_assigned = assignments.contains_key(&high.id);
        let low_assigned = assignments.contains_key(&low.id);
        assert_ne!(high_assigned, low_assigned);
    }

    #[test]
    fn process_item_mutual_exclusion_applies_to_action_assignments() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut status = category("Status", false);
        status.is_exclusive = true;
        create_category(&store, &status);

        let todo = child_category("Todo", status.id, true);
        create_category(&store, &todo);

        let in_progress = child_category("InProgress", status.id, false);
        create_category(&store, &in_progress);

        let mut workflow = category("Workflow", true);
        workflow.actions.push(Action::Assign {
            targets: HashSet::from([in_progress.id]),
        });
        create_category(&store, &workflow);

        let item = create_item(&store, "Todo Workflow");
        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(
            assignments.contains_key(&todo.id),
            "earlier child should keep precedence over later action-derived sibling"
        );
        assert!(
            !assignments.contains_key(&in_progress.id),
            "later action-derived sibling should be suppressed inside the exclusive family"
        );
    }

    #[test]
    fn process_item_mutual_exclusion_keeps_manual_source_over_action_assignment() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut status = category("Status", false);
        status.is_exclusive = true;
        create_category(&store, &status);

        let todo = child_category("Todo", status.id, false);
        create_category(&store, &todo);

        let in_progress = child_category("InProgress", status.id, false);
        create_category(&store, &in_progress);

        let mut workflow = category("Workflow", true);
        workflow.actions.push(Action::Assign {
            targets: HashSet::from([in_progress.id]),
        });
        create_category(&store, &workflow);

        let item = create_item(&store, "Workflow item");
        store
            .assign_item(item.id, todo.id, &manual_assignment())
            .unwrap();

        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(
            assignments.contains_key(&todo.id),
            "manual exclusive choice should survive later derived action assignments"
        );
        assert!(
            !assignments.contains_key(&in_progress.id),
            "derived action should not replace an existing manual exclusive choice"
        );
    }

    #[test]
    fn process_item_implicit_match_does_not_override_manual_exclusive_sibling() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut status = category("Status", false);
        status.is_exclusive = true;
        create_category(&store, &status);

        let ready = child_category("Ready", status.id, true);
        create_category(&store, &ready);

        let complete = child_category("Complete", status.id, false);
        create_category(&store, &complete);

        let item = create_item(&store, "Close docs example");
        set_item_note(
            &store,
            item.id,
            Some("The note includes aglet list --category Ready."),
        );
        store
            .assign_item(item.id, complete.id, &manual_assignment())
            .unwrap();

        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert_eq!(
            assignments
                .get(&complete.id)
                .map(|assignment| assignment.source()),
            Some(AssignmentSource::Manual),
            "manual exclusive choice should survive implicit-string matches"
        );
        assert!(
            !assignments.contains_key(&ready.id),
            "implicit-string sibling should not be re-added over manual status"
        );
    }

    #[test]
    fn process_item_mutual_exclusion_keeps_manual_choice_over_implicit_sibling() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut priority = category("Priority", false);
        priority.is_exclusive = true;
        create_category(&store, &priority);

        let low = child_category("Low", priority.id, false);
        create_category(&store, &low);

        let medium = child_category("Medium", priority.id, false);
        create_category(&store, &medium);

        let high = child_category("High", priority.id, true);
        create_category(&store, &high);

        let item = create_item(&store, "High impact");
        store
            .assign_item(item.id, low.id, &manual_assignment())
            .unwrap();

        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert_eq!(
            assignments
                .get(&low.id)
                .map(|assignment| assignment.source()),
            Some(AssignmentSource::Manual)
        );
        assert!(!assignments.contains_key(&medium.id));
        assert!(
            !assignments.contains_key(&high.id),
            "implicit-string sibling should not override the manual choice"
        );
    }

    #[test]
    fn process_item_exclusive_family_prefers_earlier_profile_match() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let tui = category("TUI", true);
        create_category(&store, &tui);

        let mut priority = category("Priority", false);
        priority.is_exclusive = true;
        create_category(&store, &priority);

        let mut high = child_category("High", priority.id, false);
        let mut high_criteria = Query::default();
        high_criteria.set_criterion(CriterionMode::And, tui.id);
        high.conditions.push(Condition::Profile {
            criteria: Box::new(high_criteria),
        });
        create_category(&store, &high);

        let mut low = child_category("Low", priority.id, false);
        let mut low_criteria = Query::default();
        low_criteria.set_criterion(CriterionMode::And, tui.id);
        low.conditions.push(Condition::Profile {
            criteria: Box::new(low_criteria),
        });
        create_category(&store, &low);

        let item = create_item(&store, "TUI task");
        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(assignments.contains_key(&tui.id));
        assert!(
            assignments.contains_key(&high.id),
            "earlier matching child should win inside the exclusive family"
        );
        assert!(
            !assignments.contains_key(&low.id),
            "later matching child should be suppressed"
        );
    }

    #[test]
    fn process_item_exclusive_family_prefers_earlier_action_target_over_later_condition() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut tui = category("TUI", true);
        create_category(&store, &tui);

        let mut priority = category("Priority", false);
        priority.is_exclusive = true;
        create_category(&store, &priority);

        let high = child_category("High", priority.id, false);
        create_category(&store, &high);

        let mut low = child_category("Low", priority.id, false);
        let mut low_criteria = Query::default();
        low_criteria.set_criterion(CriterionMode::And, tui.id);
        low.conditions.push(Condition::Profile {
            criteria: Box::new(low_criteria),
        });
        create_category(&store, &low);

        tui.actions.push(Action::Assign {
            targets: HashSet::from([high.id]),
        });
        store.update_category(&tui).unwrap();

        let item = create_item(&store, "TUI task");
        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(assignments.contains_key(&tui.id));
        assert!(
            assignments.contains_key(&high.id),
            "earlier action-derived child should keep precedence"
        );
        assert!(
            !assignments.contains_key(&low.id),
            "later condition-derived sibling should be suppressed"
        );
    }

    #[test]
    fn evaluate_all_items_basic_retroactive_match() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let sarah = category("Sarah", true);
        create_category(&store, &sarah);

        let contains = create_item(&store, "Lunch with Sarah");
        let not_contains = create_item(&store, "Lunch with Alex");

        let result = evaluate_all_items(&store, &classifier, sarah.id).unwrap();
        assert_eq!(result.processed_items, 2);
        assert_eq!(result.affected_items, 1);

        let contains_assignments = store.get_assignments_for_item(contains.id).unwrap();
        let not_contains_assignments = store.get_assignments_for_item(not_contains.id).unwrap();

        assert!(contains_assignments.contains_key(&sarah.id));
        assert!(!not_contains_assignments.contains_key(&sarah.id));
    }

    #[test]
    fn evaluate_all_items_keeps_each_items_vetoes() {
        let store = Store::open_memory().unwrap();
        let sarah = category("Sarah", true);
        create_category(&store, &sarah);
        let vetoed = create_item(&store, "Lunch with Sarah");
        let allowed = create_item(&store, "Call Sarah");
        store
            .add_assignment_veto(vetoed.id, sarah.id, None)
            .unwrap();

        evaluate_all_items(&store, &SubstringClassifier, sarah.id).unwrap();

        let has_sarah = |item_id| {
            let assignments = store.get_assignments_for_item(item_id).unwrap();
            assignments.contains_key(&sarah.id)
        };
        assert!(!has_sarah(vetoed.id));
        assert!(has_sarah(allowed.id));
    }

    #[test]
    fn evaluate_all_items_no_double_assignment() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let sarah = category("Sarah", true);
        create_category(&store, &sarah);

        let item = create_item(&store, "Sarah meeting");
        process_item(&store, &classifier, item.id).unwrap();

        let result = evaluate_all_items(&store, &classifier, sarah.id).unwrap();
        assert_eq!(result.processed_items, 1);
        assert_eq!(result.total_new_assignments, 0);

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert_eq!(assignments.len(), 1);
        assert!(assignments.contains_key(&sarah.id));
    }

    #[test]
    fn evaluate_all_items_with_actions() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let calendar = category("Calendar", false);
        create_category(&store, &calendar);

        let mut meetings = category("Meetings", true);
        meetings.actions.push(Action::Assign {
            targets: HashSet::from([calendar.id]),
        });
        create_category(&store, &meetings);

        let first = create_item(&store, "Meetings with team");
        let second = create_item(&store, "Plan meetings agenda");
        let third = create_item(&store, "Buy groceries");

        let result = evaluate_all_items(&store, &classifier, meetings.id).unwrap();
        assert_eq!(result.processed_items, 3);
        assert_eq!(result.affected_items, 2);

        let first_assignments = store.get_assignments_for_item(first.id).unwrap();
        let second_assignments = store.get_assignments_for_item(second.id).unwrap();
        let third_assignments = store.get_assignments_for_item(third.id).unwrap();

        assert!(first_assignments.contains_key(&meetings.id));
        assert!(first_assignments.contains_key(&calendar.id));
        assert!(second_assignments.contains_key(&meetings.id));
        assert!(second_assignments.contains_key(&calendar.id));
        assert!(!third_assignments.contains_key(&meetings.id));
        assert!(!third_assignments.contains_key(&calendar.id));
    }

    #[test]
    fn evaluate_all_items_with_subsumption() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let projects = category("Projects", false);
        create_category(&store, &projects);

        let alpha = child_category("Project Alpha", projects.id, true);
        create_category(&store, &alpha);

        let first = create_item(&store, "Project Alpha kickoff");
        let second = create_item(&store, "General note");

        let result = evaluate_all_items(&store, &classifier, alpha.id).unwrap();
        assert_eq!(result.processed_items, 2);
        assert_eq!(result.affected_items, 1);

        let first_assignments = store.get_assignments_for_item(first.id).unwrap();
        let second_assignments = store.get_assignments_for_item(second.id).unwrap();

        assert!(first_assignments.contains_key(&alpha.id));
        assert!(first_assignments.contains_key(&projects.id));
        assert!(!second_assignments.contains_key(&alpha.id));
        assert!(!second_assignments.contains_key(&projects.id));
    }

    #[test]
    fn evaluate_all_items_with_mutual_exclusion() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut status = category("Status", false);
        status.is_exclusive = true;
        create_category(&store, &status);

        let todo = child_category("Todo", status.id, false);
        create_category(&store, &todo);

        let in_progress = child_category("InProgress", status.id, false);
        create_category(&store, &in_progress);

        let mut workflow = category("Workflow", true);
        workflow.actions.push(Action::Assign {
            targets: HashSet::from([in_progress.id]),
        });
        create_category(&store, &workflow);

        let item = create_item(&store, "Workflow item");
        store
            .assign_item(item.id, todo.id, &manual_assignment())
            .unwrap();

        let result = evaluate_all_items(&store, &classifier, workflow.id).unwrap();
        assert_eq!(result.processed_items, 1);
        assert_eq!(result.affected_items, 1);

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(
            assignments.contains_key(&todo.id),
            "manual exclusive choice should survive during bulk evaluation too"
        );
        assert!(
            !assignments.contains_key(&in_progress.id),
            "bulk evaluation should suppress later action-derived siblings in an exclusive family"
        );
    }

    #[test]
    fn evaluate_all_items_empty_store() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let category = category("Anything", true);
        create_category(&store, &category);

        let result = evaluate_all_items(&store, &classifier, category.id).unwrap();
        assert_eq!(result.processed_items, 0);
        assert_eq!(result.affected_items, 0);
        assert_eq!(result.total_new_assignments, 0);
        assert_eq!(result.total_deferred_removals, 0);
    }

    #[test]
    fn evaluate_all_items_idempotent_re_run() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let sarah = category("Sarah", true);
        create_category(&store, &sarah);

        create_item(&store, "Sarah ping");
        create_item(&store, "No match here");

        let first = evaluate_all_items(&store, &classifier, sarah.id).unwrap();
        assert_eq!(first.processed_items, 2);
        assert_eq!(first.affected_items, 1);
        assert!(first.total_new_assignments > 0);

        let second = evaluate_all_items(&store, &classifier, sarah.id).unwrap();
        assert_eq!(second.processed_items, 2);
        assert_eq!(second.affected_items, 0);
        assert_eq!(second.total_new_assignments, 0);
        assert_eq!(second.total_deferred_removals, 0);
    }

    #[test]
    fn process_item_max_passes_cap_returns_error() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mut stages = Vec::new();
        for index in 1..=11 {
            let stage = category(&format!("Stage{index}"), false);
            create_category(&store, &stage);
            stages.push(stage);
        }

        for index in 0..10 {
            let mut stage = store.get_category(stages[index].id).unwrap();
            let mut criteria = Query::default();
            criteria.set_criterion(CriterionMode::And, stages[index + 1].id);
            stage.conditions = vec![Condition::Profile {
                criteria: Box::new(criteria),
            }];
            store.update_category(&stage).unwrap();
        }

        let mut trigger = Category::new("Trigger".to_string());
        trigger.actions.push(Action::Assign {
            targets: HashSet::from([stages[10].id]),
        });
        create_category(&store, &trigger);

        let item = create_item(&store, "Trigger this chain");

        let err = process_item(&store, &classifier, item.id).unwrap_err();
        match err {
            AgletError::InvalidOperation { message } => {
                assert!(message.contains("exceeded 10 passes"));
            }
            other => panic!("unexpected error: {other:?}"),
        }

        // With savepoint rollback, cap-exceeded errors should not leave writes behind.
        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(assignments.is_empty());
    }

    #[test]
    fn process_item_cycle_detection_converges() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let b = category("B", false);
        create_category(&store, &b);

        let mut a = Category::new("A".to_string());
        a.actions.push(Action::Assign {
            targets: HashSet::from([b.id]),
        });
        create_category(&store, &a);

        let mut b_updated = store.get_category(b.id).unwrap();
        b_updated.actions.push(Action::Assign {
            targets: HashSet::from([a.id]),
        });
        store.update_category(&b_updated).unwrap();

        let item = create_item(&store, "A");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&a.id));
        assert!(result.new_assignments.contains(&b.id));

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(assignments.contains_key(&a.id));
        assert!(assignments.contains_key(&b.id));
    }

    #[test]
    fn process_item_deferred_removes_applied_after_loop() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let backlog = category("Backlog", false);
        create_category(&store, &backlog);

        let mut active = Category::new("Active".to_string());
        active.actions.push(Action::Remove {
            targets: HashSet::from([backlog.id]),
        });
        create_category(&store, &active);

        let item = create_item(&store, "Active work");
        store
            .assign_item(item.id, backlog.id, &manual_assignment())
            .unwrap();

        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&active.id));
        assert!(result
            .deferred_removals
            .iter()
            .any(|removal| removal.target == backlog.id));

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(assignments.contains_key(&active.id));
        assert!(!assignments.contains_key(&backlog.id));
    }

    #[test]
    fn process_item_remove_applies_regardless_of_source() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let projects = category("Projects", false);
        create_category(&store, &projects);

        let mut cleanup = Category::new("Cleanup".to_string());
        cleanup.actions.push(Action::Remove {
            targets: HashSet::from([projects.id]),
        });
        create_category(&store, &cleanup);

        let item = create_item(&store, "Cleanup this");
        store
            .assign_item(item.id, projects.id, &manual_assignment())
            .unwrap();

        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(!assignments.contains_key(&projects.id));
    }

    #[test]
    fn process_item_deferred_removes_do_not_trigger_re_evaluation() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let backlog = category("Backlog", false);
        create_category(&store, &backlog);

        let cleared = category_with_profile("Cleared", &[], &[backlog.id]);
        create_category(&store, &cleared);

        let mut active = Category::new("Active".to_string());
        active.actions.push(Action::Remove {
            targets: HashSet::from([backlog.id]),
        });
        create_category(&store, &active);

        let item = create_item(&store, "Active item");
        store
            .assign_item(item.id, backlog.id, &manual_assignment())
            .unwrap();

        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(!assignments.contains_key(&backlog.id));
        assert!(!assignments.contains_key(&cleared.id));
    }

    #[test]
    fn process_item_idempotent_re_run() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let calendar = category("Calendar", false);
        create_category(&store, &calendar);

        let mut meetings = Category::new("Meetings".to_string());
        meetings.actions.push(Action::Assign {
            targets: HashSet::from([calendar.id]),
        });
        create_category(&store, &meetings);

        let item = create_item(&store, "Meetings later today");

        let first = process_item(&store, &classifier, item.id).unwrap();
        assert!(!first.new_assignments.is_empty());

        let second = process_item(&store, &classifier, item.id).unwrap();
        assert!(second.new_assignments.is_empty());
        assert!(second.deferred_removals.is_empty());
    }

    // ── run_in_savepoint ───────────────────────────────────────────────────────

    #[test]
    fn run_in_savepoint_rolls_back_db_mutations_on_error() {
        use super::run_in_savepoint;

        let store = Store::open_memory().unwrap();
        let tag = category("Tag", false);
        create_category(&store, &tag);
        let item = create_item(&store, "some task");

        // Run a closure that assigns the item to `tag` and then returns an
        // error.  The savepoint must roll back so the assignment is NOT
        // persisted.
        let result: Result<(), AgletError> = run_in_savepoint(&store, || {
            store
                .assign_item(item.id, tag.id, &manual_assignment())
                .unwrap();
            Err(AgletError::InvalidOperation {
                message: "deliberate test error".to_string(),
            })
        });

        assert!(result.is_err(), "closure error should propagate");

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(
            !assignments.contains_key(&tag.id),
            "assignment made inside the failing closure must be rolled back"
        );
    }

    #[test]
    fn run_in_savepoint_commits_db_mutations_on_success() {
        use super::run_in_savepoint;

        let store = Store::open_memory().unwrap();
        let tag = category("Tag", false);
        create_category(&store, &tag);
        let item = create_item(&store, "some task");

        let result: Result<(), AgletError> = run_in_savepoint(&store, || {
            store
                .assign_item(item.id, tag.id, &manual_assignment())
                .unwrap();
            Ok(())
        });

        assert!(result.is_ok(), "successful closure should commit");

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(
            assignments.contains_key(&tag.id),
            "assignment made inside a successful savepoint should be persisted"
        );
    }

    // ---------------------------------------------------------------
    // Profile condition test scenarios (brainstormed from Beeswax spec)
    // ---------------------------------------------------------------

    /// Helper to create a category with profile condition including OR criteria.
    fn category_with_profile_or(
        name: &str,
        include: &[CategoryId],
        exclude: &[CategoryId],
        or: &[CategoryId],
    ) -> Category {
        let mut cat = category(name, false);
        let mut criteria = Query::default();
        for &id in include {
            criteria.set_criterion(CriterionMode::And, id);
        }
        for &id in exclude {
            criteria.set_criterion(CriterionMode::Not, id);
        }
        for &id in or {
            criteria.set_criterion(CriterionMode::Or, id);
        }
        cat.conditions.push(Condition::Profile {
            criteria: Box::new(criteria),
        });
        cat
    }

    #[test]
    fn profile_single_criterion_delegation() {
        // "If Project A → assign to Mary"
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let project_a = category("Project A", true);
        create_category(&store, &project_a);
        let mary = category_with_profile("Mary", &[project_a.id], &[]);
        create_category(&store, &mary);

        let item = create_item(&store, "Review the Project A docs");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&project_a.id));
        assert!(result.new_assignments.contains(&mary.id));

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert_eq!(
            assignments.get(&mary.id).unwrap().origin.as_deref(),
            Some("profile:Mary")
        );
    }

    #[test]
    fn profile_compound_and_trigger() {
        // "If Urgent AND Project Alpha → assign to Escalated"
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let urgent = category("Urgent", true);
        let project_alpha = category("Project Alpha", true);
        let escalated = category_with_profile("Escalated", &[urgent.id, project_alpha.id], &[]);
        create_category(&store, &urgent);
        create_category(&store, &project_alpha);
        create_category(&store, &escalated);

        let item = create_item(&store, "Urgent Project Alpha deploy is failing");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&urgent.id));
        assert!(result.new_assignments.contains(&project_alpha.id));
        assert!(result.new_assignments.contains(&escalated.id));
    }

    #[test]
    fn profile_partial_match_does_not_fire() {
        // Item in Urgent but NOT Project Alpha → Escalated should NOT fire
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let urgent = category("Urgent", true);
        let project_alpha = category("Project Alpha", true);
        let escalated = category_with_profile("Escalated", &[urgent.id, project_alpha.id], &[]);
        create_category(&store, &urgent);
        create_category(&store, &project_alpha);
        create_category(&store, &escalated);

        let item = create_item(&store, "Urgent fix the login page");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&urgent.id));
        assert!(!result.new_assignments.contains(&project_alpha.id));
        assert!(!result.new_assignments.contains(&escalated.id));
    }

    #[test]
    fn profile_exclude_pattern() {
        // "If Work AND NOT Delegated → assign to My-Tasks"
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let work = category("Work", true);
        let delegated = category("Delegated", false);
        let my_tasks = category_with_profile("My-Tasks", &[work.id], &[delegated.id]);
        create_category(&store, &work);
        create_category(&store, &delegated);
        create_category(&store, &my_tasks);

        // Item with "Work" but not "Delegated" → should match
        let item = create_item(&store, "Work on the API refactor");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&work.id));
        assert!(result.new_assignments.contains(&my_tasks.id));
    }

    #[test]
    fn profile_exclude_blocks_when_present() {
        // "If Work AND NOT Delegated → assign to My-Tasks" — but item IS Delegated
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let work = category("Work", true);
        let delegated = category("Delegated", false);
        let my_tasks = category_with_profile("My-Tasks", &[work.id], &[delegated.id]);
        create_category(&store, &work);
        create_category(&store, &delegated);
        create_category(&store, &my_tasks);

        let item = create_item(&store, "Work stuff");
        store
            .assign_item(item.id, delegated.id, &manual_assignment())
            .unwrap();
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(!result.new_assignments.contains(&my_tasks.id));
    }

    #[test]
    fn profile_cascading_chain() {
        // Escalated → Notify:Manager (cascading two profile conditions)
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let urgent = category("Urgent", true);
        let project_alpha = category("Project Alpha", true);
        let escalated = category_with_profile("Escalated", &[urgent.id, project_alpha.id], &[]);
        let notify = category_with_profile("Notify-Manager", &[escalated.id], &[]);
        create_category(&store, &urgent);
        create_category(&store, &project_alpha);
        create_category(&store, &escalated);
        create_category(&store, &notify);

        let item = create_item(&store, "Urgent Project Alpha outage");
        let result = process_item(&store, &classifier, item.id).unwrap();

        assert!(result.new_assignments.contains(&escalated.id));
        assert!(result.new_assignments.contains(&notify.id));
    }

    #[test]
    fn profile_late_satisfaction() {
        // Assign Urgent first (no fire), then assign Project Alpha → rule fires
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let urgent = category("Urgent", false);
        let project_alpha = category("Project Alpha", false);
        let escalated = category_with_profile("Escalated", &[urgent.id, project_alpha.id], &[]);
        create_category(&store, &urgent);
        create_category(&store, &project_alpha);
        create_category(&store, &escalated);

        let item = create_item(&store, "some neutral text");

        // Manual assign Urgent only — Escalated should NOT fire
        store
            .assign_item(item.id, urgent.id, &manual_assignment())
            .unwrap();
        let result = process_item(&store, &classifier, item.id).unwrap();
        assert!(!result.new_assignments.contains(&escalated.id));

        // Now also assign Project Alpha — Escalated should fire
        store
            .assign_item(item.id, project_alpha.id, &manual_assignment())
            .unwrap();
        let result = process_item(&store, &classifier, item.id).unwrap();
        assert!(result.new_assignments.contains(&escalated.id));
    }

    #[test]
    fn profile_order_independence() {
        // Assign B then A vs A then B → same result
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let cat_a = category("CatA", false);
        let cat_b = category("CatB", false);
        let target = category_with_profile("Target", &[cat_a.id, cat_b.id], &[]);
        create_category(&store, &cat_a);
        create_category(&store, &cat_b);
        create_category(&store, &target);

        // Order 1: A then B
        let item1 = create_item(&store, "neutral text one");
        store
            .assign_item(item1.id, cat_a.id, &manual_assignment())
            .unwrap();
        store
            .assign_item(item1.id, cat_b.id, &manual_assignment())
            .unwrap();
        let result1 = process_item(&store, &classifier, item1.id).unwrap();

        // Order 2: B then A
        let item2 = create_item(&store, "neutral text two");
        store
            .assign_item(item2.id, cat_b.id, &manual_assignment())
            .unwrap();
        store
            .assign_item(item2.id, cat_a.id, &manual_assignment())
            .unwrap();
        let result2 = process_item(&store, &classifier, item2.id).unwrap();

        assert!(result1.new_assignments.contains(&target.id));
        assert!(result2.new_assignments.contains(&target.id));
    }

    #[test]
    fn profile_idempotent_when_already_assigned() {
        // Item already in target → no duplicate assignment
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let trigger = category("Trigger", false);
        let target = category_with_profile("Target", &[trigger.id], &[]);
        create_category(&store, &trigger);
        create_category(&store, &target);

        let item = create_item(&store, "neutral");
        store
            .assign_item(item.id, trigger.id, &manual_assignment())
            .unwrap();
        store
            .assign_item(item.id, target.id, &manual_assignment())
            .unwrap();

        let result = process_item(&store, &classifier, item.id).unwrap();
        // Target already assigned, so it shouldn't appear in new_assignments
        assert!(!result.new_assignments.contains(&target.id));
    }

    #[test]
    fn profile_provenance_tracking() {
        // Auto-assigned via profile gets origin="profile:CategoryName"
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let trigger = category("Trigger", false);
        let target = category_with_profile("Target", &[trigger.id], &[]);
        create_category(&store, &trigger);
        create_category(&store, &target);

        let item = create_item(&store, "neutral");
        store
            .assign_item(item.id, trigger.id, &manual_assignment())
            .unwrap();
        process_item(&store, &classifier, item.id).unwrap();

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        let target_assignment = assignments.get(&target.id).unwrap();
        assert_eq!(target_assignment.source(), AssignmentSource::AutoMatch);
        assert_eq!(target_assignment.origin.as_deref(), Some("profile:Target"));
    }

    #[test]
    fn profile_or_criteria() {
        // "If CatA OR CatB → assign to Target"
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let cat_a = category("CatA", false);
        let cat_b = category("CatB", false);
        let target = category_with_profile_or("Target", &[], &[], &[cat_a.id, cat_b.id]);
        create_category(&store, &cat_a);
        create_category(&store, &cat_b);
        create_category(&store, &target);

        // Only CatA assigned — should still fire (OR)
        let item = create_item(&store, "neutral");
        store
            .assign_item(item.id, cat_a.id, &manual_assignment())
            .unwrap();
        let result = process_item(&store, &classifier, item.id).unwrap();
        assert!(result.new_assignments.contains(&target.id));
    }

    #[test]
    fn profile_or_criteria_no_match() {
        // OR criteria but none present → should NOT fire
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let cat_a = category("CatA", false);
        let cat_b = category("CatB", false);
        let target = category_with_profile_or("Target", &[], &[], &[cat_a.id, cat_b.id]);
        create_category(&store, &cat_a);
        create_category(&store, &cat_b);
        create_category(&store, &target);

        let item = create_item(&store, "neutral");
        let result = process_item(&store, &classifier, item.id).unwrap();
        assert!(!result.new_assignments.contains(&target.id));
    }

    #[test]
    fn profile_multiple_conditions_or_semantics() {
        // Category with two profile conditions — either one matching should fire
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let cat_a = category("CatA", false);
        let cat_b = category("CatB", false);
        create_category(&store, &cat_a);
        create_category(&store, &cat_b);

        // Target has TWO separate profile conditions (OR'd across conditions)
        let mut target = category("Target", false);
        let mut criteria1 = Query::default();
        criteria1.set_criterion(CriterionMode::And, cat_a.id);
        target.conditions.push(Condition::Profile {
            criteria: Box::new(criteria1),
        });
        let mut criteria2 = Query::default();
        criteria2.set_criterion(CriterionMode::And, cat_b.id);
        target.conditions.push(Condition::Profile {
            criteria: Box::new(criteria2),
        });
        create_category(&store, &target);

        // Only CatB assigned — second condition matches
        let item = create_item(&store, "neutral");
        store
            .assign_item(item.id, cat_b.id, &manual_assignment())
            .unwrap();
        let result = process_item(&store, &classifier, item.id).unwrap();
        assert!(result.new_assignments.contains(&target.id));
    }

    #[test]
    fn condition_match_mode_all_requires_date_and_profile_rules() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let cost = category("Cost", false);
        create_category(&store, &cost);

        let mut target = category_with_date(
            "Moto Budget 2025",
            DateSource::When,
            DateMatcher::Range {
                from: DateValueExpr::AbsoluteDate(jiff::civil::date(2026, 1, 1)),
                through: DateValueExpr::AbsoluteDate(jiff::civil::date(2026, 12, 31)),
            },
        );
        target.condition_match_mode = ConditionMatchMode::All;
        let mut criteria = Query::default();
        criteria.set_criterion(CriterionMode::And, cost.id);
        target.conditions.push(Condition::Profile {
            criteria: Box::new(criteria),
        });
        create_category(&store, &target);

        let item = create_item(&store, "Moto registration");
        set_item_when(
            &store,
            item.id,
            Some(jiff::civil::date(2026, 4, 4).at(10, 0, 0, 0)),
        );
        store
            .assign_item(item.id, cost.id, &manual_assignment())
            .unwrap();

        let result = process_item(&store, &classifier, item.id).unwrap();
        assert!(result.new_assignments.contains(&target.id));
        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(matches!(
            assignments
                .get(&target.id)
                .map(|assignment| &assignment.explanation),
            Some(AssignmentExplanation::ConditionGroup {
                match_mode: ConditionMatchMode::All,
                ..
            })
        ));

        let missing_cost = create_item(&store, "Moto insurance");
        set_item_when(
            &store,
            missing_cost.id,
            Some(jiff::civil::date(2026, 4, 5).at(10, 0, 0, 0)),
        );
        let missing_cost_result = process_item(&store, &classifier, missing_cost.id).unwrap();
        assert!(!missing_cost_result.new_assignments.contains(&target.id));

        let missing_date = create_item(&store, "Moto inspection");
        store
            .assign_item(missing_date.id, cost.id, &manual_assignment())
            .unwrap();
        let missing_date_result = process_item(&store, &classifier, missing_date.id).unwrap();
        assert!(!missing_date_result.new_assignments.contains(&target.id));
    }

    // ---------------------------------------------------------------
    // "Mom OR Dad → Family" scenarios — two ways to express OR
    // ---------------------------------------------------------------

    #[test]
    fn profile_mom_or_dad_via_or_criteria() {
        // Single condition with OR criteria: --or Mom --or Dad
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mom = category("Mom", false);
        let dad = category("Dad", false);
        let family = category_with_profile_or("Family", &[], &[], &[mom.id, dad.id]);
        create_category(&store, &mom);
        create_category(&store, &dad);
        create_category(&store, &family);

        // Only Mom assigned → Family fires
        let item1 = create_item(&store, "neutral one");
        store
            .assign_item(item1.id, mom.id, &manual_assignment())
            .unwrap();
        let result1 = process_item(&store, &classifier, item1.id).unwrap();
        assert!(result1.new_assignments.contains(&family.id));

        // Only Dad assigned → Family fires
        let item2 = create_item(&store, "neutral two");
        store
            .assign_item(item2.id, dad.id, &manual_assignment())
            .unwrap();
        let result2 = process_item(&store, &classifier, item2.id).unwrap();
        assert!(result2.new_assignments.contains(&family.id));

        // Neither assigned → Family does NOT fire
        let item3 = create_item(&store, "neutral three");
        let result3 = process_item(&store, &classifier, item3.id).unwrap();
        assert!(!result3.new_assignments.contains(&family.id));
    }

    #[test]
    fn profile_mom_or_dad_via_multiple_conditions() {
        // Two separate profile conditions: condition1 = --and Mom, condition2 = --and Dad
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mom = category("Mom", false);
        let dad = category("Dad", false);
        create_category(&store, &mom);
        create_category(&store, &dad);

        let mut family = category("Family", false);
        let mut c1 = Query::default();
        c1.set_criterion(CriterionMode::And, mom.id);
        family.conditions.push(Condition::Profile {
            criteria: Box::new(c1),
        });
        let mut c2 = Query::default();
        c2.set_criterion(CriterionMode::And, dad.id);
        family.conditions.push(Condition::Profile {
            criteria: Box::new(c2),
        });
        create_category(&store, &family);

        // Only Mom assigned → Family fires (first condition matches)
        let item1 = create_item(&store, "neutral one");
        store
            .assign_item(item1.id, mom.id, &manual_assignment())
            .unwrap();
        let result1 = process_item(&store, &classifier, item1.id).unwrap();
        assert!(result1.new_assignments.contains(&family.id));

        // Only Dad assigned → Family fires (second condition matches)
        let item2 = create_item(&store, "neutral two");
        store
            .assign_item(item2.id, dad.id, &manual_assignment())
            .unwrap();
        let result2 = process_item(&store, &classifier, item2.id).unwrap();
        assert!(result2.new_assignments.contains(&family.id));

        // Both assigned → Family fires (both conditions match)
        let item3 = create_item(&store, "neutral three");
        store
            .assign_item(item3.id, mom.id, &manual_assignment())
            .unwrap();
        store
            .assign_item(item3.id, dad.id, &manual_assignment())
            .unwrap();
        let result3 = process_item(&store, &classifier, item3.id).unwrap();
        assert!(result3.new_assignments.contains(&family.id));

        // Neither assigned → Family does NOT fire
        let item4 = create_item(&store, "neutral four");
        let result4 = process_item(&store, &classifier, item4.id).unwrap();
        assert!(!result4.new_assignments.contains(&family.id));
    }

    #[test]
    fn process_item_implicit_match_auto_breaks_non_sticky_assignment() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let mom = category("Mom", true);
        create_category(&store, &mom);

        let mut item = create_item(&store, "Call Mom about birthday");
        let first = process_item(&store, &classifier, item.id).unwrap();
        assert!(first.new_assignments.contains(&mom.id));

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        let mom_assignment = assignments.get(&mom.id).unwrap();
        assert_eq!(mom_assignment.source(), AssignmentSource::AutoMatch);
        assert!(!mom_assignment.sticky);

        item.text = "Call Dad about birthday".to_string();
        item.modified_at = Timestamp::now();
        store.update_item(&item).unwrap();

        let second = process_item(&store, &classifier, item.id).unwrap();
        assert!(second.removed_assignments.contains(&mom.id));
        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(
            !assignments.contains_key(&mom.id),
            "implicit string assignment should auto-break when text no longer matches"
        );
    }

    #[test]
    fn process_item_profile_assignment_auto_breaks_when_prerequisite_removed() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let urgent = category("Urgent", false);
        let project_alpha = category("Project Alpha", false);
        let escalated = category_with_profile("Escalated", &[urgent.id, project_alpha.id], &[]);
        create_category(&store, &urgent);
        create_category(&store, &project_alpha);
        create_category(&store, &escalated);

        let item = create_item(&store, "neutral");
        store
            .assign_item(item.id, urgent.id, &manual_assignment())
            .unwrap();
        store
            .assign_item(item.id, project_alpha.id, &manual_assignment())
            .unwrap();

        let first = process_item(&store, &classifier, item.id).unwrap();
        assert!(first.new_assignments.contains(&escalated.id));
        let escalated_assignment = store.get_assignments_for_item(item.id).unwrap();
        assert!(!escalated_assignment[&escalated.id].sticky);

        store.unassign_item(item.id, urgent.id).unwrap();
        let second = process_item(&store, &classifier, item.id).unwrap();
        assert!(second.removed_assignments.contains(&escalated.id));
        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(
            !assignments.contains_key(&escalated.id),
            "profile assignment should auto-break when prerequisite assignment disappears"
        );
    }

    #[test]
    fn process_item_action_assignment_persists_after_live_condition_breaks() {
        let store = Store::open_memory().unwrap();
        let classifier = SubstringClassifier;

        let urgent = category("Urgent", false);
        let project_alpha = category("Project Alpha", false);
        let mut escalated = category_with_profile("Escalated", &[urgent.id, project_alpha.id], &[]);
        let notify = category("Notify", false);
        escalated.actions.push(Action::Assign {
            targets: HashSet::from([notify.id]),
        });
        create_category(&store, &urgent);
        create_category(&store, &project_alpha);
        create_category(&store, &escalated);
        create_category(&store, &notify);

        let item = create_item(&store, "neutral");
        store
            .assign_item(item.id, urgent.id, &manual_assignment())
            .unwrap();
        store
            .assign_item(item.id, project_alpha.id, &manual_assignment())
            .unwrap();

        let first = process_item(&store, &classifier, item.id).unwrap();
        assert!(first.new_assignments.contains(&escalated.id));
        assert!(first.new_assignments.contains(&notify.id));

        store.unassign_item(item.id, urgent.id).unwrap();
        let second = process_item(&store, &classifier, item.id).unwrap();
        assert!(second.removed_assignments.contains(&escalated.id));

        let assignments = store.get_assignments_for_item(item.id).unwrap();
        assert!(!assignments.contains_key(&escalated.id));
        assert!(
            assignments.contains_key(&notify.id),
            "action-produced assignment should remain after live condition assignment breaks"
        );
        assert_eq!(assignments[&notify.id].source(), AssignmentSource::Action);
        assert!(assignments[&notify.id].sticky);
    }
}
