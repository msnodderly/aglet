use super::*;

/// Pane border: bold yellow when focused, cyan otherwise.
fn review_border(focused: bool) -> Style {
    if focused {
        fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        fg(Color::Cyan)
    }
}

/// Pane block titled `" > label "` when focused, `" label "` otherwise.
fn review_pane(label: &str, focused: bool) -> Block<'static> {
    let marker = if focused { "> " } else { "" };
    Block::bordered()
        .title(format!(" {marker}{label} "))
        .border_style(review_border(focused))
}

impl App {
    pub(crate) fn render_suggestion_review(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let Some(state) = &self.classification.suggestion_review else {
            return;
        };

        frame.render_widget(Clear, area);
        let block =
            titled_block(" Review Suggestions ", Color::Cyan).border_type(BorderType::Rounded);
        let inner = block.inner(area);
        frame.render_widget(block, area);

        if inner.height < 3 || inner.width < 10 {
            return;
        }

        // Two-pane layout: item list (left) | suggestion detail (right)
        let [items_area, detail_area] =
            Layout::horizontal([Constraint::Percentage(35), Constraint::Percentage(65)])
                .areas(inner);

        // === Left pane: item list ===
        let items_focused = state.focus == SuggestionReviewFocus::Items;
        let items_block = review_pane(&format!("Items ({})", state.items.len()), items_focused);
        let items_inner = items_block.inner(items_area);
        frame.render_widget(items_block, items_area);

        let item_lines: Vec<Line<'_>> = state
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let is_selected = i == state.item_index;
                // Cursor row: selected_row_style (Cyan bg + Black fg)
                let is_cursor = is_selected && items_focused;
                let base = if is_cursor {
                    selected_row_style()
                } else {
                    fg(Color::White)
                };
                let text_style = if is_selected {
                    base.add_modifier(Modifier::BOLD)
                } else {
                    base
                };
                let (prefix_style, count_style) = if is_cursor {
                    (base, base)
                } else {
                    (text_style, fg(Color::Yellow))
                };
                Line::from(vec![
                    Span::styled(row_marker(is_selected), prefix_style),
                    Span::styled(&*item.item_text, text_style),
                    Span::styled(format!("  ({})", item.suggestions.len()), count_style),
                ])
            })
            .collect();
        let item_scroll = list_scroll_for_selected_line(items_inner, Some(state.item_index));
        frame.render_widget(
            Paragraph::new(item_lines).scroll((item_scroll, 0)),
            items_inner,
        );

        // === Right pane: selected item detail + suggestions ===
        let sugg_focused = state.focus == SuggestionReviewFocus::Suggestions;
        let Some(item) = state.items.get(state.item_index) else {
            let detail_block = Block::bordered()
                .title(" Suggestions ")
                .border_style(review_border(sugg_focused));
            frame.render_widget(detail_block, detail_area);
            return;
        };
        let detail_block = review_pane("Suggestions", sugg_focused);
        let detail_inner = detail_block.inner(detail_area);
        frame.render_widget(detail_block, detail_area);
        let [header_area, list_area] =
            Layout::vertical([Constraint::Length(3), Constraint::Min(1)]).areas(detail_inner);

        // Item header
        let gray = fg(Color::Gray);
        let mut header_lines = vec![Line::from(vec![
            Span::styled("Item: ", gray),
            Span::styled(
                &*item.item_text,
                fg(Color::White).add_modifier(Modifier::BOLD),
            ),
        ])];
        if let Some(note) = &item.note_excerpt {
            header_lines.push(Line::from(vec![
                Span::styled("Note: ", gray),
                Span::styled(note.as_str(), gray),
            ]));
        }
        if !item.current_assignments.is_empty() {
            header_lines.push(Line::from(vec![
                Span::styled("Assigned: ", gray),
                Span::styled(item.current_assignments.join(", "), fg(Color::White)),
            ]));
        }
        frame.render_widget(Paragraph::new(header_lines), header_area);

        // Suggestion list
        let cat_names = category_name_map(&self.categories);
        let reason_width = list_area.width.saturating_sub(10) as usize;
        let mut sugg_lines: Vec<Line<'_>> = Vec::new();
        let mut selected_suggestion_line = Some(0usize);
        for (i, review) in item.suggestions.iter().enumerate() {
            let is_selected_suggestion = i == state.suggestion_cursor;
            let is_cursor = sugg_focused && is_selected_suggestion;
            let suggestion = &review.suggestion;
            let category_name = candidate_assignment_label(&suggestion.assignment, &cat_names);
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

            // Cursor row: selected_row_style (Cyan bg + Black fg)
            let (row_style, marker_style, name_style, meta_style) = if is_cursor {
                let sel = selected_row_style();
                let marker_fg = if review.accepted {
                    Color::Black
                } else {
                    Color::Red
                };
                (
                    sel,
                    sel.fg(marker_fg).add_modifier(Modifier::BOLD),
                    sel.add_modifier(Modifier::BOLD),
                    Style::default().fg(Color::DarkGray).bg(Color::Cyan),
                )
            } else {
                let marker_fg = if review.accepted {
                    Color::LightGreen
                } else {
                    Color::LightRed
                };
                (
                    Style::default(),
                    fg(marker_fg),
                    fg(Color::White).add_modifier(Modifier::BOLD),
                    gray,
                )
            };
            if is_selected_suggestion {
                selected_suggestion_line = Some(sugg_lines.len());
            }
            sugg_lines.push(Line::from(vec![
                Span::styled(row_marker(is_cursor), row_style),
                Span::styled(if review.accepted { "[x]" } else { "[ ]" }, marker_style),
                Span::styled(" ", row_style),
                Span::styled(category_name, name_style),
                Span::styled(
                    format!("  [{provider_label} {confidence_label}]"),
                    meta_style,
                ),
            ]));
            if is_selected_suggestion {
                let reason_prefix = if is_cursor { "    Reason: " } else { "      " };
                let wrapped_reason = wrap_text_for_board_cell(rationale, reason_width.max(12));
                for (line_index, line) in wrapped_reason.into_iter().enumerate() {
                    let prefix = if line_index == 0 {
                        reason_prefix
                    } else {
                        "            "
                    };
                    sugg_lines.push(Line::from(Span::styled(
                        format!("{prefix}{line}"),
                        meta_style,
                    )));
                }
            }
        }
        let sugg_scroll = list_scroll_for_selected_line(list_area, selected_suggestion_line);
        frame.render_widget(
            Paragraph::new(sugg_lines).scroll((sugg_scroll, 0)),
            list_area,
        );
    }
}
