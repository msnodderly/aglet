//! Rendering: tables, JSON rows, Markdown export, and category trees.

use crate::*;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Prints to stdout. When the reader has gone, as in `aglet list | head`, the
/// command ends quietly; the standard `print!` would panic.
pub(crate) fn print_out(args: std::fmt::Arguments<'_>) {
    if let Err(err) = io::stdout().lock().write_fmt(args) {
        if err.kind() != io::ErrorKind::BrokenPipe {
            eprintln!("error: cannot write output: {err}");
        }
        std::process::exit(i32::from(err.kind() != io::ErrorKind::BrokenPipe));
    }
}

#[derive(Serialize)]
pub(crate) struct JsonItemRow {
    pub(crate) id: String,
    pub(crate) text: String,
    pub(crate) status: String,
    pub(crate) is_done: bool,
    pub(crate) when: Option<String>,
    pub(crate) categories: Vec<String>,
    /// The number or date it has under a category, by category name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) values: BTreeMap<String, String>,
    pub(crate) note: Option<String>,
    /// Configured section column values (present only when the section
    /// defines columns).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) column_values: Option<Vec<JsonColumnValueOutput>>,
}

#[derive(Serialize)]
pub(crate) struct JsonColumnValueOutput {
    pub(crate) column: String,
    pub(crate) value: String,
}

#[derive(Serialize)]
pub(crate) struct JsonItemsOutput {
    pub(crate) items: Vec<JsonItemRow>,
}

/// A view section; subsections carry no `subsections` key.
#[derive(Serialize)]
pub(crate) struct JsonViewSectionOutput {
    pub(crate) title: String,
    pub(crate) items: Vec<JsonItemRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) subsections: Option<Vec<JsonViewSectionOutput>>,
    pub(crate) summaries: Vec<String>,
}

#[derive(Serialize)]
pub(crate) struct JsonViewOutput {
    pub(crate) view: String,
    pub(crate) hide_dependent_items: bool,
    pub(crate) category_aliases: Vec<ViewCategoryAliasRow>,
    pub(crate) sections: Vec<JsonViewSectionOutput>,
    pub(crate) unmatched_label: Option<String>,
    pub(crate) unmatched: Option<Vec<JsonItemRow>>,
}

/// One view alias, as listed in table output and serialized in JSON output.
#[derive(Serialize)]
pub(crate) struct ViewCategoryAliasRow {
    pub(crate) category_id: CategoryId,
    #[serde(rename = "category")]
    pub(crate) category_name: String,
    pub(crate) alias: String,
}

pub(crate) fn print_json(payload: &impl Serialize) -> CliResult {
    println!("{}", serde_json::to_string_pretty(payload)?);
    Ok(())
}

pub(crate) fn sorted_rows<'a>(
    items: &'a [Item],
    sort_keys: &[SortKey],
    categories: &[Category],
) -> Vec<&'a Item> {
    let mut rows: Vec<&Item> = items.iter().collect();
    if !sort_keys.is_empty() {
        rows.sort_by(|left, right| compare_items_by_sort_keys(left, right, sort_keys, categories));
    }
    rows
}

pub(crate) fn item_categories(
    item: &Item,
    category_names: &HashMap<CategoryId, String>,
) -> Vec<String> {
    let mut names: Vec<String> = item
        .assignments
        .keys()
        .filter_map(|id| category_names.get(id))
        .cloned()
        .collect();
    names.sort_by_key(|name| name.to_ascii_lowercase());
    names
}

/// The columns a view section defines (empty when the section is missing).
fn section_columns(view: &View, section_index: usize) -> &[Column] {
    view.layout_section(section_index)
        .map_or(&[], |section| section.columns.as_slice())
}

