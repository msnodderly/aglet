use super::*;

impl App {
    fn is_category_direct_edit_dirty(&self) -> bool {
        self.category_direct_edit
            .as_ref()
            .map(|state| {
                let current: Vec<Option<CategoryId>> =
                    state.rows.iter().map(|r| r.category_id).collect();
                current != state.original_category_ids
            })
            .unwrap_or(false)
    }

    pub(crate) fn render_category_direct_edit_picker(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
    ) {
        let dirty_marker = if self.is_category_direct_edit_dirty() {
            " *"
        } else {
            ""
        };
        let title = format!("Set Category{dirty_marker}");
        frame.render_widget(Clear, area);
        frame.render_widget(
            Block::default()
                .title(title)
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan)),
            area,
        );

        if area.width < 4 || area.height < 6 {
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
                Constraint::Length(1), // context
                Constraint::Length(1), // scope/context details
                Constraint::Length(6), // row list
                Constraint::Length(3), // active input
                Constraint::Min(6),    // suggestions / create confirm
                Constraint::Length(2), // help/actions
            ])
            .split(inner);

        let direct_state = self.category_direct_edit_state();
        let context_text = direct_state
            .map(|state| {
                let focus_label = match state.focus {
                    CategoryDirectEditFocus::Entries => "Entries",
                    CategoryDirectEditFocus::Input => "Input",
                    CategoryDirectEditFocus::Suggestions => "Suggestions",
                };
                format!(
                    "Column: {}  Item: {}  Row: {}/{}  Focus: {}",
                    state.parent_name,
                    truncate_board_cell(&state.item_label, 28),
                    state.active_row.saturating_add(1),
                    state.rows.len(),
                    focus_label,
                )
            })
            .or_else(|| {
                self.current_view().and_then(|view| {
                    self.current_slot().and_then(|slot| {
                        let section = match slot.context {
                            SlotContext::Section { section_index }
                            | SlotContext::GeneratedSection { section_index, .. } => {
                                view.sections.get(section_index)
                            }
                            _ => None,
                        }?;
                        let section_column_index =
                            Self::board_column_to_section_column_index(section, self.column_index)?;
                        let column = section.columns.get(section_column_index)?;
                        let heading = view
                            .category_aliases
                            .get(&column.heading)
                            .map(|alias| alias.trim())
                            .filter(|alias| !alias.is_empty())
                            .map(|alias| alias.to_string())
                            .or_else(|| {
                                self.categories
                                    .iter()
                                    .find(|c| c.id == column.heading)
                                    .map(|c| c.name.clone())
                            })
                            .unwrap_or_else(|| "?".to_string());
                        let item_label = self
                            .selected_item()
                            .map(|item| truncate_board_cell(&board_item_label(item), 40))
                            .unwrap_or_else(|| "(no item)".to_string());
                        Some(format!("Column: {heading}  Item: {item_label}"))
                    })
                })
            })
            .unwrap_or_else(|| "Set category".to_string());
        frame.render_widget(
            Paragraph::new(context_text).style(Style::default().fg(MUTED_TEXT_COLOR)),
            chunks[0],
        );

        let scope_text = self
            .category_direct_edit_state()
            .map(|state| {
                let exclusive = self
                    .categories
                    .iter()
                    .find(|c| c.id == state.parent_id)
                    .map(|c| if c.is_exclusive { "yes" } else { "no" })
                    .unwrap_or("?");
                format!(
                    "Scope: This column only  Parent: {} (exclusive: {exclusive})",
                    state.parent_name
                )
            })
            .unwrap_or_else(|| "Scope: This column only".to_string());
        frame.render_widget(
            Paragraph::new(scope_text).style(Style::default().fg(MUTED_TEXT_COLOR)),
            chunks[1],
        );

        let focus = direct_state
            .map(|state| state.focus)
            .unwrap_or(CategoryDirectEditFocus::Input);
        let active_input = self.active_category_direct_edit_input_text().unwrap_or("");
        let active_row_index = direct_state.map(|s| s.active_row).unwrap_or(0);
        let rows: Vec<ListItem<'_>> = direct_state
            .map(|state| {
                state
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(idx, row)| {
                        let label = if row.input.trimmed().is_empty() {
                            "(new row)".to_string()
                        } else {
                            row.input.text().to_string()
                        };
                        let resolved_marker = if row.category_id.is_some() { "" } else { " *" };
                        let prefix = format!("{:>2}. ", idx + 1);
                        let style = if idx == state.active_row
                            && focus != CategoryDirectEditFocus::Entries
                        {
                            Style::default().fg(Color::Cyan)
                        } else {
                            Style::default()
                        };
                        ListItem::new(format!("{prefix}{label}{resolved_marker}")).style(style)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let entries_border = if focus == CategoryDirectEditFocus::Entries {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default()
        };
        let mut entries_state = Self::list_state_for(chunks[2], Some(active_row_index));
        frame.render_stateful_widget(
            List::new(rows)
                .highlight_symbol("> ")
                .highlight_style(selected_row_style())
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("Assigned In This Column")
                        .border_style(entries_border),
                ),
            chunks[2],
            &mut entries_state,
        );

        let input_border = if focus == CategoryDirectEditFocus::Input {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default()
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("Category> ", Style::default().fg(Color::Yellow)),
                Span::raw(active_input),
            ]))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title("Edit Active Row")
                    .border_style(input_border),
            ),
            chunks[3],
        );

        let inline_create_name = self
            .category_direct_edit_state()
            .and_then(|state| state.create_confirm_name.as_deref());
        if let Some(name) = inline_create_name {
            self.render_category_create_confirm_panel(
                frame,
                chunks[4],
                name,
                "as a new child category in this column?",
            );
            frame.render_widget(
                Paragraph::new("S save draft  Esc cancel draft")
                    .style(Style::default().fg(MUTED_TEXT_COLOR)),
                chunks[5],
            );
            return;
        }

        let matches = self.get_current_suggest_matches();
        let has_matches = !matches.is_empty();
        let help_text = if active_input.trim().is_empty() {
            "Empty row: Enter removes row (or keeps one blank). S saves draft. Esc cancels draft."
        } else if has_matches {
            match focus {
                CategoryDirectEditFocus::Entries => {
                    "Entries: Up/Down move rows | Tab/Shift-Tab focus | n/a add | x remove | S save"
                }
                CategoryDirectEditFocus::Input => {
                    "Input: type edits active row | Enter resolve/create | Tab focus-next | S save"
                }
                CategoryDirectEditFocus::Suggestions => {
                    "Suggestions: Up/Down move | Tab copies name | Enter resolves row | S save"
                }
            }
        } else {
            "No match: Enter opens create confirm. S saves only resolved rows. Esc cancels draft."
        };

        if matches.is_empty() {
            let empty_msg = if active_input.trim().is_empty() {
                "(no suggestions yet)"
            } else {
                "(no matches)"
            };
            frame.render_widget(
                Paragraph::new(empty_msg).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("Suggested Categories")
                        .border_style(if focus == CategoryDirectEditFocus::Suggestions {
                            Style::default().fg(Color::Cyan)
                        } else {
                            Style::default()
                        }),
                ),
                chunks[4],
            );
            frame.render_widget(
                Paragraph::new(help_text)
                    .style(Style::default().fg(MUTED_TEXT_COLOR))
                    .wrap(Wrap { trim: true }),
                chunks[5],
            );
            return;
        }

        let selected_idx = self
            .category_direct_edit_state()
            .map(|s| s.suggest_index.min(matches.len() - 1))
            .unwrap_or(0);

        let items: Vec<ListItem<'_>> = matches
            .iter()
            .map(|id| {
                let name = self
                    .categories
                    .iter()
                    .find(|c| c.id == *id)
                    .map(|c| c.name.as_str())
                    .unwrap_or("?");
                ListItem::new(name)
            })
            .collect();
        let item_count = items.len();
        let mut state = Self::list_state_for(chunks[4], Some(selected_idx));
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("> ")
                .highlight_style(selected_row_style())
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("Suggested Categories")
                        .border_style(if focus == CategoryDirectEditFocus::Suggestions {
                            Style::default().fg(Color::Cyan)
                        } else {
                            Style::default()
                        }),
                ),
            chunks[4],
            &mut state,
        );
        Self::render_vertical_scrollbar(frame, chunks[4], item_count, state.offset());
        frame.render_widget(
            Paragraph::new(help_text)
                .style(Style::default().fg(MUTED_TEXT_COLOR))
                .wrap(Wrap { trim: true }),
            chunks[5],
        );
    }

    pub(crate) fn category_direct_edit_cursor_position(&self, area: Rect) -> Option<(u16, u16)> {
        if self.mode != Mode::CategoryDirectEdit || area.width < 4 || area.height < 4 {
            return None;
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
                Constraint::Length(6),
                Constraint::Length(3),
                Constraint::Min(6),
                Constraint::Length(2),
            ])
            .split(inner);
        let input_area = chunks[3];
        let input_x = input_area.x.saturating_add(1);
        let input_y = input_area.y.saturating_add(1);
        let prefix_len = "Category> ".chars().count().min(u16::MAX as usize) as u16;
        let cursor_chars = self
            .active_category_direct_edit_row()
            .map(|row| row.input.cursor())
            .unwrap_or_else(|| self.input.cursor())
            .min(u16::MAX as usize) as u16;
        let max_x = input_area
            .x
            .saturating_add(input_area.width.saturating_sub(2));
        let x = input_x
            .saturating_add(prefix_len)
            .saturating_add(cursor_chars)
            .min(max_x);
        Some((x, input_y))
    }

    fn render_category_create_confirm_panel(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        name: &str,
        description_suffix: &str,
    ) {
        frame.render_widget(
            Paragraph::new(format!(
                "Create \"{}\" {}\ny:confirm  Esc:cancel",
                name, description_suffix
            ))
            .style(Style::default().fg(MUTED_TEXT_COLOR))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title("Create Category"),
            ),
            area,
        );
    }

    pub(crate) fn render_category_column_picker(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        frame.render_widget(Clear, area);
        frame.render_widget(
            Block::default()
                .title("Set Category")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan)),
            area,
        );
        if area.width < 4 || area.height < 6 {
            return;
        }
        let Some(state) = self.category_column_picker_state() else {
            return;
        };

        let inner = Rect {
            x: area.x.saturating_add(1),
            y: area.y.saturating_add(1),
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(2),
        };
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(2),
                Constraint::Length(5),
                Constraint::Length(4),
                Constraint::Min(4),
                Constraint::Length(2),
            ])
            .split(inner);

        let selected_names: Vec<String> = self
            .categories
            .iter()
            .filter(|c| state.selected_ids.contains(&c.id))
            .map(|c| c.name.clone())
            .collect();
        let selected_display = if selected_names.is_empty() {
            "(none)".to_string()
        } else {
            selected_names.join(", ")
        };
        frame.render_widget(
            Paragraph::new(format!(
                "Column: {}  Mode: {}\nSelected: {}",
                state.parent_name,
                if state.is_exclusive {
                    "single"
                } else {
                    "multi"
                },
                truncate_board_cell(&selected_display, 56),
            ))
            .style(Style::default().fg(MUTED_TEXT_COLOR))
            .wrap(Wrap { trim: true }),
            chunks[0],
        );

        frame.render_widget(
            Paragraph::new(state.item_label.clone())
                .style(Style::default().fg(MUTED_TEXT_COLOR))
                .block(Block::default().borders(Borders::ALL).title("Item Context"))
                .wrap(Wrap { trim: false })
                .scroll((state.item_preview_scroll, 0)),
            chunks[1],
        );

        let input_border = if state.focus == CategoryColumnPickerFocus::FilterInput {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default()
        };
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(vec![
                    Span::styled("Search or create> ", Style::default().fg(Color::Yellow)),
                    Span::raw(state.filter.text()),
                ]),
                Line::from(vec![Span::styled(
                    "Enter reuses an exact match or creates a new child category and saves it.",
                    Style::default().fg(MUTED_TEXT_COLOR),
                )]),
            ])
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title("Search or Create")
                    .border_style(input_border),
            ),
            chunks[2],
        );

        let matches = self.category_column_picker_matches();
        let items: Vec<ListItem<'_>> = if matches.is_empty() {
            let msg = if state.filter.text().trim().is_empty() {
                "(type to search existing child categories)"
            } else {
                "(no exact match yet; Enter will create this as a new child)"
            };
            vec![ListItem::new(msg)]
        } else {
            matches
                .iter()
                .map(|id| {
                    let label = self
                        .categories
                        .iter()
                        .find(|c| c.id == *id)
                        .map(|c| c.name.as_str())
                        .unwrap_or("(missing)");
                    let mark = if state.is_exclusive {
                        if state.selected_ids.contains(id) {
                            "(*)"
                        } else {
                            "( )"
                        }
                    } else if state.selected_ids.contains(id) {
                        "[x]"
                    } else {
                        "[ ]"
                    };
                    ListItem::new(format!("{mark} {label}"))
                })
                .collect()
        };
        let selected = if matches.is_empty() {
            None
        } else {
            Some(state.list_index.min(matches.len() - 1))
        };
        let mut list_state = Self::list_state_for(chunks[3], selected);
        frame.render_stateful_widget(
            List::new(items)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("Categories")
                        .border_style(if state.focus == CategoryColumnPickerFocus::List {
                            Style::default().fg(Color::Cyan)
                        } else {
                            Style::default()
                        }),
                )
                .highlight_symbol("> ")
                .highlight_style(selected_row_style()),
            chunks[3],
            &mut list_state,
        );
        Self::render_vertical_scrollbar(
            frame,
            chunks[3],
            matches.len().max(1),
            list_state.offset(),
        );

        frame.render_widget(
            Paragraph::new(
                "Type to search or name a new category | Tab list | Space toggle in list | Enter use/create+save | Esc cancel",
            )
            .style(Style::default().fg(MUTED_TEXT_COLOR))
            .wrap(Wrap { trim: true }),
            chunks[4],
        );
    }

    pub(crate) fn category_column_picker_cursor_position(&self, area: Rect) -> Option<(u16, u16)> {
        if self.mode != Mode::CategoryColumnPicker || area.width < 4 || area.height < 4 {
            return None;
        }
        let state = self.category_column_picker_state()?;
        if state.focus != CategoryColumnPickerFocus::FilterInput {
            return None;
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
                Constraint::Length(2),
                Constraint::Length(5),
                Constraint::Length(4),
                Constraint::Min(4),
                Constraint::Length(2),
            ])
            .split(inner);
        let input_area = chunks[2];
        let input_x = input_area.x.saturating_add(1);
        let input_y = input_area.y.saturating_add(1);
        let prefix_len = "Search or create> ".chars().count().min(u16::MAX as usize) as u16;
        let cursor_chars = state.filter.cursor().min(u16::MAX as usize) as u16;
        let max_x = input_area
            .x
            .saturating_add(input_area.width.saturating_sub(2));
        Some((
            input_x
                .saturating_add(prefix_len)
                .saturating_add(cursor_chars)
                .min(max_x),
            input_y,
        ))
    }

    pub(crate) fn render_board_add_column_picker(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
    ) {
        frame.render_widget(Clear, area);
        frame.render_widget(
            Block::default()
                .title("Add Column")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan)),
            area,
        );
        if area.width < 4 || area.height < 6 {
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
                Constraint::Length(2),
                Constraint::Length(3),
                Constraint::Min(5),
                Constraint::Length(2),
            ])
            .split(inner);

        let header = self
            .board_add_column
            .as_ref()
            .map(|state| {
                let dir = match state.anchor.direction {
                    AddColumnDirection::Left => "left",
                    AddColumnDirection::Right => "right",
                };
                let section = self
                    .current_view()
                    .and_then(|v| v.sections.get(state.anchor.section_index))
                    .map(|s| s.title.as_str())
                    .unwrap_or("(missing)");
                format!(
                    "Section: {}  Insert {} of current column  Index: {}",
                    section, dir, state.anchor.insert_index
                )
            })
            .unwrap_or_else(|| "Insert a category column".to_string());
        frame.render_widget(
            Paragraph::new(header)
                .style(Style::default().fg(MUTED_TEXT_COLOR))
                .wrap(Wrap { trim: true }),
            chunks[0],
        );

        let input_text = self.board_add_column_input_text().unwrap_or("");
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("Category> ", Style::default().fg(Color::Yellow)),
                Span::raw(input_text),
            ]))
            .block(Block::default().borders(Borders::ALL).title("Typeahead")),
            chunks[1],
        );

        if let Some(name) = self.board_add_column_create_confirm_name() {
            self.render_category_create_confirm_panel(
                frame,
                chunks[2],
                name,
                "as a new top-level category and insert its column?",
            );
        } else {
            let matches = self.get_board_add_column_suggest_matches();
            let items: Vec<ListItem<'_>> = if matches.is_empty() {
                let msg = if input_text.trim().is_empty() {
                    "(type to filter categories)"
                } else {
                    "(no matches)"
                };
                vec![ListItem::new(msg)]
            } else {
                matches
                    .iter()
                    .map(|id| {
                        let label = self
                            .categories
                            .iter()
                            .find(|c| c.id == *id)
                            .map(|c| c.name.as_str())
                            .unwrap_or("(missing)");
                        ListItem::new(label)
                    })
                    .collect()
            };
            let selected = self.board_add_column.as_ref().and_then(|s| {
                (!matches.is_empty()).then(|| s.suggest_index.min(matches.len() - 1))
            });
            let mut list_state = Self::list_state_for(chunks[2], selected);
            frame.render_stateful_widget(
                List::new(items)
                    .block(Block::default().borders(Borders::ALL).title("Categories"))
                    .highlight_symbol("> ")
                    .highlight_style(selected_row_style()),
                chunks[2],
                &mut list_state,
            );
        }

        frame.render_widget(
            Paragraph::new(
                "Type filter | Up/Down select | Tab autocomplete | Enter insert | Esc cancel",
            )
            .style(Style::default().fg(MUTED_TEXT_COLOR))
            .wrap(Wrap { trim: true }),
            chunks[3],
        );
    }

    pub(crate) fn board_add_column_cursor_position(&self, area: Rect) -> Option<(u16, u16)> {
        if self.mode != Mode::BoardAddColumnPicker || area.width < 4 || area.height < 4 {
            return None;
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
                Constraint::Length(2),
                Constraint::Length(3),
                Constraint::Min(5),
                Constraint::Length(2),
            ])
            .split(inner);
        let input_area = chunks[1];
        let input_x = input_area.x.saturating_add(1);
        let input_y = input_area.y.saturating_add(1);
        let prefix_len = "Category> ".chars().count().min(u16::MAX as usize) as u16;
        let cursor_chars = self
            .board_add_column
            .as_ref()
            .map(|s| s.input.cursor())
            .unwrap_or(0)
            .min(u16::MAX as usize) as u16;
        let max_x = input_area
            .x
            .saturating_add(input_area.width.saturating_sub(2));
        Some((
            input_x
                .saturating_add(prefix_len)
                .saturating_add(cursor_chars)
                .min(max_x),
            input_y,
        ))
    }
}
