use crate::*;
use aglet_core::date_rules::{
    parse_date_value_expr, render_compare_op, render_date_source, render_date_value_expr,
    EvaluationContext,
};
use aglet_core::model::{AssignmentSource, ConditionMatchMode, DateMatcher, DateValueExpr};
use jiff::civil::{DateTime, Time};
use jiff::Span;
use CategoryManagerDetailsFocus as Field;

struct WorkflowRolePrepResult {
    auto_match_disabled: bool,
    warn_other_derived_sources: bool,
}

/// Workflow roles by index: 0 is the Ready Queue, anything else the Claim Result.
const WORKFLOW_ROLE_LABELS: [&str; 2] = ["Ready Queue", "Claim Result"];

fn workflow_role_id(workflow: &WorkflowConfig, role: usize) -> Option<CategoryId> {
    if role == 0 {
        workflow.ready_category_id
    } else {
        workflow.claim_category_id
    }
}

fn workflow_role_slot(workflow: &mut WorkflowConfig, role: usize) -> &mut Option<CategoryId> {
    if role == 0 {
        &mut workflow.ready_category_id
    } else {
        &mut workflow.claim_category_id
    }
}

const DETAILS_FIELD_HINT: &str = "j/k: focus field  Enter/Space: toggle/edit";
const CONDITION_LIST_HINTS: &str =
    "m:toggle  a:add profile  d:add date  Enter:edit  x:delete  Esc:close";
const LIST_HINTS: &str = "a:add  Enter:edit  x:delete  Esc:close";

/// The two multi-line text fields of the details pane.
#[derive(Clone, Copy, PartialEq)]
enum DetailsText {
    Note,
    AlsoMatch,
}

impl DetailsText {
    fn focus(self) -> Field {
        match self {
            Self::Note => Field::Note,
            Self::AlsoMatch => Field::AlsoMatch,
        }
    }
}

/// Selected-category config fields shown as `[x]` flag rows, with the name
/// used in the status line after a toggle.
fn category_flag(category: &mut Category, field: Field) -> Option<(&mut bool, &'static str)> {
    Some(match field {
        Field::Exclusive => (&mut category.is_exclusive, "exclusive"),
        Field::AutoMatch => (&mut category.enable_implicit_string, "auto-match"),
        Field::SemanticMatch => (
            &mut category.enable_semantic_classification,
            "semantic-match",
        ),
        Field::MatchCategoryName => (&mut category.match_category_name, "match-category-name"),
        Field::Actionable => (&mut category.is_actionable, "actionable"),
        _ => return None,
    })
}

fn parse_also_match_entries(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

fn editable_condition_indices(category: &Category) -> Vec<usize> {
    category
        .conditions
        .iter()
        .enumerate()
        .filter(|(_, condition)| !matches!(condition, Condition::ImplicitString))
        .map(|(index, _)| index)
        .collect()
}

pub(crate) fn condition_match_mode_label(mode: ConditionMatchMode) -> &'static str {
    match mode {
        ConditionMatchMode::Any => "ANY",
        ConditionMatchMode::All => "ALL",
    }
}

/// `current` moved one step through `items`, wrapping.
fn cycle<T: Copy + PartialEq>(items: &[T], current: T, forward: bool) -> T {
    let pos = items.iter().position(|item| *item == current).unwrap_or(0);
    items[next_index(pos, items.len(), if forward { 1 } else { -1 })]
}

fn date_draft_from_condition(condition: &Condition) -> Option<DateConditionDraft> {
    let Condition::Date { source, matcher } = condition else {
        return None;
    };
    let mut draft = DateConditionDraft {
        source: *source,
        ..DateConditionDraft::default()
    };
    let input = |expr: &DateValueExpr| text_buffer::TextBuffer::new(render_date_value_expr(expr));
    match matcher {
        DateMatcher::Compare { op, value } => {
            draft.kind = DateConditionDraftKind::Compare(*op);
            draft.value_input = input(value);
        }
        DateMatcher::Range {
            from: DateValueExpr::TimeToday(time),
            through: DateValueExpr::Today,
        } if *time == default_afternoon_start() => {
            draft.kind = DateConditionDraftKind::ThisAfternoon;
        }
        DateMatcher::Range {
            from: from @ DateValueExpr::TimeToday(_),
            through: DateValueExpr::Today,
        } => {
            draft.kind = DateConditionDraftKind::TodayAfter;
            draft.value_input = input(from);
        }
        DateMatcher::Range {
            from: DateValueExpr::Today,
            through: through @ DateValueExpr::TimeToday(_),
        } => {
            draft.kind = DateConditionDraftKind::TodayBefore;
            draft.value_input = input(through);
        }
        DateMatcher::Range { from, through } => {
            draft.kind = DateConditionDraftKind::Range;
            draft.from_input = input(from);
            draft.through_input = input(through);
        }
    }
    Some(draft)
}

fn cycle_date_match_mode(draft: &mut DateConditionDraft, forward: bool) {
    const MODES: [DateConditionDraftKind; 9] = [
        DateConditionDraftKind::Compare(DateCompareOp::On),
        DateConditionDraftKind::Compare(DateCompareOp::Before),
        DateConditionDraftKind::Compare(DateCompareOp::After),
        DateConditionDraftKind::Compare(DateCompareOp::AtOrBefore),
        DateConditionDraftKind::Compare(DateCompareOp::AtOrAfter),
        DateConditionDraftKind::Range,
        DateConditionDraftKind::TodayAfter,
        DateConditionDraftKind::TodayBefore,
        DateConditionDraftKind::ThisAfternoon,
    ];
    draft.kind = cycle(&MODES, draft.kind, forward);
    if draft_uses_time_value(draft.kind) && matches!(draft.value_input.trimmed(), "" | "today") {
        draft.value_input = text_buffer::TextBuffer::new("1:00pm today".to_string());
    }
}

fn default_afternoon_start() -> Time {
    Time::new(13, 0, 0, 0).expect("1pm should be representable")
}

pub(crate) fn draft_uses_range_fields(kind: DateConditionDraftKind) -> bool {
    matches!(kind, DateConditionDraftKind::Range)
}

pub(crate) fn draft_uses_value_field(kind: DateConditionDraftKind) -> bool {
    matches!(kind, DateConditionDraftKind::Compare(_)) || draft_uses_time_value(kind)
}

/// Today After/Before take a time of day rather than a date.
fn draft_uses_time_value(kind: DateConditionDraftKind) -> bool {
    matches!(
        kind,
        DateConditionDraftKind::TodayAfter | DateConditionDraftKind::TodayBefore
    )
}

pub(crate) fn draft_match_label(kind: DateConditionDraftKind) -> String {
    match kind {
        DateConditionDraftKind::Compare(op) => render_compare_op(op).to_string(),
        DateConditionDraftKind::Range => "Range".to_string(),
        DateConditionDraftKind::TodayAfter => "Today After".to_string(),
        DateConditionDraftKind::TodayBefore => "Today Before".to_string(),
        DateConditionDraftKind::ThisAfternoon => "This Afternoon".to_string(),
    }
}

pub(crate) fn draft_value_label(kind: DateConditionDraftKind) -> &'static str {
    match kind {
        DateConditionDraftKind::TodayAfter => "After",
        DateConditionDraftKind::TodayBefore => "Before",
        _ => "Value",
    }
}

fn parse_time_today_value_expr(input: &str) -> Result<DateValueExpr, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("time value cannot be empty".to_string());
    }
    if let Ok(expr) = parse_date_value_expr(trimmed) {
        return match expr {
            DateValueExpr::TimeToday(_) => Ok(expr),
            _ => Err(format!(
                "expected a time like '1:00pm' or '1:00pm today', got '{trimmed}'"
            )),
        };
    }
    parse_date_value_expr(&format!("{trimmed} today")).and_then(|expr| match expr {
        DateValueExpr::TimeToday(_) => Ok(expr),
        _ => Err(format!("expected a time like '1:00pm', got '{trimmed}'")),
    })
}

/// Parses one date-editor input: a time of day when `time` is set, else a date.
fn parse_draft_value(time: bool, text: &str) -> Result<DateValueExpr, String> {
    let trimmed = text.trim();
    if time {
        parse_time_today_value_expr(trimmed)
    } else if trimmed.is_empty() {
        Err("date value cannot be empty".to_string())
    } else {
        parse_date_value_expr(trimmed)
    }
}

/// The date editor's text input under the field cursor, if that field is shown.
fn focused_date_input(draft: &mut DateConditionDraft) -> Option<&mut text_buffer::TextBuffer> {
    match draft.field_focus {
        DateConditionField::Value if draft_uses_value_field(draft.kind) => {
            Some(&mut draft.value_input)
        }
        DateConditionField::From if draft_uses_range_fields(draft.kind) => {
            Some(&mut draft.from_input)
        }
        DateConditionField::Through if draft_uses_range_fields(draft.kind) => {
            Some(&mut draft.through_input)
        }
        _ => None,
    }
}

/// Next (or previous) date-editor field, skipping fields the kind hides.
fn date_field_step(draft: &DateConditionDraft, forward: bool) -> DateConditionField {
    use DateConditionField::*;
    let range = draft_uses_range_fields(draft.kind);
    let value = draft_uses_value_field(draft.kind);
    match (draft.field_focus, forward) {
        (Source, true) => Match,
        (Match, true) if range => From,
        (Match, true) if value => Value,
        (Match | Value | Through, true) => Source,
        (From, true) => Through,
        (Source, false) if range => Through,
        (Source, false) if value => Value,
        (Source | Value | From, false) => Match,
        (Match, false) => Source,
        (Through, false) => From,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DateDraftMessageSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Clone)]
pub(crate) struct DateDraftMessage {
    pub(crate) severity: DateDraftMessageSeverity,
    pub(crate) text: String,
}

#[derive(Clone, Default)]
pub(crate) struct DateConditionDraftFeedback {
    pub(crate) preview: String,
    pub(crate) messages: Vec<DateDraftMessage>,
}

/// Resolves a range bound to the instant it starts (`end == false`) or ends.
/// Date-only values cover the whole day.
fn resolve_range_bound(expr: &DateValueExpr, ctx: &EvaluationContext, end: bool) -> DateTime {
    let days_from_today = |days: i64| {
        ctx.today()
            .checked_add(Span::new().days(days))
            .expect("relative date should be representable")
    };
    let date = match expr {
        DateValueExpr::Today => ctx.today(),
        DateValueExpr::Tomorrow => days_from_today(1),
        DateValueExpr::DaysFromToday(days) => days_from_today(i64::from(*days)),
        DateValueExpr::DaysAgo(days) => days_from_today(-i64::from(*days)),
        DateValueExpr::AbsoluteDate(date) => *date,
        DateValueExpr::AbsoluteDateTime(datetime) => return *datetime,
        DateValueExpr::TimeToday(time) => return ctx.today().to_datetime(*time),
    };
    let date = if end {
        date.checked_add(Span::new().days(1))
            .expect("next day should be representable")
    } else {
        date
    };
    date.to_datetime(Time::midnight())
}