/// The numbers and dates `item` has under categories, by category name.
fn item_values(
    item: &Item,
    category_names: &HashMap<CategoryId, String>,
) -> BTreeMap<String, String> {
    let assignments = item.assignments.iter();
    assignments
        .filter_map(|(category_id, assignment)| {
            let value = match assignment.value()? {
                CategoryValue::Number(number) => number.to_string(),
                CategoryValue::Date(date) => date.to_string(),
            };
            Some((category_names.get(category_id)?.clone(), value))
        })
        .collect()
}

/// JSON rows for `items`. With a `(view, section index)` whose section
/// defines columns, each row carries the column values (UX audit P2-CLI-1).
pub(crate) fn json_rows(
    items: &[Item],
    category_names: &HashMap<CategoryId, String>,
    sort_keys: &[SortKey],
    categories: &[Category],
    section: Option<(&View, usize)>,
) -> Vec<JsonItemRow> {
    let columns = section.map_or(&[][..], |(view, index)| section_columns(view, index));
    sorted_rows(items, sort_keys, categories)
        .into_iter()
        .map(|item| JsonItemRow {
            id: item.id.to_string(),
            text: item.text.clone(),
            status: item.status_label().to_string(),
            is_done: item.is_done,
            when: item.when_date.map(|dt| dt.to_string()),
            categories: item_categories(item, category_names),
            values: item_values(item, category_names),
            note: item.note.clone(),
            column_values: section.filter(|_| !columns.is_empty()).map(|(view, _)| {
                columns
                    .iter()
                    .map(|column| JsonColumnValueOutput {
                        column: section_column_header(view, column, category_names),
                        value: section_column_cell(item, column, categories, category_names),
                    })
                    .collect()
            }),
        })
        .collect()
}

/// Appends one Markdown block per item (sorted by text), then a blank line.
pub(crate) fn append_markdown_items(
    out: &mut String,
    items: &[Item],
    category_names: &HashMap<CategoryId, String>,
    store: &Store,
    include_links: bool,
    heading_prefix: &str,
) -> CliResult {
    let mut rows: Vec<&Item> = items.iter().collect();
    rows.sort_by_cached_key(|item| (item.text.to_ascii_lowercase(), item.id));
    if rows.is_empty() {
        out.push_str("(no items)\n");
    }

    for (index, item) in rows.into_iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let when = item.when_date.map_or("-".to_string(), |dt| dt.to_string());
        writeln!(out, "{heading_prefix} {}", item.text)?;
        writeln!(out, "- ID: `{}`", item.id)?;
        writeln!(out, "- Status: `{}`", item.status_label())?;
        writeln!(out, "- When: `{when}`")?;

        let mut categories: Vec<String> = item
            .assignments
            .iter()
            .filter_map(|(id, assignment)| {
                let name = category_names.get(id)?;
                Some(match assignment.value() {
                    Some(value) => format!("{name} = {value}"),
                    None => name.clone(),
                })
            })
            .collect();
        categories.sort_by_key(|name| name.to_ascii_lowercase());
        if categories.is_empty() {
            out.push_str("- Categories: (none)\n");
        } else {
            writeln!(out, "- Categories: {}", categories.join(", "))?;
        }

        if let Some(note) = &item.note {
            let newline = if note.ends_with('\n') { "" } else { "\n" };
            write!(out, "- Note:\n```text\n{note}{newline}```\n")?;
        } else {
            out.push_str("- Note: (none)\n");
        }

        if include_links {
            out.push_str("- Links:\n```text\n");
            for line in item_link_section_lines(store, item.id)? {
                writeln!(out, "{line}")?;
            }
            out.push_str("```\n");
        }
    }
    out.push('\n');
    Ok(())
}

