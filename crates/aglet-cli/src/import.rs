//! `import` subcommands.

use crate::*;

/// Unanswered LLM requests in a row before an import stops asking. One can be
/// a cold model load on a healthy server; each can cost the full timeout.
const MAX_UNANSWERED_IN_A_ROW: usize = 2;

pub(crate) fn cmd_import(aglet: &Aglet<'_>, store: &Store, command: ImportCommand) -> CliResult {
    let ImportCommand::Csv {
        path,
        title_col,
        date_col,
        note_col,
        category_cols,
        category_parent,
        category_separator,
        vendor_cols,
        value_cols,
        assign,
        dry_run,
    } = command;
    let global_assignments = resolve_tag_category_assignments(&store.get_hierarchy()?, &assign)?;
    let mappings = |specs: &[String], flag_name: &str| -> CliResult<Vec<(String, String)>> {
        specs
            .iter()
            .map(|spec| parse_source_parent_mapping(spec, flag_name))
            .collect()
    };
    let vendor_mappings = mappings(&vendor_cols, "--vendor-col")?;
    let value_mappings = mappings(&value_cols, "--value-col")?;

    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_path(&path)
        .map_err(|e| format!("failed to read CSV '{}': {e}", path.display()))?;
    let headers = reader.headers()?.clone();
    let tag = |name: &str, parent: Option<&str>| {
        ensure_category_exists(aglet, store, name, parent, CategoryValueKind::Tag)
    };

    // The whole import is one transaction: a bad row leaves the database
    // untouched, and rows are not fsynced one at a time. A dry run goes
    // through the same path and returns an error so it is always rolled
    // back; `dry_run_rows` tells that rollback apart from a real failure.
    let mut dry_run_rows = None;
    let today = jiff::Zoned::now().date();
    let outcome = aglet.transaction(|| -> CliResult<Vec<ItemId>> {
        let mut created = Vec::new();
        let mut rows = 0usize;
        for record in reader.records() {
            let record = record?;
            let value_of = |column: &str| csv_record_value(&record, &headers, column);
            let optional = |column: &Option<String>| -> CliResult<Option<String>> {
                let value = column.as_deref().map(value_of).transpose()?;
                Ok(value.filter(|value| !value.is_empty()))
            };
            let title = value_of(&title_col)?;
            if title.is_empty() {
                continue;
            }
            let note = optional(&note_col)?;
            let parsed_when = optional(&date_col)?
                .map(|value| parse_when_datetime_input(&value))
                .transpose()?;

            let mut tags = global_assignments.clone();
            for column in &category_cols {
                let raw = value_of(column)?;
                let tokens = raw.split(&category_separator).map(str::trim);
                for token in tokens.filter(|token| !token.is_empty()) {
                    let category_id = tag(token, category_parent.as_deref())?;
                    tags.push((category_id, token.to_string()));
                }
            }
            for (source_column, parent_name) in &vendor_mappings {
                let vendor_name = value_of(source_column)?;
                if !vendor_name.is_empty() {
                    tags.push((tag(&vendor_name, Some(parent_name))?, vendor_name));
                }
            }
            let mut values = Vec::new();
            for (source_column, category_name) in &value_mappings {
                let raw_value = value_of(source_column)?;
                if raw_value.is_empty() {
                    continue;
                }
                let existing = store.get_hierarchy()?;
                let date_category = category_by_name(&existing, category_name)
                    .ok()
                    .filter(|category| category.value_kind == CategoryValueKind::Date);
                if let Some(category) = date_category {
                    values.push((category.id, parse_category_value(category, &raw_value)?));
                    continue;
                }
                let value = CategoryValue::Number(parse_decimal_value(&raw_value)?);
                let numeric = CategoryValueKind::Numeric;
                let category_id =
                    ensure_category_exists(aglet, store, category_name, None, numeric)?;
                values.push((category_id, value));
            }

            rows += 1;
            if dry_run {
                continue;
            }
            let mut item = Item::new(title);
            item.note = note;
            aglet.create_item_with(&item, SaveOptions::on(today).without_semantic())?;
            if let Some(when) = parsed_when {
                set_item_when(aglet, item.id, when)?;
            }
            apply_assignments(aglet, item.id, tags, values)?;
            created.push(item.id);
        }
        if dry_run {
            dry_run_rows = Some(rows);
            return Err("dry run: rolled back".into());
        }
        Ok(created)
    });
    if let Some(rows) = dry_run_rows {
        println!("dry-run imported_rows={rows}");
        return Ok(());
    }
    let created = outcome?;

    // LLM suggestions run after the commit so the write lock is never held
    // across network calls. The rows are saved by now, so a classification
    // failure is a warning: failing the command would invite a retry that
    // duplicates them.
    let mut unclassified = 0usize;
    let mut unanswered_in_a_row = 0usize;
    let mut cause = None;
    for item_id in &created {
        if matches!(
            aglet.store().get_item(*item_id),
            Err(AgletError::NotFound { .. })
        ) {
            // A category action deleted it during the import.
            continue;
        }
        if unanswered_in_a_row == MAX_UNANSWERED_IN_A_ROW {
            unclassified += 1;
            continue;
        }
        match aglet.classify_item_semantic_after_save(*item_id) {
            Ok(Some(_)) => unanswered_in_a_row = 0,
            Ok(None) => {}
            Err(AgletError::LlmUnavailable { reason }) => {
                unclassified += 1;
                unanswered_in_a_row += 1;
                cause = Some(reason);
            }
            Err(err) => {
                unclassified += 1;
                eprintln!("warning: classification failed for {item_id}: {err}");
            }
        }
    }
    println!("imported_rows={}", created.len());
    if unclassified > 0 {
        let cause = cause.map_or(String::new(), |cause| format!(" Cause: {cause}"));
        eprintln!(
            "warning: {unclassified} imported row(s) were saved but not classified. \
             To classify them, select them in the TUI and press =.{cause}"
        );
    }
    Ok(())
}
