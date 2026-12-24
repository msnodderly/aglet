//! Shared lookups and argument parsing used by several commands.

use crate::*;

pub(crate) fn resolve_item_id(input: &str, store: &Store) -> CliResult<ItemId> {
    // Try full UUID parse first
    if let Ok(id) = ItemId::parse_str(input) {
        return Ok(id);
    }
    // Fall back to prefix resolution
    Ok(store.resolve_item_prefix(input)?)
}

pub(crate) fn print_warnings(warnings: &[String]) {
    for warning in warnings {
        eprintln!("warning: {warning}");
    }
}

/// Prints `new_assignments=N` when processing added categories, then any
/// warnings.
pub(crate) fn print_process_result(result: &aglet_core::engine::ProcessItemResult) {
    if !result.new_assignments.is_empty() {
        println!("new_assignments={}", result.new_assignments.len());
    }
    print_warnings(&result.warnings);
}

/// The `processed_items=N, affected_items=M` tail of bulk-update messages.
pub(crate) fn bulk_counts(result: &aglet_core::engine::EvaluateAllItemsResult) -> String {
    let (processed, affected) = (result.processed_items, result.affected_items);
    format!("processed_items={processed}, affected_items={affected}")
}

pub(crate) fn describe_category_action(
    action: &Action,
    category_names: &HashMap<CategoryId, String>,
) -> String {
    if let Action::SetWhen { value } = action {
        return format!("SetWhen {}", render_date_value_expr(value));
    }
    let Some(targets) = action.category_targets() else {
        return action.kind_label().to_string();
    };
    let mut names: Vec<&str> = targets
        .iter()
        .map(|id| category_names.get(id).map_or("(deleted)", String::as_str))
        .collect();
    names.sort();
    format!("{} [{}]", action.kind_label(), names.join(", "))
}

pub(crate) fn indexed_category_action_row(
    index: usize,
    action: &Action,
    category_names: &HashMap<CategoryId, String>,
) -> String {
    let description = describe_category_action(action, category_names);
    format!("{}. {description}", index + 1)
}

/// `category not found: Hgih. Did you mean "High"?`: the closest of `names` to
/// `wanted`, if one is close.
fn not_found_message<'a>(kind: &str, wanted: &str, names: impl Iterator<Item = &'a str>) -> String {
    /// clap uses the same measure and limit for mistyped commands.
    const CLOSE: f64 = 0.7;
    let score = |name: &str| strsim::jaro(&name.to_lowercase(), &wanted.to_lowercase());
    let closest = names
        .map(|name| (score(name), name))
        .filter(|(score, _)| *score > CLOSE)
        .max_by(|(a, _), (b, _)| a.total_cmp(b));
    match closest {
        Some((_, name)) => format!("{kind} not found: {wanted}. Did you mean \"{name}\"?"),
        None => format!("{kind} not found: {wanted}"),
    }
}

pub(crate) fn category_by_name<'a>(
    categories: &'a [Category],
    name: &str,
) -> CliResult<&'a Category> {
    categories
        .iter()
        .find(|category| category.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| {
            let names = categories.iter().map(|category| category.name.as_str());
            not_found_message("category", name, names).into()
        })
}

pub(crate) fn category_id_by_name(categories: &[Category], name: &str) -> CliResult<CategoryId> {
    Ok(category_by_name(categories, name)?.id)
}

/// `when`, `entry`, `done`, or the name of a Date category.
pub(crate) fn date_source_by_name(categories: &[Category], name: &str) -> CliResult<DateSource> {
    let is_named = |source: &DateSource| {
        let built_in = source.built_in_name();
        built_in.is_some_and(|built_in| built_in.eq_ignore_ascii_case(name))
    };
    if let Some(source) = DateSource::BUILT_IN.into_iter().find(is_named) {
        return Ok(source);
    }
    let category = category_by_name(categories, name)?;
    if category.value_kind != CategoryValueKind::Date {
        let name = &category.name;
        return Err(format!(
            "category '{name}' has no dates; use when, entry, done, or a category of type date"
        )
        .into());
    }
    Ok(DateSource::Category(category.id))
}