pub(crate) fn build_markdown_export(
    store: &Store,
    view_name: Option<&str>,
    include_links: bool,
) -> CliResult<String> {
    let items = store.list_items()?;
    let categories = store.get_hierarchy()?;
    let category_names = category_name_map(&categories);
    let mut out = String::new();
    let append = |out: &mut String, items: &[Item], heading_prefix: &str| {
        append_markdown_items(
            out,
            items,
            &category_names,
            store,
            include_links,
            heading_prefix,
        )
    };

    let Some(name) = view_name else {
        out.push_str("# Items\n\n");
        append(&mut out, &items, "##")?;
        return Ok(out);
    };
    let view = view_by_name(store, name)?;
    writeln!(out, "# {}\n", view.name)?;
    let result = resolve_view(&view, &items, &categories, jiff::Zoned::now().date());
    let mut rendered_any = false;
    for section in result.sections {
        writeln!(out, "## {}\n", section.title)?;
        if section.subsections.is_empty() {
            append(&mut out, &section.items, "###")?;
            rendered_any = true;
        }
        for subsection in section.subsections {
            writeln!(out, "### {}\n", subsection.title)?;
            append(&mut out, &subsection.items, "####")?;
            rendered_any = true;
        }
    }
    if let Some(unmatched) = result.unmatched.filter(|rows| !rows.is_empty()) {
        let heading = result.unmatched_label.as_deref().unwrap_or("Unassigned");
        writeln!(out, "## {heading}\n")?;
        append(&mut out, &unmatched, "###")?;
        rendered_any = true;
    }
    if !rendered_any {
        out.push_str("(no items)\n");
    }
    Ok(out)
}

/// Prints items outside any view: a JSON `items` list or an item table.
pub(crate) fn print_items(
    items: &[Item],
    category_names: &HashMap<CategoryId, String>,
    sort_keys: &[SortKey],
    categories: &[Category],
    output_format: OutputFormatArg,
    table_style: TableStyle,
) -> CliResult {
    if output_format == OutputFormatArg::Json {
        let items = json_rows(items, category_names, sort_keys, categories, None);
        return print_json(&JsonItemsOutput { items });
    }
    print_item_table(items, category_names, sort_keys, categories, table_style);
    Ok(())
}

pub(crate) fn view_category_alias_rows(
    view: &View,
    category_names: &HashMap<CategoryId, String>,
) -> Vec<ViewCategoryAliasRow> {
    let mut rows: Vec<ViewCategoryAliasRow> = view
        .category_aliases
        .iter()
        .filter(|(_, alias)| !alias.trim().is_empty())
        .map(|(category_id, alias)| ViewCategoryAliasRow {
            category_id: *category_id,
            category_name: category_names
                .get(category_id)
                .cloned()
                .unwrap_or_else(|| format!("(deleted:{category_id})")),
            alias: alias.trim().to_string(),
        })
        .collect();
    rows.sort_by_cached_key(|row| {
        let name = row.category_name.to_ascii_lowercase();
        (name, row.alias.to_ascii_lowercase(), row.category_id)
    });
    rows
}

/// One heading of a resolved view and the items under it, in reading order.
/// `view show` and `view pdf` both print these.
pub(crate) struct ViewGroup {
    /// `None` for the items of a view that has no sections.
    pub(crate) title: Option<String>,
    pub(crate) is_subsection: bool,
    /// The section that gives the columns and sort; `None` for items outside
    /// every section.
    pub(crate) section_index: Option<usize>,
    /// `None` for a section whose items are all in its subsections.
    pub(crate) items: Option<Vec<Item>>,
}

pub(crate) fn view_groups(result: ViewResult) -> Vec<ViewGroup> {
    let has_sections = !result.sections.is_empty();
    let mut groups = Vec::new();
    for section in result.sections {
        let section_index = Some(section.section_index);
        groups.push(ViewGroup {
            title: Some(section.title),
            is_subsection: false,
            section_index,
            items: section.subsections.is_empty().then_some(section.items),
        });
        groups.extend(section.subsections.into_iter().map(|sub| ViewGroup {
            title: Some(sub.title),
            is_subsection: true,
            section_index,
            items: Some(sub.items),
        }));
    }
    if let Some(unmatched) = result.unmatched.filter(|items| !items.is_empty()) {
        let heading = match result.unmatched_label.as_deref() {
            None | Some("Unassigned") => "Other",
            Some(label) => label,
        };
        groups.push(ViewGroup {
            title: has_sections.then(|| heading.to_string()),
            is_subsection: false,
            section_index: None,
            items: Some(unmatched),
        });
    }
    groups
}

