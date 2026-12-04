use super::*;

impl App {
    pub(crate) fn input_panel_cursor_position(
        &self,
        popup_area: Rect,
        panel: &input_panel::InputPanel,
    ) -> Option<(u16, u16)> {
        use input_panel::InputPanelFocus;

        if popup_area.width < 3 || popup_area.height < 3 {
            return None;
        }
        let regions = input_panel_popup_regions(popup_area, panel.kind)?;
        match panel.focus {
            InputPanelFocus::Text => {
                let prefix_str = match panel.kind {
                    input_panel::InputPanelKind::NameInput
                    | input_panel::InputPanelKind::CategoryCreate => "  Name> ",
                    input_panel::InputPanelKind::WhenDate => "  When: ",
                    input_panel::InputPanelKind::NumericValue => "  Value> ",
                    _ => "  Description: ",
                };
                let prefix_len = prefix_str.chars().count().min(u16::MAX as usize) as u16;
                let (_, visible_cursor) = clip_text_for_row(
                    panel.text.text(),
                    panel.text.cursor(),
                    (regions.text.width as usize).saturating_sub(prefix_len as usize),
                    true,
                );
                let input_chars = visible_cursor.min(u16::MAX as usize) as u16;
                let max_x = regions
                    .text
                    .x
                    .saturating_add(regions.text.width.saturating_sub(1));
                let cursor_x = regions
                    .text
                    .x
                    .saturating_add(prefix_len)
                    .saturating_add(input_chars)
                    .min(max_x);
                Some((cursor_x, regions.text.y))
            }
            InputPanelFocus::Note => {
                // tui-textarea renders its own styled cursor that correctly
                // handles word wrapping; no terminal cursor needed.
                None
            }
            InputPanelFocus::Categories => {
                if panel.kind == input_panel::InputPanelKind::EditItem {
                    return None;
                }
                if panel.category_filter_editing {
                    let filter_rect = regions.categories_filter?;
                    let prefix = "> Filter> ";
                    let max_x = filter_rect
                        .x
                        .saturating_add(filter_rect.width.saturating_sub(1));
                    let cursor_x =
                        filter_rect
                            .x
                            .saturating_add(prefix.chars().count().min(u16::MAX as usize) as u16)
                            .saturating_add(
                                panel.category_filter.cursor().min(u16::MAX as usize) as u16
                            )
                            .min(max_x);
                    return Some((cursor_x, filter_rect.y));
                }

                // Show cursor in the numeric value field if on an assigned numeric category row.
                let cat_list = if panel.category_filter_editing {
                    regions.categories_list?
                } else {
                    regions.categories_inner?
                };
                let selected_row = self.input_panel_selected_category_row_for(panel)?.row;
                let is_assigned = panel.categories.contains(&selected_row.id);
                let is_numeric =
                    selected_row.value_kind == aglet_core::model::CategoryValueKind::Numeric;
                if is_assigned && is_numeric {
                    if let Some(buf) = panel.numeric_buffers.get(&selected_row.id) {
                        // Value field is right-aligned: "[value_]"
                        // The cursor should be positioned within that field.
                        let value_text_len = buf.text().chars().count() + 2; // "[" + text + "]"
                        let buf_cursor = buf.cursor();
                        // Position: end of inner rect - value_text_len + 1 (for "[") + buf_cursor
                        let field_start_x = cat_list
                            .x
                            .saturating_add(cat_list.width)
                            .saturating_sub(value_text_len as u16);
                        let cursor_x = field_start_x
                            .saturating_add(1) // skip "["
                            .saturating_add(buf_cursor.min(u16::MAX as usize) as u16)
                            .min(cat_list.x.saturating_add(cat_list.width.saturating_sub(1)));
                        let scroll =
                            list_scroll_for_selected_line(cat_list, Some(panel.category_cursor))
                                as usize;
                        let visible_row = panel.category_cursor.saturating_sub(scroll);
                        let cursor_y = cat_list
                            .y
                            .saturating_add(visible_row.min(u16::MAX as usize) as u16)
                            .min(cat_list.y.saturating_add(cat_list.height.saturating_sub(1)));
                        return Some((cursor_x, cursor_y));
                    }
                }
                None
            }
            InputPanelFocus::When => {
                let prefix_str = "  When: ";
                let prefix_len = prefix_str.chars().count().min(u16::MAX as usize) as u16;
                let (_, visible_cursor) = clip_text_for_row(
                    panel.when_buffer.text(),
                    panel.when_buffer.cursor(),
                    (regions.when?.width as usize).saturating_sub(prefix_len as usize),
                    true,
                );
                let input_chars = visible_cursor.min(u16::MAX as usize) as u16;
                let max_x = regions
                    .when?
                    .x
                    .saturating_add(regions.when?.width.saturating_sub(1));
                let cursor_x = regions
                    .when?
                    .x
                    .saturating_add(prefix_len)
                    .saturating_add(input_chars)
                    .min(max_x);
                Some((cursor_x, regions.when?.y))
            }
            InputPanelFocus::TypePicker => None,
        }
    }