pub(crate) fn names_to_category_ids(
    categories: &[Category],
    names: &[String],
) -> CliResult<HashSet<CategoryId>> {
    names
        .iter()
        .map(|name| category_id_by_name(categories, name))
        .collect()
}

pub(crate) fn view_by_name(store: &Store, name: &str) -> CliResult<View> {
    if name.eq_ignore_ascii_case(READY_QUEUE_VIEW_NAME) {
        let workflow = resolved_workflow_or_err(store)?;
        return Ok(build_ready_queue_view(store, workflow)?);
    }
    let views = store.list_views()?;
    views
        .iter()
        .find(|view| view.name.eq_ignore_ascii_case(name))
        .cloned()
        .ok_or_else(|| {
            let names = views.iter().map(|view| view.name.as_str());
            not_found_message("view", name, names).into()
        })
}

pub(crate) fn duplicate_category_create_error(
    requested_name: &str,
    requested_parent: Option<&str>,
    existing_id: Option<CategoryId>,
) -> String {
    let parent_context = requested_parent
        .map(|parent| format!(" under parent \"{parent}\""))
        .unwrap_or_default();
    let id_fragment = existing_id
        .map(|id| format!(" (existing id: {id})"))
        .unwrap_or_default();

    format!(
        "category \"{requested_name}\" already exists{id_fragment}. Category names are global across the database, so it cannot be created{parent_context}. Use `aglet category assign <item-id> \"{requested_name}\"` to assign items to the existing category."
    )
}

pub(crate) fn parse_decimal_value(input: &str) -> CliResult<Decimal> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("value cannot be empty".into());
    }
    let normalized = trimmed.replace(',', "");
    normalized
        .parse::<Decimal>()
        .map_err(|e| format!("invalid decimal value '{input}': {e}").into())
}

/// The date that `--when` or a CSV date column names, and its repeat if any.
pub(crate) fn parse_when_datetime_input(
    input: &str,
) -> CliResult<(DateTime, Option<RecurrenceRule>)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("date/time cannot be empty".into());
    }

    aglet_core::dates::parse_when(trimmed, jiff::Zoned::now().date()).ok_or_else(|| {
        format!(
            "could not parse date/time from '{trimmed}'. Supported: today/tomorrow/yesterday, this|next <weekday>, in 2 weeks, month day[, year], YYYY-MM-DD, YYYYMMDD, M/D/YY (+ optional time like 'at 3pm'), or a repeat such as 'every friday'."
        )
        .into()
    })
}

/// Sets the item's date, and its repeat when the date names one.
pub(crate) fn set_item_when(
    aglet: &Aglet<'_>,
    item_id: ItemId,
    (when, rule): (DateTime, Option<RecurrenceRule>),
) -> CliResult {
    aglet.set_item_when_date(item_id, Some(when), Some("manual:cli.when".to_string()))?;
    if rule.is_some() {
        aglet.set_item_recurrence_rule(item_id, rule)?;
    }
    Ok(())
}

/// Resolves `--category` names to `(id, name)` tag assignments, skipping
/// repeats and rejecting categories that need a value.
pub(crate) fn resolve_tag_category_assignments(
    categories: &[Category],
    names: &[String],
) -> CliResult<Vec<(CategoryId, String)>> {
    let mut assignments: Vec<(CategoryId, String)> = Vec::new();
    for name in names {
        let category = category_by_name(categories, name)?;
        if assignments.iter().any(|(id, _)| *id == category.id) {
            continue;
        }
        if category.value_kind != CategoryValueKind::Tag {
            let kind = category.value_kind.label();
            let value = value_placeholder(category.value_kind);
            return Err(format!(
                "category '{0}' is {kind}; use --value \"{0}={value}\" instead",
                category.name
            )
            .into());
        }
        assignments.push((category.id, category.name.clone()));
    }
    Ok(assignments)
}

/// How error messages name the value a category of `kind` takes.
pub(crate) fn value_placeholder(kind: CategoryValueKind) -> &'static str {
    match kind {
        CategoryValueKind::Date => "<date>",
        CategoryValueKind::Tag | CategoryValueKind::Numeric => "<number>",
    }
}

