use super::*;

impl App {
    /// Inner text row of the assign popup's category input block (bordered
    /// row between the target line and the panes). Shared by the renderer
    /// and the cursor positioning so they cannot drift.
    fn item_assign_popup_input_inner(area: Rect) -> Option<Rect> {
        if area.width < 6 || area.height < 11 {
            return None;
        }
        Some(Rect {
            x: area.x.saturating_add(2),
            y: area.y.saturating_add(5),
            width: area.width.saturating_sub(4),
            height: 1,
        })
    }

    /// Terminal cursor position for the popup-local category input
    /// (`Mode::ItemAssignInput`). Cursor coordinates are set explicitly —
    /// see the Category Manager cursor note in AGENTS.md.
    pub(crate) fn item_assign_input_cursor_position(&self, popup_area: Rect) -> Option<(u16, u16)> {
        if self.mode != Mode::ItemAssignInput {
            return None;
        }
        let input_inner = Self::item_assign_popup_input_inner(popup_area)?;
        let (_, visible_cursor) = clip_text_for_row(
            self.input.text(),
            self.input.cursor(),
            input_inner.width as usize,
            true,
        );
        let max_x = input_inner
            .x
            .saturating_add(input_inner.width.saturating_sub(1));
        let cursor_x = input_inner
            .x
            .saturating_add(visible_cursor.min(u16::MAX as usize) as u16)
            .min(max_x);
        Some((cursor_x, input_inner.y))
    }

