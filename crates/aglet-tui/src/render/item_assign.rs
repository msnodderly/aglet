use super::input_panel_view::{pane_border_style, text_field_cursor};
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
        Some(text_field_cursor(
            input_inner,
            0,
            self.input.text(),
            self.input.cursor(),
        ))
    }

    pub(crate) fn render_item_assign_picker(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        frame.render_widget(Clear, area);
        frame.render_widget(titled_block("Assign Item", Color::Cyan), area);
        if area.width < 6 || area.height < 11 {
            return;
        }

        let [header_area, legend_area, target_area, input_area, panes_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Min(1),
        ])
        .areas(inner_area(area));

        // Header — changes based on which pane is active.
        let header = match self.item_assign_pane {
            ItemAssignPane::Categories =>
                "Edit item categories  (Tab/S-Tab: switch pane  Space: toggle  n or /: type  Enter: apply+close  Esc: close)",
            ItemAssignPane::ViewSection =>
                "Assign to view/section  (Tab/S-Tab: switch pane  Space: assign  Enter: apply+close  r: remove from view  j/k: navigate  Esc: close)",
        };
        frame.render_widget(Paragraph::new(header), header_area);
        let legend = if self.item_assign_preview.unavailable {
            Paragraph::new("Preview unavailable: the database is busy with another write")
                .style(fg(Color::Yellow))
        } else {
            Paragraph::new(
                "[x] assigned   [-] vetoed   green = will add   red = will remove   dim = derived (via \u{2026})",
            )
            .style(MUTED)
        };
        frame.render_widget(legend, legend_area);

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
        let item_label_width = target_area
            .width
            .saturating_sub((format!("Target: {batch_suffix}").chars().count() as u16) + 1)
            as usize;
        let item_context = truncate_board_cell(&item_context, item_label_width.max(8));
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("Target: ", MUTED),
                Span::styled(item_context, Style::new().add_modifier(Modifier::BOLD)),
                Span::styled(batch_suffix, MUTED),
            ])),
            target_area,
        );

        // Category input lives inside the popup (next to the results it
        // filters), not in the global footer (UX audit P2-3).
        let input_active = self.mode == Mode::ItemAssignInput;
        frame.render_widget(
            Block::bordered()
                .title(focus_title("Category", input_active))
                .border_style(pane_border_style(input_active)),
            input_area,
        );
        if let Some(input_inner) = Self::item_assign_popup_input_inner(area) {
            let input_line = if !input_active && self.input.trimmed().is_empty() {
                muted_line("(n or / to type — filters categories; Enter resolves or creates)")
            } else {
                let (visible, _) = clip_text_for_row(
                    self.input.text(),
                    self.input.cursor(),
                    input_inner.width as usize,
                    input_active,
                );
                Line::from(visible)
            };
            frame.render_widget(Paragraph::new(input_line), input_inner);
        }

        let [cat_pane, view_pane] =
            Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
                .areas(panes_area);
        self.render_item_assign_category_pane(frame, cat_pane);
        self.render_item_assign_view_pane(frame, view_pane);
    }

    /// Left pane: the category checklist with pending-change colors.
    fn render_item_assign_category_pane(&self, frame: &mut ratatui::Frame<'_>, pane: Rect) {
        let cat_active = self.item_assign_pane == ItemAssignPane::Categories;
        // Filtered lists hide ancestors, so depth indentation is relative to
        // nothing: render matches flat with a dimmed breadcrumb instead (UX
        // audit P2-5).
        let filtered_flat = !self.input.trimmed().is_empty();
        let visible_category_indices = self.item_assign_visible_category_row_indices();

        let cat_items: Vec<ListItem<'_>> = if visible_category_indices.is_empty() {
            let empty_label = if filtered_flat {
                "(no matching categories)"
            } else {
                "(no categories)"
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
                    let flags: Vec<&str> = [
                        (row.value_kind == CategoryValueKind::Numeric, "numeric"),
                        (row.is_exclusive, "exclusive"),
                    ]
                    .into_iter()
                    .filter_map(|(on, flag)| on.then_some(flag))
                    .collect();
                    let suffix = if flags.is_empty() {
                        String::new()
                    } else {
                        format!(" [{}]", flags.join(","))
                    };
                    let (assigned_count, total_count) =
                        self.effective_action_assignment_counts(row.id);
                    let assigned_here = self.selected_item_has_assignment(row.id);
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
                    } else if self.item_assign_vetoes.contains(&row.id) {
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
                        'x'
                    } else if to_remove {
                        ' '
                    } else {
                        base_state
                    };
                    let derived_via = if total_count <= 1 && assigned_here {
                        self.selected_item_assignment_via(row.id)
                    } else {
                        None
                    };
                    let indent = if filtered_flat {
                        String::new()
                    } else {
                        "  ".repeat(row.depth)
                    };
                    let style = if to_add {
                        fg(Color::Green)
                    } else if to_remove {
                        fg(Color::Red)
                    } else if derived_via.is_some() {
                        // Derived assignments render dimmed.
                        MUTED.add_modifier(Modifier::DIM)
                    } else {
                        Style::default()
                    };
                    let mut spans = vec![Span::styled(
                        format!("[{marker}] {indent}{}{suffix}", row.name),
                        style,
                    )];
                    // Pending add under an exclusive parent: name the sibling
                    // it will displace before apply.
                    let displaced: Vec<String> = if to_add {
                        modes::board::exclusive_siblings_to_clear(&self.category_rows, row_index)
                            .into_iter()
                            .filter(|sibling| self.selected_item_has_assignment(*sibling))
                            .filter_map(|sibling| {
                                self.categories
                                    .iter()
                                    .find(|category| category.id == sibling)
                                    .map(|category| category.name.clone())
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    if !displaced.is_empty() {
                        spans.push(Span::styled(
                            format!("  (replaces: {})", displaced.join(", ")),
                            fg(Color::Yellow),
                        ));
                    }
                    if let Some(via) = derived_via {
                        spans.push(Span::styled(format!("  ({via})"), MUTED));
                    }
                    if let Some(crumb) = filtered_flat
                        .then(|| category_breadcrumb(row.id, &self.categories))
                        .flatten()
                    {
                        spans.push(Span::styled(format!("  \u{2014} {crumb}"), MUTED));
                    }
                    ListItem::new(Line::from(spans))
                })
                .collect()
        };

        let mut cat_state =
            Self::list_state_for(pane, self.item_assign_selected_category_row_index());
        let cat_count = cat_items.len();
        frame.render_stateful_widget(
            List::new(cat_items)
                .highlight_symbol("> ")
                .highlight_style(if cat_active {
                    selected_row_style()
                } else {
                    Style::new().bg(Color::DarkGray)
                })
                .block(
                    Block::bordered()
                        .title(focus_title("Categories", cat_active))
                        .border_style(pane_border_style(cat_active)),
                ),
            pane,
            &mut cat_state,
        );
        Self::render_vertical_scrollbar(frame, pane, cat_count, cat_state.offset());
    }

    /// Right pane: views and their sections, with pending gain/lose markers.
    fn render_item_assign_view_pane(&self, frame: &mut ratatui::Frame<'_>, pane: Rect) {
        let view_active = self.item_assign_pane == ItemAssignPane::ViewSection;
        let view_items: Vec<ListItem<'_>> = if self.view_assign_rows.is_empty() {
            vec![ListItem::new(Line::from("(no views)"))]
        } else {
            self.view_assign_rows
                .iter()
                .enumerate()
                .map(|(row_idx, row)| match row {
                    ViewAssignRow::ViewHeader { name, .. } => ListItem::new(Line::styled(
                        format!("  {name}"),
                        Style::new().add_modifier(Modifier::BOLD),
                    )),
                    ViewAssignRow::SectionRow {
                        view_idx,
                        section_idx,
                        label,
                    } => {
                        let (present, total) = self.item_in_section_counts(*view_idx, *section_idx);
                        let checkbox = if present == 0 {
                            "[ ]"
                        } else if total > 1 && present != total {
                            "[~]"
                        } else {
                            "[x]"
                        };
                        let key = (*view_idx, *section_idx);
                        let to_gain = self.item_assign_preview.section_to_gain.contains(&key);
                        let to_lose = self.item_assign_preview.section_to_lose.contains(&key);
                        let (preview_prefix, style) = if to_gain {
                            ("[+] ", fg(Color::Green))
                        } else if to_lose {
                            ("[-] ", fg(Color::Red))
                        } else {
                            ("    ", Style::default())
                        };
                        let is_selected = view_active && row_idx == self.item_assign_view_row_index;
                        ListItem::new(Line::styled(
                            format!(
                                "{}{preview_prefix}{checkbox}   {label}",
                                row_marker(is_selected)
                            ),
                            style,
                        ))
                    }
                })
                .collect()
        };

        // Compute scroll offset so the selected row stays visible.
        let view_selected = (view_active && !self.view_assign_rows.is_empty())
            .then_some(self.item_assign_view_row_index);
        let mut view_state = Self::list_state_for(pane, view_selected);
        let view_count = view_items.len();
        frame.render_stateful_widget(
            List::new(view_items).block(
                Block::bordered()
                    .title(focus_title("View / Section", view_active))
                    .border_style(pane_border_style(view_active)),
            ),
            pane,
            &mut view_state,
        );
        Self::render_vertical_scrollbar(frame, pane, view_count, view_state.offset());
    }
}
