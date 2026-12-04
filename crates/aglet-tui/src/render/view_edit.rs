use super::*;

impl App {
    // -------------------------------------------------------------------------
    // ViewEdit (unified view editor)
    // -------------------------------------------------------------------------
    pub(crate) fn render_view_edit_screen(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let Some(state) = &self.view_edit_state else {
            return;
        };

        let view_settings_height = if area.height >= 28 {
            13
        } else if area.height >= 18 {
            9
        } else {
            0
        };
        let (view_settings_area, sections_root_area) = if view_settings_height > 0 {
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(view_settings_height), Constraint::Min(1)])
                .split(area);
            (Some(rows[0]), rows[1])
        } else {
            (None, area)
        };

        let preview_three_column = state.preview_visible
            && sections_root_area.width >= 120
            && sections_root_area.height >= 12;
        let preview_stacked_right = state.preview_visible && !preview_three_column;
        let panes = if preview_three_column {
            Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Percentage(36),
                    Constraint::Percentage(42),
                    Constraint::Percentage(22),
                ])
                .split(sections_root_area)
        } else {
            Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
                .split(sections_root_area)
        };
        let sections_area = panes[0];
        let (details_area, preview_area) = if preview_three_column && panes.len() > 2 {
            (panes[1], Some(panes[2]))
        } else if preview_stacked_right {
            let right = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Percentage(68), Constraint::Percentage(32)])
                .split(panes[1]);
            (right[0], Some(right[1]))
        } else {
            (panes[1], None)
        };

        let focused_border = Color::Cyan;
        let inactive_border = Color::Rgb(60, 70, 90);

        let category_names = category_name_map(&self.categories);
        let dim = Color::Rgb(110, 118, 138); // visible mid-gray for dimmed text

        if let Some(view_settings_area) = view_settings_area {
            let settings_focused = state.pane_focus == ViewEditPaneFocus::Details
                && state.region != ViewEditRegion::Sections;
            let settings_border = if settings_focused {
                focused_border
            } else {
                inactive_border
            };
            frame.render_widget(
                Block::default()
                    .title(if settings_focused {
                        "> VIEW SETTINGS "
                    } else {
                        " VIEW SETTINGS "
                    })
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(settings_border)),
                view_settings_area,
            );

            let inner = Rect {
                x: view_settings_area.x.saturating_add(1),
                y: view_settings_area.y.saturating_add(1),
                width: view_settings_area.width.saturating_sub(2),
                height: view_settings_area.height.saturating_sub(2),
            };
            if inner.width > 8 && inner.height > 0 {
                let columns = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
                    .split(inner);
                let sel_style = Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD);
                let row_marker = |active: bool| if active { "> " } else { "  " };
                let row_style = |active: bool| {
                    if active {
                        sel_style
                    } else {
                        Style::default()
                    }
                };
                let pad = 22usize;

                let editing_view_name =
                    matches!(state.inline_input, Some(ViewEditInlineInput::ViewName));
                let name_selected = settings_focused
                    && (Self::view_details_on_name_row(state) || editing_view_name);
                let name_line = if editing_view_name {
                    let label = format!(
                        "{}{:<width$}< ",
                        row_marker(name_selected),
                        "Name",
                        width = pad
                    );
                    Line::from(inline_edit_spans(
                        &label,
                        state.inline_buf.text(),
                        state.inline_buf.cursor(),
                        row_style(name_selected),
                        row_style(name_selected),
                    ))
                } else {
                    Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(name_selected),
                        "Name",
                        state.draft.name,
                        width = pad
                    ))
                };
                let view_type_selected =
                    settings_focused && Self::view_details_on_view_type_row(state);
                let view_type = if state.draft.datebook_config.is_some() {
                    "Datebook"
                } else {
                    "Board"
                };
                let view_type = if state.is_new_view {
                    view_type.to_string()
                } else {
                    format!("{view_type} (locked)")
                };
                let criteria_selected = settings_focused
                    && state.region == ViewEditRegion::Criteria
                    && !state.name_focused
                    && !state.view_type_focused;
                let criteria_summary = if state.draft.criteria.criteria.is_empty() {
                    "(no criteria - matches all items)".to_string()
                } else {
                    state
                        .draft
                        .criteria
                        .criteria
                        .iter()
                        .map(|criterion| {
                            let prefix = match criterion.mode {
                                CriterionMode::And => "Require",
                                CriterionMode::Not => "Exclude",
                                CriterionMode::Or => "Or",
                            };
                            let name = category_names
                                .get(&criterion.category_id)
                                .cloned()
                                .unwrap_or_else(|| "(deleted)".to_string());
                            format!("{prefix}: {name}")
                        })
                        .collect::<Vec<String>>()
                        .join("; ")
                };
                let when_include = if state.draft.criteria.virtual_include.is_empty() {
                    "(all)".to_string()
                } else {
                    when_bucket_options()
                        .iter()
                        .filter(|bucket| state.draft.criteria.virtual_include.contains(*bucket))
                        .map(|bucket| when_bucket_label(*bucket).to_string())
                        .collect::<Vec<String>>()
                        .join(", ")
                };
                let when_exclude = if state.draft.criteria.virtual_exclude.is_empty() {
                    "(none)".to_string()
                } else {
                    when_bucket_options()
                        .iter()
                        .filter(|bucket| state.draft.criteria.virtual_exclude.contains(*bucket))
                        .map(|bucket| when_bucket_label(*bucket).to_string())
                        .collect::<Vec<String>>()
                        .join(", ")
                };

                let mut left_items = vec![
                    ListItem::new(name_line).style(row_style(name_selected)),
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(view_type_selected),
                        "View type",
                        view_type,
                        width = pad
                    )))
                    .style(row_style(view_type_selected)),
                    ListItem::new(Line::from("")),
                    ListItem::new(Line::from("  Filter criteria:")),
                    ListItem::new(Line::from(format!(
                        "{}{}",
                        row_marker(criteria_selected),
                        criteria_summary
                    )))
                    .style(row_style(criteria_selected)),
                ];
                left_items.push(ListItem::new(Line::from("")));
                let date_include_selected = settings_focused
                    && state.region == ViewEditRegion::Unmatched
                    && state.unmatched_field_index == 0;
                left_items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(date_include_selected),
                        "Date range (include)",
                        when_include,
                        width = pad
                    )))
                    .style(row_style(date_include_selected)),
                );
                let date_exclude_selected = settings_focused
                    && state.region == ViewEditRegion::Unmatched
                    && state.unmatched_field_index == 1;
                left_items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(date_exclude_selected),
                        "Date range (exclude)",
                        when_exclude,
                        width = pad
                    )))
                    .style(row_style(date_exclude_selected)),
                );

                let display_mode = match state.draft.board_display_mode {
                    BoardDisplayMode::SingleLine => "single-line",
                    BoardDisplayMode::MultiLine => "multi-line",
                };
                let section_flow = match state.draft.section_flow {
                    SectionFlow::Vertical => "vertical (stacked lanes)",
                    SectionFlow::Horizontal => "horizontal (kanban lanes)",
                };
                let alias_count = state
                    .draft
                    .category_aliases
                    .values()
                    .filter(|alias| !alias.trim().is_empty())
                    .count();
                let alias_summary = if alias_count == 0 {
                    "(none)".to_string()
                } else {
                    format!("{alias_count} configured")
                };
                let unmatched_value = if state.draft.show_unmatched {
                    "shown"
                } else {
                    "hidden"
                };
                let hide_dependent = if state.draft.hide_dependent_items {
                    "yes"
                } else {
                    "no"
                };
                let mut right_items = Vec::new();
                for (field_index, label, value) in [
                    (2usize, "Display mode", display_mode.to_string()),
                    (3, "Section flow", section_flow.to_string()),
                    (
                        4,
                        "Empty sections",
                        state.draft.empty_sections.label().to_string(),
                    ),
                    (8, "Aliases", alias_summary),
                    (5, "Show unmatched", unmatched_value.to_string()),
                    (6, "Hide dependent", hide_dependent.to_string()),
                    (
                        7,
                        "Unmatched label",
                        format!("\"{}\"", state.draft.unmatched_label),
                    ),
                ] {
                    let selected = settings_focused
                        && state.region == ViewEditRegion::Unmatched
                        && state.unmatched_field_index == field_index;
                    right_items.push(
                        ListItem::new(Line::from(format!(
                            "{}{:<width$}{}",
                            row_marker(selected),
                            label,
                            value,
                            width = pad
                        )))
                        .style(row_style(selected)),
                    );
                }

                frame.render_widget(List::new(left_items), columns[0]);
                frame.render_widget(List::new(right_items), columns[1]);

                if editing_view_name && settings_focused {
                    let text_start = columns[0].x + 2 + pad as u16 + 2;
                    let cursor_x = text_start + state.inline_buf.cursor() as u16;
                    let max_x = columns[0].x + columns[0].width.saturating_sub(1);
                    frame.set_cursor_position((cursor_x.min(max_x), columns[0].y));
                }
            }
        }

        // ── Details pane (row-based, view or selected section) ──────────────
        {
            let criterion_mode_label = |mode: CriterionMode| -> &'static str {
                match mode {
                    CriterionMode::And => "Require",
                    CriterionMode::Not => "Exclude",
                    CriterionMode::Or => "Or",
                }
            };

            let criterion_mode_color = |mode: CriterionMode| -> Color {
                match mode {
                    CriterionMode::And => Color::Green,
                    CriterionMode::Not => Color::Red,
                    CriterionMode::Or => Color::Yellow,
                }
            };

            let summarize_query = |query: &Query| -> Vec<(CriterionMode, String)> {
                query
                    .criteria
                    .iter()
                    .map(|criterion| {
                        let name = category_names
                            .get(&criterion.category_id)
                            .cloned()
                            .unwrap_or_else(|| "(deleted)".to_string());
                        (
                            criterion.mode,
                            format!("{}: {}", criterion_mode_label(criterion.mode), name),
                        )
                    })
                    .collect()
            };

            let summarize_category_set = |set: &std::collections::HashSet<CategoryId>| -> String {
                if set.is_empty() {
                    return "(none)".to_string();
                }
                let mut names: Vec<String> = set
                    .iter()
                    .map(|id| {
                        category_names
                            .get(id)
                            .cloned()
                            .unwrap_or_else(|| "(deleted)".to_string())
                    })
                    .collect();
                names.sort_by_key(|s| s.to_ascii_lowercase());
                names.join(", ")
            };

            let show_view_details = view_settings_area.is_none()
                && (state.region != ViewEditRegion::Sections
                    || state.sections_view_row_selected
                    || state.draft.sections.get(state.section_index).is_none());
            let details_focused = state.pane_focus == ViewEditPaneFocus::Details
                && (view_settings_area.is_none() || state.region == ViewEditRegion::Sections);
            let details_border = if details_focused {
                focused_border
            } else {
                inactive_border
            };

            let mut items: Vec<ListItem<'_>> = Vec::new();
            let mut selected_line: Option<usize> = None;
            let title_base = if state.draft.datebook_config.is_some() {
                "GENERATED PERIODS"
            } else {
                "DETAILS"
            };
            let title = if details_focused {
                format!("> {title_base} ")
            } else {
                format!(" {title_base} ")
            };

            // Context banner: full-width colored bar distinguishing view vs section
            {
                let banner = if show_view_details {
                    let view_name = &state.draft.name;
                    ListItem::new(Line::from(vec![Span::styled(
                        format!(" VIEW: {} ", view_name),
                        Style::default().fg(Color::Black).bg(Color::Cyan),
                    )]))
                } else {
                    let section_name = state
                        .draft
                        .sections
                        .get(state.section_index)
                        .map(|s| s.title.as_str())
                        .unwrap_or("?");
                    ListItem::new(Line::from(vec![Span::styled(
                        format!(" SECTION: {} ", section_name),
                        Style::default().fg(Color::Black).bg(Color::Green),
                    )]))
                };
                items.push(banner);
            }

            if state.draft.datebook_config.is_some() {
                items.clear();
                let reference_date = jiff::Zoned::now().date();
                let resolved = resolve_view(
                    &state.draft,
                    &self.all_items,
                    &self.categories,
                    reference_date,
                );
                if resolved.sections.is_empty() {
                    items.push(ListItem::new(Line::from("  (no generated periods)")));
                } else {
                    let sel_style = Style::default()
                        .fg(Color::Black)
                        .bg(Color::Cyan)
                        .add_modifier(Modifier::BOLD);
                    for (idx, section) in resolved.sections.iter().enumerate() {
                        let subsection_count = section.subsections.len();
                        let count = if subsection_count == 0 {
                            section.items.len()
                        } else {
                            section.subsections.iter().map(|s| s.items.len()).sum()
                        };
                        let selected = details_focused
                            && idx == state.section_index.min(resolved.sections.len() - 1);
                        if selected {
                            selected_line = Some(items.len());
                        }
                        let marker = if selected { "> " } else { "  " };
                        let style = if selected {
                            sel_style
                        } else {
                            Style::default()
                        };
                        items.push(
                            ListItem::new(Line::from(format!(
                                "{}{:<24}{} item{}",
                                marker,
                                section.title,
                                count,
                                if count == 1 { "" } else { "s" }
                            )))
                            .style(style),
                        );
                    }
                }
            } else if show_view_details {
                let display_mode_label = match state.draft.board_display_mode {
                    BoardDisplayMode::SingleLine => "single-line",
                    BoardDisplayMode::MultiLine => "multi-line",
                };
                let section_flow_label = match state.draft.section_flow {
                    SectionFlow::Vertical => "vertical (stacked lanes)",
                    SectionFlow::Horizontal => "horizontal (kanban lanes)",
                };
                let empty_sections_label = state.draft.empty_sections.label();

                let separator_style = Style::default().fg(dim);
                let pad = 26; // column alignment width

                let sel_style = Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD);
                let row_marker = |active: bool| if active { "> " } else { "  " };
                // Helper: style + track selected_line for unmatched-region fields
                let style_for_unmatched_field =
                    |field_index: usize,
                     items: &[ListItem<'_>],
                     selected_line_ref: &mut Option<usize>| {
                        if details_focused
                            && state.region == ViewEditRegion::Unmatched
                            && state.unmatched_field_index == field_index
                        {
                            *selected_line_ref = Some(items.len());
                            sel_style
                        } else {
                            Style::default()
                        }
                    };
                let unmatched_field_selected = |field_index: usize| {
                    details_focused
                        && state.region == ViewEditRegion::Unmatched
                        && state.unmatched_field_index == field_index
                };

                // ── Name ──
                let editing_view_name =
                    matches!(state.inline_input, Some(ViewEditInlineInput::ViewName));
                let name_row_focused =
                    details_focused && Self::view_details_on_name_row(state) && !editing_view_name;
                let view_name_style = if editing_view_name || name_row_focused {
                    selected_line = Some(items.len());
                    sel_style
                } else {
                    Style::default()
                };
                let name_line = if editing_view_name {
                    let label = format!(
                        "{}{:<width$}◀ ",
                        row_marker(editing_view_name || name_row_focused),
                        "Name",
                        width = pad
                    );
                    Line::from(inline_edit_spans(
                        &label,
                        state.inline_buf.text(),
                        state.inline_buf.cursor(),
                        view_name_style,
                        view_name_style,
                    ))
                } else {
                    Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(name_row_focused),
                        "Name",
                        state.draft.name,
                        width = pad
                    ))
                };
                items.push(ListItem::new(name_line).style(view_name_style));

                let view_type_row_focused = details_focused
                    && Self::view_details_on_view_type_row(state)
                    && !editing_view_name;
                let view_type_style = if view_type_row_focused {
                    selected_line = Some(items.len());
                    sel_style
                } else {
                    Style::default()
                };
                let view_type_label = if state.draft.datebook_config.is_some() {
                    "Datebook"
                } else {
                    "Board"
                };
                let view_type_label = if state.is_new_view {
                    view_type_label.to_string()
                } else {
                    format!("{view_type_label} (locked)")
                };
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(view_type_row_focused),
                        "View type",
                        view_type_label,
                        width = pad
                    )))
                    .style(view_type_style),
                );

                // ── Separator ──
                items.push(ListItem::new(Line::from(Span::styled(
                    "  ─────────────────────────────────────────",
                    separator_style,
                ))));

                // ── Filter criteria ──
                items.push(ListItem::new(Line::from("  Filter criteria:")));

                let criteria_row_start = items.len();
                let criteria_lines = summarize_query(&state.draft.criteria);
                if criteria_lines.is_empty() {
                    let style = if details_focused && state.region == ViewEditRegion::Criteria {
                        selected_line = Some(criteria_row_start);
                        sel_style
                    } else {
                        Style::default()
                    };
                    items.push(
                        ListItem::new(Line::from(format!(
                            "{}  (no criteria — matches all items)",
                            row_marker(details_focused && state.region == ViewEditRegion::Criteria)
                        )))
                        .style(style),
                    );
                } else {
                    for (i, (mode, criterion)) in criteria_lines.iter().enumerate() {
                        let is_selected = details_focused
                            && state.region == ViewEditRegion::Criteria
                            && i == state.criteria_index;
                        if is_selected {
                            selected_line = Some(criteria_row_start + i);
                        }
                        let text_color = if is_selected {
                            Color::Black
                        } else {
                            criterion_mode_color(*mode)
                        };
                        let line = Line::from(vec![
                            Span::raw(format!("{}  ", row_marker(is_selected))),
                            Span::styled(criterion.clone(), Style::default().fg(text_color)),
                        ]);
                        let style = if is_selected {
                            sel_style
                        } else {
                            Style::default()
                        };
                        items.push(ListItem::new(line).style(style));
                    }
                }

                // ── Datebook config (only for datebook views) ──
                if let Some(config) = &state.draft.datebook_config {
                    items.push(ListItem::new(Line::from(Span::styled(
                        "  ─────────────────────────────────────────",
                        separator_style,
                    ))));
                    items.push(ListItem::new(Line::from("  Datebook config:")));

                    let datebook_fields: &[(&str, String)] = &[
                        ("Period", config.period.label().to_string()),
                        ("Interval", config.interval.label().to_string()),
                        ("Anchor", config.anchor.label().to_string()),
                        ("Date source", config.date_source.label().to_string()),
                    ];
                    for (fi, (label, value)) in datebook_fields.iter().enumerate() {
                        let is_selected = details_focused
                            && state.region == ViewEditRegion::Datebook
                            && state.datebook_field_index == fi;
                        if is_selected {
                            selected_line = Some(items.len());
                        }
                        let style = if is_selected {
                            sel_style
                        } else {
                            Style::default()
                        };
                        items.push(
                            ListItem::new(Line::from(format!(
                                "{}{:<width$}{}",
                                row_marker(is_selected),
                                label,
                                value,
                                width = pad
                            )))
                            .style(style),
                        );
                    }
                }

                // ── Separator ──
                items.push(ListItem::new(Line::from(Span::styled(
                    "  ─────────────────────────────────────────",
                    separator_style,
                ))));

                // ── Date range ──
                let when_include = if state.draft.criteria.virtual_include.is_empty() {
                    "(all)".to_string()
                } else {
                    when_bucket_options()
                        .iter()
                        .filter(|b| state.draft.criteria.virtual_include.contains(*b))
                        .map(|b| when_bucket_label(*b).to_string())
                        .collect::<Vec<String>>()
                        .join(", ")
                };
                let when_exclude = if state.draft.criteria.virtual_exclude.is_empty() {
                    "(none)".to_string()
                } else {
                    when_bucket_options()
                        .iter()
                        .filter(|b| state.draft.criteria.virtual_exclude.contains(*b))
                        .map(|b| when_bucket_label(*b).to_string())
                        .collect::<Vec<String>>()
                        .join(", ")
                };

                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(unmatched_field_selected(0)),
                        "Date range (include)",
                        when_include,
                        width = pad
                    )))
                    .style(style_for_unmatched_field(
                        0,
                        &items,
                        &mut selected_line,
                    )),
                );
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(unmatched_field_selected(1)),
                        "Date range (exclude)",
                        when_exclude,
                        width = pad
                    )))
                    .style(style_for_unmatched_field(
                        1,
                        &items,
                        &mut selected_line,
                    )),
                );

                // ── Separator ──
                items.push(ListItem::new(Line::from(Span::styled(
                    "  ─────────────────────────────────────────",
                    separator_style,
                ))));

                // ── Display ──
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(unmatched_field_selected(2)),
                        "Display mode",
                        display_mode_label,
                        width = pad
                    )))
                    .style(style_for_unmatched_field(
                        2,
                        &items,
                        &mut selected_line,
                    )),
                );
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(unmatched_field_selected(3)),
                        "Section flow",
                        section_flow_label,
                        width = pad
                    )))
                    .style(style_for_unmatched_field(
                        3,
                        &items,
                        &mut selected_line,
                    )),
                );
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(unmatched_field_selected(4)),
                        "Empty sections",
                        empty_sections_label,
                        width = pad
                    )))
                    .style(style_for_unmatched_field(
                        4,
                        &items,
                        &mut selected_line,
                    )),
                );

                let configured_aliases: Vec<_> = state
                    .draft
                    .category_aliases
                    .iter()
                    .filter(|(_, alias)| !alias.trim().is_empty())
                    .map(|(cat_id, alias)| {
                        let cat_name = self
                            .categories
                            .iter()
                            .find(|c| c.id == *cat_id)
                            .map(|c| c.name.as_str())
                            .unwrap_or("?");
                        (cat_name.to_string(), alias.clone())
                    })
                    .collect();
                let alias_summary = if configured_aliases.is_empty() {
                    "(none)".to_string()
                } else {
                    format!("{} configured", configured_aliases.len())
                };
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(unmatched_field_selected(8)),
                        "Aliases",
                        alias_summary,
                        width = pad
                    )))
                    .style(style_for_unmatched_field(
                        8,
                        &items,
                        &mut selected_line,
                    )),
                );
                // Show configured aliases as indented sub-rows (display-only)
                for (cat_name, alias) in &configured_aliases {
                    items.push(ListItem::new(Line::from(Span::styled(
                        format!("      {} \u{2192} {}", cat_name, alias),
                        Style::default().fg(MUTED_TEXT_COLOR),
                    ))));
                }

                // ── Separator ──
                items.push(ListItem::new(Line::from(Span::styled(
                    "  ─────────────────────────────────────────",
                    separator_style,
                ))));

                // ── Unmatched ──
                let unmatched_value = if state.draft.show_unmatched {
                    format!("yes, as \"{}\"", state.draft.unmatched_label)
                } else {
                    "hidden".to_string()
                };
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(unmatched_field_selected(5)),
                        "Show unmatched",
                        unmatched_value,
                        width = pad
                    )))
                    .style(style_for_unmatched_field(
                        5,
                        &items,
                        &mut selected_line,
                    )),
                );

                let hide_dependent_value = if state.draft.hide_dependent_items {
                    "yes".to_string()
                } else {
                    "no".to_string()
                };
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(unmatched_field_selected(6)),
                        "Hide dependent",
                        hide_dependent_value,
                        width = pad
                    )))
                    .style(style_for_unmatched_field(
                        6,
                        &items,
                        &mut selected_line,
                    )),
                );

                let editing_unmatched_label = matches!(
                    state.inline_input,
                    Some(ViewEditInlineInput::UnmatchedLabel)
                );
                let unmatched_label_style =
                    style_for_unmatched_field(7, &items, &mut selected_line);
                let unmatched_label_line = if editing_unmatched_label {
                    let label = format!(
                        "{}{:<width$}◀ ",
                        row_marker(unmatched_field_selected(7) || editing_unmatched_label),
                        "Unmatched label",
                        width = pad
                    );
                    Line::from(inline_edit_spans(
                        &label,
                        state.inline_buf.text(),
                        state.inline_buf.cursor(),
                        unmatched_label_style,
                        unmatched_label_style,
                    ))
                } else {
                    Line::from(format!(
                        "{}{:<width$}\"{}\"",
                        row_marker(unmatched_field_selected(7)),
                        "Unmatched label",
                        state.draft.unmatched_label,
                        width = pad
                    ))
                };
                items.push(ListItem::new(unmatched_label_line).style(unmatched_label_style));
            } else if !show_view_details && state.draft.sections.get(state.section_index).is_some()
            {
                let section = &state.draft.sections[state.section_index];
                let editing_title = matches!(
                    state.inline_input,
                    Some(ViewEditInlineInput::SectionTitle { section_index, .. })
                    if section_index == state.section_index
                );
                let title_text = if editing_title {
                    format!("◀ {}", state.inline_buf.text())
                } else {
                    section.title.clone()
                };

                let separator_style = Style::default().fg(dim);
                let pad = 26; // column alignment width

                let sel_style = Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD);
                let row_marker = |active: bool| if active { "> " } else { "  " };

                // Helper: style + track selected_line for a given field index
                let style_for_section_field =
                    |field_index: usize,
                     items: &[ListItem<'_>],
                     selected_line_ref: &mut Option<usize>| {
                        if details_focused
                            && state.region == ViewEditRegion::Sections
                            && state.section_details_field_index == field_index
                        {
                            *selected_line_ref = Some(items.len());
                            sel_style
                        } else {
                            Style::default()
                        }
                    };
                let section_field_selected = |field_index: usize| {
                    details_focused
                        && state.region == ViewEditRegion::Sections
                        && state.section_details_field_index == field_index
                };

                // ── Group 1: Identity ──
                let title_field_style = style_for_section_field(0, &items, &mut selected_line);
                let title_line = if editing_title {
                    let label = format!(
                        "{}{:<width$}◀ ",
                        row_marker(section_field_selected(0) || editing_title),
                        "Title",
                        width = pad
                    );
                    Line::from(inline_edit_spans(
                        &label,
                        state.inline_buf.text(),
                        state.inline_buf.cursor(),
                        title_field_style,
                        title_field_style,
                    ))
                } else {
                    Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(section_field_selected(0)),
                        "Title",
                        title_text,
                        width = pad
                    ))
                };
                items.push(ListItem::new(title_line).style(title_field_style));

                let criteria_lines = summarize_query(&section.criteria);
                let is_filter_selected = details_focused
                    && state.region == ViewEditRegion::Sections
                    && state.section_details_field_index == 1;
                if criteria_lines.is_empty() {
                    items.push(
                        ListItem::new(Line::from(format!(
                            "{}{:<width$}(none)",
                            row_marker(section_field_selected(1)),
                            "Filter",
                            width = pad
                        )))
                        .style(style_for_section_field(
                            1,
                            &items,
                            &mut selected_line,
                        )),
                    );
                } else {
                    let mut spans = vec![Span::raw(format!(
                        "{}{:<width$}",
                        row_marker(is_filter_selected),
                        "Filter",
                        width = pad
                    ))];
                    for (idx, (mode, text)) in criteria_lines.iter().enumerate() {
                        if idx > 0 {
                            spans.push(Span::raw("; "));
                        }
                        let text_color = if is_filter_selected {
                            Color::Black
                        } else {
                            criterion_mode_color(*mode)
                        };
                        spans.push(Span::styled(text.clone(), Style::default().fg(text_color)));
                    }
                    let line = Line::from(spans);
                    let style = if is_filter_selected {
                        selected_line = Some(items.len());
                        sel_style
                    } else {
                        Style::default()
                    };
                    items.push(ListItem::new(line).style(style));
                }

                // ── Separator ──
                items.push(ListItem::new(Line::from(Span::styled(
                    "  ─────────────────────────────────────────",
                    separator_style,
                ))));

                // ── Group 2: Display ──
                let columns_summary = if section.columns.is_empty() {
                    "(none)".to_string()
                } else {
                    section
                        .columns
                        .iter()
                        .map(|column| {
                            category_names
                                .get(&column.heading)
                                .cloned()
                                .unwrap_or_else(|| "(deleted)".to_string())
                        })
                        .collect::<Vec<String>>()
                        .join(", ")
                };
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(section_field_selected(2)),
                        "Columns",
                        columns_summary,
                        width = pad
                    )))
                    .style(style_for_section_field(
                        2,
                        &items,
                        &mut selected_line,
                    )),
                );
                let mode_label = match section.board_display_mode_override {
                    None => "(use view default)".to_string(),
                    Some(BoardDisplayMode::SingleLine) => "single-line".to_string(),
                    Some(BoardDisplayMode::MultiLine) => "multi-line".to_string(),
                };
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(section_field_selected(3)),
                        "Display mode",
                        mode_label,
                        width = pad
                    )))
                    .style(style_for_section_field(
                        3,
                        &items,
                        &mut selected_line,
                    )),
                );

                // ── Separator ──
                items.push(ListItem::new(Line::from(Span::styled(
                    "  ─────────────────────────────────────────",
                    separator_style,
                ))));

                // ── Group 3: Automation / Behavior ──
                let auto_assign_summary = {
                    let mut summary = summarize_category_set(&section.on_insert_assign);
                    if auto_assign_outside_criteria(
                        &section.on_insert_assign,
                        &section.criteria,
                        &self.categories,
                    ) {
                        summary.push_str("  \u{26A0} not in section criteria");
                    }
                    summary
                };
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(section_field_selected(4)),
                        "Auto-assign on add",
                        auto_assign_summary,
                        width = pad
                    )))
                    .style(style_for_section_field(
                        4,
                        &items,
                        &mut selected_line,
                    )),
                );
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(section_field_selected(5)),
                        "Auto-unassign on remove",
                        summarize_category_set(&section.on_remove_unassign),
                        width = pad
                    )))
                    .style(style_for_section_field(
                        5,
                        &items,
                        &mut selected_line,
                    )),
                );
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(section_field_selected(6)),
                        "Section layout",
                        self.view_edit_section_layout_value(section),
                        width = pad
                    )))
                    .style(style_for_section_field(
                        6,
                        &items,
                        &mut selected_line,
                    )),
                );
                if details_focused
                    && state.region == ViewEditRegion::Sections
                    && state.section_details_field_index == 6
                {
                    let help_style = Style::default().fg(Color::Rgb(170, 178, 198));
                    items.push(ListItem::new(Line::from(Span::styled(
                        "    Behavior:",
                        help_style,
                    ))));
                    items.push(ListItem::new(Line::from(Span::styled(
                        "    - Flat: keeps one section",
                        help_style,
                    ))));
                    items.push(ListItem::new(Line::from(Span::styled(
                        "    - Split: creates child lanes + \"(Other)\"",
                        help_style,
                    ))));
                    items.push(ListItem::new(Line::from(Span::styled(
                        "    Requirements: single Include parent, no Exclude/Any/Text/Date filters.",
                        help_style,
                    ))));
                }

                // ── Group 4: Date range (subset of view's date range) ──
                items.push(ListItem::new(Line::from(Span::styled(
                    "  ─────────────────────────────────────────",
                    separator_style,
                ))));

                let format_buckets =
                    |set: &std::collections::HashSet<WhenBucket>, empty_label: &str| -> String {
                        if set.is_empty() {
                            empty_label.to_string()
                        } else {
                            when_bucket_options()
                                .iter()
                                .filter(|b| set.contains(*b))
                                .map(|b| when_bucket_label(*b).to_string())
                                .collect::<Vec<String>>()
                                .join(", ")
                        }
                    };
                let section_include_label =
                    format_buckets(&section.criteria.virtual_include, "(inherit view)");
                let section_exclude_label =
                    format_buckets(&section.criteria.virtual_exclude, "(none)");
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(section_field_selected(7)),
                        "Date range (include)",
                        section_include_label,
                        width = pad
                    )))
                    .style(style_for_section_field(
                        7,
                        &items,
                        &mut selected_line,
                    )),
                );
                items.push(
                    ListItem::new(Line::from(format!(
                        "{}{:<width$}{}",
                        row_marker(section_field_selected(8)),
                        "Date range (exclude)",
                        section_exclude_label,
                        width = pad
                    )))
                    .style(style_for_section_field(
                        8,
                        &items,
                        &mut selected_line,
                    )),
                );
                if details_focused
                    && state.region == ViewEditRegion::Sections
                    && (state.section_details_field_index == 7
                        || state.section_details_field_index == 8)
                {
                    let help_style = Style::default().fg(Color::Rgb(170, 178, 198));
                    let view_include = &state.draft.criteria.virtual_include;
                    let view_summary = if view_include.is_empty() {
                        "any".to_string()
                    } else {
                        when_bucket_options()
                            .iter()
                            .filter(|b| view_include.contains(*b))
                            .map(|b| when_bucket_label(*b).to_string())
                            .collect::<Vec<String>>()
                            .join(", ")
                    };
                    items.push(ListItem::new(Line::from(Span::styled(
                        format!("    Section options limited to view range: {view_summary}"),
                        help_style,
                    ))));
                }
            } else {
                items.push(ListItem::new(Line::from("  No selection")));
            }

            let content_len = items.len();
            let block = Block::default()
                .title(title)
                .borders(Borders::ALL)
                .border_style(Style::default().fg(details_border));
            let mut list_state = Self::list_state_for(details_area, selected_line);
            frame.render_stateful_widget(
                List::new(items).block(block),
                details_area,
                &mut list_state,
            );
            Self::render_vertical_scrollbar(frame, details_area, content_len, list_state.offset());

            // Position the terminal cursor on the active inline text input.
            if state.inline_input.is_some() {
                if let Some(sel) = selected_line {
                    let offset = list_state.offset();
                    if sel >= offset {
                        let visible_row = (sel - offset) as u16;
                        // inner area: 1 for border
                        let inner_y = details_area.y + 1 + visible_row;
                        if inner_y < details_area.y + details_area.height.saturating_sub(1) {
                            // Compute x: the inline text is after "◀ " prefix inside
                            // the formatted row. Place cursor at the TextBuffer cursor.
                            let cursor_col = state.inline_buf.cursor();
                            // The text starts at: border(1) + padding(2) + label(pad=26) + "◀ "(2)
                            let text_start = details_area.x + 1 + 2 + 26 + 2;
                            let cursor_x = text_start + cursor_col as u16;
                            let max_x = details_area.x + details_area.width.saturating_sub(2);
                            frame.set_cursor_position((cursor_x.min(max_x), inner_y));
                        }
                    }
                }
            }
        }

        // ── Sections region ──────────────────────────────────────────────────
        {
            let inline_editing_section = state.inline_input.as_ref().and_then(|inp| {
                if let ViewEditInlineInput::SectionTitle { section_index, .. } = inp {
                    Some(*section_index)
                } else {
                    None
                }
            });

            let filter_active = !state.sections_filter_buf.trimmed().is_empty();
            let filter_editing = matches!(
                state.inline_input,
                Some(ViewEditInlineInput::SectionsFilter)
            );
            let dirty_marker = if state.dirty { " *" } else { "" };
            let datebook_mode = state.draft.datebook_config.is_some();
            let view_label = if datebook_mode {
                "DATEBOOK RULES".to_string()
            } else {
                format!("SECTIONS: {}", state.draft.name)
            };
            let sections_title: Line<'_> = if filter_editing {
                let prefix = format!(" {view_label}{dirty_marker}  /",);
                Line::from(inline_edit_spans(
                    &prefix,
                    state.sections_filter_buf.text(),
                    state.sections_filter_buf.cursor(),
                    Style::default(),
                    Style::default(),
                ))
            } else if filter_active {
                Line::from(format!(
                    " {view_label}{dirty_marker}  /{} ",
                    state.sections_filter_buf.text()
                ))
            } else {
                Line::from(format!(" {view_label}{dirty_marker} "))
            };
            let block = Block::default()
                .title(sections_title)
                .borders(Borders::ALL)
                .border_style(Style::default().fg(
                    if state.pane_focus == ViewEditPaneFocus::Sections {
                        focused_border
                    } else {
                        inactive_border
                    },
                ));

            let mut items: Vec<ListItem<'_>> = Vec::new();
            let mut selected_line: Option<usize> = None;
            let sections_pane_focused = state.pane_focus == ViewEditPaneFocus::Sections;

            let visible_section_indices: Vec<usize> = {
                let q = state.sections_filter_buf.trimmed().to_ascii_lowercase();
                if q.is_empty() {
                    (0..state.draft.sections.len()).collect()
                } else {
                    state
                        .draft
                        .sections
                        .iter()
                        .enumerate()
                        .filter_map(|(i, s)| {
                            if s.title.to_ascii_lowercase().contains(&q) {
                                Some(i)
                            } else {
                                None
                            }
                        })
                        .collect()
                }
            };

            if let Some(config) = &state.draft.datebook_config {
                let sel_style = Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD);
                let row_marker = |active: bool| if active { "> " } else { "  " };
                for (idx, (label, value)) in [
                    ("Period", config.period.label()),
                    ("Interval", config.interval.label()),
                    ("Anchor", config.anchor.label()),
                    ("Date source", config.date_source.label()),
                ]
                .iter()
                .enumerate()
                {
                    let selected = sections_pane_focused
                        && state.region == ViewEditRegion::Datebook
                        && state.datebook_field_index == idx;
                    if selected {
                        selected_line = Some(items.len());
                    }
                    let style = if selected {
                        sel_style
                    } else {
                        Style::default()
                    };
                    items.push(
                        ListItem::new(Line::from(format!(
                            "{}{:<18}{}",
                            row_marker(selected),
                            label,
                            value
                        )))
                        .style(style),
                    );
                }
                items.push(ListItem::new(Line::from("")));
                items.push(ListItem::new(Line::from(Span::styled(
                    "  Generated from item dates.",
                    Style::default().fg(dim),
                ))));
                items.push(ListItem::new(Line::from(Span::styled(
                    "  No manual section add/delete/reorder.",
                    Style::default().fg(dim),
                ))));
            } else if state.draft.sections.is_empty() {
                items.push(ListItem::new(Line::from("  (no sections — n:add)")));
            } else if visible_section_indices.is_empty() {
                items.push(ListItem::new(Line::from("  (no matching sections)")));
            } else {
                for i in visible_section_indices {
                    let section = &state.draft.sections[i];
                    let is_active_section =
                        i == state.section_index && !state.sections_view_row_selected;
                    if is_active_section {
                        selected_line = Some(items.len());
                    }
                    let cursor = if is_active_section && state.region == ViewEditRegion::Sections {
                        "▸"
                    } else {
                        " "
                    };
                    let style = if is_active_section && sections_pane_focused {
                        Style::default()
                            .fg(Color::Black)
                            .bg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    } else if is_active_section {
                        Style::default().add_modifier(Modifier::REVERSED)
                    } else {
                        Style::default()
                    };
                    let line = if inline_editing_section == Some(i) {
                        let prefix = format!(" {} {}. ", cursor, i + 1,);
                        Line::from(inline_edit_spans(
                            &prefix,
                            state.inline_buf.text(),
                            state.inline_buf.cursor(),
                            style,
                            style,
                        ))
                    } else {
                        Line::from(format!(" {} {}. {}", cursor, i + 1, section.title))
                    };
                    items.push(ListItem::new(line).style(style));
                }
            }

            let content_len = items.len();
            let mut list_state = Self::list_state_for(sections_area, selected_line);
            frame.render_stateful_widget(
                List::new(items).block(block),
                sections_area,
                &mut list_state,
            );
            Self::render_vertical_scrollbar(frame, sections_area, content_len, list_state.offset());

            // Position cursor for section title inline editing.
            if let Some(section_idx) = inline_editing_section {
                if let Some(sel) = selected_line {
                    let offset = list_state.offset();
                    if sel >= offset {
                        let visible_row = (sel - offset) as u16;
                        let inner_y = sections_area.y + 1 + visible_row;
                        if inner_y < sections_area.y + sections_area.height.saturating_sub(1) {
                            let cursor_col = state.inline_buf.cursor();
                            // Format: " {cursor}(1) {idx}.(varies) {text}"
                            let idx_width = format!("{}.", section_idx + 1).len();
                            let prefix_len = 1 + 1 + 1 + idx_width + 1; // " ▸ N. "
                            let text_start = sections_area.x + 1 + prefix_len as u16;
                            let cursor_x = text_start + cursor_col as u16;
                            let max_x = sections_area.x + sections_area.width.saturating_sub(2);
                            frame.set_cursor_position((cursor_x.min(max_x), inner_y));
                        }
                    }
                }
            }
            // Position cursor for sections filter in title bar.
            if filter_editing {
                let cursor_col = state.sections_filter_buf.cursor();
                // Title: " VIEW: {name}{dirty}  /{filter}◀ "
                let prefix_len = 1 + view_label.len() + dirty_marker.len() + 2 + 1; // " VIEW:...  /"
                let cursor_x = sections_area.x + 1 + prefix_len as u16 + cursor_col as u16;
                let max_x = sections_area.x + sections_area.width.saturating_sub(2);
                let cursor_y = sections_area.y;
                frame.set_cursor_position((cursor_x.min(max_x), cursor_y));
            }
        }

        // ── Preview pane (optional) ─────────────────────────────────────────
        if let Some(preview_area) = preview_area {
            let preview_focused = state.pane_focus == ViewEditPaneFocus::Preview;
            let preview_border = if preview_focused {
                focused_border
            } else {
                inactive_border
            };

            let reference_date = jiff::Zoned::now().date();
            let resolved = resolve_view(
                &state.draft,
                &self.all_items,
                &self.categories,
                reference_date,
            );
            let mut preview_items: Vec<ListItem<'_>> = Vec::new();
            preview_items.push(ListItem::new(Line::from(format!(
                "  Matches: {}",
                state.preview_count
            ))));
            preview_items.push(ListItem::new(Line::from(format!(
                "  Sections: {} configured",
                state.draft.sections.len()
            ))));
            preview_items.push(ListItem::new(Line::from("")));

            if resolved.sections.is_empty() {
                preview_items.push(ListItem::new(Line::from("  (no section lanes)")));
            } else {
                let sample_limit = 3usize;
                for section in &resolved.sections {
                    let subsection_count = section.subsections.len();
                    let section_count = if subsection_count == 0 {
                        section.items.len()
                    } else {
                        section.subsections.iter().map(|s| s.items.len()).sum()
                    };
                    preview_items.push(ListItem::new(Line::from(format!(
                        "  {}: {}",
                        section.title, section_count
                    ))));
                    if subsection_count > 0 {
                        preview_items.push(ListItem::new(Line::from(format!(
                            "    generated: {}",
                            subsection_count
                        ))));
                    }
                    // Show sample items
                    let sample_items = &section.items;
                    for item in sample_items.iter().take(sample_limit) {
                        let truncated = if item.text.len() > 30 {
                            format!("{}…", &item.text[..29])
                        } else {
                            item.text.clone()
                        };
                        preview_items.push(ListItem::new(Line::from(Span::styled(
                            format!("    {truncated}"),
                            Style::default().fg(dim),
                        ))));
                    }
                    if section_count > sample_limit {
                        preview_items.push(ListItem::new(Line::from(Span::styled(
                            format!("    ({} more)", section_count - sample_limit),
                            Style::default().fg(dim),
                        ))));
                    }
                }
            }

            let unmatched_count = resolved
                .unmatched
                .as_ref()
                .map(|items| items.len())
                .unwrap_or(0);
            preview_items.push(ListItem::new(Line::from("")));
            preview_items.push(ListItem::new(Line::from(format!(
                "  Unmatched: {} ({})",
                if state.draft.show_unmatched {
                    "shown"
                } else {
                    "hidden"
                },
                unmatched_count
            ))));
            preview_items.push(ListItem::new(Line::from(format!(
                "  Dependent items: {}",
                if state.draft.hide_dependent_items {
                    "hidden"
                } else {
                    "shown"
                }
            ))));

            let selected_preview_row = if preview_items.is_empty() {
                None
            } else {
                Some(
                    state
                        .preview_scroll
                        .min(preview_items.len().saturating_sub(1)),
                )
            };
            let content_len = preview_items.len();
            let mut list_state = Self::list_state_for(preview_area, selected_preview_row);
            frame.render_stateful_widget(
                List::new(preview_items)
                    .block(
                        Block::default()
                            .title(" PREVIEW ")
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(preview_border)),
                    )
                    .highlight_style(if preview_focused {
                        Style::default()
                            .fg(Color::Black)
                            .bg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                    }),
                preview_area,
                &mut list_state,
            );
            Self::render_vertical_scrollbar(frame, preview_area, content_len, list_state.offset());
        }

        // ── Picker overlay ───────────────────────────────────────────────────
        if let Some(overlay) = &state.overlay {
            let overlay_area = centered_rect(64, 72, area);
            frame.render_widget(Clear, overlay_area);
            match overlay {
                ViewEditOverlay::CategoryPicker { target } => {
                    let filtered_indices = self.view_edit_filtered_category_row_indices(state);
                    let selected_filtered_index = filtered_indices
                        .iter()
                        .position(|&i| i == state.picker_index)
                        .unwrap_or(0);
                    let is_criteria_picker = matches!(
                        target,
                        CategoryEditTarget::ViewCriteria | CategoryEditTarget::SectionCriteria
                    );
                    let is_alias_picker = matches!(target, CategoryEditTarget::ViewAliases);
                    let toggle_hint = if is_alias_picker {
                        "A/Enter edit alias"
                    } else if is_criteria_picker {
                        "Sp:cycle +/-:req/exc 0:clr Enter/Tab done"
                    } else {
                        "Space/Enter toggle"
                    };
                    let context_label = match target {
                        CategoryEditTarget::ViewCriteria => "View criteria".to_string(),
                        CategoryEditTarget::ViewAliases => "View aliases".to_string(),
                        CategoryEditTarget::SectionCriteria => {
                            let name = state
                                .draft
                                .sections
                                .get(state.section_index)
                                .map(|s| s.title.as_str())
                                .unwrap_or("?");
                            format!("Section \"{name}\" criteria")
                        }
                        CategoryEditTarget::SectionColumns => {
                            let name = state
                                .draft
                                .sections
                                .get(state.section_index)
                                .map(|s| s.title.as_str())
                                .unwrap_or("?");
                            format!("Section \"{name}\" columns")
                        }
                        CategoryEditTarget::SectionOnInsertAssign => {
                            let name = state
                                .draft
                                .sections
                                .get(state.section_index)
                                .map(|s| s.title.as_str())
                                .unwrap_or("?");
                            format!("Section \"{name}\" auto-assign")
                        }
                        CategoryEditTarget::SectionOnRemoveUnassign => {
                            let name = state
                                .draft
                                .sections
                                .get(state.section_index)
                                .map(|s| s.title.as_str())
                                .unwrap_or("?");
                            format!("Section \"{name}\" auto-unassign")
                        }
                    };
                    let pos_label = format!(
                        "{}/{}",
                        (selected_filtered_index + 1).min(filtered_indices.len().max(1)),
                        filtered_indices.len()
                    );
                    let title = if is_criteria_picker {
                        format!(" {context_label}  {pos_label}  ({toggle_hint}) ")
                    } else {
                        format!(" {context_label}  {pos_label}  ({toggle_hint}, Esc done) ")
                    };
                    let section_index = state.section_index;
                    let items: Vec<ListItem<'_>> = self
                        .category_rows
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| filtered_indices.contains(i))
                        .map(|(i, row)| {
                            let indent = "  ".repeat(row.depth);
                            let is_criteria_target = matches!(
                                target,
                                CategoryEditTarget::ViewCriteria
                                    | CategoryEditTarget::SectionCriteria
                            );
                            let criterion_mode = if is_criteria_target {
                                let query = match target {
                                    CategoryEditTarget::ViewCriteria => Some(&state.draft.criteria),
                                    CategoryEditTarget::ViewAliases => None,
                                    CategoryEditTarget::SectionCriteria => {
                                        state.draft.sections.get(section_index).map(|s| &s.criteria)
                                    }
                                    _ => None,
                                };
                                query.and_then(|q| q.mode_for(row.id))
                            } else {
                                None
                            };
                            let selected_style = if i == state.picker_index {
                                Style::default()
                                    .fg(Color::Black)
                                    .bg(Color::Cyan)
                                    .add_modifier(Modifier::BOLD)
                            } else {
                                Style::default()
                            };
                            if is_criteria_target {
                                let is_selected = i == state.picker_index;
                                let (glyph, label, glyph_color) = match criterion_mode {
                                    None => (" ", "", dim),
                                    Some(CriterionMode::And) => ("+", " Require", Color::Green),
                                    Some(CriterionMode::Not) => ("-", " Exclude", Color::Red),
                                    Some(CriterionMode::Or) => ("*", " Or", Color::Yellow),
                                };
                                let fg = if is_selected {
                                    Color::Black
                                } else {
                                    glyph_color
                                };
                                let glyph_style = Style::default().fg(fg);
                                let label_style = if is_selected {
                                    Style::default().fg(Color::Black)
                                } else {
                                    Style::default().fg(glyph_color).add_modifier(Modifier::DIM)
                                };
                                let name_style = if is_selected {
                                    Style::default().fg(Color::Black)
                                } else {
                                    Style::default()
                                };
                                let line = Line::from(vec![
                                    Span::raw(indent.to_string()),
                                    Span::styled(format!("[{glyph}]"), glyph_style),
                                    Span::styled(format!(" {}", row.name), name_style),
                                    Span::styled(label.to_string(), label_style),
                                ]);
                                ListItem::new(line).style(selected_style)
                            } else if is_alias_picker {
                                let active_alias_edit = matches!(
                                    state.inline_input,
                                    Some(ViewEditInlineInput::CategoryAlias { category_id })
                                    if category_id == row.id
                                );
                                let current_alias = if active_alias_edit {
                                    state.inline_buf.text().to_string()
                                } else {
                                    state
                                        .draft
                                        .category_aliases
                                        .get(&row.id)
                                        .cloned()
                                        .unwrap_or_default()
                                };
                                let alias_text = if current_alias.trim().is_empty() {
                                    "(none)".to_string()
                                } else {
                                    current_alias
                                };
                                if active_alias_edit {
                                    let prefix = format!("{indent}{}  alias: ", row.name);
                                    ListItem::new(Line::from(inline_edit_spans(
                                        &prefix,
                                        state.inline_buf.text(),
                                        state.inline_buf.cursor(),
                                        selected_style,
                                        selected_style,
                                    )))
                                    .style(selected_style)
                                } else {
                                    let label =
                                        format!("{indent}{}  alias: {alias_text}", row.name);
                                    ListItem::new(Line::from(label)).style(selected_style)
                                }
                            } else {
                                let checked = match target {
                                    CategoryEditTarget::ViewAliases => false,
                                    CategoryEditTarget::SectionColumns => state
                                        .draft
                                        .sections
                                        .get(section_index)
                                        .map(|section| {
                                            section.columns.iter().any(|col| col.heading == row.id)
                                        })
                                        .unwrap_or(false),
                                    CategoryEditTarget::SectionOnInsertAssign => state
                                        .draft
                                        .sections
                                        .get(section_index)
                                        .map(|section| section.on_insert_assign.contains(&row.id))
                                        .unwrap_or(false),
                                    CategoryEditTarget::SectionOnRemoveUnassign => state
                                        .draft
                                        .sections
                                        .get(section_index)
                                        .map(|section| section.on_remove_unassign.contains(&row.id))
                                        .unwrap_or(false),
                                    _ => false,
                                };
                                let invalid_reason =
                                    if matches!(target, CategoryEditTarget::SectionColumns) {
                                        self.categories
                                            .iter()
                                            .find(|cat| cat.id == row.id)
                                            .and_then(column_heading_ineligibility_reason)
                                    } else {
                                        None
                                    };
                                let checkbox = if invalid_reason.is_some() {
                                    "-"
                                } else if checked {
                                    "x"
                                } else {
                                    " "
                                };
                                let spans = vec![
                                    Span::raw(indent.to_string()),
                                    Span::styled(
                                        format!("[{checkbox}] "),
                                        if invalid_reason.is_some() && i != state.picker_index {
                                            Style::default().fg(dim)
                                        } else {
                                            Style::default()
                                        },
                                    ),
                                    Span::styled(
                                        row.name.clone(),
                                        if invalid_reason.is_some() && i != state.picker_index {
                                            Style::default().fg(dim)
                                        } else {
                                            Style::default()
                                        },
                                    ),
                                ];
                                ListItem::new(Line::from(spans)).style(selected_style)
                            }
                        })
                        .collect();
                    let block = Block::default()
                        .title(title)
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Yellow));
                    let mut list_state = Self::list_state_for(
                        overlay_area,
                        if filtered_indices.is_empty() {
                            None
                        } else {
                            Some(selected_filtered_index)
                        },
                    );
                    frame.render_stateful_widget(
                        List::new(items).block(block),
                        overlay_area,
                        &mut list_state,
                    );

                    // Position cursor for alias inline editing inside the overlay.
                    if is_alias_picker {
                        if let Some(ViewEditInlineInput::CategoryAlias { category_id }) =
                            &state.inline_input
                        {
                            // Find the row for this category in the filtered list.
                            if let Some(row) =
                                self.category_rows.iter().find(|r| r.id == *category_id)
                            {
                                let vis_sel = selected_filtered_index;
                                let offset = list_state.offset();
                                if vis_sel >= offset {
                                    let visible_row = (vis_sel - offset) as u16;
                                    let inner_y = overlay_area.y + 1 + visible_row;
                                    if inner_y
                                        < overlay_area.y + overlay_area.height.saturating_sub(1)
                                    {
                                        let indent_len = 2 * row.depth;
                                        let name_len = row.name.len();
                                        let prefix_len = indent_len + name_len + "  alias: ".len();
                                        let cursor_col = state.inline_buf.cursor();
                                        let cursor_x = overlay_area.x
                                            + 1
                                            + prefix_len as u16
                                            + cursor_col as u16;
                                        let max_x =
                                            overlay_area.x + overlay_area.width.saturating_sub(2);
                                        frame.set_cursor_position((cursor_x.min(max_x), inner_y));
                                    }
                                }
                            }
                        }
                    }
                }
                ViewEditOverlay::BucketPicker { target } => {
                    let view_include = &state.draft.criteria.virtual_include;
                    let options: Vec<WhenBucket> =
                        if target.is_section() && !view_include.is_empty() {
                            when_bucket_options()
                                .iter()
                                .copied()
                                .filter(|b| view_include.contains(b))
                                .collect()
                        } else {
                            when_bucket_options().to_vec()
                        };
                    let selected_set: Option<&std::collections::HashSet<WhenBucket>> = match target
                    {
                        BucketEditTarget::ViewVirtualInclude => {
                            Some(&state.draft.criteria.virtual_include)
                        }
                        BucketEditTarget::ViewVirtualExclude => {
                            Some(&state.draft.criteria.virtual_exclude)
                        }
                        BucketEditTarget::SectionVirtualInclude => state
                            .draft
                            .sections
                            .get(state.section_index)
                            .map(|s| &s.criteria.virtual_include),
                        BucketEditTarget::SectionVirtualExclude => state
                            .draft
                            .sections
                            .get(state.section_index)
                            .map(|s| &s.criteria.virtual_exclude),
                    };
                    let items: Vec<ListItem<'_>> = options
                        .iter()
                        .enumerate()
                        .map(|(i, bucket)| {
                            let checked = selected_set
                                .map(|set| set.contains(bucket))
                                .unwrap_or(false);
                            let mark = if checked { "[x]" } else { "[ ]" };
                            let label = format!("  {} {}", mark, when_bucket_label(*bucket));
                            let style = if i == state.picker_index {
                                Style::default()
                                    .fg(Color::Black)
                                    .bg(Color::Cyan)
                                    .add_modifier(Modifier::BOLD)
                            } else {
                                Style::default()
                            };
                            ListItem::new(Line::from(label)).style(style)
                        })
                        .collect();
                    let title = match target {
                        BucketEditTarget::ViewVirtualInclude => " View date range — include ",
                        BucketEditTarget::ViewVirtualExclude => " View date range — exclude ",
                        BucketEditTarget::SectionVirtualInclude => " Section date range — include ",
                        BucketEditTarget::SectionVirtualExclude => " Section date range — exclude ",
                    };
                    let block = Block::default()
                        .title(title)
                        .title_bottom(" Space:toggle  C:clear  Esc:close ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Yellow));
                    let mut list_state =
                        Self::list_state_for(overlay_area, Some(state.picker_index));
                    frame.render_stateful_widget(
                        List::new(items).block(block),
                        overlay_area,
                        &mut list_state,
                    );
                }
            }
        }

        // ── Discard confirmation overlay ──────────────────────────────────────
        if state.discard_confirm {
            let w = area.width.min(48);
            let h = 5;
            let x = area.x + area.width.saturating_sub(w) / 2;
            let y = area.y + area.height.saturating_sub(h) / 2;
            let overlay_area = Rect::new(x, y, w, h);
            frame.render_widget(Clear, overlay_area);
            frame.render_widget(
                Paragraph::new(vec![
                    Line::from("Save changes before closing?"),
                    Line::from(""),
                    Line::from("y: save and close   n: discard   Esc: keep editing"),
                ])
                .block(
                    Block::default()
                        .title(" Confirm ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Yellow)),
                )
                .wrap(Wrap { trim: false }),
                overlay_area,
            );
        }

        if let Some(section_index) = state.section_delete_confirm {
            let section_name = state
                .draft
                .sections
                .get(section_index)
                .map(|s| s.title.clone())
                .unwrap_or_else(|| "(missing)".to_string());
            let w = area.width.min(64);
            let h = 6;
            let x = area.x + area.width.saturating_sub(w) / 2;
            let y = area.y + area.height.saturating_sub(h) / 2;
            let overlay_area = Rect::new(x, y, w, h);
            frame.render_widget(Clear, overlay_area);
            frame.render_widget(
                Paragraph::new(vec![
                    Line::from("Delete section?"),
                    Line::from(format!("\"{section_name}\"")),
                    Line::from(""),
                    Line::from("y:confirm  Esc:cancel"),
                ])
                .block(
                    Block::default()
                        .title(" Confirm Delete ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Yellow)),
                )
                .wrap(Wrap { trim: false }),
                overlay_area,
            );
        }
    }
}
