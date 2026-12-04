use super::*;
use input_panel::{InputPanel, InputPanelFocus, InputPanelKind};

/// Border of the input panel and its details popup: bold cyan.
const PANEL_BORDER: Style = fg(Color::Cyan).add_modifier(Modifier::BOLD);

/// Border of a focusable pane: bold yellow when focused, cyan otherwise.
pub(super) fn pane_border_style(focused: bool) -> Style {
    if focused {
        fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        fg(Color::Cyan)
    }
}

/// Terminal cursor for a one-row field drawn as `prefix_len` columns of
/// label then the clipped buffer text, clamped inside `rect`.
pub(super) fn text_field_cursor(
    rect: Rect,
    prefix_len: usize,
    text: &str,
    cursor: usize,
) -> (u16, u16) {
    let (_, visible_cursor) = clip_text_for_row(
        text,
        cursor,
        (rect.width as usize).saturating_sub(prefix_len),
        true,
    );
    let x = rect
        .x
        .saturating_add(prefix_len.min(u16::MAX as usize) as u16)
        .saturating_add(visible_cursor.min(u16::MAX as usize) as u16)
        .min(rect.x.saturating_add(rect.width.saturating_sub(1)));
    (x, rect.y)
}

/// Label before the main text field, e.g. `"> Name> "` or `"  Description: "`.
fn text_field_prefix(kind: InputPanelKind, focused: bool) -> String {
    let label = match kind {
        InputPanelKind::NameInput | InputPanelKind::CategoryCreate => "Name>",
        InputPanelKind::NumericValue => "Value>",
        InputPanelKind::WhenDate => "When:",
        InputPanelKind::AddItem | InputPanelKind::EditItem => "Description:",
    };
    format!("{}{label} ", row_marker(focused))
}

const WHEN_PREFIX: &str = "  When: ";
const FILTER_PREFIX: &str = "> Filter> ";

impl App {
    pub(crate) fn input_panel_cursor_position(
        &self,
        popup_area: Rect,
        panel: &InputPanel,
    ) -> Option<(u16, u16)> {
        if popup_area.width < 3 || popup_area.height < 3 {
            return None;
        }
        let regions = input_panel_popup_regions(popup_area, panel.kind)?;
        match panel.focus {
            InputPanelFocus::Text => Some(text_field_cursor(
                regions.text,
                text_field_prefix(panel.kind, false).chars().count(),
                panel.text.text(),
                panel.text.cursor(),
            )),
            InputPanelFocus::When => Some(text_field_cursor(
                regions.when?,
                WHEN_PREFIX.len(),
                panel.when_buffer.text(),
                panel.when_buffer.cursor(),
            )),
            InputPanelFocus::Categories if panel.kind != InputPanelKind::EditItem => {
                if panel.category_filter_editing {
                    let filter = regions.categories_filter?;
                    let x =
                        filter
                            .x
                            .saturating_add(FILTER_PREFIX.len() as u16)
                            .saturating_add(
                                panel.category_filter.cursor().min(u16::MAX as usize) as u16
                            )
                            .min(filter.x.saturating_add(filter.width.saturating_sub(1)));
                    return Some((x, filter.y));
                }
                // Show cursor in the numeric value field if on an assigned numeric category row.
                let cat_list = regions.categories_inner?;
                let row = self.input_panel_selected_category_row_for(panel)?.row;
                if !panel.categories.contains(&row.id)
                    || row.value_kind != CategoryValueKind::Numeric
                {
                    return None;
                }
                let buf = panel.numeric_buffers.get(&row.id)?;
                // Value field is right-aligned: "[value_]"; the cursor sits
                // within it, after the "[".
                let value_text_len = buf.text().chars().count() + 2;
                let x = cat_list
                    .x
                    .saturating_add(cat_list.width)
                    .saturating_sub(value_text_len as u16)
                    .saturating_add(1)
                    .saturating_add(buf.cursor().min(u16::MAX as usize) as u16)
                    .min(cat_list.x.saturating_add(cat_list.width.saturating_sub(1)));
                let scroll =
                    list_scroll_for_selected_line(cat_list, Some(panel.category_cursor)) as usize;
                let visible_row = panel.category_cursor.saturating_sub(scroll);
                let y = cat_list
                    .y
                    .saturating_add(visible_row.min(u16::MAX as usize) as u16)
                    .min(cat_list.y.saturating_add(cat_list.height.saturating_sub(1)));
                Some((x, y))
            }
            // tui-textarea renders its own styled cursor for the note, which
            // handles word wrapping; no terminal cursor needed.
            InputPanelFocus::Note | InputPanelFocus::Categories | InputPanelFocus::TypePicker => {
                None
            }
        }
    }