/// Reads `input` as the number or date that `category` takes.
pub(crate) fn parse_category_value(category: &Category, input: &str) -> CliResult<CategoryValue> {
    match category.value_kind {
        CategoryValueKind::Numeric => Ok(CategoryValue::Number(parse_decimal_value(input)?)),
        CategoryValueKind::Date => {
            let (date, rule) = parse_when_datetime_input(input)?;
            if rule.is_some() {
                return Err(format!(
                    "'{input}' repeats, and only the When date can; give {} one date",
                    category.name
                )
                .into());
            }
            Ok(CategoryValue::Date(date))
        }
        CategoryValueKind::Tag => Err(format!(
            "category '{0}' is not Numeric or Date; assign it without a value",
            category.name
        )
        .into()),
    }
}

/// Resolves `--value CATEGORY=VALUE` specs to `(id, value)` pairs; a later
/// spec for the same category replaces an earlier one.
pub(crate) fn resolve_value_assignments(
    categories: &[Category],
    specs: &[String],
) -> CliResult<Vec<(CategoryId, CategoryValue)>> {
    let mut assignments: Vec<(CategoryId, CategoryValue)> = Vec::new();
    for spec in specs {
        let (category_name, raw_value) = spec
            .split_once('=')
            .ok_or_else(|| format!("invalid --value '{spec}': expected CATEGORY=VALUE"))?;
        let category_name = category_name.trim();
        if category_name.is_empty() {
            return Err(
                format!("invalid --value '{spec}': missing category name before '='").into(),
            );
        }
        let category = category_by_name(categories, category_name)?;
        let value = parse_category_value(category, raw_value)?;
        assignments.retain(|(id, _)| *id != category.id);
        assignments.push((category.id, value));
    }
    Ok(assignments)
}

/// Applies resolved tag, number, and date assignments to an item. Assigning
/// `Done` marks the item done instead.
pub(crate) fn apply_assignments(
    aglet: &Aglet<'_>,
    item_id: ItemId,
    tags: Vec<(CategoryId, String)>,
    values: Vec<(CategoryId, CategoryValue)>,
) -> CliResult {
    for (category_id, category_name) in tags {
        if category_name.eq_ignore_ascii_case("Done") {
            aglet.mark_item_done(item_id)?;
        } else {
            let origin = Some("manual:cli.assign".to_string());
            aglet.assign_item_manual(item_id, category_id, origin)?;
        }
    }
    for (category_id, value) in values {
        let origin = Some("manual:cli.set-value".to_string());
        aglet.assign_item_value_manual(item_id, category_id, value, origin)?;
    }
    Ok(())
}

pub(crate) fn query_from_category_names(
    categories: &[Category],
    include: &[String],
    or_include: &[String],
    exclude: &[String],
) -> CliResult<Query> {
    let mut query = Query::default();
    for (mode, names) in [
        (CriterionMode::And, include),
        (CriterionMode::Or, or_include),
        (CriterionMode::Not, exclude),
    ] {
        for category_id in names_to_category_ids(categories, names)? {
            query.set_criterion(mode, category_id);
        }
    }
    Ok(query)
}

pub(crate) fn ensure_mutable_view(view: &View) -> CliResult {
    if aglet_core::store::is_system_view_name(&view.name) {
        return Err(format!("cannot modify system view: {}", view.name).into());
    }
    Ok(())
}

pub(crate) fn section_mut(view: &mut View, section_index: usize) -> CliResult<&mut Section> {
    let section_count = view.sections.len();
    view.layout_section_mut(section_index).ok_or_else(|| {
        format!("section index {section_index} out of range (view has {section_count} sections)")
            .into()
    })
}

pub(crate) fn find_column_index(
    section: &Section,
    category_names: &HashMap<CategoryId, String>,
    column_name: &str,
) -> CliResult<usize> {
    let wanted = column_name.to_ascii_lowercase();
    section
        .columns
        .iter()
        .position(|column| {
            category_names
                .get(&column.heading)
                .is_some_and(|name| name.eq_ignore_ascii_case(&wanted))
        })
        .ok_or_else(|| format!("column '{column_name}' not found").into())
}

