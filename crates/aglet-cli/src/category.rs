//! `category` subcommands.

use crate::*;

pub(crate) fn cmd_category(
    aglet: &Aglet<'_>,
    store: &Store,
    command: CategoryCommand,
) -> CliResult {
    let categories = store.get_hierarchy()?;
    let names = category_name_map(&categories);
    let lookup = |name: &str| category_id_by_name(&categories, name);
    let load = |name: &str| -> CliResult<Category> { Ok(store.get_category(lookup(name)?)?) };
    let name_of = |id: CategoryId| {
        names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "(deleted)".to_string())
    };

    match command {
        CategoryCommand::List => print_category_tree(&categories),
        CategoryCommand::Show { name } => {
            let category = load(&name)?;
            let parent = category.parent.and_then(|id| names.get(&id));
            println!("id:              {}", category.id);
            println!("name:            {}", category.name);
            println!(
                "parent:          {}",
                parent.map_or("(root)", String::as_str)
            );
            println!("type:            {:?}", category.value_kind);
            println!("exclusive:       {}", category.is_exclusive);
            println!("actionable:      {}", category.is_actionable);
            println!("implicit_string: {}", category.enable_implicit_string);
            if category.value_kind == CategoryValueKind::Numeric {
                if let Some(format) = &category.numeric_format {
                    let currency = format.currency_symbol.as_deref().unwrap_or("(none)");
                    println!("numeric.decimals: {}", format.decimal_places);
                    println!("numeric.currency: {currency}");
                    let thousands = format.use_thousands_separator;
                    println!("numeric.thousands_separator: {thousands}");
                }
            }
            if let Some(note) = &category.note {
                println!("note:            {note}");
            }
            if !category.children.is_empty() {
                let children: Vec<&str> = category
                    .children
                    .iter()
                    .filter_map(|id| names.get(id).map(String::as_str))
                    .collect();
                println!("children:        {}", children.join(", "));
            }
            if !category.conditions.is_empty() {
                println!("conditions:");
            }
            for (i, condition) in category.conditions.iter().enumerate() {
                let kind = match condition {
                    Condition::ImplicitString => "ImplicitString",
                    Condition::Profile { .. } => "Profile",
                    Condition::Date { .. } => "Date",
                    Condition::Numeric { .. } => "Numeric",
                };
                let rendered = condition.render(&name_of);
                println!("  {}. [{kind}] {rendered} -> {}", i + 1, category.name);
            }
            if !category.actions.is_empty() {
                println!("actions:");
            }
            for (index, action) in category.actions.iter().enumerate() {
                println!("  {}", indexed_category_action_row(index, action, &names));
            }
            println!("created_at:      {}", category.created_at);
            println!("modified_at:     {}", category.modified_at);
            let mode = condition_mode_label(category.condition_match_mode);
            println!("condition_mode:  {mode}");
        }
        CategoryCommand::Create {
            name,
            parent,
            exclusive,
            disable_implicit_string,
            category_type,
        } => {
            let mut category = Category::new(name.clone());
            category.parent = parent.as_deref().map(lookup).transpose()?;
            category.is_exclusive = exclusive;
            category.enable_implicit_string = !disable_implicit_string;
            if let Some(category_type) = category_type {
                category.value_kind = category_type.into_model();
            }
            let result = aglet.create_category(&category).map_err(|err| match err {
                AgletError::DuplicateName { name: duplicate } => {
                    let existing = categories
                        .iter()
                        .find(|existing| existing.name.eq_ignore_ascii_case(&duplicate));
                    let existing_id = existing.map(|existing| existing.id);
                    duplicate_category_create_error(&name, parent.as_deref(), existing_id).into()
                }
                other => CliError::from(other),
            })?;
            println!(
                "created category {} (type={:?}, {})",
                category.name,
                category.value_kind,
                bulk_counts(&result)
            );
            print_warnings(&result.warnings);
        }
        CategoryCommand::Delete { name } => {
            store.delete_category(lookup(&name)?)?;
            println!("deleted category {name}");
        }
        CategoryCommand::Rename { name, new_name } => {
            let mut category = load(&name)?;
            category.name = new_name.clone();
            let result = aglet.update_category(&category)?;
            println!("renamed {name} -> {new_name} ({})", bulk_counts(&result));
            print_warnings(&result.warnings);
        }
        CategoryCommand::Reparent { name, parent, root } => {
            let mut category = load(&name)?;
            category.parent = match (root, parent) {
                (true, _) => None,
                (false, Some(parent_name)) => Some(lookup(&parent_name)?),
                (false, None) => {
                    return Err("specify --parent <name> or --root to make top-level".into())
                }
            };
            let result = aglet.update_category(&category)?;
            let new_parent = category.parent.and_then(|id| names.get(&id));
            println!(
                "reparented {name} under {} ({})",
                new_parent.map_or("(root)", String::as_str),
                bulk_counts(&result)
            );
            print_warnings(&result.warnings);
        }
        CategoryCommand::Update {
            name,
            exclusive,
            actionable,
            implicit_string,
            note,
            clear_note,
            category_type,
        } => {
            let mut category = load(&name)?;
            if exclusive.is_none()
                && actionable.is_none()
                && implicit_string.is_none()
                && note.is_none()
                && !clear_note
                && category_type.is_none()
            {
                return Err("nothing to update: specify --exclusive, --actionable, --implicit-string, --type, --note, or --clear-note".into());
            }
            category.is_exclusive = exclusive.unwrap_or(category.is_exclusive);
            category.is_actionable = actionable.unwrap_or(category.is_actionable);
            category.enable_implicit_string =
                implicit_string.unwrap_or(category.enable_implicit_string);
            if clear_note {
                category.note = None;
            } else if let Some(note) = note {
                category.note = Some(note).filter(|note| !note.is_empty());
            }
            if let Some(category_type) = category_type {
                category.value_kind = category_type.into_model();
            }
            let result = aglet.update_category(&category)?;
            println!(
                "updated {} (type={:?}, exclusive={}, actionable={}, implicit_string={}, {})",
                category.name,
                category.value_kind,
                category.is_exclusive,
                category.is_actionable,
                category.enable_implicit_string,
                bulk_counts(&result)
            );
            print_warnings(&result.warnings);
        }
        CategoryCommand::Assign {
            item_id,
            category_name,
        } => {
            let item_id = resolve_item_id(&item_id, store)?;
            let category = category_by_name(&categories, &category_name)?;
            if category_name.eq_ignore_ascii_case("Done") {
                aglet.mark_item_done(item_id)?;
                println!(
                    "assigned item {item_id} to category Done (is_done and done_date updated)"
                );
                return Ok(());
            }
            if category.value_kind == CategoryValueKind::Numeric {
                return Err(format!(
                    "category '{0}' is Numeric; use `aglet category set-value <item-id> \"{0}\" <number>`",
                    category.name
                ).into());
            }
            let origin = Some("manual:cli.assign".to_string());
            let result = aglet.assign_item_manual(item_id, category.id, origin)?;
            println!("assigned item {item_id} to category {category_name}");
            print_process_result(&result);
        }
        CategoryCommand::SetValue {
            item_id,
            category_name,
            value,
        } => {
            let item_id = resolve_item_id(&item_id, store)?;
            let category_id = lookup(&category_name)?;
            let value = parse_decimal_value(&value)?;
            let origin = Some("manual:cli.set-value".to_string());
            let result = aglet.assign_item_numeric_manual(item_id, category_id, value, origin)?;
            println!("set value for item {item_id} category {category_name} = {value}");
            print_process_result(&result);
        }
        CategoryCommand::Format {
            name,
            decimals,
            currency,
            clear_currency,
            thousands,
            no_thousands,
        } => {
            if decimals.is_none()
                && currency.is_none()
                && !clear_currency
                && !thousands
                && !no_thousands
            {
                return Err(
                    "nothing to update: specify --decimals, --currency, --clear-currency, --thousands, or --no-thousands"
                        .into(),
                );
            }
            if currency.is_some() && clear_currency {
                return Err("--currency and --clear-currency are mutually exclusive".into());
            }

            let mut category = load(&name)?;
            if category.value_kind != CategoryValueKind::Numeric {
                return Err(format!(
                    "category '{}' is not Numeric; numeric formatting only applies to Numeric categories",
                    category.name
                ).into());
            }
            let format = category.numeric_format.get_or_insert_with(Default::default);
            format.decimal_places = decimals.unwrap_or(format.decimal_places);
            if currency.is_some() || clear_currency {
                format.currency_symbol = currency.filter(|currency| !currency.is_empty());
            }
            if thousands || no_thousands {
                format.use_thousands_separator = thousands;
            }
            let format = format.clone();
            let result = aglet.update_category(&category)?;
            println!(
                "updated numeric format for {} (decimals={}, currency={}, thousands={}, {})",
                category.name,
                format.decimal_places,
                format.currency_symbol.as_deref().unwrap_or("(none)"),
                format.use_thousands_separator,
                bulk_counts(&result)
            );
            print_warnings(&result.warnings);
        }
        CategoryCommand::Unassign {
            item_id,
            category_name,
        } => {
            let item_id = resolve_item_id(&item_id, store)?;
            let category_id = lookup(&category_name)?;
            if category_name.eq_ignore_ascii_case("Done") && store.get_item(item_id)?.is_done {
                aglet.toggle_item_done(item_id)?;
                println!("unassigned item {item_id} from category Done (marked not-done)");
                return Ok(());
            }
            aglet.unassign_item_manual(item_id, category_id)?;
            let vetoed = store.get_vetoes_for_item(item_id)?.contains(&category_id);
            let veto_note = if vetoed {
                " (vetoed: will not be auto-assigned again; clear with `category clear-veto`)"
            } else {
                ""
            };
            println!("unassigned item {item_id} from category {category_name}{veto_note}");
        }
        CategoryCommand::ListVetoes { item_id } => {
            let item_id = resolve_item_id(&item_id, store)?;
            let vetoes = store.get_vetoes_for_item(item_id)?;
            if vetoes.is_empty() {
                println!("no vetoes for item {item_id}");
            }
            let mut labels: Vec<String> = vetoes
                .iter()
                .map(|id| names.get(id).cloned().unwrap_or_else(|| id.to_string()))
                .collect();
            labels.sort();
            for label in labels {
                println!("{label}");
            }
        }
        CategoryCommand::ClearVeto {
            item_id,
            category_name,
        } => {
            let item_id = resolve_item_id(&item_id, store)?;
            store.remove_assignment_veto(item_id, lookup(&category_name)?)?;
            println!("cleared veto on {category_name} for item {item_id}");
        }
        CategoryCommand::AddCondition {
            name,
            and_categories,
            not_categories,
            or_categories,
        } => {
            if and_categories.is_empty() && not_categories.is_empty() && or_categories.is_empty() {
                return Err("at least one criterion required: use --and, --not, or --or".into());
            }
            let mut category = load(&name)?;
            let mut criteria = Vec::new();
            for (mode, category_names) in [
                (CriterionMode::And, &and_categories),
                (CriterionMode::Not, &not_categories),
                (CriterionMode::Or, &or_categories),
            ] {
                for category_name in category_names {
                    let category_id = lookup(category_name)?;
                    criteria.push(Criterion { mode, category_id });
                }
            }
            let query = Query {
                criteria,
                ..Query::default()
            };
            category.conditions.push(Condition::Profile {
                criteria: Box::new(query),
            });
            let result = aglet.update_category(&category)?;
            println!(
                "added profile condition #{} to {name} ({})",
                category.conditions.len(),
                bulk_counts(&result)
            );
            print_warnings(&result.warnings);
        }
        CategoryCommand::AddDateCondition {
            name,
            source,
            on,
            before,
            after,
            at_or_before,
            at_or_after,
            from,
            through,
        } => {
            let mut category = load(&name)?;
            let compares = [
                (DateCompareOp::On, on),
                (DateCompareOp::Before, before),
                (DateCompareOp::After, after),
                (DateCompareOp::AtOrBefore, at_or_before),
                (DateCompareOp::AtOrAfter, at_or_after),
            ];
            let matcher = build_date_matcher(compares, from, through)?;
            let source = source.into_model();
            let rendered = render_date_condition(source, &matcher);
            category
                .conditions
                .push(Condition::Date { source, matcher });
            let result = aglet.update_category(&category)?;
            println!(
                "added date condition #{} to {name}: {rendered} ({})",
                category.conditions.len(),
                bulk_counts(&result)
            );
            print_warnings(&result.warnings);
        }
        CategoryCommand::AddNumericCondition {
            name,
            numeric_category,
            min,
            max,
            outside,
        } => {
            let category_id = lookup(&name)?;
            let target = load(&numeric_category)?;
            if target.value_kind != CategoryValueKind::Numeric {
                return Err(format!("category '{}' is not Numeric", target.name).into());
            }
            let parse_bound = |label: &str, raw: Option<String>| {
                raw.map(|value| {
                    value
                        .parse::<Decimal>()
                        .map_err(|_| format!("invalid {label} value: {value}"))
                })
                .transpose()
            };
            let min = parse_bound("--min", min)?;
            let max = parse_bound("--max", max)?;
            if let Some((low, high)) = min.zip(max).filter(|(low, high)| low > high) {
                return Err(format!("--min {low} is greater than --max {high}").into());
            }
            if outside && min.is_none() && max.is_none() {
                return Err("--outside requires --min and/or --max".into());
            }

            let mut category = store.get_category(category_id)?;
            category.conditions.push(Condition::Numeric {
                category_id: target.id,
                min,
                max,
                outside,
            });
            let result = aglet.update_category(&category)?;
            println!(
                "added numeric condition #{} to {name}: {} ({})",
                category.conditions.len(),
                aglet_core::model::render_numeric_condition(&target.name, min, max, outside),
                bulk_counts(&result)
            );
            print_warnings(&result.warnings);
        }
        CategoryCommand::SetConditionMode { name, mode } => {
            let mut category = load(&name)?;
            category.condition_match_mode = mode.into_model();
            let result = aglet.update_category(&category)?;
            println!(
                "set condition mode on {name} to {} ({})",
                condition_mode_label(category.condition_match_mode),
                bulk_counts(&result)
            );
            print_warnings(&result.warnings);
        }
        CategoryCommand::RemoveCondition { name, index } => {
            let mut category = load(&name)?;
            check_one_based_index(index, category.conditions.len(), "condition", &name)?;
            let removed = category.conditions.remove(index - 1);
            let result = aglet.update_category(&category)?;
            let desc = removed.render(&name_of);
            println!(
                "removed condition #{index} ({desc}) from {name} ({})",
                bulk_counts(&result)
            );
            print_warnings(&result.warnings);
        }
        CategoryCommand::AddAction {
            name,
            assign_categories,
            remove_categories,
            assign_numeric,
            value,
            set_when,
            mark_done,
            delete,
        } => {
            let kinds_requested = [
                !assign_categories.is_empty(),
                !remove_categories.is_empty(),
                assign_numeric.is_some(),
                set_when.is_some(),
                mark_done,
                delete,
            ];
            if kinds_requested
                .iter()
                .filter(|requested| **requested)
                .count()
                != 1
            {
                return Err(
                    "specify exactly one action kind: --assign, --remove, --assign-numeric, --set-when, --mark-done, or --delete"
                        .into(),
                );
            }

            let category_id = lookup(&name)?;
            let (action, action_kind) = if !assign_categories.is_empty() {
                let targets = names_to_category_ids(&categories, &assign_categories)?;
                (Action::Assign { targets }, "assign")
            } else if !remove_categories.is_empty() {
                let targets = names_to_category_ids(&categories, &remove_categories)?;
                (Action::Remove { targets }, "remove")
            } else if let Some(numeric_name) = &assign_numeric {
                let target = lookup(numeric_name)?;
                let raw = value.as_deref().expect("clap enforces --value");
                let value = raw
                    .parse::<Decimal>()
                    .map_err(|_| format!("invalid --value: {raw}"))?;
                (Action::AssignNumeric { target, value }, "assign-numeric")
            } else if let Some(expr) = &set_when {
                let value = parse_date_value_expr(expr)?;
                (Action::SetWhen { value }, "set-when")
            } else if mark_done {
                (Action::MarkDone, "mark-done")
            } else {
                (Action::Delete, "delete")
            };

            let (action_index, result) = aglet.add_category_action(category_id, action)?;
            println!(
                "added {action_kind} action #{} to {name} ({})",
                action_index + 1,
                bulk_counts(&result)
            );
            print_warnings(&result.warnings);
        }
        CategoryCommand::SetAllowDelete { name, enabled } => {
            let enabled = match enabled.to_ascii_lowercase().as_str() {
                "true" | "on" | "yes" | "1" => true,
                "false" | "off" | "no" | "0" => false,
                other => return Err(format!("expected true/false, got '{other}'").into()),
            };
            let mut category = load(&name)?;
            category.allow_delete_action = enabled;
            aglet.update_category(&category)?;
            let state = if enabled { "enabled" } else { "disabled" };
            println!("allow_delete_action on {name} is now {state}");
        }
        CategoryCommand::RemoveAction { name, index } => {
            let category = load(&name)?;
            check_one_based_index(index, category.actions.len(), "action", &name)?;
            let (removed, result) = aglet.remove_category_action(category.id, index - 1)?;
            let desc = describe_category_action(&removed, &names);
            println!(
                "removed action #{index} ({desc}) from {name} ({})",
                bulk_counts(&result)
            );
            print_warnings(&result.warnings);
        }
    }
    Ok(())
}

