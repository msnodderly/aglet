//! `view` subcommands.

use crate::*;

pub(crate) fn cmd_view(aglet: &Aglet<'_>, store: &Store, command: ViewCommand) -> CliResult {
    let _ = aglet;
    match command {
        ViewCommand::List => {
            let mut views = store.list_views()?;
            if let Ok(Some(workflow)) = resolve_workflow_config(store) {
                if let Ok(rq_view) = build_ready_queue_view(store, workflow) {
                    views.insert(0, rq_view);
                }
            }
            if views.is_empty() {
                println!("no views");
                return Ok(());
            }
            for view in views {
                println!(
                    "{} (sections={}, and={}, not={}, or={}, hide_dependent_items={})",
                    view.name,
                    view.sections.len(),
                    view.criteria.and_category_ids().count(),
                    view.criteria.not_category_ids().count(),
                    view.criteria.or_category_ids().count(),
                    view.hide_dependent_items
                );
            }
            println!("hint: use `aglet view show \"<name>\"` to see view contents");
        }
        ViewCommand::Show {
            name,
            sort,
            format,
            blocked,
            not_blocked,
        } => {
            if name.eq_ignore_ascii_case(READY_QUEUE_VIEW_NAME) {
                if blocked {
                    return Err(
                        "Ready Queue only shows claimable items; --blocked is not supported".into(),
                    );
                }
                if not_blocked {
                    return Err(
                        "Ready Queue already excludes blocked items; --not-blocked is redundant"
                            .into(),
                    );
                }
                return cmd_ready(store, sort, format, TableStyle::Verbose);
            }
            let categories = store.get_hierarchy()?;
            let category_names = category_name_map(&categories);
            let mut items = store.list_items()?;
            let blocked_item_ids = blocked_item_ids(store, &items)?;
            if let Some(blocked) = dependency_state_filter_from_flags(blocked, not_blocked) {
                retain_items_by_dependency_state(store, &mut items, blocked)?;
            }
            let view = view_by_name(store, &name)?;
            let sort_keys = parse_sort_specs(&sort, &categories)?;
            print_items_for_view(
                &view,
                &items,
                &categories,
                &category_names,
                &sort_keys,
                format,
                &blocked_item_ids,
                TableStyle::Verbose,
            )?;
        }
        ViewCommand::Pdf(args) => cmd_view_pdf(store, args)?,
        ViewCommand::Create {
            name,
            include,
            or_include,
            exclude,
            hide_unmatched,
            hide_dependent_items,
        } => {
            let categories = store.get_hierarchy()?;
            let mut view = View::new(name);
            view.show_unmatched = !hide_unmatched;
            view.hide_dependent_items = hide_dependent_items;
            view.criteria =
                query_from_category_names(&categories, &include, &or_include, &exclude)?;
            store.create_view(&view)?;
            println!("created view {}", view.name);
        }
        ViewCommand::Edit {
            name,
            hide_unmatched,
            hide_dependent_items,
        } => {
            ensure_not_ready_queue(&name)?;
            let mut view = view_by_name(store, &name)?;
            let before = (view.show_unmatched, view.hide_dependent_items);
            if let Some(hide_unmatched) = hide_unmatched {
                view.show_unmatched = !hide_unmatched;
            }
            view.hide_dependent_items = hide_dependent_items.unwrap_or(view.hide_dependent_items);
            if before == (view.show_unmatched, view.hide_dependent_items) {
                return Err(
                    "no editable view changes requested (pass --hide-unmatched and/or --hide-dependent-items)"
                        .into(),
                );
            }
            store.update_view(&view)?;
            println!("updated view {}", view.name);
        }
        ViewCommand::Clone {
            source_name,
            new_name,
        } => {
            ensure_not_ready_queue(&source_name)?;
            let source = view_by_name(store, &source_name)?;
            let cloned = store.clone_view(source.id, new_name)?;
            println!("cloned view {} -> {}", source_name, cloned.name);
        }
        ViewCommand::Rename { name, new_name } => {
            ensure_not_ready_queue(&name)?;
            let mut view = view_by_name(store, &name)?;
            view.name = new_name.clone();
            store.update_view(&view)?;
            println!("renamed view {name} -> {new_name}");
        }
        ViewCommand::Delete { name } => {
            ensure_not_ready_queue(&name)?;
            store.delete_view(view_by_name(store, &name)?.id)?;
            println!("deleted view {name}");
        }
        ViewCommand::SetSummary {
            name,
            section,
            column,
            func,
        } => {
            let mut view = mutable_view_by_name(store, &name)?;
            let category_names = category_name_map(&store.get_hierarchy()?);
            let col_lower = column.to_lowercase();
            let column_ref = section_mut(&mut view, section)?
                .columns
                .iter_mut()
                .find(|c| {
                    let name = category_names.get(&c.heading);
                    name.is_some_and(|name| name.to_lowercase() == col_lower)
                })
                .ok_or_else(|| format!("column '{column}' not found in section {section}"))?;
            column_ref.summary_fn = Some(func.into_model());
            let col_name = &category_names[&column_ref.heading];
            store.update_view(&view)?;
            println!(
                "set summary on view '{}' section {section} column '{col_name}' to {}",
                view.name,
                func.into_model().label()
            );
        }
        ViewCommand::Section { command } => match command {
            ViewSectionCommand::Add {
                name,
                title,
                include,
                or_include,
                exclude,
                show_children,
            } => {
                let categories = store.get_hierarchy()?;
                let mut view = mutable_view_by_name(store, &name)?;
                ensure_own_sections(&view)?;
                view.sections.push(Section {
                    title: title.clone(),
                    criteria: query_from_category_names(
                        &categories,
                        &include,
                        &or_include,
                        &exclude,
                    )?,
                    show_children,
                    ..Section::default()
                });
                store.update_view(&view)?;
                println!("added section {title} to view {}", view.name);
            }
            ViewSectionCommand::Remove { name, section } => {
                let mut view = mutable_view_by_name(store, &name)?;
                ensure_own_sections(&view)?;
                section_mut(&mut view, section)?;
                let removed = view.sections.remove(section);
                store.update_view(&view)?;
                println!("removed section {} from view {}", removed.title, view.name);
            }
            ViewSectionCommand::Update {
                name,
                section,
                title,
                include,
                or_include,
                exclude,
                clear_criteria,
                show_children,
                sort,
                clear_sort,
            } => {
                let categories = store.get_hierarchy()?;
                let mut view = mutable_view_by_name(store, &name)?;
                let has_criteria_flags = clear_criteria
                    || !include.is_empty()
                    || !or_include.is_empty()
                    || !exclude.is_empty();
                if has_criteria_flags || title.is_some() || show_children.is_some() {
                    ensure_own_sections(&view)?;
                }
                let section_ref = section_mut(&mut view, section)?;
                if let Some(title) = title {
                    section_ref.title = title;
                }
                if has_criteria_flags {
                    section_ref.criteria =
                        query_from_category_names(&categories, &include, &or_include, &exclude)?;
                }
                section_ref.show_children = show_children.unwrap_or(section_ref.show_children);
                if clear_sort || !sort.is_empty() {
                    section_ref.sort = parse_sort_specs(&sort, &categories)?;
                }
                store.update_view(&view)?;
                println!("updated section {section} in view {}", view.name);
            }
        },
        ViewCommand::Column { command } => {
            let categories = store.get_hierarchy()?;
            let category_names = category_name_map(&categories);
            match command {
                ViewColumnCommand::Add {
                    name,
                    section,
                    column,
                    kind,
                    width,
                    summary,
                } => {
                    let heading = category_id_by_name(&categories, &column)?;
                    let mut view = mutable_view_by_name(store, &name)?;
                    let default_kind = ColumnKind::for_heading(&column);
                    section_mut(&mut view, section)?.columns.push(Column {
                        kind: kind.map_or(default_kind, CliColumnKind::into_model),
                        heading,
                        width: width.unwrap_or(Column::DEFAULT_WIDTH),
                        summary_fn: summary.map(CliSummaryFn::into_model),
                    });
                    store.update_view(&view)?;
                    println!(
                        "added column {column} to view {} section {section}",
                        view.name
                    );
                }
                ViewColumnCommand::Remove {
                    name,
                    section,
                    column,
                } => {
                    let mut view = mutable_view_by_name(store, &name)?;
                    let section_ref = section_mut(&mut view, section)?;
                    let column_index = find_column_index(section_ref, &category_names, &column)?;
                    section_ref.remove_column(column_index);
                    store.update_view(&view)?;
                    println!(
                        "removed column {column} from view {} section {section}",
                        view.name
                    );
                }
                ViewColumnCommand::Update {
                    name,
                    section,
                    column,
                    kind,
                    width,
                    summary,
                } => {
                    if kind.is_none() && width.is_none() && summary.is_none() {
                        return Err(
                            "nothing to update: specify --kind, --width, and/or --summary".into(),
                        );
                    }
                    let mut view = mutable_view_by_name(store, &name)?;
                    let section_ref = section_mut(&mut view, section)?;
                    let column_index = find_column_index(section_ref, &category_names, &column)?;
                    let column_ref = &mut section_ref.columns[column_index];
                    if let Some(kind) = kind {
                        column_ref.kind = kind.into_model();
                    }
                    column_ref.width = width.unwrap_or(column_ref.width);
                    if let Some(summary) = summary {
                        column_ref.summary_fn = Some(summary.into_model());
                    }
                    store.update_view(&view)?;
                    println!(
                        "updated column {column} in view {} section {section}",
                        view.name
                    );
                }
            }
        }
        ViewCommand::Alias { command } => {
            let categories = store.get_hierarchy()?;
            match command {
                ViewAliasCommand::Set {
                    name,
                    category,
                    alias,
                } => {
                    let category_id = category_id_by_name(&categories, &category)?;
                    let mut view = mutable_view_by_name(store, &name)?;
                    view.category_aliases.insert(category_id, alias.clone());
                    store.update_view(&view)?;
                    println!("set alias for {category} in view {} to {alias}", view.name);
                }
                ViewAliasCommand::Clear { name, category } => {
                    let category_id = category_id_by_name(&categories, &category)?;
                    let mut view = mutable_view_by_name(store, &name)?;
                    view.category_aliases.remove(&category_id);
                    store.update_view(&view)?;
                    println!("cleared alias for {category} in view {}", view.name);
                }
            }
        }
        ViewCommand::SetItemLabel { name, label, clear } => {
            if clear && label.is_some() {
                return Err("--clear and <label> are mutually exclusive".into());
            }
            if !clear && label.is_none() {
                return Err("provide a label or pass --clear".into());
            }
            let mut view = mutable_view_by_name(store, &name)?;
            view.item_column_label = label;
            store.update_view(&view)?;
            println!("updated item column label for view {}", view.name);
        }
        ViewCommand::SetRemoveFromView {
            name,
            categories,
            clear,
        } => {
            if clear && !categories.is_empty() {
                return Err("--clear cannot be combined with category names".into());
            }
            if !clear && categories.is_empty() {
                return Err("provide one or more categories or pass --clear".into());
            }
            let hierarchy = store.get_hierarchy()?;
            let mut view = mutable_view_by_name(store, &name)?;
            // With --clear there are no names, so this yields the empty set.
            view.remove_from_view_unassign = names_to_category_ids(&hierarchy, &categories)?;
            store.update_view(&view)?;
            println!("updated remove-from-view categories for view {}", view.name);
        }
        ViewCommand::CreateDatebook {
            name,
            period,
            interval,
            anchor,
            date_source,
            end_source,
        } => {
            let categories = store.get_hierarchy()?;
            let date_source = date_source_by_name(&categories, &date_source)?;
            let end_source = end_source
                .map(|name| date_source_by_name(&categories, &name))
                .transpose()?;
            if end_source == Some(date_source) {
                return Err("--end-source is the same date as --date-source".into());
            }
            let config = DatebookConfig {
                period: period.into_model(),
                interval: interval.into_model(),
                anchor: anchor.into_model(),
                date_source,
                end_source,
                ..Default::default()
            };
            if !config.is_valid() {
                return Err(format!(
                    "invalid datebook config: {} interval is too coarse for {} period",
                    config.interval.label(),
                    config.period.label(),
                )
                .into());
            }
            let mut view = View::new(name);
            view.datebook_config = Some(config);
            store.create_view(&view)?;
            println!("created datebook view \"{}\"", view.name);
        }
        ViewCommand::DatebookBrowse { name, offset, step } => {
            let mut view = mutable_view_by_name(store, &name)?;
            let Some(config) = view.datebook_config.as_mut() else {
                return Err(format!("\"{}\" is not a datebook view", view.name).into());
            };
            match (offset, step) {
                (0, _) => (config.browse_offset, config.browse_interval_offset) = (0, 0),
                (_, BrowseStepArg::Window) => config.browse_offset += offset,
                (_, BrowseStepArg::Bucket) => config.browse_interval_offset += offset,
            }
            let (window_offset, bucket_offset) =
                (config.browse_offset, config.browse_interval_offset);
            store.update_view(&view)?;
            let bucket_note = match bucket_offset {
                0 => String::new(),
                _ => format!(" (bucket offset {bucket_offset})"),
            };
            println!(
                "browse offset for \"{}\" set to {window_offset}{bucket_note}",
                view.name
            );
        }
    }
    Ok(())
}

/// Rejects edits to the Ready Queue system view by name.
fn ensure_not_ready_queue(name: &str) -> CliResult {
    if name.eq_ignore_ascii_case(READY_QUEUE_VIEW_NAME) {
        return Err(format!("cannot modify system view: {READY_QUEUE_VIEW_NAME}").into());
    }
    Ok(())
}

/// Rejects section changes to a datebook, whose sections come from dates.
fn ensure_own_sections(view: &View) -> CliResult {
    if view.datebook_config.is_some() {
        return Err(format!(
            "{} is a datebook: its sections are its intervals. Set their columns with `view column` and their sort with `view section update --sort`, both for section 0",
            view.name
        )
        .into());
    }
    Ok(())
}

/// Loads a view for authoring, rejecting the system views.
fn mutable_view_by_name(store: &Store, name: &str) -> CliResult<View> {
    let view = view_by_name(store, name)?;
    ensure_mutable_view(&view)?;
    Ok(view)
}