/// The sort of a section: `sort_keys` from the command line, or else the sort
/// saved with it.
pub(crate) fn section_sort_keys<'a>(
    view: &'a View,
    section_index: usize,
    sort_keys: &'a [SortKey],
) -> &'a [SortKey] {
    match view.layout_section(section_index) {
        Some(section) if sort_keys.is_empty() => section.sort.as_slice(),
        _ => sort_keys,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn print_items_for_view(
    view: &View,
    items: &[Item],
    categories: &[Category],
    category_names: &HashMap<CategoryId, String>,
    sort_keys: &[SortKey],
    output_format: OutputFormatArg,
    blocked_item_ids: &HashSet<ItemId>,
    table_style: TableStyle,
) -> CliResult {
    let mut result = resolve_view(view, items, categories, jiff::Zoned::now().date());
    if view.hide_dependent_items {
        result.retain_items(|item| !blocked_item_ids.contains(&item.id));
    }
    let alias_rows = view_category_alias_rows(view, category_names);
    let summaries = |section_index: usize, items: &[Item]| {
        section_summary_entries(view, section_index, items, categories, category_names)
    };

    if output_format == OutputFormatArg::Json {
        let unmatched = result.unmatched.filter(|rows| !rows.is_empty());
        let rows = |section_index: usize, items: &[Item]| {
            let section = Some((view, section_index));
            let sort_keys = section_sort_keys(view, section_index, sort_keys);
            json_rows(items, category_names, sort_keys, categories, section)
        };
        let mut sections = Vec::new();
        for section in result.sections {
            let index = section.section_index;
            let subsections: Vec<JsonViewSectionOutput> = section
                .subsections
                .into_iter()
                .map(|subsection| JsonViewSectionOutput {
                    items: rows(index, &subsection.items),
                    summaries: summaries(index, &subsection.items),
                    title: subsection.title,
                    subsections: None,
                })
                .collect();
            sections.push(JsonViewSectionOutput {
                items: if subsections.is_empty() {
                    rows(index, &section.items)
                } else {
                    Vec::new()
                },
                summaries: summaries(index, &section.items),
                title: section.title,
                subsections: Some(subsections),
            });
        }
        let unmatched_label = unmatched.is_some().then(|| {
            result
                .unmatched_label
                .unwrap_or_else(|| "Unassigned".into())
        });
        return print_json(&JsonViewOutput {
            view: view.name.clone(),
            hide_dependent_items: view.hide_dependent_items,
            category_aliases: alias_rows,
            sections,
            unmatched_label,
            unmatched: unmatched
                .map(|rows| json_rows(&rows, category_names, sort_keys, categories, None)),
        });
    }

    println!("# {}", view.name);
    if view.hide_dependent_items {
        println!("Blocked items are hidden");
    }
    if !alias_rows.is_empty() {
        println!("\nAliases:");
        for row in &alias_rows {
            println!("- {} => {}", row.category_name, row.alias);
        }
    }

    let print_table = |items: &[Item], sort_keys: &[SortKey]| {
        print_item_table(items, category_names, sort_keys, categories, table_style)
    };
    let print_section = |section_index: usize, items: &[Item]| {
        let sort_keys = section_sort_keys(view, section_index, sort_keys);
        // Configured columns render as real table columns with an inline
        // TOTAL row; the definitions line and the separate summary line are
        // redundant there.
        if let Some(table) = render_section_column_table(
            view,
            section_index,
            items,
            category_names,
            sort_keys,
            categories,
        ) {
            print!("{table}");
            return;
        }
        print_table(items, sort_keys);
        if let Some(line) =
            section_summary_line(view, section_index, items, categories, category_names)
        {
            println!("{line}");
        }
    };
    for group in view_groups(result) {
        if let Some(title) = &group.title {
            let marks = if group.is_subsection { "###" } else { "##" };
            println!("\n{marks} {title}");
        }
        match (group.section_index, &group.items) {
            (Some(section_index), Some(items)) => print_section(section_index, items),
            (None, Some(items)) => print_table(items, sort_keys),
            (_, None) => {}
        }
    }
    Ok(())
}

pub(crate) fn section_summary_line(
    view: &View,
    section_index: usize,
    items: &[Item],
    categories: &[Category],
    category_names: &HashMap<CategoryId, String>,
) -> Option<String> {
    let entries = section_summary_entries(view, section_index, items, categories, category_names);
    (!entries.is_empty()).then(|| format!("summary: {}", entries.join(" | ")))
}

pub(crate) fn section_summary_entries(
    view: &View,
    section_index: usize,
    items: &[Item],
    categories: &[Category],
    category_names: &HashMap<CategoryId, String>,
) -> Vec<String> {
    section_columns(view, section_index)
        .iter()
        .filter_map(|column| {
            let summary_fn = active_summary(column)?;
            let value = column_summary_value(summary_fn, column.heading, items, categories)?;
            let heading = category_names
                .get(&column.heading)
                .cloned()
                .unwrap_or_else(|| format!("(deleted:{})", column.heading));
            Some(format!(
                "{heading}({})={}",
                summary_fn.label(),
                value.normalize()
            ))
        })
        .collect()
}

/// The column's summary function, unless it is unset or `None`.
fn active_summary(column: &Column) -> Option<SummaryFn> {
    column
        .summary_fn
        .filter(|summary| *summary != SummaryFn::None)
}

/// Summarizes the numeric values `items` hold for `heading_id`; `None` when
/// the heading is not a Numeric category or there is nothing to summarize.
pub(crate) fn column_summary_value(
    summary_fn: SummaryFn,
    heading_id: CategoryId,
    items: &[Item],
    categories: &[Category],
) -> Option<Decimal> {
    categories
        .iter()
        .find(|category| category.id == heading_id)
        .filter(|category| category.value_kind == CategoryValueKind::Numeric)?;
    items
        .iter()
        .filter_map(|item| item.assignments.get(&heading_id)?.numeric_value)
        .collect::<NumericAggregate>()
        .value_for(summary_fn)
}

/// Compact one-line rows (UX audit P2-CLI-2): 8-char id, honest DONE?
/// column, humane date, title (with a note glyph), and direct leaf
/// categories only. `--verbose` restores the original multi-line format.
pub(crate) fn render_compact_item_table(
    items: &[Item],
    category_names: &HashMap<CategoryId, String>,
    sort_keys: &[SortKey],
    categories: &[Category],
) -> String {
    if items.is_empty() {
        return "(no items)\n".to_string();
    }

    let body: Vec<(String, &str, String, String)> = sorted_rows(items, sort_keys, categories)
        .into_iter()
        .map(|item| {
            let id8: String = item.id.to_string().chars().take(8).collect();
            let when = item
                .when_date
                .map_or("-".to_string(), aglet_core::dates::format_human_datetime);
            let mut title = item.text.clone();
            if item.note.as_deref().is_some_and(|note| !note.is_empty()) {
                title.push_str(" \u{266A}");
            }
            let leaf_names: Vec<String> = display_category_ids(item, categories)
                .iter()
                .map(|id| {
                    category_names
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| id.to_string())
                })
                .collect();
            if !leaf_names.is_empty() {
                title.push_str(&format!("  [{}]", leaf_names.join(", ")));
            }
            (id8, item.status_label(), when, title)
        })
        .collect();

    let when_width = body
        .iter()
        .map(|(_, _, when, _)| when.chars().count())
        .fold("WHEN".len(), usize::max);
    let mut out = format!(
        "{:<8}  {:<5}  {:<when_width$}  TITLE\n",
        "ID", "DONE?", "WHEN"
    );
    out.push_str(&format!(
        "--------  -----  {}  -----\n",
        "-".repeat(when_width)
    ));
    for (id8, done, when, title) in body {
        out.push_str(&format!(
            "{id8:<8}  {done:<5}  {when:<when_width$}  {title}\n"
        ));
    }
    out
}