    pub(crate) fn input_panel_edit_details_lines(
        &self,
        panel: &input_panel::InputPanel,
    ) -> Vec<Line<'static>> {
        let Some(item_id) = panel.item_id else {
            return vec![Line::from("(missing item)")];
        };
        let Some(item) = self.all_items.iter().find(|item| item.id == item_id) else {
            return vec![Line::from("(missing item)")];
        };

        let mut lines = Vec::new();

        let mut info_lines = self.item_info_header_lines_for_item(item);
        if info_lines.len() >= 2 {
            info_lines.truncate(info_lines.len() - 2);
        }
        for line in info_lines.into_iter().skip(3) {
            lines.push(Line::from(line));
        }

        lines.push(Line::from(""));
        lines.push(Line::from("Assignment Provenance"));
        let rows = self.inspect_assignment_rows_for_item(item);
        if rows.is_empty() {
            lines.push(Line::from("  (none)"));
        } else {
            for row in rows {
                lines.push(Line::from(format!(
                    "  {} | source={} | origin={}",
                    row.category_name, row.source_label, row.origin_label
                )));
                if let Some(explanation) = row.explanation_label {
                    lines.push(Line::from(format!("    {explanation}")));
                }
            }
        }
        lines
    }

    pub(crate) fn input_panel_edit_details_line_count(
        &self,
        panel: &input_panel::InputPanel,
    ) -> usize {
        self.input_panel_edit_details_lines(panel).len().max(1)
    }

    pub(crate) fn render_input_panel_details_popup(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        panel: &input_panel::InputPanel,
    ) {
        frame.render_widget(Clear, area);
        let block = Block::default()
            .title("Item Details")
            .borders(Borders::ALL)
            .border_style(
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            );
        let inner = block.inner(area);
        frame.render_widget(block, area);

        if inner.width < 3 || inner.height < 3 {
            return;
        }

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(1), Constraint::Length(1)])
            .split(inner);
        frame.render_widget(
            Paragraph::new(self.input_panel_edit_details_lines(panel))
                .scroll((panel.details_scroll.min(u16::MAX as usize) as u16, 0))
                .wrap(Wrap { trim: false }),
            chunks[0],
        );
        Self::render_vertical_scrollbar(
            frame,
            chunks[0],
            self.input_panel_edit_details_line_count(panel),
            panel.details_scroll,
        );
        frame.render_widget(
            Paragraph::new("Esc/I close | j/k or PgUp/PgDn scroll")
                .style(Style::default().fg(MUTED_TEXT_COLOR)),
            chunks[1],
        );
    }

    pub(crate) fn render_input_panel(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        panel: &mut input_panel::InputPanel,
    ) {
        use input_panel::{InputPanelFocus, InputPanelKind};

        frame.render_widget(Clear, area);

        let dirty_marker = if panel.is_dirty() { " *" } else { "" };
        let title = match panel.kind {
            InputPanelKind::AddItem => format!("Add Item{dirty_marker}"),
            InputPanelKind::EditItem => format!("Edit Item{dirty_marker}"),
            InputPanelKind::NameInput => format!("Name{dirty_marker}"),
            InputPanelKind::WhenDate => format!("Edit When{dirty_marker}"),
            InputPanelKind::NumericValue => format!("Set Value{dirty_marker}"),
            InputPanelKind::CategoryCreate => format!("Create Category{dirty_marker}"),
        };
        let block = Block::default()
            .title(title)
            .title_style(Style::default().fg(Color::White))
            .borders(Borders::ALL)
            .border_style(
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            );
        frame.render_widget(block, area);

        let Some(regions) = input_panel_popup_regions(area, panel.kind) else {
            return;
        };

        // Text field
        let text_marker = if panel.focus == InputPanelFocus::Text {
            "> "
        } else {
            "  "
        };
        let text_label = match panel.kind {
            InputPanelKind::NameInput | InputPanelKind::CategoryCreate => "Name",
            InputPanelKind::WhenDate => "When",
            InputPanelKind::NumericValue => "Value",
            _ => "Description",
        };
        let text_prefix = if matches!(
            panel.kind,
            InputPanelKind::NameInput
                | InputPanelKind::CategoryCreate
                | InputPanelKind::NumericValue
        ) {
            format!("{text_marker}{text_label}> ")
        } else {
            format!("{text_marker}{text_label}: ")
        };
        let text_width = regions.text.width as usize;
        let (visible_value, _) = clip_text_for_row(
            panel.text.text(),
            panel.text.cursor(),
            text_width.saturating_sub(text_prefix.chars().count()),
            panel.focus == InputPanelFocus::Text,
        );
        let text_prefix_style = if panel.focus == InputPanelFocus::Text {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        let text_spans = vec![
            Span::styled(text_prefix, text_prefix_style),
            Span::raw(visible_value),
        ];
        frame.render_widget(Paragraph::new(Line::from(text_spans)), regions.text);

        if panel.kind == InputPanelKind::NumericValue && !panel.preview_context.is_empty() {
            if let Some(context_rect) = regions.context {
                frame.render_widget(
                    Paragraph::new(format!("  {}", panel.preview_context))
                        .style(Style::default().fg(MUTED_TEXT_COLOR)),
                    context_rect,
                );
            }
        }

        if panel.kind == InputPanelKind::WhenDate {
            if let Some(context_rect) = regions.context {
                let context_text = format!("Item: {}", panel.preview_context);
                frame.render_widget(
                    Paragraph::new(context_text).style(Style::default().fg(MUTED_TEXT_COLOR)),
                    context_rect,
                );
            }
        }

        // When-date field (AddItem/EditItem only)
        if let Some(when_rect) = regions.when {
            let when_focused = panel.focus == InputPanelFocus::When;
            let when_marker = if when_focused { "> " } else { "  " };
            let when_prefix = format!("{when_marker}When: ");
            let when_width = when_rect.width as usize;
            let (when_visible, _) = clip_text_for_row(
                panel.when_buffer.text(),
                panel.when_buffer.cursor(),
                when_width.saturating_sub(when_prefix.chars().count()),
                when_focused,
            );
            let when_prefix_style = if when_focused {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            let when_value_style = if !when_focused && panel.when_buffer.text().is_empty() {
                Style::default().fg(MUTED_TEXT_COLOR)
            } else {
                Style::default()
            };
            let when_display = if !when_focused && panel.when_buffer.text().is_empty() {
                "(none — today, tomorrow, every monday, daily, …)"
            } else {
                &when_visible
            };
            let mut when_spans = vec![
                Span::styled(when_prefix, when_prefix_style),
                Span::styled(when_display, when_value_style),
            ];
            // Show recurrence annotation (↻ rule → next date) when the buffer
            // holds a normalized date. While the user is actively typing new raw
            // text the buffer won't parse as a datetime, so the annotation
            // naturally hides until the next Enter/Tab resolves it.
            if let Some(ref rule) = panel.parsed_recurrence_rule {
                let trimmed = panel.when_buffer.text().trim().replace(' ', "T");
                let parsed = trimmed.parse::<jiff::civil::DateTime>().or_else(|_| {
                    trimmed
                        .parse::<jiff::civil::Date>()
                        .map(|date| date.at(0, 0, 0, 0))
                });
                if let Ok(dt) = parsed {
                    let next = rule.next_date(dt);
                    let annotation =
                        format!("  \u{21BB} {} \u{2192} {}", rule.display(), next.date());
                    when_spans.push(Span::styled(annotation, Style::default().fg(Color::Cyan)));
                }
            }
            frame.render_widget(Paragraph::new(Line::from(when_spans)), when_rect);
        }

        // Live When parse preview (AddItem/EditItem): the context row under the
        // When field shows what the current buffer text will be stored as — or
        // the parse error — before the panel is saved.
        if matches!(
            panel.kind,
            InputPanelKind::AddItem | InputPanelKind::EditItem
        ) {
            if let Some(context_rect) = regions.context {
                let raw = panel.when_buffer.trimmed().to_string();
                if !raw.is_empty() {
                    let (preview_text, preview_style) = match Self::parse_when_datetime_input(&raw)
                    {
                        Ok(Some((dt, rule))) => {
                            let mut text = format!(
                                "  \u{21B3} When: {}",
                                when_echo_with_interpretation(&raw, dt)
                            );
                            if let Some(rule) =
                                panel.parsed_recurrence_rule.as_ref().or(rule.as_ref())
                            {
                                text.push_str(&format!("  \u{21BB} {}", rule.display()));
                            }
                            (text, Style::default().fg(MUTED_TEXT_COLOR))
                        }
                        Ok(None) => (String::new(), Style::default()),
                        Err(e) => (
                            format!("  \u{21B3} When: {e}"),
                            Style::default().fg(Color::LightRed),
                        ),
                    };
                    if !preview_text.is_empty() {
                        frame.render_widget(
                            Paragraph::new(preview_text).style(preview_style),
                            context_rect,
                        );
                    }
                }
            }
        }

        // Note (not shown for NameInput)
        if let Some(note_rect) = regions.note {
            let note_focused = panel.focus == InputPanelFocus::Note;
            let note_border_style = if note_focused {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Cyan)
            };
            let note_widget = panel.note.widget_mut();
            note_widget.set_placeholder_text(ITEM_NOTE_PLACEHOLDER_TEXT);
            note_widget.set_placeholder_style(Style::default().fg(MUTED_TEXT_COLOR));
            note_widget.set_style(Style::default());
            note_widget.set_cursor_line_style(Style::default());
            if note_focused {
                note_widget.set_cursor_style(
                    Style::default()
                        .fg(Color::Black)
                        .bg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                );
            } else {
                note_widget.set_cursor_style(Style::default());
            }
            note_widget.set_block(
                Block::default()
                    .title(if note_focused { "> Note" } else { "Note" })
                    .borders(Borders::ALL)
                    .border_style(note_border_style),
            );
            frame.render_widget(panel.note.widget(), note_rect);
            let note_scroll =
                list_scroll_for_selected_line(note_rect, Some(panel.note.line_col().0));
            Self::render_vertical_scrollbar(
                frame,
                note_rect,
                panel.note.text().lines().count().max(1),
                note_scroll as usize,
            );
        }

        // Inline categories list (bordered, scrollable)
        if let Some(cat_rect) = regions.categories {
            let cat_focused = panel.focus == InputPanelFocus::Categories;
            let cat_border_style = if cat_focused {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Cyan)
            };
            let visible_indices = self.input_panel_visible_category_row_indices_for(panel);
            let cat_inner = regions.categories_inner.unwrap_or(cat_rect);
            let cat_filter_rect = regions.categories_filter.unwrap_or(cat_inner);
            let cat_list_rect = if panel.category_filter_editing {
                regions.categories_list.unwrap_or(cat_inner)
            } else {
                cat_inner
            };
            let inner_width = cat_list_rect.width as usize;

            if panel.category_filter_editing {
                frame.render_widget(
                    Block::default()
                        .title(if cat_focused {
                            "> Categories"
                        } else {
                            "Categories"
                        })
                        .borders(Borders::ALL)
                        .style(Style::default())
                        .border_style(cat_border_style),
                    cat_rect,
                );
                frame.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        format!("> Filter> {}", panel.category_filter.text()),
                        Style::default().fg(Color::Yellow),
                    ))),
                    cat_filter_rect,
                );
            } else {
                frame.render_widget(
                    Block::default()
                        .title(if cat_focused {
                            "> Categories"
                        } else {
                            "Categories"
                        })
                        .borders(Borders::ALL)
                        .style(Style::default())
                        .border_style(cat_border_style),
                    cat_rect,
                );
                let mut lines: Vec<Line<'_>> = Vec::new();

                // Pending suggestions at the top (before categories)
                let suggestion_len = panel.pending_suggestions.len();
                if suggestion_len > 0 {
                    lines.push(Line::from(vec![
                        Span::styled("─── Suggested ", Style::default().fg(Color::Yellow)),
                        Span::styled("(Space: toggle) ", Style::default().fg(Color::Gray)),
                        Span::styled("───", Style::default().fg(Color::Yellow)),
                    ]));
                    let suggestion_cat_names = category_name_map(&self.categories);
                    for (si, (suggestion, decision)) in panel.pending_suggestions.iter().enumerate()
                    {
                        let is_cursor = cat_focused && panel.category_cursor == si;
                        let marker = decision.marker();
                        let marker_style = match decision {
                            SuggestionDecision::Pending => Style::default().fg(Color::Yellow),
                            SuggestionDecision::Accept => Style::default().fg(Color::LightGreen),
                            SuggestionDecision::Reject => Style::default().fg(Color::LightRed),
                        };
                        let marker_style = if is_cursor {
                            marker_style
                                .bg(Color::DarkGray)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            marker_style
                        };
                        let cat_name = candidate_assignment_label(
                            &suggestion.assignment,
                            &suggestion_cat_names,
                        );
                        let provider_label = suggestion
                            .model
                            .as_ref()
                            .map(|model| format!("{}:{model}", suggestion.provider_id))
                            .unwrap_or_else(|| suggestion.provider_id.clone());
                        let confidence_label = suggestion
                            .confidence
                            .map(|value| format!("{:.0}%", value * 100.0))
                            .unwrap_or_else(|| "-".to_string());
                        let rationale = suggestion.rationale.as_deref().unwrap_or("text match");
                        let base_style = if is_cursor {
                            Style::default().fg(Color::White).bg(Color::DarkGray)
                        } else {
                            Style::default().fg(Color::White)
                        };
                        let dim_style = if is_cursor {
                            Style::default().fg(Color::Gray).bg(Color::DarkGray)
                        } else {
                            Style::default().fg(Color::Gray)
                        };
                        lines.push(Line::from(vec![
                            Span::styled(format!("{marker} "), marker_style),
                            Span::styled(cat_name.clone(), base_style),
                            Span::styled(
                                format!("  [{provider_label} {confidence_label}] ({rationale})"),
                                dim_style,
                            ),
                        ]));
                    }
                    lines.push(Line::from(Span::styled(
                        "─────────────────",
                        Style::default().fg(Color::Yellow),
                    )));
                }

                let cat_lines: Vec<Line<'_>> = if self.category_rows.is_empty() {
                    vec![Line::from(Span::styled(
                        "(no categories)",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    ))]
                } else if visible_indices.is_empty() {
                    vec![Line::from(Span::styled(
                        "(no matching categories)",
                        Style::default().fg(MUTED_TEXT_COLOR),
                    ))]
                } else {
                    visible_indices
                        .iter()
                        .enumerate()
                        .map(|(i, row_index)| {
                            let row = &self.category_rows[*row_index];
                            let is_assigned = panel.categories.contains(&row.id);
                            let is_numeric =
                                row.value_kind == aglet_core::model::CategoryValueKind::Numeric;
                            let is_cursor =
                                cat_focused && (i + suggestion_len) == panel.category_cursor;

                            let check = if is_assigned && is_numeric {
                                "[#] "
                            } else if is_assigned {
                                "[x] "
                            } else {
                                "[ ] "
                            };

                            // Filtered lists render flat with a breadcrumb
                            // suffix instead of orphaned indentation (P2-5).
                            let filtered_flat = !panel.category_filter.text().trim().is_empty();
                            let indent = if filtered_flat {
                                String::new()
                            } else {
                                "  ".repeat(row.depth)
                            };

                            let base_style = if is_cursor {
                                Style::default().fg(Color::Black).bg(Color::Cyan)
                            } else if row.is_reserved {
                                Style::default()
                                    .fg(Color::DarkGray)
                                    .add_modifier(Modifier::DIM)
                            } else {
                                Style::default()
                            };

                            let suffix_style = if is_cursor {
                                Style::default().fg(Color::DarkGray).bg(Color::Cyan)
                            } else {
                                Style::default().fg(MUTED_TEXT_COLOR)
                            };

                            let type_suffix = if row.is_reserved {
                                " [reserved]"
                            } else if is_numeric {
                                " [numeric]"
                            } else {
                                ""
                            };

                            let main_prefix = format!("{check}{indent}{}", row.name);

                            if is_assigned && is_numeric {
                                if let Some(buf) = panel.numeric_buffers.get(&row.id) {
                                    let value_display = buf.text();
                                    let value_text = if value_display.is_empty() {
                                        "________".to_string()
                                    } else {
                                        value_display.to_string()
                                    };
                                    let left_len =
                                        main_prefix.chars().count() + type_suffix.chars().count();
                                    let value_len = 1 + value_text.chars().count();
                                    let total_needed = left_len + value_len;
                                    let padding = if inner_width > total_needed {
                                        " ".repeat(inner_width - total_needed)
                                    } else {
                                        " ".to_string()
                                    };
                                    let value_style = if is_cursor {
                                        Style::default().fg(Color::Black).bg(Color::LightCyan)
                                    } else {
                                        Style::default().fg(Color::Cyan)
                                    };
                                    let mut spans = vec![Span::styled(main_prefix, base_style)];
                                    if !type_suffix.is_empty() {
                                        spans.push(Span::styled(
                                            type_suffix.to_string(),
                                            suffix_style,
                                        ));
                                    }
                                    spans.push(Span::styled(padding, base_style));
                                    spans.push(Span::styled(value_text, value_style));
                                    return Line::from(spans);
                                }
                            }

                            let mut spans = vec![Span::styled(main_prefix, base_style)];
                            if !type_suffix.is_empty() {
                                spans.push(Span::styled(type_suffix.to_string(), suffix_style));
                            }
                            if filtered_flat {
                                if let Some(crumb) = category_breadcrumb(row.id, &self.categories) {
                                    spans.push(Span::styled(
                                        format!("  \u{2014} {crumb}"),
                                        suffix_style,
                                    ));
                                }
                            }
                            Line::from(spans)
                        })
                        .collect()
                };
                lines.extend(cat_lines);

                let visual_cursor = if suggestion_len > 0 {
                    if panel.category_cursor < suggestion_len {
                        panel.category_cursor + 1
                    } else {
                        panel.category_cursor + 2
                    }
                } else {
                    panel.category_cursor
                };
                let cat_scroll = list_scroll_for_selected_line(cat_list_rect, Some(visual_cursor));
                let item_count = lines.len();

                if cat_list_rect.width > 0 && cat_list_rect.height > 0 {
                    frame.render_widget(
                        Paragraph::new(lines).scroll((cat_scroll, 0)),
                        cat_list_rect,
                    );
                    Self::render_vertical_scrollbar(
                        frame,
                        cat_list_rect,
                        item_count,
                        cat_scroll as usize,
                    );
                }
            }
        }

        // Type picker (CategoryCreate only)
        if let Some(type_rect) = regions.type_picker {
            let type_marker = if panel.focus == InputPanelFocus::TypePicker {
                "> "
            } else {
                "  "
            };
            let (tag_label, num_label) = match panel.value_kind {
                aglet_core::model::CategoryValueKind::Tag => ("[Tag]", " Numeric "),
                aglet_core::model::CategoryValueKind::Numeric => (" Tag ", "[Numeric]"),
            };
            let type_style = if panel.focus == InputPanelFocus::TypePicker {
                Style::default().fg(Color::Cyan)
            } else {
                Style::default()
            };
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(format!("{type_marker}Type:   "), type_style),
                    Span::raw(tag_label),
                    Span::raw("  "),
                    Span::raw(num_label),
                ])),
                type_rect,
            );
        }

        // Help row
        let base_help = match panel.focus {
            InputPanelFocus::Text => match panel.kind {
                InputPanelKind::NumericValue => "Type value  Enter/Ctrl-S:save  Esc:cancel",
                InputPanelKind::NameInput => "Type name  Enter/Ctrl-S:save  Esc:cancel",
                InputPanelKind::WhenDate => {
                    "Enter natural language or ISO datetime  Enter/Ctrl-S:save  Esc:cancel"
                }
                InputPanelKind::CategoryCreate => "Type name  Enter/Ctrl-S:save  Esc:cancel  Tab:next",
                InputPanelKind::EditItem => "Type title  Enter/Ctrl-S:save  Esc:cancel  Tab:when",
                InputPanelKind::AddItem => "Type title  Enter/Ctrl-S:save  Esc:cancel  Tab:when",
            },
            InputPanelFocus::Note => {
                if panel.kind == InputPanelKind::EditItem {
                    "Type note  Enter:new line  Ctrl-S:save  Tab:actions  Esc:cancel"
                } else {
                    "Type note  Enter:new line  Ctrl-S:save  Tab:categories  Esc:cancel"
                }
            }
            InputPanelFocus::Categories if panel.category_filter_editing => {
                "Type filter  Enter:keep  Esc:done  Tab:next"
            }
            InputPanelFocus::Categories if panel.kind == InputPanelKind::EditItem => {
                "j/k:move  Space:toggle  /:filter  a:picker  I:inspect  S/Ctrl-S:save  Tab:text  Esc:close"
            }
            InputPanelFocus::Categories => "j/k:move  Space:toggle  /:filter  S/Ctrl-S:save  Tab:text  Esc:close",
            InputPanelFocus::TypePicker => "Left/Right/Space toggle type  Ctrl-S:save  Tab:text  Esc:cancel",
            InputPanelFocus::When => {
                "today, tomorrow, every monday, daily, monthly on the 15th  Enter:recalc  Ctrl-S:save  Tab:next  Esc:cancel"
            }
        };
        let mut help_style = Style::default();
        let help_text = if panel.kind == InputPanelKind::WhenDate {
            let is_when_error = self.status.starts_with("Could not parse")
                || self.status.starts_with("When edit failed:");
            if is_when_error {
                help_style = Style::default().fg(Color::LightRed);
                self.status.clone()
            } else {
                base_help.to_string()
            }
        } else if panel.kind == InputPanelKind::AddItem && !panel.preview_context.is_empty() {
            format!("{} | {}", panel.preview_context, base_help)
        } else {
            base_help.to_string()
        };
        frame.render_widget(Paragraph::new(help_text).style(help_style), regions.help);

        // Second help line for WhenDate: supported format hints.
        if panel.kind == InputPanelKind::WhenDate {
            if let Some(help2_rect) = regions.help2 {
                let is_error = self.status.starts_with("Could not parse")
                    || self.status.starts_with("When edit failed:");
                let hint_style = if is_error {
                    Style::default().fg(Color::LightRed)
                } else {
                    Style::default().fg(MUTED_TEXT_COLOR)
                };
                let hint_text = if is_error {
                    // On error, repeat the error on line 2 (line 1 already has key hints)
                    String::new()
                } else {
                    "today | tomorrow | <weekday> | this/next <weekday> | next/last week/month | next year | in N days/weeks/months | end of week/month | YYYY-MM-DD".to_string()
                };
                frame.render_widget(Paragraph::new(hint_text).style(hint_style), help2_rect);
            }
        }
    }
}