pub(crate) fn date_condition_draft_feedback(
    draft: &DateConditionDraft,
    category_name: &str,
) -> DateConditionDraftFeedback {
    use DateDraftMessageSeverity::{Error, Info, Warning};
    let source = render_date_source(draft.source);
    let time = draft_uses_time_value(draft.kind);
    // Each input yields its parsed expression or error, plus preview text.
    let parse = |input: &text_buffer::TextBuffer| match parse_draft_value(time, input.text()) {
        Ok(expr) => {
            let normalized = render_date_value_expr(&expr);
            (Ok(expr), normalized)
        }
        Err(err) => (Err(err), input.text().trim().to_string()),
    };
    let mut messages = Vec::new();
    let mut push = |severity, text: String| messages.push(DateDraftMessage { severity, text });

    let preview = if draft_uses_range_fields(draft.kind) {
        let (from, from_preview) = parse(&draft.from_input);
        let (through, through_preview) = parse(&draft.through_input);
        match (from, through) {
            (Ok(from), Ok(through)) => {
                let ctx = EvaluationContext::now();
                let lower = resolve_range_bound(&from, &ctx, false);
                let upper = resolve_range_bound(&through, &ctx, true);
                match lower.cmp(&upper) {
                    std::cmp::Ordering::Greater => push(
                        Error,
                        "Impossible range: 'Through' is earlier than 'From'.".to_string(),
                    ),
                    std::cmp::Ordering::Equal => push(
                        Warning,
                        "Suspicious range: this matches only a single instant.".to_string(),
                    ),
                    std::cmp::Ordering::Less => push(
                        Info,
                        format!("Parsed: {from_preview} through {through_preview}"),
                    ),
                }
            }
            (from, through) => {
                if let Err(error) = from {
                    push(Error, format!("From: {error}"));
                }
                if let Err(error) = through {
                    push(Error, format!("Through: {error}"));
                }
            }
        }
        format!("{source} from {from_preview} through {through_preview} -> {category_name}")
    } else if draft_uses_value_field(draft.kind) {
        let (value, value_preview) = parse(&draft.value_input);
        let date_only_cutoff = matches!(
            draft.kind,
            DateConditionDraftKind::Compare(DateCompareOp::AtOrBefore | DateCompareOp::AtOrAfter)
        ) && value.as_ref().is_ok_and(|expr| {
            !matches!(
                expr,
                DateValueExpr::AbsoluteDateTime(_) | DateValueExpr::TimeToday(_)
            )
        });
        let (preview, parsed) = match draft.kind {
            DateConditionDraftKind::Compare(op) => (
                format!("{source} {} {value_preview}", render_compare_op(op)),
                format!("Parsed: {value_preview}"),
            ),
            DateConditionDraftKind::TodayAfter => (
                format!("{source} today, after {value_preview}"),
                format!("Parsed: today, after {value_preview}"),
            ),
            _ => (
                format!("{source} today, before {value_preview}"),
                format!("Parsed: today, before {value_preview}"),
            ),
        };
        match value {
            Err(error) => push(Error, format!("{}: {error}", draft_value_label(draft.kind))),
            Ok(_) if date_only_cutoff => push(
                Warning,
                "Date-only cutoff spans a whole day. Add a time if you meant a clock boundary."
                    .to_string(),
            ),
            Ok(_) => push(Info, parsed),
        }
        format!("{preview} -> {category_name}")
    } else {
        push(Info, "Parsed: from 1:00pm today through today".to_string());
        format!("{source} this afternoon -> {category_name}")
    };
    DateConditionDraftFeedback { preview, messages }
}

impl App {
    pub(crate) fn selected_category(&self) -> Option<&Category> {
        let id = self.selected_category_id()?;
        self.categories.iter().find(|category| category.id == id)
    }

    /// Reloads app state from the store and re-selects `category_id`.
    fn refresh_and_select(&mut self, aglet: &Aglet<'_>, category_id: CategoryId) -> TuiResult<()> {
        self.refresh(aglet.store())?;
        self.set_category_selection_by_id(category_id);
        Ok(())
    }

    fn normalize_focused_date_condition_field(&mut self) {
        let Some(edit) = self.category_manager_condition_edit_mut() else {
            return;
        };
        let time = draft_uses_time_value(edit.draft_date.kind);
        let Some(input) = focused_date_input(&mut edit.draft_date) else {
            return;
        };
        if input.trimmed().is_empty() {
            return;
        }
        if let Ok(expr) = parse_draft_value(time, input.text()) {
            input.set(render_date_value_expr(&expr));
        }
    }

    fn prepare_category_for_workflow_role(
        &mut self,
        category_id: CategoryId,
        aglet: &Aglet<'_>,
    ) -> TuiResult<WorkflowRolePrepResult> {
        let mut category = aglet.store().get_category(category_id)?;
        let warn_other_derived_sources =
            !category.conditions.is_empty() || !category.actions.is_empty();
        let auto_match_disabled = category.enable_implicit_string;
        if auto_match_disabled {
            category.enable_implicit_string = false;
            aglet.update_category(&category)?;
            let implicit_origin = format!("cat:{}", category.name);
            let implicit_assigned_item_ids: Vec<_> = aglet
                .store()
                .list_items()?
                .into_iter()
                .filter_map(|item| {
                    item.assignments.get(&category_id).and_then(|assignment| {
                        ((assignment.source() == AssignmentSource::AutoMatch
                            || assignment.source() == AssignmentSource::AutoClassified)
                            && assignment.origin.as_deref() == Some(implicit_origin.as_str()))
                        .then_some(item.id)
                    })
                })
                .collect();
            if !implicit_assigned_item_ids.is_empty() {
                for item_id in implicit_assigned_item_ids {
                    aglet.store().unassign_item(item_id, category_id)?;
                }
                let refreshed_category = aglet.store().get_category(category_id)?;
                aglet.update_category(&refreshed_category)?;
            }
        }
        Ok(WorkflowRolePrepResult {
            auto_match_disabled,
            warn_other_derived_sources,
        })
    }

    fn workflow_setup_cross_role_conflict_status(
        &self,
        aglet: &Aglet<'_>,
        role_index: usize,
        selected_category_id: CategoryId,
    ) -> TuiResult<Option<String>> {
        let role = usize::from(role_index != 0);
        let current_role_id = workflow_role_id(&self.workflow_config, role);
        if workflow_role_id(&self.workflow_config, 1 - role) != Some(selected_category_id)
            || current_role_id == Some(selected_category_id)
        {
            return Ok(None);
        }

        let selected_name = aglet.store().get_category(selected_category_id)?.name;
        let current_name = current_role_id
            .and_then(|category_id| aglet.store().get_category(category_id).ok())
            .map(|category| category.name)
            .unwrap_or_else(|| "(unset)".to_string());
        let (role_label, other_role_label) =
            (WORKFLOW_ROLE_LABELS[role], WORKFLOW_ROLE_LABELS[1 - role]);
        Ok(Some(format!(
            "{selected_name} is already the {other_role_label} category. Select {current_name} to unset {role_label}, or another category to replace it"
        )))
    }

    fn category_manager_save_key_pressed(key: KeyEvent) -> bool {
        is_ctrl_s(key)
            || matches!(key.code, KeyCode::Char('S'))
            || (matches!(key.code, KeyCode::Char('s'))
                && key.modifiers.contains(KeyModifiers::SHIFT))
    }

    /// A save key while a details draft is dirty but no longer being typed into.
    fn category_manager_details_save_pending(&self, key: KeyEvent) -> bool {
        Self::category_manager_save_key_pressed(key)
            && (self.category_manager_details_note_dirty()
                || self.category_manager_details_also_match_dirty())
            && !self.category_manager_details_note_editing()
            && !self.category_manager_details_also_match_editing()
    }

    fn close_category_manager_with_status(&mut self, status: &str) {
        self.mode = Mode::Normal;
        self.close_category_manager_session();
        self.workflow_setup_open = false;
        self.settings.workflow_role_picker = None;
        self.clear_input();
        self.status = status.to_string();
    }