/// A section's items as rows of cells, before any layout.
pub(crate) struct SectionTable<'a> {
    /// One per column. The items' titles are the column at `item_column`.
    pub(crate) headers: Vec<String>,
    pub(crate) item_column: usize,
    /// Which columns hold numbers.
    pub(crate) numeric: Vec<bool>,
    pub(crate) rows: Vec<(&'a Item, Vec<String>)>,
    /// Each column's summary and its value, when any column has a summary.
    pub(crate) totals: Option<Vec<Option<(SummaryFn, String)>>>,
}

/// The table of a section with its configured columns (numeric formatting
/// matches the TUI cells), or `None` when it defines no columns.
pub(crate) fn section_table<'a>(
    view: &View,
    section_index: usize,
    items: &'a [Item],
    category_names: &HashMap<CategoryId, String>,
    sort_keys: &[SortKey],
    categories: &[Category],
) -> Option<SectionTable<'a>> {
    let section = view.layout_section(section_index)?;
    let columns = &section.columns;
    if columns.is_empty() {
        return None;
    }
    let item_column = section.item_column_index.min(columns.len());
    let category = |column: &Column| categories.iter().find(|c| c.id == column.heading);

    let mut headers: Vec<String> = columns
        .iter()
        .map(|column| section_column_header(view, column, category_names))
        .collect();
    headers.insert(item_column, "TITLE".to_string());
    let mut numeric: Vec<bool> = columns
        .iter()
        .map(|column| category(column).is_some_and(|c| c.value_kind == CategoryValueKind::Numeric))
        .collect();
    numeric.insert(item_column, false);
    let rows = sorted_rows(items, sort_keys, categories)
        .into_iter()
        .map(|item| {
            let mut cells: Vec<String> = columns
                .iter()
                .map(|column| section_column_cell(item, column, categories, category_names))
                .collect();
            cells.insert(item_column, item.text.clone());
            (item, cells)
        })
        .collect();
    let has_totals = columns.iter().any(|c| active_summary(c).is_some());
    let totals = has_totals.then(|| {
        let mut totals: Vec<_> = columns
            .iter()
            .map(|column| {
                let summary_fn = active_summary(column)?;
                let value = column_summary_value(summary_fn, column.heading, items, categories)?;
                let format = category(column).and_then(|c| c.numeric_format.as_ref());
                let cell = aglet_core::numeric_format::format_numeric_cell(Some(value), format);
                Some((summary_fn, cell))
            })
            .collect();
        totals.insert(item_column, None);
        totals
    });
    Some(SectionTable {
        headers,
        item_column,
        numeric,
        rows,
        totals,
    })
}