    pub(crate) fn input_panel_edit_details_lines(&self, panel: &InputPanel) -> Vec<Line<'static>> {
        let Some(item) = panel
            .item_id
            .and_then(|item_id| self.all_items.iter().find(|item| item.id == item_id))
        else {
            return vec![Line::from("(missing item)")];
        };

        let mut info_lines = self.item_info_header_lines_for_item(item);
        if info_lines.len() >= 2 {
            info_lines.truncate(info_lines.len() - 2);
        }
        let mut lines: Vec<Line<'static>> =
            info_lines.into_iter().skip(3).map(Line::from).collect();

        lines.push(Line::from(""));
        lines.push(Line::from("Assignment Provenance"));
        let rows = self.inspect_assignment_rows_for_item(item);
        if rows.is_empty() {
            lines.push(Line::from("  (none)"));
        }
        for row in rows {
            lines.push(Line::from(format!(
                "  {} | source={} | origin={}",
                row.category_name, row.source_label, row.origin_label
            )));
            if let Some(explanation) = row.explanation_label {
                lines.push(Line::from(format!("    {explanation}")));
            }
        }
        lines
    }

    pub(crate) fn input_panel_edit_details_line_count(&self, panel: &InputPanel) -> usize {
        self.input_panel_edit_details_lines(panel).len().max(1)
    }

    pub(crate) fn render_input_panel_details_popup(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        panel: &InputPanel,
    ) {
        frame.render_widget(Clear, area);
        let block = Block::bordered()
            .title("Item Details")
            .border_style(PANEL_BORDER);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.width < 3 || inner.height < 3 {
            return;
        }

        let [body, help] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);
        let lines = self.input_panel_edit_details_lines(panel);
        let line_count = lines.len().max(1);
        frame.render_widget(
            Paragraph::new(lines)
                .scroll((panel.details_scroll.min(u16::MAX as usize) as u16, 0))
                .wrap(Wrap { trim: false }),
            body,
        );
        Self::render_vertical_scrollbar(frame, body, line_count, panel.details_scroll);
        frame.render_widget(
            Paragraph::new("Esc/I close | j/k or PgUp/PgDn scroll").style(MUTED),
            help,
        );
    }

    /// Context row under the When field of Add/Edit Item: what the buffer
    /// will be stored as, or the parse error, before the panel is saved.
    fn input_panel_when_preview(panel: &InputPanel) -> Option<(String, Style)> {
        let raw = panel.when_buffer.trimmed();
        match Self::parse_when_datetime_input(raw) {
            Ok(Some((dt, rule))) => {
                let mut text = format!(
                    "  \u{21B3} When: {}",
                    when_echo_with_interpretation(raw, dt)
                );
                if let Some(rule) = panel.parsed_recurrence_rule.as_ref().or(rule.as_ref()) {
                    text.push_str(&format!("  \u{21BB} {}", rule.display()));
                }
                Some((text, MUTED))
            }
            Ok(None) => None,
            Err(e) => Some((format!("  \u{21B3} When: {e}"), fg(Color::LightRed))),
        }
    }

    pub(crate) fn render_input_panel(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        panel: &mut InputPanel,
    ) {
        frame.render_widget(Clear, area);

        let title = match panel.kind {
            InputPanelKind::AddItem => "Add Item",
            InputPanelKind::EditItem => "Edit Item",
            InputPanelKind::NameInput => "Name",
            InputPanelKind::WhenDate => "Edit When",
            InputPanelKind::NumericValue => "Set Value",
            InputPanelKind::CategoryCreate => "Create Category",
        };
        let dirty_marker = if panel.is_dirty() { " *" } else { "" };
        frame.render_widget(
            Block::bordered()
                .title(format!("{title}{dirty_marker}"))
                .title_style(fg(Color::White))
                .border_style(PANEL_BORDER),
            area,
        );

        let Some(regions) = input_panel_popup_regions(area, panel.kind) else {
            return;
        };
        let focus_style = |focused: bool| {
            if focused {
                fg(Color::Yellow).add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            }
        };

        // Text field
        let text_focused = panel.focus == InputPanelFocus::Text;
        let text_prefix = text_field_prefix(panel.kind, text_focused);
        let (visible_value, _) = clip_text_for_row(
            panel.text.text(),
            panel.text.cursor(),
            (regions.text.width as usize).saturating_sub(text_prefix.chars().count()),
            text_focused,
        );
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(text_prefix, focus_style(text_focused)),
                Span::raw(visible_value),
            ])),
            regions.text,
        );

        // Context row: the target label, or the live When parse preview.
        if let Some(context_rect) = regions.context {
            let context = match panel.kind {
                InputPanelKind::NumericValue if !panel.preview_context.is_empty() => {
                    Some((format!("  {}", panel.preview_context), MUTED))
                }
                InputPanelKind::WhenDate => {
                    Some((format!("Item: {}", panel.preview_context), MUTED))
                }
                InputPanelKind::AddItem | InputPanelKind::EditItem => {
                    Self::input_panel_when_preview(panel)
                }
                _ => None,
            };
            if let Some((text, style)) = context {
                frame.render_widget(Paragraph::new(text).style(style), context_rect);
            }
        }

        // When-date field (AddItem/EditItem only)
        if let Some(when_rect) = regions.when {
            let when_focused = panel.focus == InputPanelFocus::When;
            let when_prefix = format!("{}When: ", row_marker(when_focused));
            let value = if !when_focused && panel.when_buffer.text().is_empty() {
                Span::styled("(none — today, tomorrow, every monday, daily, …)", MUTED)
            } else {
                Span::raw(
                    clip_text_for_row(
                        panel.when_buffer.text(),
                        panel.when_buffer.cursor(),
                        (when_rect.width as usize).saturating_sub(when_prefix.chars().count()),
                        when_focused,
                    )
                    .0,
                )
            };
            let mut when_spans = vec![Span::styled(when_prefix, focus_style(when_focused)), value];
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
                    when_spans.push(Span::styled(annotation, fg(Color::Cyan)));
                }
            }
            frame.render_widget(Paragraph::new(Line::from(when_spans)), when_rect);
        }

        // Note (not shown for NameInput)
        if let Some(note_rect) = regions.note {
            let note_focused = panel.focus == InputPanelFocus::Note;
            let note_widget = panel.note.widget_mut();
            note_widget.set_placeholder_text(ITEM_NOTE_PLACEHOLDER_TEXT);
            note_widget.set_placeholder_style(MUTED);
            note_widget.set_style(Style::default());
            note_widget.set_cursor_line_style(Style::default());
            note_widget.set_cursor_style(if note_focused {
                Style::new()
                    .fg(Color::Black)
                    .bg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            });
            note_widget.set_block(
                Block::bordered()
                    .title(focus_title("Note", note_focused))
                    .border_style(pane_border_style(note_focused)),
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
            frame.render_widget(
                Block::bordered()
                    .title(focus_title("Categories", cat_focused))
                    .border_style(pane_border_style(cat_focused)),
                cat_rect,
            );
            let cat_inner = regions.categories_inner.unwrap_or(cat_rect);
            if panel.category_filter_editing {
                frame.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        format!("{FILTER_PREFIX}{}", panel.category_filter.text()),
                        fg(Color::Yellow),
                    ))),
                    regions.categories_filter.unwrap_or(cat_inner),
                );
            } else {
                self.render_input_panel_category_list(frame, cat_inner, panel, cat_focused);
            }
        }

        // Type picker (CategoryCreate only)
        if let Some(type_rect) = regions.type_picker {
            let type_focused = panel.focus == InputPanelFocus::TypePicker;
            let kinds = match panel.value_kind {
                CategoryValueKind::Tag => "[Tag]   Numeric ",
                CategoryValueKind::Numeric => " Tag   [Numeric]",
            };
            let type_style = if type_focused {
                fg(Color::Cyan)
            } else {
                Style::default()
            };
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(format!("{}Type:   ", row_marker(type_focused)), type_style),
                    Span::raw(kinds),
                ])),
                type_rect,
            );
        }

        // Help row
        let base_help = match (panel.focus, panel.kind) {
            (InputPanelFocus::Text, InputPanelKind::NumericValue) => {
                "Type value  Enter/Ctrl-S:save  Esc:cancel"
            }
            (InputPanelFocus::Text, InputPanelKind::NameInput) => {
                "Type name  Enter/Ctrl-S:save  Esc:cancel"
            }
            (InputPanelFocus::Text, InputPanelKind::WhenDate) => {
                "Enter natural language or ISO datetime  Enter/Ctrl-S:save  Esc:cancel"
            }
            (InputPanelFocus::Text, InputPanelKind::CategoryCreate) => {
                "Type name  Enter/Ctrl-S:save  Esc:cancel  Tab:next"
            }
            (InputPanelFocus::Text, _) => "Type title  Enter/Ctrl-S:save  Esc:cancel  Tab:when",
            (InputPanelFocus::Note, InputPanelKind::EditItem) => {
                "Type note  Enter:new line  Ctrl-S:save  Tab:actions  Esc:cancel"
            }
            (InputPanelFocus::Note, _) => {
                "Type note  Enter:new line  Ctrl-S:save  Tab:categories  Esc:cancel"
            }
            (InputPanelFocus::Categories, _) if panel.category_filter_editing => {
                "Type filter  Enter:keep  Esc:done  Tab:next"
            }
            (InputPanelFocus::Categories, InputPanelKind::EditItem) => {
                "j/k:move  Space:toggle  /:filter  a:picker  I:inspect  S/Ctrl-S:save  Tab:text  Esc:close"
            }
            (InputPanelFocus::Categories, _) => {
                "j/k:move  Space:toggle  /:filter  S/Ctrl-S:save  Tab:text  Esc:close"
            }
            (InputPanelFocus::TypePicker, _) => {
                "Left/Right/Space toggle type  Ctrl-S:save  Tab:text  Esc:cancel"
            }
            (InputPanelFocus::When, _) => {
                "today, tomorrow, every monday, daily, monthly on the 15th  Enter:recalc  Ctrl-S:save  Tab:next  Esc:cancel"
            }
        };
        let when_error = panel.kind == InputPanelKind::WhenDate
            && (self.status.starts_with("Could not parse")
                || self.status.starts_with("When edit failed:"));
        let (help_text, help_style) = if when_error {
            (self.status.clone(), fg(Color::LightRed))
        } else if panel.kind == InputPanelKind::AddItem && !panel.preview_context.is_empty() {
            (
                format!("{} | {base_help}", panel.preview_context),
                Style::default(),
            )
        } else {
            (base_help.to_string(), Style::default())
        };
        frame.render_widget(Paragraph::new(help_text).style(help_style), regions.help);

        // Second help line for WhenDate: supported format hints. On error it
        // stays blank (line 1 already shows the error).
        if let Some(help2_rect) = regions.help2 {
            let (hint_text, hint_style) = if when_error {
                ("", fg(Color::LightRed))
            } else {
                ("today | tomorrow | <weekday> | this/next <weekday> | next/last week/month | next year | in N days/weeks/months | end of week/month | YYYY-MM-DD", MUTED)
            };
            frame.render_widget(Paragraph::new(hint_text).style(hint_style), help2_rect);
        }
    }

    /// Rows of the Add/Edit Item categories pane: pending suggestions on top,
    /// then the (optionally filtered) category checklist.
    fn render_input_panel_category_list(
        &self,
        frame: &mut ratatui::Frame<'_>,
        list_rect: Rect,
        panel: &InputPanel,
        cat_focused: bool,
    ) {
        let mut lines: Vec<Line<'_>> = Vec::new();

        // Pending suggestions at the top (before categories)
        let suggestion_len = panel.pending_suggestions.len();
        if suggestion_len > 0 {
            lines.push(Line::from(vec![
                Span::styled("─── Suggested ", fg(Color::Yellow)),
                Span::styled("(Space: toggle) ", fg(Color::Gray)),
                Span::styled("───", fg(Color::Yellow)),
            ]));
            let cat_names = category_name_map(&self.categories);
            for (si, (suggestion, decision)) in panel.pending_suggestions.iter().enumerate() {
                let is_cursor = cat_focused && panel.category_cursor == si;
                let on_cursor = |style: Style| {
                    if is_cursor {
                        style.bg(Color::DarkGray)
                    } else {
                        style
                    }
                };
                let marker_color = match decision {
                    SuggestionDecision::Pending => Color::Yellow,
                    SuggestionDecision::Accept => Color::LightGreen,
                    SuggestionDecision::Reject => Color::LightRed,
                };
                let mut marker_style = on_cursor(fg(marker_color));
                if is_cursor {
                    marker_style = marker_style.add_modifier(Modifier::BOLD);
                }
                let provider_label = match &suggestion.model {
                    Some(model) => format!("{}:{model}", suggestion.provider_id),
                    None => suggestion.provider_id.clone(),
                };
                let confidence_label = suggestion
                    .confidence
                    .map(|value| format!("{:.0}%", value * 100.0))
                    .unwrap_or_else(|| "-".to_string());
                let rationale = suggestion.rationale.as_deref().unwrap_or("text match");
                lines.push(Line::from(vec![
                    Span::styled(format!("{} ", decision.marker()), marker_style),
                    Span::styled(
                        candidate_assignment_label(&suggestion.assignment, &cat_names),
                        on_cursor(fg(Color::White)),
                    ),
                    Span::styled(
                        format!("  [{provider_label} {confidence_label}] ({rationale})"),
                        on_cursor(fg(Color::Gray)),
                    ),
                ]));
            }
            lines.push(Line::from(Span::styled(
                "─────────────────",
                fg(Color::Yellow),
            )));
        }

        let visible_indices = self.input_panel_visible_category_row_indices_for(panel);
        // Filtered lists render flat with a breadcrumb suffix instead of
        // orphaned indentation (P2-5).
        let filtered_flat = !panel.category_filter.text().trim().is_empty();
        if self.category_rows.is_empty() {
            lines.push(muted_line("(no categories)"));
        } else if visible_indices.is_empty() {
            lines.push(muted_line("(no matching categories)"));
        }
        for (i, row_index) in visible_indices.iter().enumerate() {
            let row = &self.category_rows[*row_index];
            let is_assigned = panel.categories.contains(&row.id);
            let is_numeric = row.value_kind == CategoryValueKind::Numeric;
            let is_cursor = cat_focused && (i + suggestion_len) == panel.category_cursor;

            let check = match (is_assigned, is_numeric) {
                (true, true) => "[#] ",
                (true, false) => "[x] ",
                _ => "[ ] ",
            };
            let indent = if filtered_flat {
                String::new()
            } else {
                "  ".repeat(row.depth)
            };
            let base_style = if is_cursor {
                Style::new().fg(Color::Black).bg(Color::Cyan)
            } else if row.is_reserved {
                fg(Color::DarkGray).add_modifier(Modifier::DIM)
            } else {
                Style::default()
            };
            let suffix_style = if is_cursor {
                Style::new().fg(Color::DarkGray).bg(Color::Cyan)
            } else {
                MUTED
            };
            let type_suffix = if row.is_reserved {
                " [reserved]"
            } else if is_numeric {
                " [numeric]"
            } else {
                ""
            };

            let main_prefix = format!("{check}{indent}{}", row.name);
            let left_len = main_prefix.chars().count() + type_suffix.chars().count();
            let mut spans = vec![Span::styled(main_prefix, base_style)];
            if !type_suffix.is_empty() {
                spans.push(Span::styled(type_suffix, suffix_style));
            }
            match panel.numeric_buffers.get(&row.id) {
                // Assigned numeric rows end with a right-aligned value field.
                Some(buf) if is_assigned && is_numeric => {
                    let value_text = if buf.text().is_empty() {
                        "________".to_string()
                    } else {
                        buf.text().to_string()
                    };
                    let total_needed = left_len + 1 + value_text.chars().count();
                    let padding = " ".repeat(
                        (list_rect.width as usize)
                            .saturating_sub(total_needed)
                            .max(1),
                    );
                    let value_style = if is_cursor {
                        Style::new().fg(Color::Black).bg(Color::LightCyan)
                    } else {
                        fg(Color::Cyan)
                    };
                    spans.push(Span::styled(padding, base_style));
                    spans.push(Span::styled(value_text, value_style));
                }
                _ => {
                    if let Some(crumb) = filtered_flat
                        .then(|| category_breadcrumb(row.id, &self.categories))
                        .flatten()
                    {
                        spans.push(Span::styled(format!("  \u{2014} {crumb}"), suffix_style));
                    }
                }
            }
            lines.push(Line::from(spans));
        }

        // The suggestions header and footer lines shift the visual cursor.
        let visual_cursor = match suggestion_len {
            0 => panel.category_cursor,
            len if panel.category_cursor < len => panel.category_cursor + 1,
            _ => panel.category_cursor + 2,
        };
        let cat_scroll = list_scroll_for_selected_line(list_rect, Some(visual_cursor));
        let item_count = lines.len();
        if list_rect.width > 0 && list_rect.height > 0 {
            frame.render_widget(Paragraph::new(lines).scroll((cat_scroll, 0)), list_rect);
            Self::render_vertical_scrollbar(frame, list_rect, item_count, cat_scroll as usize);
        }
    }
}
