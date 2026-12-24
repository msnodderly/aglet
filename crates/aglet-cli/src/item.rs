//! Item commands: add, edit, show, list, search, export, delete, restore, and the claim workflow.

use crate::*;

pub(crate) fn cmd_add(
    aglet: &Aglet<'_>,
    text: String,
    note: Option<String>,
    when: Option<String>,
    categories: Vec<String>,
    values: Vec<String>,
) -> CliResult {
    if text.trim().is_empty() {
        return Err("text cannot be empty".into());
    }
    let hierarchy = aglet.store().get_hierarchy()?;
    let category_names: Vec<String> = hierarchy.iter().map(|c| c.name.clone()).collect();
    let unknown_hashtags = unknown_hashtag_tokens(&text, &category_names);
    let tags = resolve_tag_category_assignments(&hierarchy, &categories)?;
    let values = resolve_value_assignments(&hierarchy, &values)?;
    let parsed_when = when.as_deref().map(parse_when_datetime_input).transpose()?;

    let mut item = Item::new(text);
    item.note = note;
    let result = aglet.create_item_with(&item, SaveOptions::on(jiff::Zoned::now().date()))?;
    if let Some(explicit_when) = parsed_when {
        set_item_when(aglet, item.id, explicit_when)?;
    }
    apply_assignments(aglet, item.id, tags, values)?;

    print_saved(aglet.store(), "created", item.id)?;
    print_process_result(&result);
    if let Some(line) = unknown_hashtag_feedback_line(&unknown_hashtags) {
        println!("{line}");
    }
    Ok(())
}

/// Prints `{verb} {item_id}`, then `parsed_when=...` and `recurrence=...` when
/// the stored item has them.
fn print_saved(store: &Store, verb: &str, item_id: ItemId) -> CliResult {
    let item = store.get_item(item_id)?;
    println!("{verb} {item_id}");
    if let Some(line) = parsed_when_feedback_line(item.when_date) {
        println!("{line}");
    }
    if let Some(rule) = item.recurrence_rule {
        println!("recurrence={}", rule.display());
    }
    Ok(())
}

pub(crate) fn temporal_reevaluate_before_command(aglet: &Aglet<'_>) -> CliResult {
    if aglet.has_date_conditions()? {
        aglet.reevaluate_temporal_conditions()?;
    }
    Ok(())
}