/// Renders a section's items as a text table with the configured section
/// columns as real columns and a TOTAL row when any column has a summary
/// configured (UX audit P2-CLI-1). Returns `None` when the section defines no
/// columns (caller falls back to the generic table).
pub(crate) fn render_section_column_table(
    view: &View,
    section_index: usize,
    items: &[Item],
    category_names: &HashMap<CategoryId, String>,
    sort_keys: &[SortKey],
    categories: &[Category],
) -> Option<String> {
    let table = section_table(
        view,
        section_index,
        items,
        category_names,
        sort_keys,
        categories,
    )?;
    let row = |id: String, status: &str, cells: Vec<String>| -> Vec<String> {
        [id, status.to_string()].into_iter().chain(cells).collect()
    };
    let headers = row("ID".to_string(), "STATUS", table.headers);
    let body: Vec<Vec<String>> = table
        .rows
        .into_iter()
        .map(|(item, cells)| row(item.id.to_string(), item.status_label(), cells))
        .collect();
    let totals = table.totals.map(|totals| {
        let mut cells: Vec<String> = totals
            .into_iter()
            .map(|total| {
                total.map_or_else(String::new, |(summary_fn, value)| {
                    format!("{value} ({})", summary_fn.label())
                })
            })
            .collect();
        cells[table.item_column] = "TOTAL".to_string();
        row(String::new(), "", cells)
    });

    let mut widths: Vec<usize> = headers.iter().map(|cell| cell.chars().count()).collect();
    for row in body.iter().chain(totals.iter()) {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let render_row = |cells: &[String]| {
        let padded: Vec<String> = cells
            .iter()
            .zip(&widths)
            .map(|(cell, width)| format!("{cell:<width$}"))
            .collect();
        format!("{}\n", padded.join("  ").trim_end())
    };
    let rule: Vec<String> = widths.iter().map(|width| "-".repeat(*width)).collect();
    let rule = format!("{}\n", rule.join("  "));

    let mut out = render_row(&headers) + &rule;
    if body.is_empty() {
        out.push_str("(no items)\n");
    }
    for row in &body {
        out.push_str(&render_row(row));
    }
    if let Some(totals) = totals {
        out.push_str(&rule);
        out.push_str(&render_row(&totals));
    }
    Some(out)
}

pub(crate) fn print_item_table(
    items: &[Item],
    category_names: &HashMap<CategoryId, String>,
    sort_keys: &[SortKey],
    categories: &[Category],
    style: TableStyle,
) {
    if style == TableStyle::Compact {
        let table = render_compact_item_table(items, category_names, sort_keys, categories);
        print!("{table}");
        return;
    }
    if items.is_empty() {
        println!("(no items)");
        return;
    }

    // Item ids are hyphenated UUIDs, always 36 characters wide.
    let indent = " ".repeat(36 + 2 + 6 + 2 + 19 + 2);
    println!("{:<36}  {:<6}  {:<19}  TITLE", "ID", "STATUS", "WHEN");
    println!("{}  ------  {}  -----", "-".repeat(36), "-".repeat(19));
    for item in sorted_rows(items, sort_keys, categories) {
        let when = item.when_date.map_or("-".to_string(), |dt| dt.to_string());
        let status = item.status_label();
        println!("{:<36}  {status:<6}  {when:<19}  {}", item.id, item.text);
        let categories = item_categories(item, category_names);
        if !categories.is_empty() {
            println!("{indent}categories: {}", categories.join(", "));
        }
        if let Some(note) = &item.note {
            println!("{indent}note: {}", note.replace('\n', " "));
        }
    }
}

pub(crate) fn print_category_tree(categories: &[Category]) {
    let mut roots: Vec<&Category> = categories.iter().filter(|c| c.parent.is_none()).collect();
    roots.sort_by_key(|c| c.name.to_ascii_lowercase());
    for root in roots {
        print_category_subtree(root, 0, categories);
    }
}

fn print_category_subtree(category: &Category, depth: usize, categories: &[Category]) {
    let flags: String = [
        (category.is_exclusive, " [exclusive]"),
        (!category.enable_implicit_string, " [no-implicit-string]"),
        (!category.is_actionable, " [non-actionable]"),
        (
            category.value_kind == CategoryValueKind::Numeric,
            " [numeric]",
        ),
        (category.value_kind == CategoryValueKind::Date, " [date]"),
    ]
    .iter()
    .filter_map(|(on, flag)| on.then_some(*flag))
    .collect();
    println!("{}- {}{}", "  ".repeat(depth), category.name, flags);

    for child_id in &category.children {
        if let Some(child) = categories.iter().find(|c| c.id == *child_id) {
            print_category_subtree(child, depth + 1, categories);
        }
    }
}