    pub(crate) fn render_item_assign_picker(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        frame.render_widget(Clear, area);
        frame.render_widget(
            Block::default()
                .title("Assign Item")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan)),
            area,
        );
        if area.width < 6 || area.height < 11 {
            return;
        }

        let inner = Rect {
            x: area.x.saturating_add(1),
            y: area.y.saturating_add(1),
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(2),
        };

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(3),
                Constraint::Min(1),
            ])
            .split(inner);

        // Header — changes based on which pane is active.
        let header = match self.item_assign_pane {
            ItemAssignPane::Categories =>
                "Edit item categories  (Tab/S-Tab: switch pane  Space: toggle  n or /: type  Enter: apply+close  Esc: close)",
            ItemAssignPane::ViewSection =>
                "Assign to view/section  (Tab/S-Tab: switch pane  Space: assign  Enter: apply+close  r: remove from view  j/k: navigate  Esc: close)",
        };
        frame.render_widget(Paragraph::new(header), chunks[0]);
        let legend = if self.item_assign_preview.unavailable {
            Paragraph::new("Preview unavailable: the database is busy with another write")
                .style(Style::default().fg(Color::Yellow))
        } else {
            Paragraph::new(
                "[x] assigned   [-] vetoed   green = will add   red = will remove   dim = derived (via \u{2026})",
            )
            .style(Style::default().fg(MUTED_TEXT_COLOR))
        };
        frame.render_widget(legend, chunks[1]);

        let item_context = self
            .item_assign_anchor_id()
            .or_else(|| self.selected_item_id())
            .and_then(|item_id| self.all_items.iter().find(|item| item.id == item_id))
            .map(board_item_label)
            .unwrap_or_else(|| "(no selected item)".to_string());
        let batch_suffix = if self.selected_count() > 1 {
            format!("  Batch: {} items", self.selected_count())
        } else {
            String::new()
        };
        let item_label_width = chunks[2]
            .width
            .saturating_sub((format!("Target: {batch_suffix}").chars().count() as u16) + 1)
            as usize;
        let item_context = truncate_board_cell(&item_context, item_label_width.max(8));
        let context_line = Line::from(vec![
            Span::styled("Target: ", Style::default().fg(MUTED_TEXT_COLOR)),
            Span::styled(item_context, Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(batch_suffix, Style::default().fg(MUTED_TEXT_COLOR)),
        ]);
        frame.render_widget(Paragraph::new(context_line), chunks[2]);

        // Category input lives inside the popup (next to the results it
        // filters), not in the global footer (UX audit P2-3).
        let input_active = self.mode == Mode::ItemAssignInput;
        let input_border_style = if input_active {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Cyan)
        };
        frame.render_widget(
            Block::default()
                .title(if input_active {
                    "> Category"
                } else {
                    "Category"
                })
                .borders(Borders::ALL)
                .border_style(input_border_style),
            chunks[3],
        );
        if let Some(input_inner) = Self::item_assign_popup_input_inner(area) {
            let input_line = if !input_active && self.input.trimmed().is_empty() {
                Line::from(Span::styled(
                    "(n or / to type — filters categories; Enter resolves or creates)",
                    Style::default().fg(MUTED_TEXT_COLOR),
                ))
            } else {
                let (visible, _) = clip_text_for_row(
                    self.input.text(),
                    self.input.cursor(),
                    input_inner.width as usize,
                    input_active,
                );
                Line::from(Span::raw(visible))
            };
            frame.render_widget(Paragraph::new(input_line), input_inner);
        }

        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(chunks[4]);

        // ── Left: category pane ────────────────────────────────────────────
        let cat_active = self.item_assign_pane == ItemAssignPane::Categories;
        let cat_border_style = if cat_active {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Cyan)
        };
        let visible_category_indices = self.item_assign_visible_category_row_indices();

        let cat_items: Vec<ListItem<'_>> = if visible_category_indices.is_empty() {
            let empty_label = if self.input.trimmed().is_empty() {
                "(no categories)"
            } else {
                "(no matching categories)"
            };
            vec![ListItem::new(Line::from(empty_label))]
        } else {
            visible_category_indices
                .iter()
                .filter_map(|row_index| {
                    self.category_rows
                        .get(*row_index)
                        .map(|row| (*row_index, row))
                })
                .map(|(row_index, row)| {
                    let mut flags = Vec::new();
                    if row.value_kind == aglet_core::model::CategoryValueKind::Numeric {
                        flags.push("numeric");
                    }
                    if row.is_exclusive {
                        flags.push("exclusive");
                    }
                    let suffix = if flags.is_empty() {
                        String::new()
                    } else {
                        format!(" [{}]", flags.join(","))
                    };
                    let (assigned_count, total_count) =
                        self.effective_action_assignment_counts(row.id);
                    let assigned_here = self.selected_item_has_assignment(row.id);
                    let vetoed = !assigned_here && self.item_assign_vetoes.contains(&row.id);
                    let base_state = if total_count > 1 {
                        if assigned_count == 0 {
                            ' '
                        } else if assigned_count == total_count {
                            'x'
                        } else {
                            '~'
                        }
                    } else if assigned_here {
                        'x'
                    } else if vetoed {
                        // Agenda's negative assignment: the user said no and
                        // the engine will not re-assign; Space clears the veto
                        // and assigns.
                        '-'
                    } else {
                        ' '
                    };
                    let to_add = self.item_assign_preview.cat_to_add.contains(&row.id);
                    let to_remove = self.item_assign_preview.cat_to_remove.contains(&row.id);
                    // The box always holds one character: the state after
                    // apply ([x], [ ], [-], [~] for mixed batch state). A
                    // pending change is carried by the row color alone —
                    // green = will add, red = will remove (legend line).
                    let marker = if to_add {
                        "[x]".to_string()
                    } else if to_remove {
                        "[ ]".to_string()
                    } else {
                        format!("[{base_state}]")
                    };
                    let derived_via = if total_count <= 1 && assigned_here {
                        self.selected_item_assignment_via(row.id)
                    } else {
                        None
                    };
                    // Pending add under an exclusive parent: name the sibling
                    // it will displace before apply.
                    let displaced = if to_add {
                        let names: Vec<String> = modes::board::exclusive_siblings_to_clear(
                            &self.category_rows,
                            row_index,
                        )
                        .into_iter()
                        .filter(|sibling| self.selected_item_has_assignment(*sibling))
                        .filter_map(|sibling| {
                            self.categories
                                .iter()
                                .find(|category| category.id == sibling)
                                .map(|category| category.name.clone())
                        })
                        .collect();
                        names
                    } else {
                        Vec::new()
                    };
                    // Filtered lists hide ancestors, so depth indentation is
                    // relative to nothing: render matches flat with a dimmed
                    // breadcrumb instead (UX audit P2-5).
                    let filtered_flat = !self.input.trimmed().is_empty();
                    let indent = if filtered_flat {
                        String::new()
                    } else {
                        "  ".repeat(row.depth)
                    };
                    let text = format!("{marker} {indent}{}{}", row.name, suffix);
                    let style = if to_add {
                        Style::default().fg(Color::Green)
                    } else if to_remove {
                        Style::default().fg(Color::Red)
                    } else if derived_via.is_some() {
                        // Derived assignments render dimmed.
                        Style::default()
                            .fg(MUTED_TEXT_COLOR)
                            .add_modifier(Modifier::DIM)
                    } else {
                        Style::default()
                    };
                    let mut spans = vec![Span::styled(text, style)];
                    if !displaced.is_empty() {
                        spans.push(Span::styled(
                            format!("  (replaces: {})", displaced.join(", ")),
                            Style::default().fg(Color::Yellow),
                        ));
                    }
                    if let Some(via) = derived_via {
                        spans.push(Span::styled(
                            format!("  ({via})"),
                            Style::default().fg(MUTED_TEXT_COLOR),
                        ));
                    }
                    if filtered_flat {
                        if let Some(crumb) = category_breadcrumb(row.id, &self.categories) {
                            spans.push(Span::styled(
                                format!("  \u{2014} {crumb}"),
                                Style::default().fg(MUTED_TEXT_COLOR),
                            ));
                        }
                    }
                    ListItem::new(Line::from(spans))
                })
                .collect()
        };

        let mut cat_state =
            Self::list_state_for(panes[0], self.item_assign_selected_category_row_index());
        let cat_count = cat_items.len();
        frame.render_stateful_widget(
            List::new(cat_items)
                .highlight_symbol("> ")
                .highlight_style(if cat_active {
                    selected_row_style()
                } else {
                    Style::default().bg(Color::DarkGray)
                })
                .block(
                    Block::default()
                        .title(if cat_active {
                            "> Categories"
                        } else {
                            "Categories"
                        })
                        .borders(Borders::ALL)
                        .border_style(cat_border_style),
                ),
            panes[0],
            &mut cat_state,
        );
        Self::render_vertical_scrollbar(frame, panes[0], cat_count, cat_state.offset());

        // ── Right: view/section pane ───────────────────────────────────────
        let view_active = self.item_assign_pane == ItemAssignPane::ViewSection;
        let view_border_style = if view_active {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Cyan)
        };

        let view_items: Vec<ListItem<'_>> = if self.view_assign_rows.is_empty() {
            vec![ListItem::new(Line::from("(no views)"))]
        } else {
            self.view_assign_rows
                .iter()
                .enumerate()
                .map(|(row_idx, row)| match row {
                    ViewAssignRow::ViewHeader { name, .. } => ListItem::new(Line::styled(
                        format!("  {name}"),
                        Style::default().add_modifier(Modifier::BOLD),
                    )),
                    ViewAssignRow::SectionRow {
                        view_idx,
                        section_idx,
                        label,
                    } => {
                        let (present, total) = self.item_in_section_counts(*view_idx, *section_idx);
                        let checkbox = if total > 1 {
                            if present == 0 {
                                "[ ]"
                            } else if present == total {
                                "[x]"
                            } else {
                                "[~]"
                            }
                        } else if present > 0 {
                            "[x]"
                        } else {
                            "[ ]"
                        };
                        let key = (*view_idx, *section_idx);
                        let to_gain = self.item_assign_preview.section_to_gain.contains(&key);
                        let to_lose = self.item_assign_preview.section_to_lose.contains(&key);
                        let preview_prefix = if to_gain {
                            "[+] "
                        } else if to_lose {
                            "[-] "
                        } else {
                            "    "
                        };
                        let text = format!("{preview_prefix}{checkbox}   {label}");
                        let is_selected = view_active && row_idx == self.item_assign_view_row_index;
                        let style = if to_gain {
                            Style::default().fg(Color::Green)
                        } else if to_lose {
                            Style::default().fg(Color::Red)
                        } else {
                            Style::default()
                        };
                        let line = if is_selected {
                            Line::styled(format!("> {text}"), style)
                        } else {
                            Line::styled(format!("  {text}"), style)
                        };
                        ListItem::new(line)
                    }
                })
                .collect()
        };

        // Compute scroll offset so the selected row stays visible.
        let view_selected = if view_active && !self.view_assign_rows.is_empty() {
            Some(self.item_assign_view_row_index)
        } else {
            None
        };
        let mut view_state = Self::list_state_for(panes[1], view_selected);
        let view_count = view_items.len();
        frame.render_stateful_widget(
            List::new(view_items).block(
                Block::default()
                    .title(if view_active {
                        "> View / Section"
                    } else {
                        "View / Section"
                    })
                    .borders(Borders::ALL)
                    .border_style(view_border_style),
            ),
            panes[1],
            &mut view_state,
        );
        Self::render_vertical_scrollbar(frame, panes[1], view_count, view_state.offset());
    }
}