    fn handle_category_manager_discard_confirm_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        match key.code {
            KeyCode::Char('y') => {
                self.save_category_manager_dirty_details(aglet)?;
                self.close_category_manager_with_status("Category manager closed (saved)");
            }
            KeyCode::Char('n') => {
                self.close_category_manager_with_status(
                    "Category manager closed; unsaved detail changes discarded",
                );
            }
            KeyCode::Esc => {
                self.set_category_manager_discard_confirm(false);
                self.status =
                    "Kept category manager open; unsaved detail drafts retained".to_string();
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn category_manager_parent_label(&self, parent_id: Option<CategoryId>) -> String {
        parent_id
            .and_then(|id| self.category_rows.iter().find(|row| row.id == id))
            .map(|row| row.name.clone())
            .unwrap_or_else(|| "top level".to_string())
    }

    pub(crate) fn category_name_exists_elsewhere(
        &self,
        candidate: &str,
        excluding_id: Option<CategoryId>,
    ) -> bool {
        self.categories.iter().any(|category| {
            Some(category.id) != excluding_id && category.name.eq_ignore_ascii_case(candidate)
        })
    }

    fn open_category_create_panel(&mut self, parent_id: Option<CategoryId>, status: String) {
        let parent_label = self.category_manager_parent_label(parent_id);
        self.input_panel = Some(input_panel::InputPanel::new_category_create(
            parent_id,
            &parent_label,
        ));
        // CategoryCreate uses InputPanel; clear any stale inline action first.
        self.set_category_manager_inline_action(None);
        self.name_input_context = Some(NameInputContext::CategoryCreate);
        self.mode = Mode::InputPanel;
        self.status = status;
    }

    fn start_category_inline_rename(&mut self) {
        let Some(row) = self.selected_category_row().cloned() else {
            self.status = "No selected category".to_string();
            return;
        };
        if row.is_reserved {
            self.status = format!("Category {} is reserved and cannot be renamed", row.name);
            return;
        }
        self.status = format!("Rename {}: edit name, Enter apply, Esc cancel", row.name);
        self.set_category_manager_inline_action(Some(CategoryInlineAction::Rename {
            category_id: row.id,
            buf: text_buffer::TextBuffer::new(row.name.clone()),
            original_name: row.name,
        }));
    }

    fn start_category_inline_delete_confirm(&mut self) {
        let Some(row) = self.selected_category_row().cloned() else {
            self.status = "No selected category".to_string();
            return;
        };
        self.status = format!("Delete category \"{}\"? y/n", row.name);
        self.set_category_manager_inline_action(Some(CategoryInlineAction::DeleteConfirm {
            category_id: row.id,
            category_name: row.name,
        }));
    }

    fn apply_category_inline_rename(
        &mut self,
        aglet: &Aglet<'_>,
        category_id: CategoryId,
        original_name: String,
        name: String,
    ) -> TuiResult<()> {
        if name == original_name {
            self.set_category_manager_inline_action(None);
            self.status = "Category rename canceled (unchanged)".to_string();
            return Ok(());
        }
        let mut category = aglet.store().get_category(category_id)?;
        if is_reserved_category_name(&category.name) {
            self.set_category_manager_inline_action(None);
            self.status = format!(
                "Category {} is reserved and cannot be renamed",
                category.name
            );
            return Ok(());
        }
        category.name = name.clone();
        match aglet.update_category(&category) {
            Ok(result) => {
                self.refresh_and_select(aglet, category_id)?;
                self.set_category_manager_inline_action(None);
                self.status = format!(
                    "Renamed category to {name} (processed_items={}, affected_items={})",
                    result.processed_items, result.affected_items
                );
            }
            Err(err) => {
                self.status = format!("Rename failed: {err}");
            }
        }
        Ok(())
    }

    fn apply_category_inline_delete_confirm(
        &mut self,
        aglet: &Aglet<'_>,
        category_id: CategoryId,
        category_name: String,
    ) -> TuiResult<()> {
        let old_visible_index = self.category_manager_visible_tree_index().unwrap_or(0);
        match aglet.store().delete_category(category_id) {
            Ok(()) => {
                self.refresh(aglet.store())?;
                let count = self
                    .category_manager_visible_row_indices()
                    .map_or(0, <[usize]>::len);
                if count > 0 {
                    self.set_category_manager_visible_selection(old_visible_index.min(count - 1));
                }
                self.status = format!("Deleted category {}", category_name);
            }
            Err(err) => {
                self.status = format!("Delete failed: {err}");
            }
        }
        self.set_category_manager_inline_action(None);
        Ok(())
    }

    fn details_text_editing(&self, text: DetailsText) -> bool {
        match text {
            DetailsText::Note => self.category_manager_details_note_editing(),
            DetailsText::AlsoMatch => self.category_manager_details_also_match_editing(),
        }
    }

    fn set_details_text_editing(&mut self, text: DetailsText, editing: bool) {
        match text {
            DetailsText::Note => self.set_category_manager_details_note_editing(editing),
            DetailsText::AlsoMatch => self.set_category_manager_details_also_match_editing(editing),
        }
    }

    fn details_text_dirty(&self, text: DetailsText) -> bool {
        match text {
            DetailsText::Note => self.category_manager_details_note_dirty(),
            DetailsText::AlsoMatch => self.category_manager_details_also_match_dirty(),
        }
    }

    fn mark_details_text_dirty(&mut self, text: DetailsText, dirty: bool) {
        match text {
            DetailsText::Note => self.mark_category_manager_details_note_dirty(dirty),
            DetailsText::AlsoMatch => self.mark_category_manager_details_also_match_dirty(dirty),
        }
    }

    fn reload_details_text(&mut self, text: DetailsText) {
        match text {
            DetailsText::Note => self.reload_category_manager_details_note_from_selected(),
            DetailsText::AlsoMatch => {
                self.reload_category_manager_details_also_match_from_selected()
            }
        }
    }

    /// Feeds `key` to the field's text buffer; recomputes dirtiness if it was used.
    fn type_into_details_text(&mut self, text: DetailsText, key: KeyEvent) -> bool {
        let buffer = match text {
            DetailsText::Note => self.category_manager_details_note_edit_mut(),
            DetailsText::AlsoMatch => self.category_manager_details_also_match_edit_mut(),
        };
        let handled = buffer.is_some_and(|buffer| buffer.handle_key_event(key, true));
        if handled {
            let saved = self.selected_category();
            let dirty = match text {
                DetailsText::Note => {
                    self.category_manager_details_note_text()
                        .unwrap_or_default()
                        != saved.and_then(|c| c.note.as_deref()).unwrap_or_default()
                }
                DetailsText::AlsoMatch => {
                    parse_also_match_entries(
                        self.category_manager_details_also_match_text()
                            .unwrap_or_default(),
                    ) != saved.map_or(&[][..], |c| c.also_match.as_slice())
                }
            };
            self.mark_details_text_dirty(text, dirty);
        }
        handled
    }

    fn start_details_text_edit(&mut self, text: DetailsText) {
        if self.selected_category_is_reserved() {
            self.status = "Reserved category config is read-only".to_string();
            return;
        }
        self.set_category_manager_focus(CategoryManagerFocus::Details);
        self.set_category_manager_details_focus(text.focus());
        self.set_details_text_editing(text, true);
        self.status = match text {
            DetailsText::Note => "Edit category note: type text, Esc:discard, Tab:leave",
            DetailsText::AlsoMatch => {
                "Edit also-match terms: one entry per line, Esc:discard, Tab:leave"
            }
        }
        .to_string();
    }

    fn save_details_text(&mut self, aglet: &Aglet<'_>, text: DetailsText) -> TuiResult<()> {
        if self.selected_category_is_reserved() {
            self.status = "Reserved category config is read-only".to_string();
            self.set_details_text_editing(text, false);
            self.reload_details_text(text);
            return Ok(());
        }
        let Some(category_id) = self.selected_category_id() else {
            self.status = "No selected category".to_string();
            return Ok(());
        };
        let mut category = aglet.store().get_category(category_id)?;
        let (unchanged, saved) = match text {
            DetailsText::Note => ("Category note unchanged", "note"),
            DetailsText::AlsoMatch => ("Also-match terms unchanged", "also-match terms"),
        };
        if !self.apply_details_text_draft(text, &mut category) {
            self.mark_details_text_dirty(text, false);
            self.set_details_text_editing(text, false);
            self.status = unchanged.to_string();
            return Ok(());
        }

        let result = aglet.update_category(&category)?;
        self.refresh_and_select(aglet, category_id)?;
        self.reload_details_text(text);
        self.set_category_manager_focus(CategoryManagerFocus::Details);
        self.set_category_manager_details_focus(text.focus());
        self.status = format!(
            "Saved {saved} for {} (processed_items={}, affected_items={})",
            category.name, result.processed_items, result.affected_items
        );
        Ok(())
    }

    /// Writes the field's draft into `category`; returns whether it changed.
    fn apply_details_text_draft(&self, text: DetailsText, category: &mut Category) -> bool {
        match text {
            DetailsText::Note => {
                let draft = self
                    .category_manager_details_note_text()
                    .unwrap_or_default();
                let next = (!draft.trim().is_empty()).then(|| draft.to_string());
                let changed = category.note != next;
                category.note = next;
                changed
            }
            DetailsText::AlsoMatch => {
                let next = parse_also_match_entries(
                    self.category_manager_details_also_match_text()
                        .unwrap_or_default(),
                );
                let changed = category.also_match != next;
                category.also_match = next;
                changed
            }
        }
    }

    fn save_category_manager_dirty_details(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        for text in [DetailsText::Note, DetailsText::AlsoMatch] {
            if self.details_text_dirty(text) && !self.details_text_editing(text) {
                self.save_details_text(aglet, text)?;
            }
        }
        Ok(())
    }

    /// Tab/Shift-Tab inside Details: jump between sections, leaving the pane
    /// past either end.
    fn cycle_category_manager_details_section(&mut self, reverse: bool) {
        let Some(details_focus) = self.category_manager_details_focus() else {
            return;
        };
        let sections = Field::sections(self.selected_category_is_numeric());
        let current = sections
            .iter()
            .position(|section| section.contains(&details_focus));
        let target = match (current, reverse) {
            (Some(index), true) => index
                .checked_sub(1)
                .and_then(|index| sections[index].last().copied()),
            (Some(index), false) => sections.get(index + 1).map(|section| section[0]),
            (None, true) => None,
            (None, false) => Some(sections[0][0]),
        };
        match target {
            Some(target) => {
                self.set_category_manager_focus(CategoryManagerFocus::Details);
                self.set_category_manager_details_focus(target);
            }
            None if reverse => self.set_category_manager_focus(CategoryManagerFocus::Tree),
            None => self.set_category_manager_focus(CategoryManagerFocus::Filter),
        }
    }

    fn handle_category_manager_tab_navigation(&mut self, reverse: bool) {
        match self.category_manager_focus() {
            Some(CategoryManagerFocus::Filter) => {
                self.set_category_manager_filter_editing(false);
                self.set_category_manager_focus(if reverse {
                    CategoryManagerFocus::Details
                } else {
                    CategoryManagerFocus::Tree
                });
            }
            Some(CategoryManagerFocus::Tree) => {
                self.set_category_manager_focus(if reverse {
                    CategoryManagerFocus::Filter
                } else {
                    CategoryManagerFocus::Details
                });
            }
            Some(CategoryManagerFocus::Details) => {
                self.cycle_category_manager_details_section(reverse);
            }
            None => {}
        }
    }

    fn handle_category_manager_details_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        if self.category_manager_focus() != Some(CategoryManagerFocus::Details) {
            return Ok(false);
        }
        let Some(mut details_focus) = self.category_manager_details_focus() else {
            return Ok(false);
        };

        // Snap focus to Note when viewing a numeric category (flags don't apply)
        if self.selected_category_is_numeric()
            && !Field::NUMERIC_SECTIONS
                .iter()
                .any(|section| section.contains(&details_focus))
        {
            details_focus = Field::Note;
            self.set_category_manager_details_focus(details_focus);
        }

        if self.category_manager_details_inline_input().is_some() {
            if is_ctrl_s(key) || code == KeyCode::Enter {
                self.save_category_manager_numeric_inline_edit(aglet)?;
                return Ok(true);
            }
            if code == KeyCode::Esc {
                self.set_category_manager_details_inline_input(None);
                self.status = "Numeric format edit canceled".to_string();
                return Ok(true);
            }
            return Ok(self
                .category_manager_details_inline_input_mut()
                .is_some_and(|input| input.buffer.handle_key_event(key, false)));
        }

        if self.category_manager_details_save_pending(key) {
            // Let category-manager level save handling persist any dirty detail drafts
            // before text-entry auto-start consumes the key.
            return Ok(false);
        }

        let text = match details_focus {
            Field::Note => Some(DetailsText::Note),
            Field::AlsoMatch => Some(DetailsText::AlsoMatch),
            _ => None,
        };
        if let Some(text) = text {
            if self.details_text_editing(text) {
                if is_ctrl_s(key) || matches!(code, KeyCode::Esc | KeyCode::Tab | KeyCode::BackTab)
                {
                    self.set_details_text_editing(text, false);
                    if self.details_text_dirty(text) {
                        self.save_details_text(aglet, text)?;
                    }
                    // Ctrl-S and Esc are consumed (focus stays); Tab/BackTab fall
                    // through to navigation.
                    return Ok(is_ctrl_s(key) || code == KeyCode::Esc);
                }
                return Ok(self.type_into_details_text(text, key));
            }
            // Typing on a text field starts editing it. Space toggles nothing
            // on the note, so it opens the editor below instead of typing.
            let typing = match code {
                KeyCode::Char(c) => c != ' ' || text == DetailsText::AlsoMatch,
                KeyCode::Backspace | KeyCode::Delete => true,
                _ => false,
            };
            if typing {
                self.start_details_text_edit(text);
                if self.details_text_editing(text) {
                    self.type_into_details_text(text, key);
                    return Ok(true);
                }
            }
        }

        match code {
            KeyCode::Up | KeyCode::Char('k') => self.cycle_category_manager_details_focus(-1),
            KeyCode::Down | KeyCode::Char('j') => self.cycle_category_manager_details_focus(1),
            KeyCode::Enter | KeyCode::Char(' ') => {
                let enter = code == KeyCode::Enter;
                match details_focus {
                    Field::AlsoMatch => self.start_details_text_edit(DetailsText::AlsoMatch),
                    Field::Note => self.start_details_text_edit(DetailsText::Note),
                    Field::Conditions => self.open_condition_edit_list(),
                    Field::Actions => self.open_action_edit_list(),
                    Field::DecimalPlaces if enter => self
                        .start_category_manager_numeric_inline_edit(
                            CategoryManagerDetailsInlineField::DecimalPlaces,
                        )?,
                    Field::CurrencySymbol if enter => self
                        .start_category_manager_numeric_inline_edit(
                            CategoryManagerDetailsInlineField::CurrencySymbol,
                        )?,
                    Field::DecimalPlaces | Field::CurrencySymbol => {}
                    toggle => {
                        match toggle {
                            Field::Integer => self.toggle_selected_category_integer_mode(aglet)?,
                            Field::ThousandsSeparator => {
                                self.toggle_selected_category_thousands_separator(aglet)?
                            }
                            flag => self.toggle_selected_category_flag(aglet, flag)?,
                        }
                        // Enter applies a toggle and returns to the tree.
                        if enter {
                            self.set_category_manager_focus(CategoryManagerFocus::Tree);
                        }
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn persist_selected_category_numeric_format(
        &mut self,
        aglet: &Aglet<'_>,
        next: NumericFormat,
        status: String,
    ) -> TuiResult<()> {
        let mut cat = self.selected_category().cloned().ok_or("No category")?;
        cat.numeric_format = Some(next);
        aglet.store().update_category(&cat)?;
        self.refresh_and_select(aglet, cat.id)?;
        self.set_category_manager_focus(CategoryManagerFocus::Details);
        self.normalize_category_manager_details_focus();
        self.status = status;
        Ok(())
    }

    fn toggle_selected_category_integer_mode(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let mut next = self
            .selected_category_numeric_format()
            .ok_or("No category")?;
        let was_integer = next.decimal_places == 0;
        next.decimal_places = if was_integer { 2 } else { 0 };
        let mode = if was_integer { "decimal" } else { "integer" };
        self.persist_selected_category_numeric_format(aglet, next, format!("Format: {mode} mode"))
    }

    fn toggle_selected_category_thousands_separator(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let mut next = self
            .selected_category_numeric_format()
            .ok_or("No category")?;
        next.use_thousands_separator = !next.use_thousands_separator;
        let state = if next.use_thousands_separator {
            "enabled"
        } else {
            "disabled"
        };
        self.persist_selected_category_numeric_format(
            aglet,
            next,
            format!("Thousands separator {state}"),
        )
    }

    fn start_category_manager_numeric_inline_edit(
        &mut self,
        field: CategoryManagerDetailsInlineField,
    ) -> TuiResult<()> {
        let current = self
            .selected_category_numeric_format()
            .ok_or("No category")?;
        let (focus, value, label) = match field {
            CategoryManagerDetailsInlineField::DecimalPlaces => {
                if current.decimal_places == 0 {
                    self.status = "Decimal places is disabled while Integer is enabled".to_string();
                    self.set_category_manager_details_focus(Field::Integer);
                    return Ok(());
                }
                (
                    Field::DecimalPlaces,
                    current.decimal_places.to_string(),
                    "decimal places",
                )
            }
            CategoryManagerDetailsInlineField::CurrencySymbol => (
                Field::CurrencySymbol,
                current.currency_symbol.unwrap_or_default(),
                "currency symbol",
            ),
        };
        self.set_category_manager_focus(CategoryManagerFocus::Details);
        self.set_category_manager_details_focus(focus);
        self.set_category_manager_details_inline_input(Some(CategoryManagerDetailsInlineInput {
            field,
            buffer: text_buffer::TextBuffer::new(value),
        }));
        self.status = format!("Editing {label}: Enter save, Esc cancel");
        Ok(())
    }

    fn save_category_manager_numeric_inline_edit(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(input) = self.category_manager_details_inline_input().cloned() else {
            return Ok(());
        };
        let mut next = self
            .selected_category_numeric_format()
            .ok_or("No category")?;
        let raw = input.buffer.trimmed();
        let status = match input.field {
            CategoryManagerDetailsInlineField::DecimalPlaces => {
                let Ok(parsed) = raw.parse::<u8>() else {
                    self.status = "Decimal places must be a non-negative integer".to_string();
                    return Ok(());
                };
                next.decimal_places = parsed;
                format!("Decimal places set to {parsed}")
            }
            CategoryManagerDetailsInlineField::CurrencySymbol => {
                next.currency_symbol = (!raw.is_empty()).then(|| raw.to_string());
                "Updated currency symbol".to_string()
            }
        };
        self.set_category_manager_details_inline_input(None);
        self.persist_selected_category_numeric_format(aglet, next, status)
    }

    /// Siblings of a category under `parent` (top level when `None`), in order.
    fn category_sibling_ids(&self, parent: Option<CategoryId>) -> Vec<CategoryId> {
        match parent {
            Some(parent_id) => self
                .categories
                .iter()
                .find(|c| c.id == parent_id)
                .map(|parent| parent.children.clone())
                .unwrap_or_default(),
            None => self
                .categories
                .iter()
                .filter(|c| c.parent.is_none())
                .map(|c| c.id)
                .collect(),
        }
    }

    /// Guards shared by the structural moves. Returns the selected category's
    /// id, name, and parent, or sets the status and returns `None`.
    fn structure_move_target(
        &mut self,
        reserved_status: &str,
    ) -> Option<(CategoryId, String, Option<CategoryId>)> {
        let status = if self
            .category_manager_filter_text()
            .is_some_and(|text| !text.trim().is_empty())
        {
            "Clear category filter before direct H/L/J/K moves or << / >> shifts"
        } else if self.selected_category_is_reserved() {
            reserved_status
        } else if self.selected_category_id().is_none() {
            "No selected category"
        } else if let Some(category) = self.selected_category() {
            return Some((category.id, category.name.clone(), category.parent));
        } else {
            "Selected category missing"
        };
        self.status = status.to_string();
        None
    }

    fn outdent_selected_category(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some((category_id, category_name, parent_id)) =
            self.structure_move_target("Reserved category structure is read-only")
        else {
            return Ok(());
        };
        let Some(parent_id) = parent_id else {
            self.status = format!("{category_name} is already at the top level");
            return Ok(());
        };
        let Some(parent) = self.categories.iter().find(|c| c.id == parent_id) else {
            self.status = "Outdent failed: parent category missing".to_string();
            return Ok(());
        };
        let new_parent_id = parent.parent;
        let target_siblings = self.category_sibling_ids(new_parent_id);
        let insert_index = target_siblings
            .iter()
            .position(|id| *id == parent_id)
            .map_or(target_siblings.len(), |idx| idx + 1);
        let new_parent_label = self.category_manager_parent_label(new_parent_id);
        let result =
            aglet.move_category_to_parent(category_id, new_parent_id, Some(insert_index))?;
        self.refresh_and_select(aglet, category_id)?;
        self.status = format!(
            "Outdented {} to {} (processed_items={}, affected_items={})",
            category_name, new_parent_label, result.processed_items, result.affected_items
        );
        Ok(())
    }

    fn indent_selected_category_under_previous_sibling(
        &mut self,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let Some((category_id, category_name, parent_id)) =
            self.structure_move_target("Reserved category structure is read-only")
        else {
            return Ok(());
        };
        let sibling_ids = self.category_sibling_ids(parent_id);
        let Some(idx) = sibling_ids.iter().position(|id| *id == category_id) else {
            self.status = "Indent failed: category not found among siblings".to_string();
            return Ok(());
        };
        if idx == 0 {
            self.status = format!("{category_name} has no previous sibling to indent under");
            return Ok(());
        }
        let new_parent_id = Some(sibling_ids[idx - 1]);
        let new_parent_label = self.category_manager_parent_label(new_parent_id);
        let result = aglet.move_category_to_parent(category_id, new_parent_id, None)?;
        self.refresh_and_select(aglet, category_id)?;
        self.status = format!(
            "Indented {} under {} (processed_items={}, affected_items={})",
            category_name, new_parent_label, result.processed_items, result.affected_items
        );
        Ok(())
    }

    fn reorder_selected_category_sibling(
        &mut self,
        delta: i32,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let Some((category_id, category_name, parent_id)) =
            self.structure_move_target("Reserved category order is read-only")
        else {
            return Ok(());
        };
        let sibling_ids = self.category_sibling_ids(parent_id);
        let Some(idx) = sibling_ids.iter().position(|id| *id == category_id) else {
            self.status = "Reorder failed: category not found among siblings".to_string();
            return Ok(());
        };
        let (edge, direction) = if delta < 0 {
            (idx == 0, ("first", "up"))
        } else {
            (idx + 1 >= sibling_ids.len(), ("last", "down"))
        };
        if edge {
            self.status = format!("{category_name} is already {} among siblings", direction.0);
            return Ok(());
        }
        aglet.move_category_within_parent(category_id, delta.signum())?;
        self.refresh_and_select(aglet, category_id)?;
        self.status = format!("Moved {category_name} {} among siblings", direction.1);
        Ok(())
    }

    pub(crate) fn handle_category_manager_inline_action_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let Some(action) = self.category_manager_inline_action().cloned() else {
            return Ok(false);
        };
        match (action, key.code) {
            (CategoryInlineAction::Rename { .. }, KeyCode::Esc) => {
                self.set_category_manager_inline_action(None);
                self.status = "Rename canceled".to_string();
            }
            (
                CategoryInlineAction::Rename {
                    category_id,
                    original_name,
                    buf,
                },
                KeyCode::Enter,
            ) => {
                let name = buf.trimmed().to_string();
                if name.is_empty() {
                    self.status = "Name cannot be empty".to_string();
                } else if is_reserved_category_name(&name)
                    && !original_name.eq_ignore_ascii_case(&name)
                {
                    self.status = format!(
                        "Cannot rename to reserved category '{}'. Use a different name.",
                        name
                    );
                } else if self.category_name_exists_elsewhere(&name, Some(category_id)) {
                    self.status = format!(
                        "Category '{}' already exists. Cannot rename duplicate.",
                        name
                    );
                } else {
                    self.apply_category_inline_rename(aglet, category_id, original_name, name)?;
                }
            }
            (
                CategoryInlineAction::Rename {
                    category_id,
                    original_name,
                    mut buf,
                },
                _,
            ) => {
                if buf.handle_key_event(key, false) {
                    self.set_category_manager_inline_action(Some(CategoryInlineAction::Rename {
                        category_id,
                        original_name,
                        buf,
                    }));
                }
            }
            (
                CategoryInlineAction::DeleteConfirm {
                    category_id,
                    category_name,
                },
                KeyCode::Char('y'),
            ) => {
                self.apply_category_inline_delete_confirm(aglet, category_id, category_name)?;
            }
            (CategoryInlineAction::DeleteConfirm { .. }, KeyCode::Esc) => {
                self.set_category_manager_inline_action(None);
                self.status = "Delete canceled".to_string();
            }
            (CategoryInlineAction::DeleteConfirm { .. }, _) => {}
        }
        Ok(true)
    }

    fn handle_workflow_setup_key(&mut self, key: KeyEvent, aglet: &Aglet<'_>) -> TuiResult<()> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('w') => {
                self.workflow_setup_open = false;
                self.settings.workflow_role_picker = None;
                self.status = "Workflow setup closed".to_string();
            }
            KeyCode::Down | KeyCode::Char('j') => self.workflow_setup_focus = 1,
            KeyCode::Up | KeyCode::Char('k') => self.workflow_setup_focus = 0,
            KeyCode::Char('x') => self.clear_workflow_role(aglet, self.workflow_setup_focus)?,
            KeyCode::Enter => self.open_workflow_role_picker_with_origin(
                self.workflow_setup_focus,
                WorkflowRolePickerOrigin::CategoryManager,
            ),
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn workflow_role_picker_row_indices(&self) -> Vec<usize> {
        self.category_rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.is_reserved && row.value_kind != CategoryValueKind::Numeric)
            .map(|(idx, _)| idx)
            .collect()
    }

    pub(crate) fn open_workflow_role_picker_with_origin(
        &mut self,
        role_index: usize,
        origin: WorkflowRolePickerOrigin,
    ) {
        let row_indices = self.workflow_role_picker_row_indices();
        if row_indices.is_empty() {
            self.status = "No eligible categories available for workflow roles".to_string();
            return;
        }
        let role = usize::from(role_index != 0);
        let row_index = workflow_role_id(&self.workflow_config, role)
            .and_then(|id| {
                row_indices
                    .iter()
                    .position(|idx| self.category_rows[*idx].id == id)
            })
            .unwrap_or(0);
        self.settings.workflow_role_picker = Some(WorkflowRolePickerState {
            role_index,
            row_index,
            origin,
            scroll_offset: ScrollCell::new(0),
        });
        self.status = format!(
            "{} picker: j/k select category, Enter assign, Esc back",
            WORKFLOW_ROLE_LABELS[role]
        );
    }

    pub(crate) fn handle_workflow_role_picker_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let visible_row_indices = self.workflow_role_picker_row_indices();
        let Some(picker) = self.settings.workflow_role_picker.clone() else {
            return Ok(true);
        };
        match key.code {
            KeyCode::Esc | KeyCode::Char('w') => {
                self.settings.workflow_role_picker = None;
                self.status = "Workflow category picker closed".to_string();
            }
            code @ (KeyCode::Down | KeyCode::Char('j') | KeyCode::Up | KeyCode::Char('k')) => {
                let delta = if matches!(code, KeyCode::Down | KeyCode::Char('j')) {
                    1
                } else {
                    -1
                };
                if let Some(active_picker) = self.settings.workflow_role_picker.as_mut() {
                    active_picker.row_index =
                        next_index_clamped(picker.row_index, visible_row_indices.len(), delta);
                }
            }
            KeyCode::Char('x') => {
                self.clear_workflow_role(aglet, picker.role_index)?;
                self.settings.workflow_role_picker = None;
            }
            KeyCode::Enter => {
                let Some(row) = visible_row_indices
                    .get(picker.row_index)
                    .and_then(|idx| self.category_rows.get(*idx))
                    .cloned()
                else {
                    self.status = "No category selected".to_string();
                    return Ok(true);
                };
                let preserved_selection = self.selected_category_id();
                if let Some(status) = self.workflow_setup_cross_role_conflict_status(
                    aglet,
                    picker.role_index,
                    row.id,
                )? {
                    self.status = status;
                    return Ok(true);
                }
                self.assign_workflow_role(aglet, picker.role_index, row.id, preserved_selection)?;
                self.settings.workflow_role_picker = None;
            }
            _ => {}
        }
        Ok(true)
    }

    fn clear_workflow_role(&mut self, aglet: &Aglet<'_>, role_index: usize) -> TuiResult<()> {
        let selected_category_id = self.selected_category_id();
        let role = usize::from(role_index != 0);
        let role_label = WORKFLOW_ROLE_LABELS[role];
        let mut workflow = self.workflow_config.clone();
        let Some(cleared_id) = workflow_role_slot(&mut workflow, role).take() else {
            self.status = format!("{role_label} is already unset");
            return Ok(());
        };
        let cleared_name = aglet.store().get_category(cleared_id)?.name;
        aglet.store().set_workflow_config(&workflow)?;
        self.refresh(aglet.store())?;
        if let Some(category_id) = selected_category_id {
            self.set_category_selection_by_id(category_id);
        }
        self.status = format!("Cleared {role_label} category ({cleared_name})");
        Ok(())
    }

    fn handle_classification_mode_picker_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let focus = self.settings.classification_mode_picker_focus;
        match key.code {
            KeyCode::Esc | KeyCode::Char('m') => {
                self.settings.classification_mode_picker_open = false;
                self.status = "Classification mode picker closed".to_string();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.settings.classification_mode_picker_focus = next_index_clamped(focus, 3, 1);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.settings.classification_mode_picker_focus = next_index_clamped(focus, 3, -1);
            }
            KeyCode::Enter => {
                let mode = modes::classification::literal_mode_from_index(focus);
                self.apply_category_manager_classification_mode(aglet, mode)?;
                self.settings.classification_mode_picker_open = false;
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn handle_category_manager_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        self.ensure_category_manager_session();
        if self.handle_category_manager_inline_action_key(key, aglet)? {
            return Ok(false);
        }
        if self.category_manager_discard_confirm() {
            self.handle_category_manager_discard_confirm_key(key, aglet)?;
            return Ok(false);
        }
        if self.settings.classification_mode_picker_open {
            self.handle_classification_mode_picker_key(key, aglet)?;
            return Ok(false);
        }
        if self.settings.workflow_role_picker.is_some() {
            self.handle_workflow_role_picker_key(key, aglet)?;
            return Ok(false);
        }
        if self.workflow_setup_open {
            self.handle_workflow_setup_key(key, aglet)?;
            return Ok(false);
        }
        if let Some(edit) = self.category_manager_condition_edit().cloned() {
            self.handle_condition_edit_key(key, aglet, &edit)?;
            return Ok(false);
        }
        if let Some(edit) = self.category_manager_action_edit().cloned() {
            self.handle_action_edit_key(key, aglet, &edit)?;
            return Ok(false);
        }
        if self.handle_category_manager_details_key(key, aglet)? {
            return Ok(false);
        }
        if self.category_manager_filter_editing() {
            match code {
                KeyCode::Char('/') => {
                    self.set_category_manager_focus(CategoryManagerFocus::Filter);
                    return Ok(false);
                }
                KeyCode::Esc
                | KeyCode::F(9)
                | KeyCode::Tab
                | KeyCode::BackTab
                | KeyCode::Down
                | KeyCode::Up => {
                    self.set_category_manager_filter_editing(false);
                }
                _ => {
                    if self
                        .category_manager_filter_mut()
                        .is_some_and(|filter| filter.handle_key_event(key, false))
                    {
                        self.rebuild_category_manager_visible_rows();
                        let count = self
                            .category_manager_visible_row_indices()
                            .map_or(0, <[usize]>::len);
                        self.status = if count == 0 {
                            "No categories match filter".to_string()
                        } else {
                            format!("Category filter active: {count} matches")
                        };
                        return Ok(false);
                    }
                }
            }
        }
        if !matches!(code, KeyCode::Char('<') | KeyCode::Char('>')) {
            self.set_category_manager_structure_move_prefix(None);
        }
        if self.category_manager_details_save_pending(key) {
            self.save_category_manager_dirty_details(aglet)?;
            return Ok(false);
        }
        let details_focused = self.category_manager_focus() == Some(CategoryManagerFocus::Details);
        match code {
            KeyCode::Tab => self.handle_category_manager_tab_navigation(false),
            KeyCode::BackTab => self.handle_category_manager_tab_navigation(true),
            KeyCode::Char('/') => {
                self.set_category_manager_focus(CategoryManagerFocus::Filter);
                self.set_category_manager_filter_editing(true);
                self.status = "Category filter: type to narrow list, Esc clears filter".to_string();
            }
            KeyCode::Esc | KeyCode::F(9) => {
                self.set_category_manager_filter_editing(false);
                if self
                    .category_manager_filter_text()
                    .is_some_and(|t| !t.trim().is_empty())
                {
                    if let Some(filter) = self.category_manager_filter_mut() {
                        filter.clear();
                    }
                    self.rebuild_category_manager_visible_rows();
                    self.set_category_manager_focus(CategoryManagerFocus::Tree);
                    self.status = "Category filter cleared".to_string();
                } else if self.category_manager_details_note_dirty()
                    || self.category_manager_details_also_match_dirty()
                {
                    self.set_category_manager_discard_confirm(true);
                    self.status =
                        "Save changes? y:save and close  n:discard  Esc:keep editing".to_string();
                } else {
                    self.close_category_manager_with_status("Category manager closed");
                }
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Up | KeyCode::Char('k') => {
                self.set_category_manager_filter_editing(false);
                self.save_category_manager_dirty_details(aglet)?;
                self.move_category_cursor(if matches!(code, KeyCode::Down | KeyCode::Char('j')) {
                    1
                } else {
                    -1
                });
            }
            // Structural moves are disabled while Details is focused.
            KeyCode::Char('H' | 'J' | 'K' | 'L' | '<' | '>') if details_focused => {
                self.set_category_manager_structure_move_prefix(None);
                return Ok(false);
            }
            KeyCode::Char('K') => self.reorder_selected_category_sibling(-1, aglet)?,
            KeyCode::Char('J') => self.reorder_selected_category_sibling(1, aglet)?,
            KeyCode::Char('H') => self.outdent_selected_category(aglet)?,
            KeyCode::Char('L') => self.indent_selected_category_under_previous_sibling(aglet)?,
            // `<<` outdents and `>>` indents: the first key arms, the second applies.
            KeyCode::Char(c @ ('<' | '>')) => {
                if self.category_manager_structure_move_prefix() == Some(c) {
                    self.set_category_manager_structure_move_prefix(None);
                    if c == '<' {
                        self.outdent_selected_category(aglet)?;
                    } else {
                        self.indent_selected_category_under_previous_sibling(aglet)?;
                    }
                } else {
                    self.set_category_manager_structure_move_prefix(Some(c));
                    let verb = if c == '<' { "outdent" } else { "indent" };
                    self.status = format!("Press {c} again to {verb} selected category ({c}{c})");
                }
            }
            KeyCode::Char('n') => {
                let selected_name = self.selected_category_row().map(|row| row.name.clone());
                let parent_id = self
                    .selected_category()
                    .and_then(|category| category.parent);
                let status = match selected_name {
                    Some(name) if parent_id.is_some() => {
                        let parent_label = self.category_manager_parent_label(parent_id);
                        format!("Create category at same level as {name} under {parent_label}")
                    }
                    Some(name) => format!("Create top-level category at same level as {name}"),
                    None => "Create top-level category".to_string(),
                };
                self.open_category_create_panel(parent_id, status);
            }
            KeyCode::Char('N') => {
                let selected_name = self.selected_category_row().map(|row| row.name.clone());
                let parent_id = if self.selected_category_is_numeric()
                    || self.selected_category_is_reserved()
                {
                    None
                } else {
                    self.selected_category_id()
                };
                let status = match selected_name {
                    Some(name) if parent_id.is_some() => {
                        format!("Create child category under {name}")
                    }
                    Some(name) => {
                        format!(
                            "{name} cannot have child categories here; creating top-level category"
                        )
                    }
                    None => "Create top-level category".to_string(),
                };
                self.open_category_create_panel(parent_id, status);
            }
            KeyCode::Char('r') => self.start_category_inline_rename(),
            KeyCode::Char(c @ ('e' | 'i' | 'g' | 'a')) => {
                let (field, label) = match c {
                    'e' => (Field::Exclusive, "Exclusive"),
                    'i' => (Field::AutoMatch, "Auto-match"),
                    'g' => (Field::MatchCategoryName, "Match-category-name"),
                    _ => (Field::Actionable, "Actionable"),
                };
                if self.selected_category_is_numeric() {
                    self.status = format!("{label} not applicable to numeric categories");
                } else {
                    self.toggle_selected_category_flag(aglet, field)?;
                }
            }
            KeyCode::Char('w') => {
                self.status =
                    "Workflow roles moved to Global Settings (return to Normal and use g s or F10)"
                        .to_string();
            }
            KeyCode::Char('m') => {
                self.status =
                    "Classification mode moved to Global Settings (return to Normal and use g s or F10)"
                        .to_string();
            }
            KeyCode::Enter => {
                self.set_category_manager_focus(CategoryManagerFocus::Details);
                self.status =
                    "Details pane focused: use j/k (or arrows) to select field, Enter/Space to edit/toggle"
                        .to_string();
            }
            KeyCode::Char('x') => self.start_category_inline_delete_confirm(),
            _ => {}
        }
        Ok(false)
    }

    fn apply_category_manager_classification_mode(
        &mut self,
        aglet: &Aglet<'_>,
        mode: LiteralClassificationMode,
    ) -> TuiResult<()> {
        let mut config = self.classification.ui.config.clone();
        config.literal_mode = mode;
        config.sync_enabled_flag();
        let selected_category_id = self.selected_category_id();
        let manager_focus = self.category_manager_focus();
        let details_focus = self.category_manager_details_focus();
        let mode_label = modes::classification::literal_mode_label(config.literal_mode);

        aglet.store().set_classification_config(&config)?;
        self.refresh(aglet.store())?;
        self.mode = Mode::CategoryManager;
        if let Some(category_id) = selected_category_id {
            self.set_category_selection_by_id(category_id);
        }
        if let Some(focus) = manager_focus {
            self.set_category_manager_focus(focus);
        }
        if let Some(focus) = details_focus {
            self.set_category_manager_details_focus(focus);
        }
        self.status = format!("Literal classification: {mode_label}");
        Ok(())
    }

    /// Toggles one of the selected category's boolean config flags.
    fn toggle_selected_category_flag(&mut self, aglet: &Aglet<'_>, field: Field) -> TuiResult<()> {
        if self.selected_category_is_reserved() {
            self.status = "Reserved category config is read-only".to_string();
            return Ok(());
        }
        let Some(category_id) = self.selected_category_id() else {
            self.status = "No selected category".to_string();
            return Ok(());
        };
        let mut category = aglet.store().get_category(category_id)?;
        let Some((flag, label)) = category_flag(&mut category, field) else {
            return Ok(());
        };
        *flag = !*flag;
        let on = *flag;
        let result = aglet.update_category(&category)?;
        self.refresh_and_select(aglet, category_id)?;
        self.status = format!(
            "{} {label}={on} (processed_items={}, affected_items={})",
            category.name, result.processed_items, result.affected_items
        );
        Ok(())
    }

    fn assign_workflow_role(
        &mut self,
        aglet: &Aglet<'_>,
        role_index: usize,
        category_id: CategoryId,
        selection_after: Option<CategoryId>,
    ) -> TuiResult<()> {
        let Some(row) = self.category_rows.iter().find(|row| row.id == category_id) else {
            self.status = "No selected category".to_string();
            return Ok(());
        };
        if row.is_reserved {
            self.status = "Reserved categories cannot be workflow roles".to_string();
            return Ok(());
        }
        if row.value_kind == CategoryValueKind::Numeric {
            self.status = "Workflow roles are not applicable to numeric categories".to_string();
            return Ok(());
        }

        let role = usize::from(role_index != 0);
        let (role_label, other_label) =
            (WORKFLOW_ROLE_LABELS[role], WORKFLOW_ROLE_LABELS[1 - role]);
        let name = aglet.store().get_category(category_id)?.name;
        let previous_id = workflow_role_id(&self.workflow_config, role);
        if previous_id == Some(category_id) {
            self.status = format!("{name} is already the {role_label} category");
            return Ok(());
        }
        if workflow_role_id(&self.workflow_config, 1 - role) == Some(category_id) {
            self.status = format!(
                "{name} is already the {other_label} category and cannot also be {role_label}"
            );
            return Ok(());
        }
        let previous_name = previous_id
            .and_then(|existing_id| aglet.store().get_category(existing_id).ok())
            .map(|existing| existing.name);

        let prep = self.prepare_category_for_workflow_role(category_id, aglet)?;
        let mut workflow = self.workflow_config.clone();
        *workflow_role_slot(&mut workflow, role) = Some(category_id);
        aglet.store().set_workflow_config(&workflow)?;
        self.refresh_and_select(aglet, selection_after.unwrap_or(category_id))?;
        let mut message = match previous_name {
            Some(previous) => {
                format!("{name} is now the {role_label} category (replaced {previous})")
            }
            None => format!("{name} is now the {role_label} category"),
        };
        if prep.auto_match_disabled {
            message.push_str("; Auto-match disabled for workflow role");
        }
        if prep.warn_other_derived_sources {
            message.push_str("; warning: profile rules/actions can still assign it");
        }
        self.status = message;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Condition and action editors. Both open as a list overlay; Enter/a open
    // a picker (or the date editor) on one entry.
    // -------------------------------------------------------------------------

    /// Rows offered by the condition and action pickers: every non-reserved
    /// category, as indices into `category_rows`.
    pub(crate) fn editor_picker_row_indices(&self) -> Vec<usize> {
        self.category_rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.is_reserved)
            .map(|(i, _)| i)
            .collect()
    }

    /// Picker cursor movement: returns the new `category_rows` index, if any.
    fn editor_picker_step(&self, picker_index: usize, code: KeyCode) -> Option<usize> {
        let indices = self.editor_picker_row_indices();
        let pos = indices
            .iter()
            .position(|&idx| idx == picker_index)
            .unwrap_or(0);
        match code {
            KeyCode::Char('j') | KeyCode::Down => indices
                .get((pos + 1).min(indices.len().saturating_sub(1)))
                .copied(),
            KeyCode::Char('k') | KeyCode::Up => indices.get(pos.saturating_sub(1)).copied(),
            _ => None,
        }
    }

    /// The row under the picker cursor (first eligible row if the cursor is off-list).
    fn editor_picker_row(&self, picker_index: usize) -> Option<CategoryListRow> {
        let indices = self.editor_picker_row_indices();
        let pos = indices
            .iter()
            .position(|&idx| idx == picker_index)
            .unwrap_or(0);
        indices
            .get(pos)
            .and_then(|idx| self.category_rows.get(*idx))
            .cloned()
    }

    /// Initial picker cursor: the first draft target if it is eligible.
    fn editor_picker_start(&self, first_target: Option<CategoryId>) -> usize {
        first_target
            .and_then(|id| {
                self.category_rows
                    .iter()
                    .position(|row| row.id == id && !row.is_reserved)
            })
            .unwrap_or_else(|| first_non_reserved_category_index(&self.category_rows))
    }

    fn open_condition_edit_list(&mut self) {
        if let Some(state) = &mut self.category_manager {
            state.condition_edit = Some(ConditionEditState {
                condition_index: None,
                draft_query: Query::default(),
                list_index: 0,
                picker_open: false,
                picker_index: 0,
                editor_kind: ConditionEditorKind::ProfilePicker,
                draft_date: DateConditionDraft::default(),
            });
        }
        self.condition_list_status();
    }

    fn condition_list_status(&mut self) {
        let mode = self
            .selected_category()
            .map(|category| condition_match_mode_label(category.condition_match_mode))
            .unwrap_or("ANY");
        self.status = format!("Conditions ({mode}): {CONDITION_LIST_HINTS}");
    }

    fn condition_picker_status(&mut self) {
        self.status =
            "Space:cycle  +/1:require  -/2:exclude  3:or  0:clear  Enter:save  Esc:cancel"
                .to_string();
    }

    fn condition_date_status(&mut self) {
        self.status =
            "Tab/Shift-Tab or Up/Down: field  Source/Match h/l: cycle  Enter:save  Esc:cancel"
                .to_string();
    }

    fn open_condition_edit_picker(&mut self, condition_index: Option<usize>) {
        // Load an existing condition's query.
        let draft = condition_index
            .and_then(|idx| self.selected_category()?.conditions.get(idx))
            .and_then(|condition| match condition {
                Condition::Profile { criteria } => Some(criteria.as_ref().clone()),
                _ => None,
            })
            .unwrap_or_default();
        let picker_index = self.editor_picker_start(
            draft
                .criteria
                .first()
                .map(|criterion| criterion.category_id),
        );
        if let Some(edit) = self.category_manager_condition_edit_mut() {
            edit.condition_index = condition_index;
            edit.draft_query = draft;
            edit.picker_open = true;
            edit.picker_index = picker_index;
            edit.editor_kind = ConditionEditorKind::ProfilePicker;
        }
        self.condition_picker_status();
    }

    fn open_condition_date_editor(&mut self, condition_index: Option<usize>) {
        let draft = condition_index
            .and_then(|idx| self.selected_category()?.conditions.get(idx))
            .and_then(date_draft_from_condition)
            .unwrap_or_default();
        if let Some(edit) = self.category_manager_condition_edit_mut() {
            edit.condition_index = condition_index;
            edit.picker_open = true;
            edit.editor_kind = ConditionEditorKind::DateEditor;
            edit.draft_date = draft;
        }
        self.condition_date_status();
    }

    /// Stores `condition` at `index` (or appends it), closes the picker, and
    /// reports with `hints` appended.
    fn save_condition(
        &mut self,
        aglet: &Aglet<'_>,
        index: Option<usize>,
        condition: Condition,
        hints: &str,
    ) -> TuiResult<()> {
        let Some(mut category) = self.selected_category().cloned() else {
            return Ok(());
        };
        match index {
            Some(idx) => {
                if let Some(slot) = category.conditions.get_mut(idx) {
                    *slot = condition;
                }
            }
            None => category.conditions.push(condition),
        }
        let result = aglet.update_category(&category)?;
        self.refresh_and_select(aglet, category.id)?;
        if let Some(edit) = self.category_manager_condition_edit_mut() {
            edit.picker_open = false;
        }
        let verb = if index.is_some() { "updated" } else { "added" };
        self.status = format!(
            "Condition {verb} (processed={}, affected={})  {hints}",
            result.processed_items, result.affected_items
        );
        Ok(())
    }

    fn save_condition_from_picker(
        &mut self,
        aglet: &Aglet<'_>,
        edit: &ConditionEditState,
    ) -> TuiResult<()> {
        if edit.draft_query.criteria.is_empty() {
            // Nothing to save — just close the picker
            self.cancel_condition_picker();
            return Ok(());
        }
        let condition = Condition::Profile {
            criteria: Box::new(edit.draft_query.clone()),
        };
        self.save_condition(aglet, edit.condition_index, condition, LIST_HINTS)
    }

    fn save_condition_from_date_editor(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(edit) = self.category_manager_condition_edit().cloned() else {
            return Ok(());
        };
        let draft = edit.draft_date;
        let category_name = self
            .selected_category_row()
            .map(|r| r.name.clone())
            .unwrap_or_default();
        let feedback = date_condition_draft_feedback(&draft, &category_name);
        if let Some(error) = feedback
            .messages
            .iter()
            .find(|message| message.severity == DateDraftMessageSeverity::Error)
        {
            self.status = error.text.clone();
            return Ok(());
        }

        let parse = |input: &text_buffer::TextBuffer, time: bool| {
            parse_draft_value(time, input.text()).map_err(TuiError::App)
        };
        let matcher = match draft.kind {
            DateConditionDraftKind::Range => DateMatcher::Range {
                from: parse(&draft.from_input, false)?,
                through: parse(&draft.through_input, false)?,
            },
            DateConditionDraftKind::Compare(op) => DateMatcher::Compare {
                op,
                value: parse(&draft.value_input, false)?,
            },
            DateConditionDraftKind::TodayAfter => DateMatcher::Range {
                from: parse(&draft.value_input, true)?,
                through: DateValueExpr::Today,
            },
            DateConditionDraftKind::TodayBefore => DateMatcher::Range {
                from: DateValueExpr::Today,
                through: parse(&draft.value_input, true)?,
            },
            DateConditionDraftKind::ThisAfternoon => DateMatcher::Range {
                from: DateValueExpr::TimeToday(default_afternoon_start()),
                through: DateValueExpr::Today,
            },
        };
        let condition = Condition::Date {
            source: draft.source,
            matcher,
        };
        self.save_condition(aglet, edit.condition_index, condition, CONDITION_LIST_HINTS)
    }

    fn cancel_condition_picker(&mut self) {
        let Some(edit) = self.category_manager_condition_edit_mut() else {
            return;
        };
        if edit.picker_open {
            edit.picker_open = false;
            self.condition_list_status();
        }
    }

    fn toggle_condition_match_mode(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(mut category) = self.selected_category().cloned() else {
            return Ok(());
        };
        category.condition_match_mode = match category.condition_match_mode {
            ConditionMatchMode::Any => ConditionMatchMode::All,
            ConditionMatchMode::All => ConditionMatchMode::Any,
        };
        let result = aglet.update_category(&category)?;
        self.refresh_and_select(aglet, category.id)?;
        self.status = format!(
            "{} rules now use {} matching (processed={}, affected={})",
            category.name,
            condition_match_mode_label(category.condition_match_mode),
            result.processed_items,
            result.affected_items
        );
        Ok(())
    }

    fn delete_condition_at_list_index(
        &mut self,
        aglet: &Aglet<'_>,
        list_index: usize,
    ) -> TuiResult<()> {
        let Some(mut category) = self.selected_category().cloned() else {
            return Ok(());
        };
        let condition_indices = editable_condition_indices(&category);
        let Some(&actual_index) = condition_indices.get(list_index) else {
            return Ok(());
        };
        category.conditions.remove(actual_index);
        let result = aglet.update_category(&category)?;
        self.refresh_and_select(aglet, category.id)?;

        // Keep list_index in bounds.
        let new_count = condition_indices.len() - 1;
        if let Some(edit) = self.category_manager_condition_edit_mut() {
            if edit.list_index >= new_count && new_count > 0 {
                edit.list_index = new_count - 1;
            }
        }
        self.status = format!(
            "Condition removed (processed={}, affected={})  {CONDITION_LIST_HINTS}",
            result.processed_items, result.affected_items
        );
        Ok(())
    }

    /// Sets (or with `None` clears) the picker row's criterion. Choosing the
    /// mode it already has clears it. A category cannot depend on itself.
    fn set_condition_picker_mode(&mut self, row: &CategoryListRow, mode: Option<CriterionMode>) {
        let Some(category_id) = self.selected_category_id() else {
            return;
        };
        let Some(edit) = self.category_manager_condition_edit_mut() else {
            return;
        };
        if mode.is_none() || mode == edit.draft_query.mode_for(row.id) {
            edit.draft_query.remove_criterion(row.id);
        } else if row.id == category_id {
            self.status = format!(
                "{} can't depend on itself  0:clear  Enter:save  Esc:cancel",
                row.name
            );
            return;
        } else if let Some(mode) = mode {
            edit.draft_query.set_criterion(mode, row.id);
        }
        self.condition_picker_status();
    }

    fn handle_condition_edit_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
        edit: &ConditionEditState,
    ) -> TuiResult<()> {
        match (edit.picker_open, &edit.editor_kind) {
            (false, _) => self.handle_condition_list_key(key, aglet, edit),
            (true, ConditionEditorKind::ProfilePicker) => {
                self.handle_condition_picker_key(key, aglet, edit)
            }
            (true, ConditionEditorKind::DateEditor) => self.handle_condition_date_key(key, aglet),
        }
    }

    fn handle_condition_list_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
        edit: &ConditionEditState,
    ) -> TuiResult<()> {
        let conditions: Vec<(usize, bool)> = self
            .selected_category()
            .map(|category| {
                editable_condition_indices(category)
                    .into_iter()
                    .map(|idx| {
                        (
                            idx,
                            matches!(category.conditions[idx], Condition::Date { .. }),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let count = conditions.len();
        match key.code {
            KeyCode::Esc => {
                if let Some(state) = &mut self.category_manager {
                    state.condition_edit = None;
                }
                self.status = DETAILS_FIELD_HINT.to_string();
            }
            KeyCode::Char('j') | KeyCode::Down if count > 0 => {
                if let Some(e) = self.category_manager_condition_edit_mut() {
                    e.list_index = (e.list_index + 1).min(count - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if let Some(e) = self.category_manager_condition_edit_mut() {
                    e.list_index = e.list_index.saturating_sub(1);
                }
            }
            KeyCode::Char('a' | 'A') => self.open_condition_edit_picker(None),
            KeyCode::Char('d' | 'D') => self.open_condition_date_editor(None),
            KeyCode::Char('m' | 'M') => self.toggle_condition_match_mode(aglet)?,
            KeyCode::Enter | KeyCode::Char(' ') => match conditions.get(edit.list_index) {
                Some(&(idx, true)) => self.open_condition_date_editor(Some(idx)),
                Some(&(idx, false)) => self.open_condition_edit_picker(Some(idx)),
                None => self.open_condition_edit_picker(None),
            },
            KeyCode::Char('x') if edit.list_index < count => {
                self.delete_condition_at_list_index(aglet, edit.list_index)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_condition_date_key(&mut self, key: KeyEvent, aglet: &Aglet<'_>) -> TuiResult<()> {
        let code = key.code;
        match code {
            KeyCode::Esc => {
                self.cancel_condition_picker();
                return Ok(());
            }
            KeyCode::Enter => {
                self.normalize_focused_date_condition_field();
                return self.save_condition_from_date_editor(aglet);
            }
            _ => {}
        }
        let Some(edit) = self.category_manager_condition_edit_mut() else {
            self.condition_date_status();
            return Ok(());
        };
        let draft = &mut edit.draft_date;
        // h/j/k/l and Space are text while a text field is focused.
        let typing = focused_date_input(draft).is_some();
        let field_step = match code {
            KeyCode::Down | KeyCode::Tab => Some(true),
            KeyCode::Up | KeyCode::BackTab => Some(false),
            KeyCode::Char('j') if !typing => Some(true),
            KeyCode::Char('k') if !typing => Some(false),
            _ => None,
        };
        let value_step = match code {
            KeyCode::Left | KeyCode::Char('h') if !typing => Some(false),
            KeyCode::Right | KeyCode::Char('l' | ' ') if !typing => Some(true),
            _ => None,
        };
        if let Some(forward) = field_step {
            self.normalize_focused_date_condition_field();
            if let Some(edit) = self.category_manager_condition_edit_mut() {
                edit.draft_date.field_focus = date_field_step(&edit.draft_date, forward);
            }
        } else if let Some(forward) = value_step {
            match draft.field_focus {
                DateConditionField::Source => {
                    let sources = [DateSource::When, DateSource::Entry, DateSource::Done];
                    draft.source = cycle(&sources, draft.source, forward);
                }
                DateConditionField::Match => cycle_date_match_mode(draft, forward),
                _ => {}
            }
        } else if let Some(input) = focused_date_input(draft) {
            input.handle_key_event(key, false);
        }
        self.condition_date_status();
        Ok(())
    }

    fn handle_condition_picker_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
        edit: &ConditionEditState,
    ) -> TuiResult<()> {
        let row = self.editor_picker_row(edit.picker_index);
        match key.code {
            code @ (KeyCode::Char('j' | 'k') | KeyCode::Down | KeyCode::Up) => {
                if let Some(index) = self.editor_picker_step(edit.picker_index, code) {
                    if let Some(e) = self.category_manager_condition_edit_mut() {
                        e.picker_index = index;
                    }
                }
            }
            KeyCode::Enter => self.save_condition_from_picker(aglet, edit)?,
            KeyCode::Esc => self.cancel_condition_picker(),
            KeyCode::Char(c @ (' ' | '1' | '+' | '2' | '-' | '3' | '0')) => {
                let Some(row) = row else {
                    return Ok(());
                };
                let mode = match c {
                    '1' | '+' => Some(CriterionMode::And),
                    '2' | '-' => Some(CriterionMode::Not),
                    '3' => Some(CriterionMode::Or),
                    '0' => None,
                    // Space cycles: none -> require -> exclude -> or -> none.
                    _ => match edit.draft_query.mode_for(row.id) {
                        None => Some(CriterionMode::And),
                        Some(CriterionMode::And) => Some(CriterionMode::Not),
                        Some(CriterionMode::Not) => Some(CriterionMode::Or),
                        Some(CriterionMode::Or) => None,
                    },
                };
                self.set_condition_picker_mode(&row, mode);
            }
            _ => {}
        }
        Ok(())
    }

    fn open_action_edit_list(&mut self) {
        if let Some(state) = &mut self.category_manager {
            state.action_edit = Some(ActionEditState {
                action_index: None,
                draft_kind: ActionEditKind::Assign,
                draft_targets: HashSet::new(),
                list_index: 0,
                picker_open: false,
                picker_index: 0,
            });
        }
        self.action_list_status();
    }

    fn action_list_status(&mut self) {
        self.status = format!("Actions: {LIST_HINTS}");
    }

    fn action_picker_status(&mut self) {
        self.status =
            "Space:toggle target  1:Assign  2:Remove  3:MarkDone  4:Delete  Enter:save  Esc:cancel"
                .to_string();
    }

    fn open_action_edit_picker(&mut self, action_index: Option<usize>) {
        let (draft_kind, draft_targets) =
            match action_index.and_then(|idx| self.selected_category()?.actions.get(idx)) {
                Some(Action::Assign { targets }) => (ActionEditKind::Assign, targets.clone()),
                Some(Action::Remove { targets }) => (ActionEditKind::Remove, targets.clone()),
                Some(Action::MarkDone) => (ActionEditKind::MarkDone, HashSet::new()),
                Some(Action::Delete) => (ActionEditKind::Delete, HashSet::new()),
                // Value-carrying actions are authored via the CLI; editing one
                // here starts a fresh Assign draft.
                Some(Action::AssignNumeric { .. } | Action::SetWhen { .. }) | None => {
                    (ActionEditKind::Assign, HashSet::new())
                }
            };
        let picker_index = self.editor_picker_start(draft_targets.iter().next().copied());
        if let Some(edit) = self.category_manager_action_edit_mut() {
            edit.action_index = action_index;
            edit.draft_kind = draft_kind;
            edit.draft_targets = draft_targets;
            edit.picker_open = true;
            edit.picker_index = picker_index;
        }
        self.action_picker_status();
    }

    fn save_action_from_picker(
        &mut self,
        aglet: &Aglet<'_>,
        edit: &ActionEditState,
    ) -> TuiResult<()> {
        let targets = edit.draft_targets.clone();
        if edit.draft_kind.takes_targets() && targets.is_empty() {
            self.cancel_action_picker();
            return Ok(());
        }
        let Some(category_id) = self.selected_category_id() else {
            return Ok(());
        };
        let new_action = match edit.draft_kind {
            ActionEditKind::Assign => Action::Assign { targets },
            ActionEditKind::Remove => Action::Remove { targets },
            ActionEditKind::MarkDone => Action::MarkDone,
            ActionEditKind::Delete => Action::Delete,
        };
        let save_result = match edit.action_index {
            Some(idx) => aglet.update_category_action(category_id, idx, new_action),
            None => aglet
                .add_category_action(category_id, new_action)
                .map(|(_, result)| result),
        };
        // Validation errors (e.g. Delete without allow_delete_action, set via
        // `category set-allow-delete`) surface in the status line.
        let result = match save_result {
            Ok(result) => result,
            Err(err) => {
                self.status = format!("Action not saved: {err}");
                return Ok(());
            }
        };
        self.refresh_and_select(aglet, category_id)?;
        if let Some(edit) = self.category_manager_action_edit_mut() {
            edit.picker_open = false;
        }
        let verb = if edit.action_index.is_some() {
            "updated"
        } else {
            "added"
        };
        self.status = format!(
            "Action {verb} (processed={}, affected={})  {LIST_HINTS}",
            result.processed_items, result.affected_items
        );
        if let Some(warning) = result.warnings.first() {
            self.status = format!("{}  Warning: {warning}", self.status);
        }
        Ok(())
    }

    fn cancel_action_picker(&mut self) {
        let Some(edit) = self.category_manager_action_edit_mut() else {
            return;
        };
        if edit.picker_open {
            edit.picker_open = false;
            self.action_list_status();
        }
    }

    fn delete_action_at_list_index(
        &mut self,
        aglet: &Aglet<'_>,
        list_index: usize,
    ) -> TuiResult<()> {
        let Some(category) = self.selected_category() else {
            return Ok(());
        };
        let (category_id, action_count) = (category.id, category.actions.len());
        if list_index >= action_count {
            return Ok(());
        }
        let (_, result) = aglet.remove_category_action(category_id, list_index)?;
        self.refresh_and_select(aglet, category_id)?;
        if let Some(edit) = self.category_manager_action_edit_mut() {
            if edit.list_index >= action_count && action_count > 0 {
                edit.list_index = action_count - 1;
            }
        }
        self.status = format!(
            "Action removed (processed={}, affected={})  {LIST_HINTS}",
            result.processed_items, result.affected_items
        );
        Ok(())
    }

    fn toggle_action_picker_target(&mut self, row: &CategoryListRow) {
        let Some(selected_category_id) = self.selected_category_id() else {
            return;
        };
        let Some(edit) = self.category_manager_action_edit_mut() else {
            return;
        };
        if row.id == selected_category_id {
            self.status = format!(
                "{} can't target itself  1:Assign  2:Remove  Enter:save  Esc:cancel",
                row.name
            );
            return;
        }
        if !edit.draft_targets.insert(row.id) {
            edit.draft_targets.remove(&row.id);
        }
        self.action_picker_status();
    }

    fn handle_action_edit_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
        edit: &ActionEditState,
    ) -> TuiResult<()> {
        if edit.picker_open {
            self.handle_action_picker_key(key, aglet, edit)
        } else {
            self.handle_action_list_key(key, aglet, edit)
        }
    }

    fn handle_action_list_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
        edit: &ActionEditState,
    ) -> TuiResult<()> {
        let count = self
            .selected_category()
            .map_or(0, |category| category.actions.len());
        match key.code {
            KeyCode::Esc => {
                if let Some(state) = &mut self.category_manager {
                    state.action_edit = None;
                }
                self.status = DETAILS_FIELD_HINT.to_string();
            }
            KeyCode::Char('j') | KeyCode::Down if count > 0 => {
                if let Some(e) = self.category_manager_action_edit_mut() {
                    e.list_index = (e.list_index + 1).min(count - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if let Some(e) = self.category_manager_action_edit_mut() {
                    e.list_index = e.list_index.saturating_sub(1);
                }
            }
            KeyCode::Char('a' | 'A') => self.open_action_edit_picker(None),
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.open_action_edit_picker((edit.list_index < count).then_some(edit.list_index));
            }
            KeyCode::Char('x' | 'd') if edit.list_index < count => {
                self.delete_action_at_list_index(aglet, edit.list_index)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_action_picker_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
        edit: &ActionEditState,
    ) -> TuiResult<()> {
        let kind = match key.code {
            code @ (KeyCode::Char('j' | 'k') | KeyCode::Down | KeyCode::Up) => {
                if let Some(index) = self.editor_picker_step(edit.picker_index, code) {
                    if let Some(e) = self.category_manager_action_edit_mut() {
                        e.picker_index = index;
                    }
                }
                return Ok(());
            }
            KeyCode::Char(' ') => {
                if let Some(row) = self.editor_picker_row(edit.picker_index) {
                    self.toggle_action_picker_target(&row);
                }
                return Ok(());
            }
            KeyCode::Enter => return self.save_action_from_picker(aglet, edit),
            KeyCode::Esc => {
                self.cancel_action_picker();
                return Ok(());
            }
            KeyCode::Char('1') => ActionEditKind::Assign,
            KeyCode::Char('2') => ActionEditKind::Remove,
            KeyCode::Char('3') => ActionEditKind::MarkDone,
            KeyCode::Char('4') => ActionEditKind::Delete,
            _ => return Ok(()),
        };
        if let Some(edit) = self.category_manager_action_edit_mut() {
            edit.draft_kind = kind;
        }
        self.action_picker_status();
        Ok(())
    }
}