pub(crate) fn read_note_from_stdin(reader: &mut impl Read) -> CliResult<String> {
    let mut input = String::new();
    reader
        .read_to_string(&mut input)
        .map_err(|e| format!("failed to read --note-stdin input: {e}"))?;
    Ok(input)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_edit(
    aglet: &Aglet<'_>,
    item_id_str: String,
    text: Option<String>,
    note: Option<String>,
    append_note: Option<String>,
    note_stdin: Option<String>,
    clear_note: bool,
    done: Option<bool>,
    when: Option<String>,
    clear_when: bool,
    recurrence: Option<String>,
    clear_recurrence: bool,
    categories: Vec<String>,
    values: Vec<String>,
) -> CliResult {
    let item_id = resolve_item_id(&item_id_str, aglet.store())?;
    let note_flags = [
        note.is_some(),
        append_note.is_some(),
        note_stdin.is_some(),
        clear_note,
    ];

    if text.is_none()
        && !note_flags.contains(&true)
        && done.is_none()
        && when.is_none()
        && !clear_when
        && recurrence.is_none()
        && !clear_recurrence
        && categories.is_empty()
        && values.is_empty()
    {
        return Err(
            "nothing to update\n\nUsage: aglet edit <ITEM_ID> [TEXT] [--note <NOTE>] [--append-note <TEXT>] [--note-stdin] [--clear-note] [--done <true|false>] [--when <DATE>] [--clear-when] [--recurrence <RULE>] [--clear-recurrence] [--category <NAME>] [--value <CATEGORY=VALUE>]\n\nExamples:\n  aglet edit <id> \"new text here\"\n  aglet edit <id> --note \"updated note\"\n  aglet edit <id> --append-note \"extra info\"\n  printf \"line one\\nline two\\n\" | aglet edit <id> --note-stdin\n  aglet edit <id> \"new text\" --note \"and note\"\n  aglet edit <id> --clear-note\n  aglet edit <id> --category Urgent --value Cost=300 --value Due=friday\n  aglet edit <id> --done true\n  aglet edit <id> --done false\n  aglet edit <id> --when 2026-02-20\n  aglet edit <id> --clear-when\n  aglet edit <id> --recurrence \"every friday\"\n  aglet edit <id> --clear-recurrence".into()
        );
    }
    if when.is_some() && clear_when {
        return Err("--when and --clear-when are mutually exclusive".into());
    }
    if note_flags.iter().filter(|flag| **flag).count() > 1 {
        return Err(
            "--note, --append-note, --note-stdin, and --clear-note are mutually exclusive".into(),
        );
    }
    let hierarchy = aglet.store().get_hierarchy()?;
    let tags = resolve_tag_category_assignments(&hierarchy, &categories)?;
    let numbers = resolve_value_assignments(&hierarchy, &values)?;

    if !tags.is_empty() || !numbers.is_empty() {
        apply_assignments(aglet, item_id, tags, numbers)?;
        print_saved(aglet.store(), "updated", item_id)?;
    }

    match done {
        Some(true) => println!("{}", mark_done(aglet, item_id)?),
        Some(false) => {
            aglet.mark_item_not_done(item_id)?;
            println!("marked not-done {item_id}");
        }
        None => {}
    }

    // The note flags are mutually exclusive, so at most one branch applies.
    let mut item = aglet.store().get_item(item_id)?;
    let note_stdin = note_stdin.filter(|value| !value.is_empty());
    if text.is_some()
        || note.is_some()
        || append_note.is_some()
        || note_stdin.is_some()
        || clear_note
    {
        if let Some(new_text) = text {
            if new_text.is_empty() {
                return Err("text cannot be empty".into());
            }
            item.text = new_text;
        }
        if clear_note {
            item.note = None;
        } else if let Some(new_note) = note {
            item.note = Some(new_note).filter(|note| !note.is_empty());
        } else if let Some(new_note) = note_stdin {
            item.note = Some(new_note);
        } else if let Some(extra) = append_note.filter(|extra| !extra.is_empty()) {
            item.note = Some(match item.note {
                Some(existing) => format!("{existing}\n{extra}"),
                None => extra,
            });
        }
        item.modified_at = jiff::Timestamp::now();
        aglet.update_item_with(&item, SaveOptions::on(jiff::Zoned::now().date()))?;
        print_saved(aglet.store(), "updated", item_id)?;
    }

    if let Some(explicit_when) = when {
        set_item_when(aglet, item_id, parse_when_datetime_input(&explicit_when)?)?;
        print_saved(aglet.store(), "updated", item_id)?;
    } else if clear_when {
        let origin = Some("manual:cli.when-clear".to_string());
        let repeats = aglet.store().get_item(item_id)?.recurrence_rule.is_some();
        aglet.transaction(|| {
            aglet.set_item_when_date(item_id, None, origin)?;
            // Without a date there is nothing to repeat from.
            aglet.set_item_recurrence_rule(item_id, None)
        })?;
        println!("updated {item_id}");
        if repeats && recurrence.is_none() && !clear_recurrence {
            println!("cleared recurrence");
        }
    }

    if recurrence.is_some() && clear_recurrence {
        return Err("--recurrence and --clear-recurrence are mutually exclusive".into());
    }
    if recurrence.is_none() && !clear_recurrence {
        return Ok(());
    }
    let rule = recurrence
        .map(|text| parse_recurrence_rule(&text))
        .transpose()?;
    let mut item = aglet.store().get_item(item_id)?;
    item.recurrence_rule = rule.clone();
    item.modified_at = jiff::Timestamp::now();
    aglet.store().update_item(&item)?;
    match rule {
        Some(rule) => println!("set recurrence: {}", rule.display()),
        None => println!("cleared recurrence"),
    }
    Ok(())
}

/// Marks an item done and describes that, with the next one if it repeats.
fn mark_done(aglet: &Aglet<'_>, item_id: ItemId) -> CliResult<String> {
    let Some(successor_id) = aglet.mark_item_done(item_id)?.successor_item_id else {
        return Ok(format!("marked done {item_id}"));
    };
    let successor = aglet.store().get_item(successor_id)?;
    let when = successor
        .when_date
        .map_or("-".to_string(), |dt| dt.to_string());
    Ok(format!(
        "marked done {item_id}; successor created: {successor_id} (when: {when})"
    ))
}

/// Marks all the items done, or none if one of them cannot be.
pub(crate) fn cmd_done(aglet: &Aglet<'_>, item_id_strs: Vec<String>) -> CliResult {
    let mut item_ids: Vec<ItemId> = Vec::new();
    for item_id_str in &item_id_strs {
        let item_id = resolve_item_id(item_id_str, aglet.store())?;
        if !item_ids.contains(&item_id) {
            item_ids.push(item_id);
        }
    }
    let lines = aglet
        .store()
        .with_immediate_transaction(|store| -> CliResult<Vec<String>> {
            item_ids
                .into_iter()
                .map(|item_id| {
                    let item = store.get_item(item_id)?;
                    if item.is_done {
                        return Ok(format!("already done {item_id}"));
                    }
                    mark_done(aglet, item_id).map_err(|err| {
                        format!("nothing marked done; '{}': {err}", item.text).into()
                    })
                })
                .collect()
        })?;
    println!("{}", lines.join("\n"));
    Ok(())
}

fn parse_recurrence_rule(text: &str) -> CliResult<RecurrenceRule> {
    let parser = BasicDateParser::default();
    match parser.parse_with_recurrence(text, jiff::Zoned::now().date()) {
        Some(aglet_core::dates::DateParseResult::Recurring { rule, .. }) => Ok(rule),
        _ => Err(format!(
            "unrecognized recurrence pattern: \"{text}\"\n\nExamples: daily, weekly, every friday, every 2 weeks, monthly on the 15th"
        ).into()),
    }
}

pub(crate) fn cmd_show(store: &Store, item_id_str: String) -> CliResult {
    let item_id = resolve_item_id(&item_id_str, store)?;
    let item = store.get_item(item_id)?;
    let categories = store.get_hierarchy()?;
    let category_names = category_name_map(&categories);

    let when = item.when_date.map_or("-".to_string(), |dt| dt.to_string());
    println!("id:         {}", item.id);
    println!("text:       {}", item.text);
    println!("status:     {}", item.status_label());
    println!("when:       {when}");
    println!("created_at: {}", item.created_at);
    println!("modified_at: {}", item.modified_at);
    if let Some(done_date) = item.done_date {
        println!("done_date:  {done_date}");
    }
    if let Some(rule) = &item.recurrence_rule {
        println!("recurrence: {}", rule.display());
    }
    if let Some(series_id) = item.recurrence_series_id {
        println!("series_id:  {series_id}");
    }
    if let Some(parent_id) = item.recurrence_parent_item_id {
        println!("parent_id:  {parent_id}");
    }
    if let Some(note) = &item.note {
        println!("note:       {note}");
    }

    if item.assignments.is_empty() {
        println!("assignments: (none)");
    } else {
        println!("assignments:");
    }
    let mut rows: Vec<_> = item
        .assignments
        .iter()
        .map(|(id, assignment)| {
            let name = category_names.get(id).cloned();
            (name.unwrap_or_else(|| id.to_string()), id, assignment)
        })
        .collect();
    rows.sort_by_key(|(name, _, _)| name.to_ascii_lowercase());
    for (name, category_id, assignment) in rows {
        let origin = assignment.origin.as_deref().unwrap_or("-");
        let value_suffix = match assignment.value() {
            Some(CategoryValue::Number(number)) => {
                let category = categories.iter().find(|c| c.id == *category_id);
                let format = category.and_then(|c| c.numeric_format.as_ref());
                let cell = aglet_core::numeric_format::format_numeric_cell(Some(number), format);
                format!(" = {cell}")
            }
            Some(date) => format!(" = {date}"),
            None => String::new(),
        };
        println!(
            "  {name}{value_suffix} | {:?} | {origin}",
            assignment.source()
        );
        if let Some(explanation) = assignment.recorded_explanation() {
            println!("    {}", explanation.summary());
        }
    }

    for line in item_link_section_lines(store, item.id)? {
        println!("{line}");
    }
    Ok(())
}

pub(crate) fn resolved_workflow_or_err(
    store: &Store,
) -> CliResult<aglet_core::workflow::ResolvedWorkflowConfig> {
    resolve_workflow_config(store)?.ok_or_else(|| workflow_setup_error_message().into())
}

/// Resolves the item and the name of the workflow's claim category.
fn claim_target(store: &Store, item_id_str: &str) -> CliResult<(ItemId, String)> {
    let item_id = resolve_item_id(item_id_str, store)?;
    let workflow = resolved_workflow_or_err(store)?;
    Ok((
        item_id,
        store.get_category(workflow.claim_category_id)?.name,
    ))
}

pub(crate) fn cmd_claim(aglet: &Aglet<'_>, store: &Store, item_id_str: String) -> CliResult {
    let (item_id, claim_category) = claim_target(store, &item_id_str)?;
    let result = aglet.claim_item_workflow(item_id)?;
    println!("claimed item {item_id} to category {claim_category}");
    print_process_result(&result);
    Ok(())
}

pub(crate) fn cmd_release(aglet: &Aglet<'_>, store: &Store, item_id_str: String) -> CliResult {
    let (item_id, claim_category) = claim_target(store, &item_id_str)?;
    let result = aglet.release_item_claim(item_id)?;
    println!("released item {item_id} from category {claim_category}");
    print_process_result(&result);
    Ok(())
}

/// Prints the Ready Queue: claimable items in the workflow's ready view.
pub(crate) fn cmd_ready(
    store: &Store,
    sort_args: Vec<String>,
    output_format: OutputFormatArg,
    table_style: TableStyle,
) -> CliResult {
    let workflow = resolved_workflow_or_err(store)?;
    let view = build_ready_queue_view(store, workflow)?;
    let categories = store.get_hierarchy()?;
    let category_names = category_name_map(&categories);
    let mut items = store.list_items()?;
    let claimable_ids = claimable_item_ids(store, &items, workflow)?;
    items.retain(|item| claimable_ids.contains(&item.id));
    let sort_keys = parse_sort_specs(&sort_args, &categories)?;
    print_items_for_view(
        &view,
        &items,
        &categories,
        &category_names,
        &sort_keys,
        output_format,
        &HashSet::new(),
        table_style,
    )
}

pub(crate) fn parsed_when_feedback_line(when_date: Option<DateTime>) -> Option<String> {
    when_date.map(|when| format!("parsed_when={when}"))
}

pub(crate) fn unknown_hashtag_feedback_line(unknown_hashtags: &[String]) -> Option<String> {
    let tags = unknown_hashtags.join(",");
    (!unknown_hashtags.is_empty()).then(|| format!("warning: unknown_hashtags={tags}"))
}

pub(crate) struct ListFilters {
    pub(crate) all_categories: Vec<String>,
    pub(crate) any_categories: Vec<String>,
    pub(crate) exclude_categories: Vec<String>,
    /// `Some(true)` keeps only blocked items, `Some(false)` only unblocked.
    pub(crate) dependency_state_filter: Option<bool>,
    pub(crate) value_eq: Vec<String>,
    pub(crate) value_in: Vec<String>,
    pub(crate) value_max: Vec<String>,
    pub(crate) include_done: bool,
}

/// Maps the `--blocked` / `--not-blocked` flags to a dependency-state filter.
pub(crate) fn dependency_state_filter_from_flags(blocked: bool, not_blocked: bool) -> Option<bool> {
    (blocked || not_blocked).then_some(blocked)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NumericPredicate {
    Eq(Decimal),
    In(Vec<Decimal>),
    Max(Decimal),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NumericFilter {
    pub(crate) category_id: CategoryId,
    pub(crate) category_name: String,
    pub(crate) predicate: NumericPredicate,
}

pub(crate) fn table_style_from_verbose(verbose: bool) -> TableStyle {
    if verbose {
        TableStyle::Verbose
    } else {
        TableStyle::Compact
    }
}

pub(crate) fn cmd_list(
    store: &Store,
    view_name: Option<String>,
    filters: ListFilters,
    sort_args: Vec<String>,
    output_format: OutputFormatArg,
    table_style: TableStyle,
) -> CliResult {
    let mut items = store.list_items()?;
    let blocked_item_ids = blocked_item_ids(store, &items)?;
    if !filters.include_done {
        items.retain(|item| !item.is_done);
    }

    let categories = store.get_hierarchy()?;
    let category_names = category_name_map(&categories);
    let sort_keys = parse_sort_specs(&sort_args, &categories)?;
    let numeric_filters = build_numeric_filters(&categories, &filters)?;
    let ids = |names: &[String]| -> CliResult<Vec<CategoryId>> {
        names
            .iter()
            .map(|name| category_id_by_name(&categories, name))
            .collect()
    };
    if !filters.all_categories.is_empty() {
        retain_items_with_all_categories(&mut items, &ids(&filters.all_categories)?);
    }
    if !filters.any_categories.is_empty() {
        retain_items_with_any_categories(&mut items, &ids(&filters.any_categories)?);
    }
    if !filters.exclude_categories.is_empty() {
        reject_items_with_any_categories(&mut items, &ids(&filters.exclude_categories)?);
    }
    retain_items_matching_numeric_filters(&mut items, &numeric_filters);
    if let Some(blocked) = filters.dependency_state_filter {
        retain_items_by_dependency_state(store, &mut items, blocked)?;
    }

    let view = match view_name {
        Some(view_name) => Some(view_by_name(store, &view_name)?),
        None => {
            let views = store.list_views()?;
            views
                .iter()
                .find(|v| v.name.eq_ignore_ascii_case(DEFAULT_VIEW_NAME))
                .cloned()
                .or_else(|| views.into_iter().next())
        }
    };
    let Some(view) = view else {
        return print_items(
            &items,
            &category_names,
            &sort_keys,
            &categories,
            output_format,
            table_style,
        );
    };
    if view.name.eq_ignore_ascii_case(READY_QUEUE_VIEW_NAME) {
        if let Some(workflow) = resolve_workflow_config(store)? {
            let claimable = claimable_item_ids(store, &items, workflow)?;
            items.retain(|item| claimable.contains(&item.id));
        }
    }
    print_items_for_view(
        &view,
        &items,
        &categories,
        &category_names,
        &sort_keys,
        output_format,
        &blocked_item_ids,
        table_style,
    )
}

pub(crate) fn retain_items_with_all_categories(items: &mut Vec<Item>, category_ids: &[CategoryId]) {
    items.retain(|item| {
        category_ids
            .iter()
            .all(|id| item.assignments.contains_key(id))
    });
}

pub(crate) fn retain_items_with_any_categories(items: &mut Vec<Item>, category_ids: &[CategoryId]) {
    items.retain(|item| {
        category_ids
            .iter()
            .any(|id| item.assignments.contains_key(id))
    });
}

pub(crate) fn reject_items_with_any_categories(items: &mut Vec<Item>, category_ids: &[CategoryId]) {
    items.retain(|item| {
        !category_ids
            .iter()
            .any(|id| item.assignments.contains_key(id))
    });
}

pub(crate) fn build_numeric_filters(
    categories: &[Category],
    filters: &ListFilters,
) -> CliResult<Vec<NumericFilter>> {
    let mut out = Vec::new();
    for (flag_name, args) in [
        ("--value-eq", &filters.value_eq),
        ("--value-in", &filters.value_in),
        ("--value-max", &filters.value_max),
    ] {
        for (category_name, value) in parse_arg_pairs(args, flag_name)? {
            let category = category_by_name(categories, &category_name)?;
            if category.value_kind != CategoryValueKind::Numeric {
                return Err(format!(
                    "category '{}' is not Numeric; numeric value filters require a Numeric category",
                    category.name
                )
                .into());
            }
            let predicate = match flag_name {
                "--value-eq" => NumericPredicate::Eq(parse_decimal_value(&value)?),
                "--value-in" => NumericPredicate::In(parse_csv_decimals(&value, &category.name)?),
                _ => NumericPredicate::Max(parse_decimal_value(&value)?),
            };
            out.push(NumericFilter {
                category_id: category.id,
                category_name: category.name.clone(),
                predicate,
            });
        }
    }
    Ok(out)
}

pub(crate) fn parse_arg_pairs(
    args: &[String],
    flag_name: &str,
) -> CliResult<Vec<(String, String)>> {
    let (pairs, remainder) = args.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(format!(
            "invalid {flag_name} arguments: expected repeated <CATEGORY> <VALUE> pairs"
        )
        .into());
    }
    Ok(pairs
        .iter()
        .map(|[category, value]| (category.clone(), value.clone()))
        .collect())
}

pub(crate) fn parse_csv_decimals(input: &str, category_name: &str) -> CliResult<Vec<Decimal>> {
    input
        .split(',')
        .map(|token| match token.trim() {
            "" => Err(format!(
                "invalid --value-in for category '{category_name}': empty value in CSV list"
            )
            .into()),
            trimmed => parse_decimal_value(trimmed),
        })
        .collect()
}

pub(crate) fn retain_items_matching_numeric_filters(
    items: &mut Vec<Item>,
    numeric_filters: &[NumericFilter],
) {
    items.retain(|item| {
        numeric_filters.iter().all(|filter| {
            let assignment = item.assignments.get(&filter.category_id);
            let Some(value) = assignment.and_then(|assignment| assignment.numeric_value) else {
                return false;
            };
            match &filter.predicate {
                NumericPredicate::Eq(expected) => value == *expected,
                NumericPredicate::In(allowed) => allowed.contains(&value),
                NumericPredicate::Max(max_value) => value <= *max_value,
            }
        })
    });
}

pub(crate) fn cmd_search(
    store: &Store,
    query: String,
    output_format: OutputFormatArg,
    dependency_state_filter: Option<bool>,
    include_done: bool,
    table_style: TableStyle,
) -> CliResult {
    let mut items = store.list_items()?;
    if !include_done {
        items.retain(|item| !item.is_done);
    }
    let categories = store.get_hierarchy()?;
    let category_names = category_name_map(&categories);

    let query = Query {
        text_search: Some(query),
        ..Query::default()
    };
    let matches = evaluate_query(&query, &items, jiff::Zoned::now().date());
    let mut matched_items: Vec<Item> = matches.into_iter().cloned().collect();
    if let Some(blocked) = dependency_state_filter {
        retain_items_by_dependency_state(store, &mut matched_items, blocked)?;
    }
    print_items(
        &matched_items,
        &category_names,
        &[],
        &categories,
        output_format,
        table_style,
    )
}

pub(crate) fn cmd_export(
    store: &Store,
    view_name: Option<String>,
    include_links: bool,
) -> CliResult {
    let body = build_markdown_export(store, view_name.as_deref(), include_links)?;
    write_stdout_allow_broken_pipe(&body)
}

pub(crate) fn write_stdout_allow_broken_pipe(body: &str) -> CliResult {
    write_output_allow_broken_pipe(&mut io::stdout().lock(), body)
}

pub(crate) fn write_output_allow_broken_pipe<W: Write>(writer: &mut W, body: &str) -> CliResult {
    match writer
        .write_all(body.as_bytes())
        .and_then(|_| writer.flush())
    {
        Err(err) if err.kind() != io::ErrorKind::BrokenPipe => {
            Err(format!("failed writing to stdout: {err}").into())
        }
        _ => Ok(()),
    }
}

pub(crate) fn cmd_delete(aglet: &Aglet<'_>, item_id_str: String) -> CliResult {
    let item_id = resolve_item_id(&item_id_str, aglet.store())?;
    aglet.delete_item(item_id, "user:cli")?;
    println!("deleted {item_id}");
    Ok(())
}

pub(crate) fn cmd_deleted(store: &Store) -> CliResult {
    let deleted = store.list_deleted_items()?;
    if deleted.is_empty() {
        println!("no deleted items");
    }
    for entry in deleted {
        println!(
            "{} | item={} | deleted_at={} | by={} | {}",
            entry.id, entry.item_id, entry.deleted_at, entry.deleted_by, entry.text
        );
    }
    Ok(())
}

pub(crate) fn cmd_restore(aglet: &Aglet<'_>, log_id_str: String) -> CliResult {
    let log_id = Uuid::parse_str(&log_id_str).map_err(|e| format!("invalid log id: {e}"))?;
    let restored = aglet.restore_deleted_item(log_id)?;
    println!("restored item {}", restored.item_id);
    if restored.missing_links > 0 {
        println!("links not restored: {}", restored.missing_links);
    }
    Ok(())
}
