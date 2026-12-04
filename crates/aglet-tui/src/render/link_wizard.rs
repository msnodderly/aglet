use super::*;

impl App {
    pub(crate) fn render_link_wizard(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        frame.render_widget(Clear, area);
        frame.render_widget(
            Block::default()
                .title("Link Wizard")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan)),
            area,
        );
        if area.width < 6 || area.height < 8 {
            return;
        }

        let Some(state) = self.link_wizard_state() else {
            return;
        };
        let action = LinkWizardAction::from_index(state.action_index);
        let anchor = self.link_wizard_anchor_item();
        let anchor_label = anchor
            .map(board_item_label)
            .unwrap_or_else(|| state.anchor_item_id.to_string());
        let source_count = self.link_wizard_source_count();
        let matches = self.link_wizard_target_matches();
        let selected_target_id = self.link_wizard_selected_target_id();

        let inner = Rect {
            x: area.x.saturating_add(1),
            y: area.y.saturating_add(1),
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(2),
        };
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1), // source line
                Constraint::Length(7), // actions
                Constraint::Length(3), // target query
                Constraint::Min(5),    // target matches
                Constraint::Length(4), // preview
                Constraint::Length(2), // help
            ])
            .split(inner);

        // Plain source line — a 2-row bordered box clipped its own content
        // and rendered as an empty rectangle (UX audit P3-3).
        let source_value = if source_count > 1 {
            format!(
                "{source_count} items \u{2014} \"{}\", \u{2026}",
                truncate_board_cell(&anchor_label, 56)
            )
        } else {
            truncate_board_cell(&anchor_label, 64)
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("Source: ", Style::default().fg(MUTED_TEXT_COLOR)),
                Span::styled(source_value, Style::default().add_modifier(Modifier::BOLD)),
            ])),
            rows[0],
        );

        let mut action_items = Vec::new();
        for (idx, candidate) in LinkWizardAction::ALL.iter().enumerate() {
            let selected = idx == state.action_index;
            let marker = if selected { ">" } else { " " };
            action_items.push(ListItem::new(format!(
                "{marker} {:<18} {}",
                candidate.label(),
                candidate.description()
            )));
        }
        let action_block = Block::default()
            .title(if state.focus == LinkWizardFocus::ScopeAction {
                "Relationship *"
            } else {
                "Relationship"
            })
            .borders(Borders::ALL)
            .border_style(if state.focus == LinkWizardFocus::ScopeAction {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default()
            });
        frame.render_widget(List::new(action_items).block(action_block), rows[1]);

        let target_title = if state.focus == LinkWizardFocus::Target {
            "Target *"
        } else {
            "Target"
        };
        let target_block = Block::default()
            .title(target_title)
            .borders(Borders::ALL)
            .border_style(if state.focus == LinkWizardFocus::Target {
                Style::default().fg(Color::Yellow)
            } else if !action.requires_target() {
                Style::default().fg(Color::DarkGray)
            } else {
                Style::default()
            });
        let target_text = if action.requires_target() {
            format!("Search> {}", state.target_filter.text())
        } else {
            "(not used for clear dependencies)".to_string()
        };
        frame.render_widget(Paragraph::new(target_text).block(target_block), rows[2]);

        let mut target_items: Vec<ListItem> = Vec::new();
        if action.requires_target() {
            for item_id in &matches {
                let label = self
                    .all_items
                    .iter()
                    .find(|item| item.id == *item_id)
                    .map(|item| {
                        // Board glyph vocabulary, not debug-style "open |".
                        let glyph = if item.is_done { '\u{2713}' } else { ' ' };
                        format!("{glyph} {}", item.text)
                    })
                    .unwrap_or_else(|| format!("? {item_id} (missing)"));
                target_items.push(ListItem::new(truncate_board_cell(&label, 72)));
            }
            if target_items.is_empty() {
                target_items.push(ListItem::new("  (no matches)"));
            }
        } else {
            target_items.push(ListItem::new(
                "  Clear dependencies removes prereqs and blocked items",
            ));
        }
        let matches_block = Block::default()
            .title("Matches")
            .borders(Borders::ALL)
            .border_style(if state.focus == LinkWizardFocus::Target {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default()
            });
        if action.requires_target() {
            let selected = if matches.is_empty() {
                None
            } else {
                Some(state.target_index.min(matches.len().saturating_sub(1)))
            };
            let mut list_state = Self::list_state_for(rows[3], selected);
            let item_count = target_items.len();
            frame.render_stateful_widget(
                List::new(target_items)
                    .highlight_symbol("> ")
                    .highlight_style(selected_row_style())
                    .block(matches_block),
                rows[3],
                &mut list_state,
            );
            Self::render_vertical_scrollbar(frame, rows[3], item_count, list_state.offset());
        } else {
            frame.render_widget(List::new(target_items).block(matches_block), rows[3]);
        }

        let preview_lines = {
            let mut lines = vec![Line::from("Preview")];
            match action {
                LinkWizardAction::BlockedBy => {
                    let target = selected_target_id
                        .and_then(|id| self.all_items.iter().find(|item| item.id == id));
                    if let Some(target) = target {
                        if source_count > 1 {
                            lines.push(Line::from(format!(
                                "  {source_count} selected items blocked by {}",
                                truncate_board_cell(&target.text, 28)
                            )));
                            lines.push(Line::from(
                                "  (applies one depends-on link per selected item)",
                            ));
                        } else {
                            lines.push(Line::from(format!(
                                "  {} blocked by {}",
                                truncate_board_cell(&anchor_label, 28),
                                truncate_board_cell(&target.text, 28)
                            )));
                            lines.push(Line::from(format!(
                                "  (stores: {} depends-on {})",
                                truncate_board_cell(&anchor_label, 22),
                                truncate_board_cell(&target.text, 22)
                            )));
                        }
                    } else {
                        lines.push(Line::from("  Select a target item"));
                        lines.push(Line::from(""));
                    }
                }
                LinkWizardAction::DependsOn => {
                    let target = selected_target_id
                        .and_then(|id| self.all_items.iter().find(|item| item.id == id));
                    if let Some(target) = target {
                        if source_count > 1 {
                            lines.push(Line::from(format!(
                                "  {source_count} selected items depend on {}",
                                truncate_board_cell(&target.text, 28)
                            )));
                        } else {
                            lines.push(Line::from(format!(
                                "  {} depends on {}",
                                truncate_board_cell(&anchor_label, 28),
                                truncate_board_cell(&target.text, 28)
                            )));
                        }
                        lines.push(Line::from(""));
                    } else {
                        lines.push(Line::from("  Select a target item"));
                        lines.push(Line::from(""));
                    }
                }
                LinkWizardAction::Blocks => {
                    let target = selected_target_id
                        .and_then(|id| self.all_items.iter().find(|item| item.id == id));
                    if let Some(target) = target {
                        if source_count > 1 {
                            lines.push(Line::from(format!(
                                "  {source_count} selected items block {}",
                                truncate_board_cell(&target.text, 28)
                            )));
                            lines.push(Line::from(
                                "  (adds one blocked relation per selected item)",
                            ));
                        } else {
                            lines.push(Line::from(format!(
                                "  {} blocks {}",
                                truncate_board_cell(&anchor_label, 28),
                                truncate_board_cell(&target.text, 28)
                            )));
                            lines.push(Line::from(format!(
                                "  (stores: {} depends-on {})",
                                truncate_board_cell(&target.text, 22),
                                truncate_board_cell(&anchor_label, 22)
                            )));
                        }
                    } else {
                        lines.push(Line::from("  Select a target item"));
                        lines.push(Line::from(""));
                    }
                }
                LinkWizardAction::RelatedTo => {
                    let target = selected_target_id
                        .and_then(|id| self.all_items.iter().find(|item| item.id == id));
                    if let Some(target) = target {
                        if source_count > 1 {
                            lines.push(Line::from(format!(
                                "  {source_count} selected items related to {}",
                                truncate_board_cell(&target.text, 26)
                            )));
                            lines.push(Line::from(
                                "  (adds one symmetric relation per selected item)",
                            ));
                        } else {
                            lines.push(Line::from(format!(
                                "  {} related to {}",
                                truncate_board_cell(&anchor_label, 26),
                                truncate_board_cell(&target.text, 26)
                            )));
                            lines.push(Line::from("  (symmetric)"));
                        }
                    } else {
                        lines.push(Line::from("  Select a target item"));
                        lines.push(Line::from(""));
                    }
                }
                LinkWizardAction::ClearDependencies => {
                    if source_count > 1 {
                        lines.push(Line::from(
                            "  Remove immediate prereqs and dependents for all selected items",
                        ));
                    } else {
                        lines.push(Line::from("  Remove all immediate prereqs and dependents"));
                    }
                    lines.push(Line::from("  (does not remove related links)"));
                }
            }
            while lines.len() < 4 {
                lines.push(Line::from(""));
            }
            lines
        };
        frame.render_widget(
            Paragraph::new(preview_lines).block(
                Block::default()
                    .title(if state.focus == LinkWizardFocus::Confirm {
                        "Apply *"
                    } else {
                        "Apply"
                    })
                    .borders(Borders::ALL)
                    .border_style(if state.focus == LinkWizardFocus::Confirm {
                        Style::default().fg(Color::Yellow)
                    } else {
                        Style::default()
                    }),
            ),
            rows[4],
        );

        frame.render_widget(
            Paragraph::new("j/k or arrows:move  Tab:focus  Enter:next/apply  type:search target  /:target focus  b/B:different block direction  d/r/c:action  Esc:cancel")
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(MUTED_TEXT_COLOR)),
            rows[5],
        );
    }

    pub(crate) fn link_wizard_cursor_position(&self, area: Rect) -> Option<(u16, u16)> {
        if self.mode != Mode::LinkWizard || area.width < 6 || area.height < 8 {
            return None;
        }
        let state = self.link_wizard_state()?;
        let action = LinkWizardAction::from_index(state.action_index);
        if state.focus != LinkWizardFocus::Target || !action.requires_target() {
            return None;
        }

        let inner = Rect {
            x: area.x.saturating_add(1),
            y: area.y.saturating_add(1),
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(2),
        };
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(2), // anchor
                Constraint::Length(7), // actions
                Constraint::Length(3), // target query
                Constraint::Min(5),    // target matches
                Constraint::Length(4), // preview
                Constraint::Length(2), // help
            ])
            .split(inner);
        let target_query = rows[2];
        let input_x = target_query.x.saturating_add(1);
        let input_y = target_query.y.saturating_add(1);
        let prefix_len = "Search> ".chars().count().min(u16::MAX as usize) as u16;
        let cursor_chars = state.target_filter.cursor().min(u16::MAX as usize) as u16;
        let max_x = target_query
            .x
            .saturating_add(target_query.width.saturating_sub(2));
        let x = input_x
            .saturating_add(prefix_len)
            .saturating_add(cursor_chars)
            .min(max_x);
        Some((x, input_y))
    }
}
