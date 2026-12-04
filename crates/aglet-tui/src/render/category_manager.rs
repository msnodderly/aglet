use super::*;

fn condition_match_mode_copy(mode: ConditionMatchMode) -> &'static str {
    match mode {
        ConditionMatchMode::Any => "ANY",
        ConditionMatchMode::All => "ALL",
    }
}

impl App {
    pub(crate) fn category_manager_action_cursor_position(&self, area: Rect) -> Option<(u16, u16)> {
        if self.mode != Mode::CategoryManager || area.width < 3 || area.height < 3 {
            return None;
        }
        let inner = Rect {
            x: area.x.saturating_add(1),
            y: area.y.saturating_add(1),
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(2),
        };
        if inner.width == 0 || inner.height == 0 {
            return None;
        }
        let max_x = inner.x.saturating_add(inner.width.saturating_sub(1));

        if let Some(action) = self.category_manager_inline_action() {
            match action {
                CategoryInlineAction::Rename { buf, .. } => {
                    let prefix_len = "Rename> ".chars().count().min(u16::MAX as usize) as u16;
                    let cursor_chars = buf.cursor().min(u16::MAX as usize) as u16;
                    let cursor_x = inner
                        .x
                        .saturating_add(prefix_len)
                        .saturating_add(cursor_chars)
                        .min(max_x);
                    return Some((cursor_x, inner.y));
                }
                CategoryInlineAction::DeleteConfirm { .. } => {}
            }
            return None;
        }

        if self.category_manager_focus() == Some(CategoryManagerFocus::Filter)
            && self.category_manager_filter_editing()
        {
            let prefix_len = "Filter: ".chars().count().min(u16::MAX as usize) as u16;
            let cursor_chars = self
                .category_manager
                .as_ref()
                .map(|state| state.filter.cursor())
                .unwrap_or(0)
                .min(u16::MAX as usize) as u16;
            let cursor_x = inner
                .x
                .saturating_add(prefix_len)
                .saturating_add(cursor_chars)
                .min(max_x);
            return Some((cursor_x, inner.y));
        }

        None
    }