pub(crate) fn parse_source_parent_mapping(
    spec: &str,
    flag_name: &str,
) -> CliResult<(String, String)> {
    let (source, parent) = spec
        .split_once('=')
        .ok_or_else(|| format!("invalid {flag_name} '{spec}': expected SOURCE=PARENT"))?;
    let source = source.trim();
    let parent = parent.trim();
    if source.is_empty() || parent.is_empty() {
        return Err(format!(
            "invalid {flag_name} '{spec}': SOURCE and PARENT must both be non-empty"
        )
        .into());
    }
    Ok((source.to_string(), parent.to_string()))
}

/// Returns the id of the category named `name`, creating it (and its
/// parent, as a Tag) when missing.
pub(crate) fn ensure_category_exists(
    aglet: &Aglet<'_>,
    store: &Store,
    name: &str,
    parent_name: Option<&str>,
    value_kind: CategoryValueKind,
) -> CliResult<CategoryId> {
    if parent_name.is_some_and(|parent| parent.eq_ignore_ascii_case(name)) {
        return Err(format!("category '{name}' cannot use itself as a parent").into());
    }

    if let Ok(existing) = category_by_name(&store.get_hierarchy()?, name) {
        if existing.value_kind != value_kind {
            return Err(format!(
                "category '{}' already exists with type {}; expected {}",
                existing.name,
                existing.value_kind.label(),
                value_kind.label()
            )
            .into());
        }
        return Ok(existing.id);
    }

    let mut category = Category::new(name.to_string());
    category.parent = parent_name
        .map(|parent| ensure_category_exists(aglet, store, parent, None, CategoryValueKind::Tag))
        .transpose()?;
    category.value_kind = value_kind;
    aglet.create_category(&category)?;
    Ok(category.id)
}

pub(crate) fn csv_record_value(
    record: &csv::StringRecord,
    headers: &csv::StringRecord,
    column_name: &str,
) -> CliResult<String> {
    let wanted = column_name.trim();
    let index = headers
        .iter()
        .position(|header| header.eq_ignore_ascii_case(wanted))
        .ok_or_else(|| format!("CSV column not found: {column_name}"))?;
    Ok(record.get(index).unwrap_or_default().trim().to_string())
}

pub(crate) fn parse_sort_specs(
    args: &[String],
    categories: &[Category],
) -> CliResult<Vec<SortKey>> {
    args.iter()
        .map(|arg| parse_sort_spec(arg, categories))
        .collect()
}

/// Parses `COLUMN[:asc|desc]`: `item`, `when`, or a category name. A suffix
/// other than asc/desc is treated as part of the column name.
pub(crate) fn parse_sort_spec(arg: &str, categories: &[Category]) -> CliResult<SortKey> {
    let trimmed = arg.trim();
    if trimmed.is_empty() {
        return Err("sort key cannot be empty".into());
    }
    let (raw_field, direction) = match trimmed.rsplit_once(':') {
        Some((field, suffix)) if suffix.eq_ignore_ascii_case("asc") => (field, SortDirection::Asc),
        Some((field, suffix)) if suffix.eq_ignore_ascii_case("desc") => {
            (field, SortDirection::Desc)
        }
        _ => (trimmed, SortDirection::Asc),
    };
    let raw_field = raw_field.trim();
    if raw_field.is_empty() {
        return Err(format!("invalid sort key '{arg}': missing column name").into());
    }

    let field = if raw_field.eq_ignore_ascii_case("item") {
        SortField::ItemText
    } else if raw_field.eq_ignore_ascii_case("when") {
        SortField::WhenDate
    } else if raw_field.eq_ignore_ascii_case("entry") {
        SortField::EntryDate
    } else if raw_field.eq_ignore_ascii_case("done") {
        SortField::DoneDate
    } else {
        SortField::Category(category_id_by_name(categories, raw_field)?)
    };
    Ok(SortKey { field, direction })
}
