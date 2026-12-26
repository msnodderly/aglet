use super::*;

/// Yellow border for the focused wizard pane, default otherwise.
fn pane_style(focused: bool) -> Style {
    if focused {
        fg(Color::Yellow)
    } else {
        Style::default()
    }
}

/// Wizard pane titled `"Title *"` with a yellow border while focused.
fn pane(title: &str, focused: bool) -> Block<'static> {
    let title = if focused {
        format!("{title} *")
    } else {
        title.to_string()
    };
    Block::bordered()
        .title(title)
        .border_style(pane_style(focused))
}

/// Wizard rows: source line (`source_rows` tall), actions, target query,
/// target matches, preview, help.
fn wizard_rows(area: Rect, source_rows: u16) -> std::rc::Rc<[Rect]> {
    Layout::vertical([
        Constraint::Length(source_rows),
        Constraint::Length(7),
        Constraint::Length(3),
        Constraint::Min(5),
        Constraint::Length(4),
        Constraint::Length(2),
    ])
    .split(inner_area(area))
}

impl App {
    pub(crate) fn render_link_wizard(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        frame.render_widget(Clear, area);
        frame.render_widget(titled_block("Link Wizard", Color::Cyan), area);
        if area.width < 6 || area.height < 8 {
            return;
        }

        let Some(state) = self.link_wizard_state() else {
            return;
        };
        let action = LinkWizardAction::from_index(state.action_index);
        let anchor_label = self.link_item_label(state.anchor_item_id);
        let source_count = self.link_wizard_source_count();
        let matches = self.link_wizard_target_matches();
        let selected = (!matches.is_empty()).then(|| state.target_index.min(matches.len() - 1));
        let selected_target_id = selected.map(|index| matches[index]);
        let target_focused = state.focus == LinkWizardFocus::Target;

        let rows = wizard_rows(area, 1);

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
                Span::styled("Source: ", MUTED),
                Span::styled(source_value, Style::default().add_modifier(Modifier::BOLD)),
            ])),
            rows[0],
        );

        let action_items: Vec<ListItem> = LinkWizardAction::ALL
            .iter()
            .enumerate()
            .map(|(idx, candidate)| {
                let marker = if idx == state.action_index { ">" } else { " " };
                ListItem::new(format!(
                    "{marker} {:<18} {}",
                    candidate.label(),
                    candidate.description()
                ))
            })
            .collect();
        let action_block = pane("Relationship", state.focus == LinkWizardFocus::ScopeAction);
        frame.render_widget(List::new(action_items).block(action_block), rows[1]);

        let mut target_block = pane("Target", target_focused);
        if !target_focused && !action.requires_target() {
            target_block = target_block.border_style(fg(Color::DarkGray));
        }
        let target_text = if action.requires_target() {
            format!("Search> {}", state.target_filter.text())
        } else {
            "(not used for clear dependencies)".to_string()
        };
        frame.render_widget(Paragraph::new(target_text).block(target_block), rows[2]);

        let matches_block = Block::bordered()
            .title("Matches")
            .border_style(pane_style(target_focused));
        if action.requires_target() {
            // Only the matches from `first` that fit the pane are built.
            let first = Self::list_state_for(rows[3], selected).offset();
            let mut target_items: Vec<ListItem> = matches
                .iter()
                .skip(first)
                .take(rows[3].height as usize)
                .map(|item_id| {
                    let label = self
                        .item_by_id(*item_id)
                        .map(|item| {
                            // Board glyph vocabulary, not debug-style "open |".
                            let glyph = if item.is_done { '\u{2713}' } else { ' ' };
                            format!("{glyph} {}", item.text)
                        })
                        .unwrap_or_else(|| format!("? {item_id} (missing)"));
                    ListItem::new(truncate_board_cell(&label, 72))
                })
                .collect();
            if target_items.is_empty() {
                target_items.push(ListItem::new("  (no matches)"));
            }
            let mut list_state =
                ListState::default().with_selected(selected.map(|index| index - first));
            frame.render_stateful_widget(
                select_list(target_items).block(matches_block),
                rows[3],
                &mut list_state,
            );
            let offset = first + list_state.offset();
            Self::render_vertical_scrollbar(frame, rows[3], matches.len(), offset);
        } else {
            frame.render_widget(
                List::new([ListItem::new(
                    "  Clear dependencies removes prereqs and blocked items",
                )])
                .block(matches_block),
                rows[3],
            );
        }

        let target = selected_target_id.and_then(|id| self.item_by_id(id));
        let (first, second) = match (action, target) {
            (LinkWizardAction::ClearDependencies, _) => (
                if source_count > 1 {
                    "  Remove immediate prereqs and dependents for all selected items".to_string()
                } else {
                    "  Remove all immediate prereqs and dependents".to_string()
                },
                "  (does not remove related links)".to_string(),
            ),
            (_, None) => ("  Select a target item".to_string(), String::new()),
            (action, Some(target)) => {
                let width = if action == LinkWizardAction::RelatedTo {
                    26
                } else {
                    28
                };
                let target_text = truncate_board_cell(&target.text, width);
                let (batch_verb, batch_note) = match action {
                    LinkWizardAction::BlockedBy => (
                        "blocked by",
                        "  (applies one depends-on link per selected item)",
                    ),
                    LinkWizardAction::DependsOn => ("depend on", ""),
                    LinkWizardAction::Blocks => {
                        ("block", "  (adds one blocked relation per selected item)")
                    }
                    _ => (
                        "related to",
                        "  (adds one symmetric relation per selected item)",
                    ),
                };
                if source_count > 1 {
                    (
                        format!("  {source_count} selected items {batch_verb} {target_text}"),
                        batch_note.to_string(),
                    )
                } else {
                    let anchor_short = truncate_board_cell(&anchor_label, 22);
                    let target_short = truncate_board_cell(&target.text, 22);
                    let stores = match action {
                        LinkWizardAction::BlockedBy => {
                            format!("  (stores: {anchor_short} depends-on {target_short})")
                        }
                        LinkWizardAction::Blocks => {
                            format!("  (stores: {target_short} depends-on {anchor_short})")
                        }
                        LinkWizardAction::RelatedTo => "  (symmetric)".to_string(),
                        _ => String::new(),
                    };
                    (
                        format!(
                            "  {} {} {target_text}",
                            truncate_board_cell(&anchor_label, width),
                            action.label()
                        ),
                        stores,
                    )
                }
            }
        };
        let preview_lines = vec![
            Line::from("Preview"),
            Line::from(first),
            Line::from(second),
            Line::from(""),
        ];
        frame.render_widget(
            Paragraph::new(preview_lines)
                .block(pane("Apply", state.focus == LinkWizardFocus::Confirm)),
            rows[4],
        );

        frame.render_widget(
            Paragraph::new("Type:find  \u{2191}/\u{2193}:choose  Enter:link  Tab:relationship  Esc:cancel  |  In relationship: b/B/d/r/c or j/k")
                .wrap(Wrap { trim: false })
                .style(MUTED),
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

        // Two source rows here, one in the render: the cursor sits one row
        // below the query box's text row. Kept as is.
        let rows = wizard_rows(area, 2);
        Some(boxed_input_cursor(
            rows[2],
            "Search> ",
            state.target_filter.cursor(),
        ))
    }
}
