use super::*;

impl App {
    pub(crate) fn render_suggestion_review(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let Some(state) = &self.classification.suggestion_review else {
            return;
        };

        frame.render_widget(Clear, area);
        let block = Block::default()
            .title(" Review Suggestions ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Cyan));
        let inner = block.inner(area);
        frame.render_widget(block, area);

        if inner.height < 3 || inner.width < 10 {
            return;
        }

        // Two-pane layout: item list (left) | suggestion detail (right)
        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(35), // item list
                Constraint::Percentage(65), // suggestion detail
            ])
            .split(inner);

        // === Left pane: item list ===
        let items_focused = state.focus == SuggestionReviewFocus::Items;
        let items_border_style = if items_focused {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Cyan)
        };
        let items_title = if items_focused {
            format!(" > Items ({}) ", state.items.len())
        } else {
            format!(" Items ({}) ", state.items.len())
        };
        let items_block = Block::default()
            .title(items_title)
            .borders(Borders::ALL)
            .border_style(items_border_style);
        let items_inner = items_block.inner(panes[0]);
        frame.render_widget(items_block, panes[0]);

        let item_lines: Vec<Line<'_>> = state
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let is_selected = i == state.item_index;
                let prefix = if is_selected { "> " } else { "  " };
                let count = item.suggestions.len();
                if is_selected && items_focused {
                    // Cursor row: selected_row_style (Cyan bg + Black fg)
                    let sel = selected_row_style();
                    Line::from(vec![
                        Span::styled(prefix, sel),
                        Span::styled(&*item.item_text, sel.add_modifier(Modifier::BOLD)),
                        Span::styled(
                            format!("  ({count})"),
                            Style::default().fg(Color::Black).bg(Color::Cyan),
                        ),
                    ])
                } else {
                    let style = if is_selected {
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    };
                    Line::from(vec![
                        Span::styled(prefix, style),
                        Span::styled(&*item.item_text, style),
                        Span::styled(format!("  ({count})"), Style::default().fg(Color::Yellow)),
                    ])
                }
            })
            .collect();
        let item_scroll = list_scroll_for_selected_line(items_inner, Some(state.item_index));
        frame.render_widget(
            Paragraph::new(item_lines).scroll((item_scroll, 0)),
            items_inner,
        );

        // === Right pane: selected item detail + suggestions ===
        let sugg_focused = state.focus == SuggestionReviewFocus::Suggestions;
        let sugg_border_style = if sugg_focused {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Cyan)
        };

        if let Some(item) = state.items.get(state.item_index) {
            let sugg_title = if sugg_focused {
                " > Suggestions "
            } else {
                " Suggestions "
            };
            let detail_block = Block::default()
                .title(sugg_title)
                .borders(Borders::ALL)
                .border_style(sugg_border_style);
            let detail_inner = detail_block.inner(panes[1]);
            frame.render_widget(detail_block, panes[1]);

            // Vertical layout: item header + suggestion list
            let detail_chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3), // item header
                    Constraint::Min(1),    // suggestion list
                ])
                .split(detail_inner);

            // Item header
            let mut header_lines = vec![Line::from(vec![
                Span::styled("Item: ", Style::default().fg(Color::Gray)),
                Span::styled(
                    &*item.item_text,
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
            ])];
            if let Some(note) = &item.note_excerpt {
                header_lines.push(Line::from(vec![
                    Span::styled("Note: ", Style::default().fg(Color::Gray)),
                    Span::styled(note.as_str(), Style::default().fg(Color::Gray)),
                ]));
            }
            if !item.current_assignments.is_empty() {
                header_lines.push(Line::from(vec![
                    Span::styled("Assigned: ", Style::default().fg(Color::Gray)),
                    Span::styled(
                        item.current_assignments.join(", "),
                        Style::default().fg(Color::White),
                    ),
                ]));
            }
            frame.render_widget(Paragraph::new(header_lines), detail_chunks[0]);

            // Suggestion list
            let cat_names = category_name_map(&self.categories);
            let reason_width = detail_chunks[1].width.saturating_sub(10) as usize;
            let mut sugg_lines: Vec<Line<'_>> = Vec::new();
            let mut selected_suggestion_line = Some(0usize);
            for (i, review) in item.suggestions.iter().enumerate() {
                let is_selected_suggestion = i == state.suggestion_cursor;
                let is_cursor = sugg_focused && is_selected_suggestion;
                let marker = if review.accepted { "[x]" } else { "[ ]" };
                let marker_color = if review.accepted {
                    Color::LightGreen
                } else {
                    Color::LightRed
                };
                let category_name =
                    candidate_assignment_label(&review.suggestion.assignment, &cat_names);
                let provider_label = review
                    .suggestion
                    .model
                    .as_ref()
                    .map(|model| format!("{}:{model}", review.suggestion.provider_id))
                    .unwrap_or_else(|| review.suggestion.provider_id.clone());
                let confidence_label = review
                    .suggestion
                    .confidence
                    .map(|value| format!("{:.0}%", value * 100.0))
                    .unwrap_or_else(|| "-".to_string());
                let rationale = review
                    .suggestion
                    .rationale
                    .as_deref()
                    .unwrap_or("text match");
                let meta = format!("{provider_label} {confidence_label}");

                if is_selected_suggestion {
                    selected_suggestion_line = Some(sugg_lines.len());
                }
                if is_cursor {
                    // Cursor row: selected_row_style (Cyan bg + Black fg)
                    let sel = selected_row_style();
                    let sel_marker = if review.accepted {
                        Style::default()
                            .fg(Color::Black)
                            .bg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                            .fg(Color::Red)
                            .bg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    };
                    sugg_lines.push(Line::from(vec![
                        Span::styled("> ", sel),
                        Span::styled(marker, sel_marker),
                        Span::styled(" ", sel),
                        Span::styled(category_name, sel.add_modifier(Modifier::BOLD)),
                        Span::styled(
                            format!("  [{meta}]"),
                            Style::default().fg(Color::DarkGray).bg(Color::Cyan),
                        ),
                    ]));
                } else {
                    sugg_lines.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(marker, Style::default().fg(marker_color)),
                        Span::raw(" "),
                        Span::styled(
                            category_name,
                            Style::default()
                                .fg(Color::White)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(format!("  [{meta}]"), Style::default().fg(Color::Gray)),
                    ]));
                }
                if is_selected_suggestion {
                    let reason_prefix = if is_cursor { "    Reason: " } else { "      " };
                    let wrapped_reason = wrap_text_for_board_cell(rationale, reason_width.max(12));
                    for (line_index, line) in wrapped_reason.into_iter().enumerate() {
                        let prefix = if line_index == 0 {
                            reason_prefix
                        } else {
                            "            "
                        };
                        let style = if is_cursor {
                            Style::default().fg(Color::DarkGray).bg(Color::Cyan)
                        } else {
                            Style::default().fg(Color::Gray)
                        };
                        sugg_lines.push(Line::from(Span::styled(format!("{prefix}{line}"), style)));
                    }
                }
            }
            let sugg_scroll =
                list_scroll_for_selected_line(detail_chunks[1], selected_suggestion_line);
            frame.render_widget(
                Paragraph::new(sugg_lines).scroll((sugg_scroll, 0)),
                detail_chunks[1],
            );
        } else {
            let detail_block = Block::default()
                .title(" Suggestions ")
                .borders(Borders::ALL)
                .border_style(sugg_border_style);
            frame.render_widget(detail_block, panes[1]);
        }
    }
}