fn condition_mode_label(mode: ConditionMatchMode) -> &'static str {
    match mode {
        ConditionMatchMode::Any => "any",
        ConditionMatchMode::All => "all",
    }
}

/// Rejects a 1-based `index` outside `1..=len` for `category show` rows.
fn check_one_based_index(index: usize, len: usize, what: &str, name: &str) -> CliResult {
    if index == 0 || index > len {
        let message = format!("{what} index {index} out of range: {name} has {len} {what}(s)");
        return Err(message.into());
    }
    Ok(())
}

/// Builds a date matcher from exactly one compare flag (`--on`, `--before`,
/// ...) or a `--from`/`--through` range.
pub(crate) fn build_date_matcher(
    compares: [(DateCompareOp, Option<String>); 5],
    from: Option<String>,
    through: Option<String>,
) -> CliResult<DateMatcher> {
    let mut given = compares
        .into_iter()
        .filter_map(|(op, value)| Some((op, value?)));
    let first = given.next();
    let compare_count = usize::from(first.is_some()) + given.count();

    if from.is_some() || through.is_some() {
        if compare_count > 0 {
            return Err(
                "use either a compare flag (--on/--before/--after/--at-or-before/--at-or-after) or a range (--from/--through), not both"
                    .into(),
            );
        }
        let from = from.ok_or("--from requires a value")?;
        let through = through.ok_or("--from also requires --through")?;
        return Ok(DateMatcher::Range {
            from: parse_date_value_expr(&from)?,
            through: parse_date_value_expr(&through)?,
        });
    }

    match (first, compare_count) {
        (Some((op, value)), 1) => Ok(DateMatcher::Compare {
            op,
            value: parse_date_value_expr(&value)?,
        }),
        _ => Err(
            "specify exactly one of --on, --before, --after, --at-or-before, --at-or-after, or --from/--through"
                .into(),
        ),
    }
}