    pub(crate) fn category_manager_details_cursor_position(
        &self,
        area: Rect,
    ) -> Option<(u16, u16)> {
        if self.mode != Mode::CategoryManager || area.width < 3 || area.height < 3 {
            return None;
        }
        if self.category_manager_focus() != Some(CategoryManagerFocus::Details) {
            return None;
        }
        let input = self.category_manager_details_inline_input()?;
        let inner = Rect {
            x: area.x.saturating_add(1),
            y: area.y.saturating_add(1),
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(2),
        };
        if inner.width == 0 || inner.height == 0 {
            return None;
        }

        let is_numeric_category = self
            .selected_category_row()
            .map(|row| row.value_kind == CategoryValueKind::Numeric)
            .unwrap_or(false);
        if !is_numeric_category {
            return None;
        }
        let flags_height = 7;
        let details_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(CATEGORY_DETAILS_INFO_HEIGHT_NUMERIC),
                Constraint::Length(flags_height),
                Constraint::Min(5),
                Constraint::Length(2),
            ])
            .split(inner);
        let flags_inner = Rect {
            x: details_chunks[1].x.saturating_add(1),
            y: details_chunks[1].y.saturating_add(1),
            width: details_chunks[1].width.saturating_sub(2),
            height: details_chunks[1].height.saturating_sub(2),
        };
        if flags_inner.width == 0 || flags_inner.height == 0 {
            return None;
        }
        let max_x = flags_inner
            .x
            .saturating_add(flags_inner.width.saturating_sub(1));
        let (line_offset, prefix) = match input.field {
            CategoryManagerDetailsInlineField::DecimalPlaces => (1u16, "  Decimal places: "),
            CategoryManagerDetailsInlineField::CurrencySymbol => (2u16, "  Currency symbol: "),
        };
        let prefix_len = prefix.chars().count().min(u16::MAX as usize) as u16;
        let cursor_chars = input.buffer.cursor().min(u16::MAX as usize) as u16;
        Some((
            flags_inner
                .x
                .saturating_add(prefix_len)
                .saturating_add(cursor_chars)
                .min(max_x),
            flags_inner.y.saturating_add(line_offset),
        ))
    }

    pub(crate) fn category_manager_condition_cursor_position(
        &self,
        area: Rect,
    ) -> Option<(u16, u16)> {
        if self.mode != Mode::CategoryManager || area.width < 3 || area.height < 3 {
            return None;
        }
        let edit = self.category_manager_condition_edit()?;
        if !edit.picker_open || !matches!(edit.editor_kind, ConditionEditorKind::DateEditor) {
            return None;
        }

        let w = area.width.min(60);
        let h = area.height.min(24);
        let x = area.x + area.width.saturating_sub(w) / 2;
        let y = area.y + area.height.saturating_sub(h) / 2;
        let overlay_area = Rect::new(x, y, w, h);
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(8),
                Constraint::Length(1),
            ])
            .split(overlay_area);

        let inner = Rect {
            x: chunks[1].x.saturating_add(1),
            y: chunks[1].y.saturating_add(1),
            width: chunks[1].width.saturating_sub(2),
            height: chunks[1].height.saturating_sub(2),
        };
        if inner.width == 0 || inner.height == 0 {
            return None;
        }
        let max_x = inner.x.saturating_add(inner.width.saturating_sub(1));
        let text_width = inner.width as usize;

        let (line_offset, prefix, cursor_chars): (u16, String, u16) =
            match edit.draft_date.field_focus {
                DateConditionField::Source => (
                    0u16,
                    "> Source:   ".to_string(),
                    render_date_source(edit.draft_date.source)
                        .chars()
                        .count()
                        .min(u16::MAX as usize) as u16,
                ),
                DateConditionField::Match => {
                    let value = draft_match_label(edit.draft_date.kind);
                    (
                        1u16,
                        "> Match:    ".to_string(),
                        value.chars().count().min(u16::MAX as usize) as u16,
                    )
                }
                DateConditionField::Value if draft_uses_value_field(edit.draft_date.kind) => {
                    let prefix = format!("> {}:    ", draft_value_label(edit.draft_date.kind));
                    let available = text_width.saturating_sub(prefix.chars().count());
                    let (_, cursor) = clip_text_for_row(
                        edit.draft_date.value_input.text(),
                        edit.draft_date.value_input.cursor(),
                        available,
                        true,
                    );
                    (2u16, prefix, cursor.min(u16::MAX as usize) as u16)
                }
                DateConditionField::From if draft_uses_range_fields(edit.draft_date.kind) => {
                    let prefix = "> From:     ".to_string();
                    let available = text_width.saturating_sub(prefix.chars().count());
                    let (_, cursor) = clip_text_for_row(
                        edit.draft_date.from_input.text(),
                        edit.draft_date.from_input.cursor(),
                        available,
                        true,
                    );
                    (2u16, prefix, cursor.min(u16::MAX as usize) as u16)
                }
                DateConditionField::Through if draft_uses_range_fields(edit.draft_date.kind) => {
                    let prefix = "> Through:  ".to_string();
                    let available = text_width.saturating_sub(prefix.chars().count());
                    let (_, cursor) = clip_text_for_row(
                        edit.draft_date.through_input.text(),
                        edit.draft_date.through_input.cursor(),
                        available,
                        true,
                    );
                    (3u16, prefix, cursor.min(u16::MAX as usize) as u16)
                }
                _ => return None,
            };

        let prefix_len = prefix.chars().count().min(u16::MAX as usize) as u16;
        Some((
            inner
                .x
                .saturating_add(prefix_len)
                .saturating_add(cursor_chars)
                .min(max_x),
            inner.y.saturating_add(line_offset),
        ))
    }

    fn render_condition_edit_overlay(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let Some(edit) = self.category_manager_condition_edit() else {
            return;
        };
        let category_name = self
            .selected_category_row()
            .map(|r| r.name.clone())
            .unwrap_or_default();
        let category = self
            .selected_category_row()
            .and_then(|row| self.categories.iter().find(|c| c.id == row.id));
        let selected_category_id = category.map(|c| c.id);

        let w = area.width.min(60);
        let h = area.height.min(24);
        let x = area.x + area.width.saturating_sub(w) / 2;
        let y = area.y + area.height.saturating_sub(h) / 2;
        let overlay_area = Rect::new(x, y, w, h);
        frame.render_widget(Clear, overlay_area);

        let category_names: std::collections::HashMap<CategoryId, &str> = self
            .categories
            .iter()
            .map(|c| (c.id, c.name.as_str()))
            .collect();

        if edit.picker_open {
            match edit.editor_kind {
                ConditionEditorKind::ProfilePicker => {
                    let title = if edit.condition_index.is_some() {
                        format!(" Edit Condition: {} ", category_name)
                    } else {
                        format!(" New Condition: {} ", category_name)
                    };

                    let chunks = Layout::default()
                        .direction(Direction::Vertical)
                        .constraints([
                            Constraint::Length(3),
                            Constraint::Min(8),
                            Constraint::Length(1),
                        ])
                        .split(overlay_area);

                    let resolve = |id: CategoryId| -> String {
                        category_names.get(&id).unwrap_or(&"(deleted)").to_string()
                    };
                    let trigger = edit.draft_query.format_trigger(&resolve);
                    let summary_text = if edit.draft_query.criteria.is_empty() {
                        "(no criteria selected yet)".to_string()
                    } else {
                        format!("{} -> {}", trigger, category_name)
                    };
                    frame.render_widget(
                        Paragraph::new(vec![Line::from(Span::styled(
                            summary_text,
                            Style::default().fg(MUTED_TEXT_COLOR),
                        ))])
                        .block(
                            Block::default()
                                .title(title)
                                .borders(Borders::ALL)
                                .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS)),
                        )
                        .wrap(Wrap { trim: false }),
                        chunks[0],
                    );

                    let filtered_indices: Vec<usize> = self
                        .category_rows
                        .iter()
                        .enumerate()
                        .filter(|(_, row)| !row.is_reserved)
                        .map(|(i, _)| i)
                        .collect();
                    let selected_row = filtered_indices
                        .iter()
                        .position(|&idx| idx == edit.picker_index)
                        .unwrap_or(0);

                    let items: Vec<ListItem<'_>> = filtered_indices
                        .iter()
                        .filter_map(|idx| self.category_rows.get(*idx))
                        .map(|row| {
                            let mode = edit.draft_query.mode_for(row.id);
                            let is_self = Some(row.id) == selected_category_id;
                            let (prefix, color) = if is_self {
                                match mode {
                                    Some(_) => ("[!] ", MUTED_TEXT_COLOR),
                                    None => ("[ ] ", MUTED_TEXT_COLOR),
                                }
                            } else {
                                match mode {
                                    Some(CriterionMode::And) => ("[+] ", Color::Green),
                                    Some(CriterionMode::Not) => ("[-] ", Color::Red),
                                    Some(CriterionMode::Or) => ("[*] ", Color::Yellow),
                                    None => ("    ", Color::White),
                                }
                            };
                            let label = format!(
                                "{}{}{}{}",
                                "  ".repeat(row.depth),
                                prefix,
                                row.name,
                                if is_self { " (self)" } else { "" }
                            );
                            ListItem::new(Line::from(Span::styled(
                                label,
                                Style::default().fg(color),
                            )))
                        })
                        .collect();

                    let mut state = ListState::default().with_selected(Some(selected_row));
                    frame.render_stateful_widget(
                        List::new(items)
                            .highlight_symbol("> ")
                            .highlight_style(selected_row_style())
                            .block(
                                Block::default()
                                    .borders(Borders::ALL)
                                    .border_style(Style::default().fg(CATEGORY_MANAGER_EDIT_FOCUS)),
                            ),
                        chunks[1],
                        &mut state,
                    );

                    frame.render_widget(
                        Paragraph::new(Line::from(Span::styled(
                            "Space:cycle  +/-/3:set  0:clear  Enter:save  Esc:cancel",
                            Style::default().fg(MUTED_TEXT_COLOR),
                        ))),
                        chunks[2],
                    );
                }
                ConditionEditorKind::DateEditor => {
                    let feedback = date_condition_draft_feedback(&edit.draft_date, &category_name);
                    let title = if edit.condition_index.is_some() {
                        format!(" Edit Date Condition: {} ", category_name)
                    } else {
                        format!(" New Date Condition: {} ", category_name)
                    };
                    let chunks = Layout::default()
                        .direction(Direction::Vertical)
                        .constraints([
                            Constraint::Length(3),
                            Constraint::Min(10),
                            Constraint::Length(2),
                        ])
                        .split(overlay_area);

                    frame.render_widget(
                        Paragraph::new(vec![Line::from(Span::styled(
                            feedback.preview.clone(),
                            Style::default().fg(
                                if feedback
                                    .messages
                                    .iter()
                                    .any(|m| m.severity == DateDraftMessageSeverity::Error)
                                {
                                    Color::LightRed
                                } else {
                                    MUTED_TEXT_COLOR
                                },
                            ),
                        ))])
                        .block(
                            Block::default()
                                .title(title)
                                .borders(Borders::ALL)
                                .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS)),
                        ),
                        chunks[0],
                    );

                    let field_prefix = |focused: bool| if focused { "> " } else { "  " };
                    let focused_label_style = Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD);
                    let match_label = draft_match_label(edit.draft_date.kind);
                    let mut lines = vec![
                        Line::from(vec![
                            Span::styled(
                                field_prefix(
                                    edit.draft_date.field_focus == DateConditionField::Source,
                                ),
                                if edit.draft_date.field_focus == DateConditionField::Source {
                                    focused_label_style
                                } else {
                                    Style::default()
                                },
                            ),
                            Span::styled(
                                "Source:   ",
                                if edit.draft_date.field_focus == DateConditionField::Source {
                                    focused_label_style
                                } else {
                                    Style::default()
                                },
                            ),
                            Span::raw(render_date_source(edit.draft_date.source)),
                        ]),
                        Line::from(vec![
                            Span::styled(
                                field_prefix(
                                    edit.draft_date.field_focus == DateConditionField::Match,
                                ),
                                if edit.draft_date.field_focus == DateConditionField::Match {
                                    focused_label_style
                                } else {
                                    Style::default()
                                },
                            ),
                            Span::styled(
                                "Match:    ",
                                if edit.draft_date.field_focus == DateConditionField::Match {
                                    focused_label_style
                                } else {
                                    Style::default()
                                },
                            ),
                            Span::raw(match_label),
                        ]),
                    ];
                    if draft_uses_range_fields(edit.draft_date.kind) {
                        let from_prefix = format!(
                            "{}From:     ",
                            field_prefix(edit.draft_date.field_focus == DateConditionField::From)
                        );
                        let through_prefix = format!(
                            "{}Through:  ",
                            field_prefix(
                                edit.draft_date.field_focus == DateConditionField::Through
                            )
                        );
                        let from_width = chunks[1]
                            .width
                            .saturating_sub(2)
                            .saturating_sub(from_prefix.chars().count() as u16)
                            as usize;
                        let through_width = chunks[1]
                            .width
                            .saturating_sub(2)
                            .saturating_sub(through_prefix.chars().count() as u16)
                            as usize;
                        let (from_visible, _) = clip_text_for_row(
                            edit.draft_date.from_input.text(),
                            edit.draft_date.from_input.cursor(),
                            from_width,
                            edit.draft_date.field_focus == DateConditionField::From,
                        );
                        let (through_visible, _) = clip_text_for_row(
                            edit.draft_date.through_input.text(),
                            edit.draft_date.through_input.cursor(),
                            through_width,
                            edit.draft_date.field_focus == DateConditionField::Through,
                        );
                        lines.push(Line::from(format!("{}{}", from_prefix, from_visible)));
                        lines.push(Line::from(format!("{}{}", through_prefix, through_visible)));
                        if let Some(line) = lines.get_mut(2) {
                            *line = Line::from(vec![
                                Span::styled(
                                    from_prefix,
                                    if edit.draft_date.field_focus == DateConditionField::From {
                                        focused_label_style
                                    } else {
                                        Style::default()
                                    },
                                ),
                                Span::raw(from_visible),
                            ]);
                        }
                        if let Some(line) = lines.get_mut(3) {
                            *line = Line::from(vec![
                                Span::styled(
                                    through_prefix,
                                    if edit.draft_date.field_focus == DateConditionField::Through {
                                        focused_label_style
                                    } else {
                                        Style::default()
                                    },
                                ),
                                Span::raw(through_visible),
                            ]);
                        }
                    } else {
                        let value_prefix = format!(
                            "{}{}:    ",
                            field_prefix(edit.draft_date.field_focus == DateConditionField::Value),
                            draft_value_label(edit.draft_date.kind)
                        );
                        let value_width = chunks[1]
                            .width
                            .saturating_sub(2)
                            .saturating_sub(value_prefix.chars().count() as u16)
                            as usize;
                        let (value_visible, _) = clip_text_for_row(
                            edit.draft_date.value_input.text(),
                            edit.draft_date.value_input.cursor(),
                            value_width,
                            edit.draft_date.field_focus == DateConditionField::Value,
                        );
                        lines.push(Line::from(vec![
                            Span::styled(
                                value_prefix,
                                if edit.draft_date.field_focus == DateConditionField::Value {
                                    focused_label_style
                                } else {
                                    Style::default()
                                },
                            ),
                            Span::raw(value_visible),
                        ]));
                    }
                    let helper_text = match edit.draft_date.kind {
                        DateConditionDraftKind::TodayAfter
                        | DateConditionDraftKind::TodayBefore => {
                            "  Examples: 1pm, 1:00pm, 1:00pm today"
                        }
                        DateConditionDraftKind::ThisAfternoon => {
                            "  Fixed shortcut: from 1:00pm today through today"
                        }
                        _ => "  Examples: today, tomorrow, may 10, 1990-11-12, 12:00pm today",
                    };
                    lines.push(Line::from(Span::styled(
                        helper_text,
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )));
                    for message in feedback.messages.iter().take(3) {
                        let style = match message.severity {
                            DateDraftMessageSeverity::Error => Style::default().fg(Color::LightRed),
                            DateDraftMessageSeverity::Warning => Style::default().fg(Color::Yellow),
                            DateDraftMessageSeverity::Info => Style::default().fg(Color::Green),
                        };
                        lines.push(Line::from(Span::styled(
                            format!("  {}", message.text),
                            style,
                        )));
                    }

                    frame.render_widget(
                        Paragraph::new(lines)
                            .block(
                                Block::default()
                                    .borders(Borders::ALL)
                                    .border_style(Style::default().fg(CATEGORY_MANAGER_EDIT_FOCUS)),
                            )
                            .wrap(Wrap { trim: false }),
                        chunks[1],
                    );

                    frame.render_widget(
                        Paragraph::new(vec![
                            Line::from(Span::styled(
                                "Tab/Shift-Tab or Up/Down: field  Source/Match h/l: cycle",
                                Style::default().fg(MUTED_TEXT_COLOR),
                            )),
                            Line::from(Span::styled(
                                "Enter:save  Esc:cancel",
                                Style::default().fg(MUTED_TEXT_COLOR),
                            )),
                        ])
                        .wrap(Wrap { trim: false }),
                        chunks[2],
                    );
                    if let Some((x, y)) = self.category_manager_condition_cursor_position(area) {
                        frame.set_cursor_position((x, y));
                    }
                }
            }
        } else {
            // Level 1: condition list
            let editable_conditions: Vec<(usize, String)> = category
                .map(|cat| {
                    cat.conditions
                        .iter()
                        .enumerate()
                        .filter_map(|(i, c)| match c {
                            Condition::Profile { criteria } => Some((
                                i,
                                format!(
                                    "[Profile] {}",
                                    criteria.format_trigger(&|id| {
                                        category_names.get(&id).unwrap_or(&"(deleted)").to_string()
                                    })
                                ),
                            )),
                            Condition::Date { source, matcher } => Some((
                                i,
                                format!(
                                    "[Date] {}",
                                    aglet_core::date_rules::render_date_condition(*source, matcher)
                                ),
                            )),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();

            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Min(5),
                    Constraint::Length(1),
                ])
                .split(overlay_area);

            let condition_mode = category
                .map(|cat| cat.condition_match_mode)
                .unwrap_or(ConditionMatchMode::Any);
            frame.render_widget(
                Paragraph::new(vec![Line::from(Span::styled(
                    format!(
                        "Items matching {} {} get assigned:",
                        condition_match_mode_copy(condition_mode),
                        if condition_mode == ConditionMatchMode::Any {
                            "rule"
                        } else {
                            "rules"
                        }
                    ),
                    Style::default().fg(MUTED_TEXT_COLOR),
                ))])
                .block(
                    Block::default()
                        .title(format!(
                            " Rules: {} [{}] ",
                            category_name,
                            condition_match_mode_copy(condition_mode)
                        ))
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS)),
                )
                .wrap(Wrap { trim: false }),
                chunks[0],
            );

            let items: Vec<ListItem<'_>> = if editable_conditions.is_empty() {
                vec![ListItem::new(Line::from(Span::styled(
                    "(no rules — press 'a' for profile or 'd' for date)",
                    Style::default().fg(MUTED_TEXT_COLOR),
                )))]
            } else {
                editable_conditions
                    .iter()
                    .enumerate()
                    .map(|(display_idx, (_actual_idx, summary))| {
                        let label =
                            format!("{}. {} -> {}", display_idx + 1, summary, category_name);
                        ListItem::new(Line::from(label))
                    })
                    .collect()
            };

            let selected_row = if editable_conditions.is_empty() {
                0
            } else {
                edit.list_index
                    .min(editable_conditions.len().saturating_sub(1))
            };
            let mut state = ListState::default().with_selected(Some(selected_row));
            frame.render_stateful_widget(
                List::new(items)
                    .highlight_symbol("> ")
                    .highlight_style(selected_row_style())
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(CATEGORY_MANAGER_EDIT_FOCUS)),
                    ),
                chunks[1],
                &mut state,
            );

            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    "m:toggle any/all  a:add profile  d:add date  Enter:edit  x:delete  Esc:close",
                    Style::default().fg(MUTED_TEXT_COLOR),
                ))),
                chunks[2],
            );
        }
    }

    fn render_action_edit_overlay(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let Some(edit) = self.category_manager_action_edit() else {
            return;
        };
        let category_name = self
            .selected_category_row()
            .map(|r| r.name.clone())
            .unwrap_or_default();
        let category = self
            .selected_category_row()
            .and_then(|row| self.categories.iter().find(|c| c.id == row.id));
        let selected_category_id = category.map(|c| c.id);

        let w = area.width.min(60);
        let h = area.height.min(24);
        let x = area.x + area.width.saturating_sub(w) / 2;
        let y = area.y + area.height.saturating_sub(h) / 2;
        let overlay_area = Rect::new(x, y, w, h);
        frame.render_widget(Clear, overlay_area);

        let category_names = category_name_map(&self.categories);

        if edit.picker_open {
            let title = if edit.action_index.is_some() {
                format!(" Edit Action: {} ", category_name)
            } else {
                format!(" New Action: {} ", category_name)
            };
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Min(8),
                    Constraint::Length(1),
                ])
                .split(overlay_area);

            let action_name = edit.draft_kind.label();
            let summary_text = if edit.draft_targets.is_empty() {
                format!("{action_name} (no targets selected yet)")
            } else {
                format!(
                    "{action_name} {}",
                    format_action_targets(&edit.draft_targets, &category_names)
                )
            };
            frame.render_widget(
                Paragraph::new(vec![Line::from(Span::styled(
                    summary_text,
                    Style::default().fg(MUTED_TEXT_COLOR),
                ))])
                .block(
                    Block::default()
                        .title(title)
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS)),
                )
                .wrap(Wrap { trim: false }),
                chunks[0],
            );

            let filtered_indices: Vec<usize> = self
                .category_rows
                .iter()
                .enumerate()
                .filter(|(_, row)| !row.is_reserved)
                .map(|(i, _)| i)
                .collect();
            let selected_row = filtered_indices
                .iter()
                .position(|&idx| idx == edit.picker_index)
                .unwrap_or(0);
            let items: Vec<ListItem<'_>> = filtered_indices
                .iter()
                .filter_map(|idx| self.category_rows.get(*idx))
                .map(|row| {
                    let is_self = Some(row.id) == selected_category_id;
                    let is_selected = edit.draft_targets.contains(&row.id);
                    let (prefix, color) = if is_self {
                        ("[!] ", MUTED_TEXT_COLOR)
                    } else if is_selected {
                        (
                            "[x] ",
                            match edit.draft_kind {
                                ActionEditKind::Assign => Color::Green,
                                ActionEditKind::Remove => Color::Red,
                                // Target-less kinds keep any leftover
                                // selections visually neutral.
                                ActionEditKind::MarkDone | ActionEditKind::Delete => {
                                    MUTED_TEXT_COLOR
                                }
                            },
                        )
                    } else {
                        ("[ ] ", Color::White)
                    };
                    let label = format!(
                        "{}{}{}{}",
                        "  ".repeat(row.depth),
                        prefix,
                        row.name,
                        if is_self { " (self)" } else { "" }
                    );
                    ListItem::new(Line::from(Span::styled(label, Style::default().fg(color))))
                })
                .collect();
            let mut state = ListState::default().with_selected(Some(selected_row));
            frame.render_stateful_widget(
                List::new(items)
                    .highlight_symbol("> ")
                    .highlight_style(selected_row_style())
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(CATEGORY_MANAGER_EDIT_FOCUS)),
                    ),
                chunks[1],
                &mut state,
            );

            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    "Space:toggle target  1:Assign  2:Remove  Enter:save  Esc:cancel",
                    Style::default().fg(MUTED_TEXT_COLOR),
                ))),
                chunks[2],
            );
        } else {
            let actions: Vec<&Action> = category
                .map(|cat| cat.actions.iter().collect())
                .unwrap_or_default();
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Min(5),
                    Constraint::Length(1),
                ])
                .split(overlay_area);

            frame.render_widget(
                Paragraph::new(vec![Line::from(Span::styled(
                    "Actions fire when this category is assigned:",
                    Style::default().fg(MUTED_TEXT_COLOR),
                ))])
                .block(
                    Block::default()
                        .title(format!(" Actions: {} ", category_name))
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS)),
                )
                .wrap(Wrap { trim: false }),
                chunks[0],
            );

            let items: Vec<ListItem<'_>> = if actions.is_empty() {
                vec![ListItem::new(Line::from(Span::styled(
                    "(no actions — press 'a' to add)",
                    Style::default().fg(MUTED_TEXT_COLOR),
                )))]
            } else {
                actions
                    .iter()
                    .enumerate()
                    .map(|(display_idx, action)| {
                        let label = format!(
                            "{}. {}",
                            display_idx + 1,
                            format_category_action(action, &category_names)
                        );
                        ListItem::new(Line::from(label))
                    })
                    .collect()
            };
            let selected_row = if actions.is_empty() {
                0
            } else {
                edit.list_index.min(actions.len().saturating_sub(1))
            };
            let mut state = ListState::default().with_selected(Some(selected_row));
            frame.render_stateful_widget(
                List::new(items)
                    .highlight_symbol("> ")
                    .highlight_style(selected_row_style())
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(CATEGORY_MANAGER_EDIT_FOCUS)),
                    ),
                chunks[1],
                &mut state,
            );

            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    "a:add  Enter:edit  x:delete  Esc:close",
                    Style::default().fg(MUTED_TEXT_COLOR),
                ))),
                chunks[2],
            );
        }
    }

    pub(crate) fn render_category_manager(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        frame.render_widget(Clear, area);

        let layout = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(1)])
            .split(area);
        let manager_focus = self
            .category_manager
            .as_ref()
            .map(|state| state.focus)
            .unwrap_or(CategoryManagerFocus::Tree);
        let details_active = manager_focus == CategoryManagerFocus::Details;
        let filter_text = self
            .category_manager
            .as_ref()
            .map(|state| state.filter.text().to_string())
            .unwrap_or_default();
        let action_prompt = self
            .category_manager_inline_action()
            .map(|action| match action {
                CategoryInlineAction::Rename { buf, .. } => format!("Rename> {}", buf.text()),
                CategoryInlineAction::DeleteConfirm { category_name, .. } => {
                    format!("Delete '{}'? y:confirm Esc:cancel", category_name)
                }
            });
        let literal_mode =
            modes::classification::literal_mode_label(self.classification.ui.config.literal_mode);
        let semantic_mode =
            modes::classification::semantic_mode_label(self.classification.ui.config.semantic_mode);
        let ready_name = self
            .workflow_config
            .ready_category_id
            .and_then(|id| self.categories.iter().find(|c| c.id == id))
            .map(|c| c.name.as_str())
            .unwrap_or("(unset)");
        let claim_name = self
            .workflow_config
            .claim_category_id
            .and_then(|id| self.categories.iter().find(|c| c.id == id))
            .map(|c| c.name.as_str())
            .unwrap_or("(unset)");
        let mut summary_spans = vec![
            Span::styled("Literal", Style::default().fg(MUTED_TEXT_COLOR)),
            Span::raw(": "),
            Span::styled(literal_mode, Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" | ", Style::default().fg(MUTED_TEXT_COLOR)),
            Span::styled("Semantic", Style::default().fg(MUTED_TEXT_COLOR)),
            Span::raw(": "),
            Span::styled(semantic_mode, Style::default().add_modifier(Modifier::BOLD)),
        ];
        // Claim-workflow segments are jargon for non-claim users; show them
        // only once the workflow categories are actually configured.
        if ready_name != "(unset)" {
            summary_spans.extend([
                Span::styled(" | ", Style::default().fg(MUTED_TEXT_COLOR)),
                Span::styled("Ready queue", Style::default().fg(MUTED_TEXT_COLOR)),
                Span::raw(": "),
                Span::styled(ready_name, Style::default().add_modifier(Modifier::BOLD)),
            ]);
        }
        if claim_name != "(unset)" {
            summary_spans.extend([
                Span::styled(" | ", Style::default().fg(MUTED_TEXT_COLOR)),
                Span::styled("Claim result", Style::default().fg(MUTED_TEXT_COLOR)),
                Span::raw(": "),
                Span::styled(claim_name, Style::default().add_modifier(Modifier::BOLD)),
            ]);
        }
        let summary_line = Line::from(summary_spans);
        frame.render_widget(
            Paragraph::new(summary_line)
                .style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS))
                .wrap(Wrap { trim: false }),
            layout[0],
        );

        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(layout[1]);
        let left = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(1)])
            .split(body[0]);

        let pane_idle = CATEGORY_MANAGER_PANE_IDLE;
        let tree_border = if manager_focus == CategoryManagerFocus::Tree {
            CATEGORY_MANAGER_PANE_FOCUS
        } else {
            pane_idle
        };
        let filter_border = if self.category_manager_filter_editing() {
            CATEGORY_MANAGER_TEXT_ENTRY
        } else if manager_focus == CategoryManagerFocus::Filter {
            CATEGORY_MANAGER_PANE_FOCUS
        } else {
            pane_idle
        };
        let details_border = if manager_focus == CategoryManagerFocus::Details {
            CATEGORY_MANAGER_PANE_FOCUS
        } else {
            pane_idle
        };
        frame.render_widget(
            Paragraph::new(if let Some(prompt) = action_prompt {
                prompt
            } else if manager_focus == CategoryManagerFocus::Filter
                && self.category_manager_filter_editing()
            {
                format!("Filter: {}", filter_text)
            } else if filter_text.trim().is_empty() {
                "Press / to filter categories. Use g s or F10 for Global Settings.".to_string()
            } else {
                format!("Filter: {}", filter_text)
            })
            .block(
                Block::default()
                    .title(if self.category_manager_inline_action().is_some() {
                        "> Action"
                    } else if self.category_manager_filter_editing() {
                        "> Filter (editing)"
                    } else if manager_focus == CategoryManagerFocus::Filter {
                        "> Filter"
                    } else {
                        "Filter"
                    })
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(filter_border).add_modifier(
                        if manager_focus == CategoryManagerFocus::Filter {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        },
                    )),
            ),
            left[0],
        );
        if let Some((x, y)) = self.category_manager_action_cursor_position(left[0]) {
            frame.set_cursor_position((x, y));
        }

        let table_area = left[1];

        let title_suffix = String::new();

        let visible_row_indices: Vec<usize> = self
            .category_manager_visible_row_indices()
            .map(|rows| rows.to_vec())
            .unwrap_or_else(|| (0..self.category_rows.len()).collect());
        let rows: Vec<Row<'_>> = if visible_row_indices.is_empty() {
            vec![Row::new(vec![Cell::from("(no categories)")])]
        } else {
            visible_row_indices
                .iter()
                .filter_map(|idx| self.category_rows.get(*idx))
                .map(|row| {
                    // Filtered tree renders flat + breadcrumb (P2-5).
                    let filtered_flat = !filter_text.trim().is_empty();
                    let indent = if filtered_flat {
                        String::new()
                    } else {
                        "  ".repeat(row.depth)
                    };
                    let mut label = format!("{indent}{}", row.name);
                    label = with_note_marker(label, self.show_note_glyphs && row.has_note);
                    let mut badges: Vec<String> = Vec::new();
                    if row.is_reserved {
                        badges.push("reserved".to_string());
                    }
                    if row.value_kind == CategoryValueKind::Numeric {
                        badges.push("numeric".to_string());
                    } else {
                        if row.is_exclusive {
                            badges.push("exclusive".to_string());
                        }
                        if self.workflow_config.ready_category_id == Some(row.id) {
                            badges.push("ready-queue".to_string());
                        }
                        if self.workflow_config.claim_category_id == Some(row.id) {
                            badges.push("claim-target".to_string());
                        }
                    }
                    if row.condition_count > 0 {
                        let suffix = if row.condition_count == 1 { "" } else { "s" };
                        badges.push(format!("{} condition{}", row.condition_count, suffix));
                    }
                    if row.action_count > 0 {
                        let suffix = if row.action_count == 1 { "" } else { "s" };
                        badges.push(format!("{} action{}", row.action_count, suffix));
                    }
                    if !badges.is_empty() {
                        label.push(' ');
                        label.push_str(
                            &badges
                                .into_iter()
                                .map(|badge| format!("[{badge}]"))
                                .collect::<Vec<_>>()
                                .join(" "),
                        );
                    }
                    let row_style = if row.is_reserved {
                        Style::default()
                            .fg(MUTED_TEXT_COLOR)
                            .add_modifier(Modifier::DIM)
                    } else {
                        Style::default()
                    };
                    let breadcrumb = if filtered_flat {
                        category_breadcrumb(row.id, &self.categories)
                    } else {
                        None
                    };
                    let cell = match breadcrumb {
                        Some(crumb) => Cell::from(Line::from(vec![
                            Span::raw(label),
                            Span::styled(
                                format!("  \u{2014} {crumb}"),
                                Style::default().fg(MUTED_TEXT_COLOR),
                            ),
                        ])),
                        None => Cell::from(label),
                    };
                    Row::new(vec![cell]).style(row_style)
                })
                .collect()
        };
        let selected_tree_row_is_reserved = self
            .selected_category_row()
            .map(|row| row.is_reserved)
            .unwrap_or(false);
        let row_count = rows.len();
        let mut state = Self::table_state_for(
            table_area,
            if visible_row_indices.is_empty() {
                None
            } else {
                Some(
                    self.category_manager_visible_tree_index()
                        .unwrap_or(0)
                        .min(visible_row_indices.len().saturating_sub(1)),
                )
            },
        );
        frame.render_stateful_widget(
            Table::new(rows, vec![Constraint::Min(20)])
                .header(
                    Row::new(vec![Cell::from("Category")])
                        .style(Style::default().add_modifier(Modifier::BOLD)),
                )
                .highlight_symbol("> ")
                .row_highlight_style(if selected_tree_row_is_reserved {
                    Style::default()
                        .fg(MUTED_TEXT_COLOR)
                        .bg(Color::DarkGray)
                        .add_modifier(Modifier::DIM)
                } else {
                    selected_row_style()
                })
                .block(
                    Block::default()
                        .title(if manager_focus == CategoryManagerFocus::Tree {
                            format!("> Category Manager{title_suffix}")
                        } else {
                            format!("Category Manager{title_suffix}")
                        })
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(tree_border).add_modifier(
                            if manager_focus == CategoryManagerFocus::Tree {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            },
                        )),
                ),
            table_area,
            &mut state,
        );
        Self::render_vertical_scrollbar(frame, table_area, row_count, state.offset());
        frame.render_widget(
            Block::default()
                .title(if manager_focus == CategoryManagerFocus::Details {
                    "> Details"
                } else {
                    "Details"
                })
                .borders(Borders::ALL)
                .border_style(Style::default().fg(details_border).add_modifier(
                    if manager_focus == CategoryManagerFocus::Details {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    },
                )),
            body[1],
        );
        let details_inner = Rect {
            x: body[1].x.saturating_add(1),
            y: body[1].y.saturating_add(1),
            width: body[1].width.saturating_sub(2),
            height: body[1].height.saturating_sub(2),
        };
        if details_inner.width > 0 && details_inner.height > 0 {
            if let Some(row) = self.selected_category_row() {
                let details_focus = self
                    .category_manager_details_focus()
                    .unwrap_or(CategoryManagerDetailsFocus::Exclusive);
                let is_reserved_category = row.is_reserved;
                let note_editing = self.category_manager_details_note_editing();
                let note_dirty = self.category_manager_details_note_dirty();
                let also_match_editing = self.category_manager_details_also_match_editing();
                let also_match_dirty = self.category_manager_details_also_match_dirty();

                let mut parent_name = "(root)".to_string();
                let mut child_count = 0usize;
                if let Some(parent_id) =
                    self.categories
                        .iter()
                        .find(|c| c.id == row.id)
                        .and_then(|c| {
                            child_count = c.children.len();
                            c.parent
                        })
                {
                    if let Some(parent) = self.categories.iter().find(|c| c.id == parent_id) {
                        parent_name = parent.name.clone();
                    }
                }

                let is_numeric_category = row.value_kind == CategoryValueKind::Numeric;
                let numeric_format = if is_numeric_category {
                    self.categories
                        .iter()
                        .find(|c| c.id == row.id)
                        .and_then(|c| c.numeric_format.clone())
                        .unwrap_or_default()
                } else {
                    NumericFormat::default()
                };
                let integer_mode = is_numeric_category && numeric_format.decimal_places == 0;
                let info_height = if is_numeric_category {
                    CATEGORY_DETAILS_INFO_HEIGHT_NUMERIC
                } else {
                    CATEGORY_DETAILS_INFO_HEIGHT
                };
                let is_ready_queue_role = self.selected_category_is_ready_queue_role();
                let is_claim_target_role = self.selected_category_is_claim_target_role();
                let workflow_role_height: u16 = if is_ready_queue_role { 2 } else { 0 }
                    + if is_claim_target_role { 2 } else { 0 };
                let flags_height = if is_numeric_category {
                    7
                } else {
                    7 + workflow_role_height
                };
                let details_chunks = if is_numeric_category {
                    Layout::default()
                        .direction(Direction::Vertical)
                        .constraints([
                            Constraint::Length(info_height),
                            Constraint::Length(flags_height),
                            Constraint::Min(5),
                            Constraint::Length(2),
                        ])
                        .split(details_inner)
                } else {
                    Layout::default()
                        .direction(Direction::Vertical)
                        .constraints([
                            Constraint::Length(info_height),
                            Constraint::Length(flags_height),
                            Constraint::Length(6),
                            Constraint::Length(4),
                            Constraint::Length(4),
                            Constraint::Min(5),
                            Constraint::Length(2),
                        ])
                        .split(details_inner)
                };
                let conditions_chunk_index: usize = 3;
                let actions_chunk_index: usize = 4;
                let note_chunk_index = if is_numeric_category { 2 } else { 5 };
                let hint_chunk_index = if is_numeric_category { 3 } else { 6 };

                let assigned_item_count = self
                    .category_assignment_counts
                    .get(&row.id)
                    .copied()
                    .unwrap_or(0);
                let mut info_lines = vec![
                    Line::from(format!("Selected: {}", row.name)),
                    Line::from(format!(
                        "Depth: {}    Children: {}    Items: {}",
                        row.depth, child_count, assigned_item_count
                    )),
                    Line::from(format!("Parent: {}", parent_name)),
                    Line::from(if row.is_reserved {
                        "Reserved: yes (read-only config)".to_string()
                    } else {
                        "Reserved: no".to_string()
                    }),
                ];
                if is_numeric_category {
                    let preview_val = rust_decimal::Decimal::new(123456, 2);
                    let preview = format_numeric_cell(Some(preview_val), Some(&numeric_format));
                    let decimals_label = if numeric_format.decimal_places == 1 {
                        "1dp".to_string()
                    } else {
                        format!("{}dp", numeric_format.decimal_places)
                    };
                    info_lines.push(Line::from(format!(
                        "Format: {} ({})",
                        preview.trim(),
                        decimals_label
                    )));
                }

                frame.render_widget(
                    Paragraph::new(info_lines).wrap(Wrap { trim: false }),
                    details_chunks[0],
                );

                let focus_prefix =
                    |active: bool| if active && details_active { "> " } else { "  " };
                let flag_line = |active: bool, label: &str, on: bool| {
                    let style = if is_reserved_category {
                        Style::default()
                            .fg(MUTED_TEXT_COLOR)
                            .add_modifier(Modifier::DIM)
                    } else if active && details_active {
                        focused_cell_style()
                    } else {
                        Style::default()
                    };
                    Line::from(Span::styled(
                        format!(
                            "{}{} {}",
                            focus_prefix(active && !is_reserved_category),
                            if on { "[x]" } else { "[ ]" },
                            label
                        ),
                        style,
                    ))
                };
                let is_numeric = row.value_kind == CategoryValueKind::Numeric;
                let flag_lines = if is_numeric {
                    let inline_input = self.category_manager_details_inline_input();
                    let integer_focused =
                        details_active && details_focus == CategoryManagerDetailsFocus::Integer;
                    let decimal_focused = details_active
                        && details_focus == CategoryManagerDetailsFocus::DecimalPlaces;
                    let currency_focused = details_active
                        && details_focus == CategoryManagerDetailsFocus::CurrencySymbol;
                    let thousands_focused = details_active
                        && details_focus == CategoryManagerDetailsFocus::ThousandsSeparator;
                    let decimal_value = inline_input
                        .filter(|input| {
                            input.field == CategoryManagerDetailsInlineField::DecimalPlaces
                        })
                        .map(|input| input.buffer.text().to_string())
                        .unwrap_or_else(|| numeric_format.decimal_places.to_string());
                    let currency_value = inline_input
                        .filter(|input| {
                            input.field == CategoryManagerDetailsInlineField::CurrencySymbol
                        })
                        .map(|input| input.buffer.text().to_string())
                        .unwrap_or_else(|| {
                            numeric_format.currency_symbol.clone().unwrap_or_default()
                        });
                    let decimal_style = if integer_mode || is_reserved_category {
                        Style::default()
                            .fg(MUTED_TEXT_COLOR)
                            .add_modifier(Modifier::DIM)
                    } else if decimal_focused {
                        focused_cell_style()
                    } else {
                        Style::default()
                    };
                    let currency_style = if is_reserved_category {
                        Style::default()
                            .fg(MUTED_TEXT_COLOR)
                            .add_modifier(Modifier::DIM)
                    } else if currency_focused {
                        focused_cell_style()
                    } else {
                        Style::default()
                    };
                    let thousands_style = if is_reserved_category {
                        Style::default()
                            .fg(MUTED_TEXT_COLOR)
                            .add_modifier(Modifier::DIM)
                    } else if thousands_focused {
                        focused_cell_style()
                    } else {
                        Style::default()
                    };
                    vec![
                        flag_line(
                            integer_focused && !is_reserved_category,
                            "Integer",
                            integer_mode,
                        ),
                        Line::from(Span::styled(
                            format!(
                                "{}Decimal places: {}",
                                if decimal_focused && !is_reserved_category {
                                    "> "
                                } else {
                                    "  "
                                },
                                if integer_mode {
                                    "(disabled in Integer mode)".to_string()
                                } else if decimal_value.is_empty() {
                                    "_".to_string()
                                } else {
                                    decimal_value
                                }
                            ),
                            decimal_style,
                        )),
                        Line::from(Span::styled(
                            format!(
                                "{}Currency symbol: {}",
                                if currency_focused && !is_reserved_category {
                                    "> "
                                } else {
                                    "  "
                                },
                                if currency_value.is_empty() {
                                    "(none)".to_string()
                                } else {
                                    currency_value
                                }
                            ),
                            currency_style,
                        )),
                        Line::from(Span::styled(
                            format!(
                                "{}{} Thousands separator",
                                if thousands_focused && !is_reserved_category {
                                    "> "
                                } else {
                                    "  "
                                },
                                if numeric_format.use_thousands_separator {
                                    "[x]"
                                } else {
                                    "[ ]"
                                }
                            ),
                            thousands_style,
                        )),
                    ]
                } else {
                    let mut lines = vec![
                        flag_line(
                            details_active
                                && details_focus == CategoryManagerDetailsFocus::Exclusive,
                            "Exclusive",
                            row.is_exclusive,
                        ),
                        flag_line(
                            details_active
                                && details_focus == CategoryManagerDetailsFocus::AutoMatch,
                            "Auto-match",
                            row.enable_implicit_string,
                        ),
                        flag_line(
                            details_active
                                && details_focus == CategoryManagerDetailsFocus::SemanticMatch,
                            "Semantic Match",
                            row.enable_semantic_classification,
                        ),
                        flag_line(
                            details_active
                                && details_focus == CategoryManagerDetailsFocus::MatchCategoryName,
                            "Match category name",
                            row.match_category_name,
                        ),
                        flag_line(
                            details_active
                                && details_focus == CategoryManagerDetailsFocus::Actionable,
                            "Actionable",
                            row.is_actionable,
                        ),
                    ];
                    if is_ready_queue_role {
                        lines.push(Line::from(Span::styled(
                            "  Workflow: Ready Queue",
                            Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS),
                        )));
                        lines.push(Line::from(Span::styled(
                            "  Configured in Global Settings (g s / F10)",
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )));
                        lines.push(Line::from(Span::styled(
                            "  (items need this to be claimable)",
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )));
                    }
                    if is_claim_target_role {
                        lines.push(Line::from(Span::styled(
                            "  Workflow: Claim Result",
                            Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS),
                        )));
                        lines.push(Line::from(Span::styled(
                            "  Configured in Global Settings (g s / F10)",
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )));
                        lines.push(Line::from(Span::styled(
                            "  (assigned by the CLI claim workflow)",
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )));
                    }
                    lines
                };
                let flags_title = if is_numeric {
                    "Numeric Format"
                } else {
                    "Flags"
                };
                let flags_border_focused = details_active
                    && !is_reserved_category
                    && !matches!(
                        details_focus,
                        CategoryManagerDetailsFocus::Note
                            | CategoryManagerDetailsFocus::AlsoMatch
                            | CategoryManagerDetailsFocus::Conditions
                            | CategoryManagerDetailsFocus::Actions
                    );
                frame.render_widget(
                    Paragraph::new(flag_lines).block(
                        Block::default()
                            .title(if flags_border_focused {
                                format!("> {flags_title}")
                            } else {
                                flags_title.to_string()
                            })
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(if flags_border_focused {
                                CATEGORY_MANAGER_EDIT_FOCUS
                            } else {
                                pane_idle
                            })),
                    ),
                    details_chunks[1],
                );

                if !is_numeric_category {
                    let also_match_block_focus = details_active
                        && !is_reserved_category
                        && details_focus == CategoryManagerDetailsFocus::AlsoMatch;
                    let also_match_title = if is_reserved_category {
                        "Also Match (read-only)"
                    } else if also_match_editing {
                        "Also Match (editing)"
                    } else if also_match_dirty {
                        "Also Match (unsaved)"
                    } else {
                        "Also Match"
                    };
                    let also_match_rect = details_chunks[2];
                    if let Some(state) = self.category_manager.as_ref() {
                        let mut also_match_widget = state.details_also_match.widget().clone();
                        also_match_widget.set_placeholder_text(ALSO_MATCH_PLACEHOLDER_TEXT);
                        also_match_widget
                            .set_placeholder_style(Style::default().fg(MUTED_TEXT_COLOR));
                        also_match_widget.set_style(if is_reserved_category {
                            Style::default()
                                .fg(MUTED_TEXT_COLOR)
                                .add_modifier(Modifier::DIM)
                        } else {
                            Style::default()
                        });
                        also_match_widget.set_cursor_line_style(Style::default());
                        if also_match_editing && !is_reserved_category {
                            also_match_widget.set_cursor_style(
                                Style::default()
                                    .fg(Color::Black)
                                    .bg(Color::Yellow)
                                    .add_modifier(Modifier::BOLD),
                            );
                        } else {
                            also_match_widget.set_cursor_style(Style::default());
                        }
                        also_match_widget.set_block(
                            Block::default()
                                .title(if also_match_block_focus {
                                    format!("> {also_match_title}")
                                } else {
                                    also_match_title.to_string()
                                })
                                .borders(Borders::ALL)
                                .border_style(Style::default().fg(if is_reserved_category {
                                    pane_idle
                                } else if also_match_editing {
                                    CATEGORY_MANAGER_EDIT_FOCUS
                                } else if also_match_block_focus {
                                    CATEGORY_MANAGER_PANE_FOCUS
                                } else {
                                    pane_idle
                                })),
                        );
                        frame.render_widget(&also_match_widget, also_match_rect);
                        let also_match_scroll = list_scroll_for_selected_line(
                            also_match_rect,
                            Some(state.details_also_match.line_col().0),
                        );
                        Self::render_vertical_scrollbar(
                            frame,
                            also_match_rect,
                            state.details_also_match.text().lines().count().max(1),
                            also_match_scroll as usize,
                        );
                    }
                }

                // Conditions subpane (non-numeric only)
                if !is_numeric_category {
                    let conditions_focused = details_active
                        && !is_reserved_category
                        && details_focus == CategoryManagerDetailsFocus::Conditions;
                    let conditions_count = self
                        .categories
                        .iter()
                        .find(|c| c.id == row.id)
                        .map(|c| {
                            c.conditions
                                .iter()
                                .filter(|cond| !matches!(cond, Condition::ImplicitString))
                                .count()
                        })
                        .unwrap_or(0);
                    let conditions_summary = if conditions_count == 0 {
                        format!(
                            "  Mode: {}\n  (none — Enter to add)",
                            condition_match_mode_label(
                                self.categories
                                    .iter()
                                    .find(|c| c.id == row.id)
                                    .map(|c| c.condition_match_mode)
                                    .unwrap_or(ConditionMatchMode::Any)
                            )
                        )
                    } else {
                        let category_names: std::collections::HashMap<CategoryId, &str> = self
                            .categories
                            .iter()
                            .map(|c| (c.id, c.name.as_str()))
                            .collect();
                        let resolve = |id: CategoryId| -> String {
                            category_names
                                .get(&id)
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| "(deleted)".to_string())
                        };
                        self.categories
                            .iter()
                            .find(|c| c.id == row.id)
                            .map(|cat| {
                                std::iter::once(format!(
                                    "  Mode: {}",
                                    condition_match_mode_label(cat.condition_match_mode)
                                ))
                                .chain(cat.conditions.iter().filter_map(|cond| match cond {
                                    Condition::Profile { criteria } => Some(format!(
                                        "  [Profile] {} -> {}",
                                        criteria.format_trigger(&resolve),
                                        row.name
                                    )),
                                    Condition::Date { source, matcher } => Some(format!(
                                        "  [Date] {} -> {}",
                                        aglet_core::date_rules::render_date_condition(
                                            *source, matcher
                                        ),
                                        row.name
                                    )),
                                    _ => None,
                                }))
                                .collect::<Vec<_>>()
                                .join("\n")
                            })
                            .unwrap_or_default()
                    };
                    let conditions_title = if conditions_count == 0 {
                        format!(
                            "Conditions [{}]",
                            condition_match_mode_label(
                                self.categories
                                    .iter()
                                    .find(|c| c.id == row.id)
                                    .map(|c| c.condition_match_mode)
                                    .unwrap_or(ConditionMatchMode::Any)
                            )
                        )
                    } else {
                        format!(
                            "Conditions [{}] (Enter to edit)",
                            condition_match_mode_label(
                                self.categories
                                    .iter()
                                    .find(|c| c.id == row.id)
                                    .map(|c| c.condition_match_mode)
                                    .unwrap_or(ConditionMatchMode::Any)
                            )
                        )
                    };
                    let conditions_title_display = if conditions_focused {
                        format!("> {conditions_title}")
                    } else {
                        conditions_title
                    };
                    frame.render_widget(
                        Paragraph::new(conditions_summary)
                            .style(if is_reserved_category {
                                Style::default()
                                    .fg(MUTED_TEXT_COLOR)
                                    .add_modifier(Modifier::DIM)
                            } else {
                                Style::default()
                            })
                            .block(
                                Block::default()
                                    .title(conditions_title_display)
                                    .borders(Borders::ALL)
                                    .border_style(Style::default().fg(if conditions_focused {
                                        CATEGORY_MANAGER_EDIT_FOCUS
                                    } else {
                                        pane_idle
                                    })),
                            ),
                        details_chunks[conditions_chunk_index],
                    );
                }

                if !is_numeric_category {
                    let actions_focused = details_active
                        && !is_reserved_category
                        && details_focus == CategoryManagerDetailsFocus::Actions;
                    let actions_summary = self
                        .categories
                        .iter()
                        .find(|c| c.id == row.id)
                        .map(|cat| {
                            if cat.actions.is_empty() {
                                "  (none — Enter to add)".to_string()
                            } else {
                                let category_names = category_name_map(&self.categories);
                                cat.actions
                                    .iter()
                                    .map(|action| {
                                        format!(
                                            "  {}",
                                            format_category_action(action, &category_names)
                                        )
                                    })
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            }
                        })
                        .unwrap_or_else(|| "  (none — Enter to add)".to_string());
                    frame.render_widget(
                        Paragraph::new(actions_summary)
                            .style(if is_reserved_category {
                                Style::default()
                                    .fg(MUTED_TEXT_COLOR)
                                    .add_modifier(Modifier::DIM)
                            } else {
                                Style::default()
                            })
                            .block(
                                Block::default()
                                    .title(if actions_focused {
                                        "> Actions (Enter to edit)".to_string()
                                    } else {
                                        "Actions (Enter to edit)".to_string()
                                    })
                                    .borders(Borders::ALL)
                                    .border_style(Style::default().fg(if actions_focused {
                                        CATEGORY_MANAGER_EDIT_FOCUS
                                    } else {
                                        pane_idle
                                    })),
                            ),
                        details_chunks[actions_chunk_index],
                    );
                }

                let note_block_focus = details_active
                    && !is_reserved_category
                    && details_focus == CategoryManagerDetailsFocus::Note;
                let note_title = if is_reserved_category {
                    "Note (read-only)"
                } else if note_editing {
                    "Note (editing)"
                } else if note_dirty {
                    "Note (unsaved)"
                } else {
                    "Note"
                };
                let note_rect = details_chunks[note_chunk_index];
                if let Some(state) = self.category_manager.as_ref() {
                    let mut note_widget = state.details_note.widget().clone();
                    note_widget.set_placeholder_text(CATEGORY_NOTE_PLACEHOLDER_TEXT);
                    note_widget.set_placeholder_style(Style::default().fg(MUTED_TEXT_COLOR));
                    note_widget.set_style(if is_reserved_category {
                        Style::default()
                            .fg(MUTED_TEXT_COLOR)
                            .add_modifier(Modifier::DIM)
                    } else {
                        Style::default()
                    });
                    note_widget.set_cursor_line_style(Style::default());
                    if note_editing && !is_reserved_category {
                        note_widget.set_cursor_style(
                            Style::default()
                                .fg(Color::Black)
                                .bg(Color::Yellow)
                                .add_modifier(Modifier::BOLD),
                        );
                    } else {
                        note_widget.set_cursor_style(Style::default());
                    }
                    let note_block = Block::default()
                        .title(if note_block_focus {
                            format!("> {note_title}")
                        } else {
                            note_title.to_string()
                        })
                        .borders(Borders::ALL)
                        .padding(Padding::new(0, 1, 0, 0))
                        .border_style(Style::default().fg(if is_reserved_category {
                            pane_idle
                        } else if note_editing {
                            CATEGORY_MANAGER_EDIT_FOCUS
                        } else if note_block_focus {
                            CATEGORY_MANAGER_PANE_FOCUS
                        } else {
                            pane_idle
                        }));
                    let note_inner = note_block.inner(note_rect);
                    note_widget.set_placeholder_text("");
                    note_widget.set_block(note_block);
                    frame.render_widget(&note_widget, note_rect);
                    if !note_editing && state.details_note.text().is_empty() {
                        frame.render_widget(
                            Paragraph::new(CATEGORY_NOTE_PLACEHOLDER_TEXT)
                                .style(Style::default().fg(MUTED_TEXT_COLOR))
                                .wrap(Wrap { trim: false }),
                            note_inner,
                        );
                    }
                    let note_scroll = list_scroll_for_selected_line(
                        note_rect,
                        Some(state.details_note.line_col().0),
                    );
                    Self::render_vertical_scrollbar(
                        frame,
                        note_rect,
                        state.details_note.text().lines().count().max(1),
                        note_scroll as usize,
                    );
                } else {
                    frame.render_widget(
                        Paragraph::new("").block(
                            Block::default()
                                .title(note_title)
                                .borders(Borders::ALL)
                                .border_style(Style::default().fg(pane_idle)),
                        ),
                        note_rect,
                    );
                }

                let details_hint = if !details_active {
                    "Enter/Tab moves focus into Details; selected category metadata is shown here."
                } else if is_reserved_category {
                    "Reserved categories are built-in and read-only here."
                } else if note_editing {
                    "Type to edit  Esc:stop editing  Tab:leave (warn if unsaved)"
                } else if also_match_editing {
                    "Type terms line-by-line  Enter:new line  Esc:stop editing  Tab:leave"
                } else {
                    match details_focus {
                        CategoryManagerDetailsFocus::Exclusive => {
                            "If enabled, only one child can be assigned to an item at a time"
                        }
                        CategoryManagerDetailsFocus::AutoMatch => {
                            "Enable fallback text matching for this category"
                        }
                        CategoryManagerDetailsFocus::SemanticMatch => {
                            "Enable LLM-backed category suggestions for this category"
                        }
                        CategoryManagerDetailsFocus::MatchCategoryName => {
                            "Include the literal category name alongside also-match terms"
                        }
                        CategoryManagerDetailsFocus::Actionable => {
                            "Items need an actionable category to be marked done"
                        }
                        CategoryManagerDetailsFocus::AlsoMatch => {
                            "Enter/Space: edit also-match terms  One term or phrase per line"
                        }
                        CategoryManagerDetailsFocus::Integer => {
                            "Enter/Space: toggle Integer mode (on sets 0dp, off restores 2dp)"
                        }
                        CategoryManagerDetailsFocus::DecimalPlaces => {
                            if integer_mode {
                                "Disabled while Integer mode is enabled"
                            } else {
                                "Enter: edit decimal places  Esc: cancel edit"
                            }
                        }
                        CategoryManagerDetailsFocus::CurrencySymbol => {
                            "Enter: edit currency symbol  Empty value clears symbol"
                        }
                        CategoryManagerDetailsFocus::ThousandsSeparator => {
                            "Enter/Space: toggle thousands separator"
                        }
                        CategoryManagerDetailsFocus::Conditions => {
                            "Profile conditions auto-assign items  Enter: details"
                        }
                        CategoryManagerDetailsFocus::Actions => {
                            "Actions fire on assignment  Enter: details"
                        }
                        CategoryManagerDetailsFocus::Note => {
                            "j/k: focus field  Enter/Space: toggle/edit"
                        }
                    }
                };
                frame.render_widget(
                    Paragraph::new(details_hint),
                    details_chunks[hint_chunk_index],
                );
                if let Some((x, y)) = self.category_manager_details_cursor_position(body[1]) {
                    frame.set_cursor_position((x, y));
                }
            } else {
                frame.render_widget(
                    Paragraph::new(vec![
                        Line::from("No category selected"),
                        Line::from(""),
                        Line::from("Select a category to edit flags and note."),
                    ])
                    .wrap(Wrap { trim: false }),
                    details_inner,
                );
            }
        }

        if self.category_manager_discard_confirm() {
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
                        .border_style(Style::default().fg(CATEGORY_MANAGER_EDIT_FOCUS)),
                )
                .wrap(Wrap { trim: false }),
                overlay_area,
            );
        }

        if self.workflow_setup_open {
            let ready_name = self
                .workflow_config
                .ready_category_id
                .and_then(|id| self.categories.iter().find(|c| c.id == id))
                .map(|c| c.name.as_str())
                .unwrap_or("(unset)");
            let claim_name = self
                .workflow_config
                .claim_category_id
                .and_then(|id| self.categories.iter().find(|c| c.id == id))
                .map(|c| c.name.as_str())
                .unwrap_or("(unset)");
            let focus = self.workflow_setup_focus;
            let ready_style = if focus == 0 {
                focused_cell_style()
            } else {
                Style::default()
            };
            let claim_style = if focus == 1 {
                focused_cell_style()
            } else {
                Style::default()
            };
            let indicator = |idx: usize| if focus == idx { "> " } else { "  " };
            let w = area.width.min(58);
            let h = 16u16;
            let x = area.x + area.width.saturating_sub(w) / 2;
            let y = area.y + area.height.saturating_sub(h) / 2;
            let overlay_area = Rect::new(x, y, w, h);
            frame.render_widget(Clear, overlay_area);
            frame.render_widget(
                Paragraph::new(vec![
                    Line::from(Span::styled(
                        "This config enables the CLI claim workflow.",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )),
                    Line::from(Span::styled(
                        "Pick two categories used by aglet claim:",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )),
                    Line::from(""),
                    Line::from(Span::styled(
                        "Ready Queue    items eligible to be claimed",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )),
                    Line::from(Span::styled(
                        format!("{}Ready Queue:   {}", indicator(0), ready_name),
                        ready_style,
                    )),
                    Line::from(""),
                    Line::from(Span::styled(
                        "Claim Result   category applied after claim",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )),
                    Line::from(Span::styled(
                        format!("{}Claim Result:  {}", indicator(1), claim_name),
                        claim_style,
                    )),
                    Line::from(""),
                    Line::from(Span::styled(
                        "Press Enter to choose a category for the",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )),
                    Line::from(Span::styled(
                        "highlighted role from a category picker.",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )),
                    Line::from(""),
                    Line::from("j/k:role  Enter:choose  x:clear  Esc:close"),
                ])
                .block(
                    Block::default()
                        .title(" Workflow Setup ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS)),
                )
                .wrap(Wrap { trim: false }),
                overlay_area,
            );
        }

        if self.settings.workflow_role_picker.is_some() {
            self.render_workflow_role_picker_overlay(frame, area);
        }

        if self.category_manager_condition_edit().is_some() {
            self.render_condition_edit_overlay(frame, area);
        }

        if self.category_manager_action_edit().is_some() {
            self.render_action_edit_overlay(frame, area);
        }

        if self.settings.classification_mode_picker_open {
            let focus = self.settings.classification_mode_picker_focus;
            let style_for = |idx: usize| {
                if focus == idx {
                    focused_cell_style()
                } else {
                    Style::default()
                }
            };
            let indicator = |idx: usize| if focus == idx { "> " } else { "  " };
            let current_mode = modes::classification::literal_mode_label(
                self.classification.ui.config.literal_mode,
            );
            let w = area.width.min(54);
            let h = 15u16;
            let x = area.x + area.width.saturating_sub(w) / 2;
            let y = area.y + area.height.saturating_sub(h) / 2;
            let overlay_area = Rect::new(x, y, w, h);
            frame.render_widget(Clear, overlay_area);
            frame.render_widget(
                Paragraph::new(vec![
                    Line::from(Span::styled(
                        "How should categories be assigned to",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )),
                    Line::from(Span::styled(
                        "new or edited items?",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )),
                    Line::from(""),
                    Line::from(Span::styled(
                        format!("Current: {current_mode}"),
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )),
                    Line::from(Span::styled(
                        format!("{}Off             no auto-classification", indicator(0)),
                        style_for(0),
                    )),
                    Line::from(Span::styled(
                        format!(
                            "{}Auto-apply      assign matches instantly (default)",
                            indicator(1)
                        ),
                        style_for(1),
                    )),
                    Line::from(Span::styled(
                        format!("{}Suggest/Review  queue for manual approval", indicator(2)),
                        style_for(2),
                    )),
                    Line::from(""),
                    Line::from(Span::styled(
                        "Classification runs when you save an item or change categories.",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )),
                    Line::from(""),
                    Line::from(Span::styled(
                        "j/k:select  Enter:apply  Esc:close",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )),
                ])
                .block(
                    Block::default()
                        .title(" Classification Mode ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS)),
                )
                .wrap(Wrap { trim: false }),
                overlay_area,
            );
        }
    }
}
