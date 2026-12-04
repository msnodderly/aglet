use super::*;

impl App {
    pub(crate) fn render_preview_provenance_panel(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
    ) {
        let mut items: Vec<ListItem<'_>> = Vec::new();
        let mut selected_line = None;
        if let Some(item) = self.selected_item() {
            for line in self.item_info_header_lines_for_item(item) {
                items.push(ListItem::new(Line::from(line)));
            }
            let rows = self.inspect_assignment_rows_for_item(item);
            if rows.is_empty() {
                items.push(ListItem::new(Line::from("(no assignments)")));
            } else {
                let picker_mode = self.mode == Mode::InspectUnassign;
                for (index, row) in rows.iter().enumerate() {
                    let entry_line = items.len();
                    items.push(ListItem::new(Line::from(format!(
                        "{} | source={} | origin={}",
                        row.category_name, row.source_label, row.origin_label
                    ))));
                    if let Some(explanation) = &row.explanation_label {
                        items.push(ListItem::new(Line::from(format!("  {explanation}"))));
                    }
                    if picker_mode && index == self.inspect_assignment_index {
                        selected_line = Some(entry_line);
                    }
                }
            }
            if let Some(vetoed) = self.vetoes_by_item.get(&item.id) {
                if !vetoed.is_empty() {
                    let mut names: Vec<String> = vetoed
                        .iter()
                        .map(|category_id| {
                            self.categories
                                .iter()
                                .find(|category| category.id == *category_id)
                                .map(|category| category.name.clone())
                                .unwrap_or_else(|| category_id.to_string())
                        })
                        .collect();
                    names.sort();
                    items.push(ListItem::new(Line::from(format!(
                        "vetoed (never auto-assign): {}",
                        names.join(", ")
                    ))));
                }
            }
        } else {
            items.push(ListItem::new(Line::from("Info")));
            items.push(ListItem::new(Line::from(
                "f focus | j/k scroll | i summary",
            )));
            items.push(ListItem::new(Line::from("")));
            items.push(ListItem::new(Line::from("(no selected item)")));
        }
        let item_count = items.len();
        let mut state = Self::list_state_for(area, selected_line);
        *state.offset_mut() = self.preview_provenance_scroll;
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("> ")
                .highlight_style(selected_row_style())
                .block(
                    Block::default()
                        .title("Preview: Info")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(
                            if self.normal_focus == NormalFocus::Preview {
                                Color::Cyan
                            } else {
                                Color::Yellow
                            },
                        )),
                ),
            area,
            &mut state,
        );
        Self::render_vertical_scrollbar(frame, area, item_count, state.offset());
    }

    pub(crate) fn item_details_lines_for_item(&self, item: &Item) -> Vec<Line<'_>> {
        self.item_details_lines_for_item_inner(item, None)
    }

    pub(crate) fn item_details_lines_for_item_wrapped(
        &self,
        item: &Item,
        content_width: usize,
    ) -> Vec<Line<'_>> {
        self.item_details_lines_for_item_inner(item, Some(content_width))
    }

    fn item_details_lines_for_item_inner(
        &self,
        item: &Item,
        content_width: Option<usize>,
    ) -> Vec<Line<'_>> {
        let category_names = category_name_map(&self.categories);
        let (categories, hidden_category_count) =
            item_display_category_labels(item, &self.categories, &category_names);
        let pending_suggestions = self.pending_suggestion_count_for_item(item.id);
        let mut lines = vec![
            Line::from("Summary"),
            Line::from("f focus | j/k scroll | i info"),
            Line::from(""),
            Line::from(format!("ID: {}", item.id)),
            Line::from(format!(
                "Suggestions: {}",
                if pending_suggestions == 0 {
                    "-".to_string()
                } else {
                    format!("{pending_suggestions} pending")
                }
            )),
            Line::from(""),
            Line::from("Note"),
        ];

        match &item.note {
            Some(note) if !note.is_empty() => {
                for line in note.lines() {
                    Self::push_note_preview_line(&mut lines, line, content_width);
                }
            }
            _ => lines.push(Line::from("  (none)")),
        }
        lines.push(Line::from(""));
        lines.push(Line::from("Categories"));
        if categories.is_empty() {
            lines.push(Line::from("  (none)"));
        } else {
            lines.push(Line::from(format!("  {}", categories.join(", "))));
        }
        if hidden_category_count > 0 {
            // Full closure (subsumed parents, reserved plumbing) stays one
            // keystroke away in the Info pane (UX audit P3-2).
            lines.push(Line::from(Span::styled(
                format!("  (+{hidden_category_count} more via rules \u{2014} i:info)"),
                Style::default().fg(MUTED_TEXT_COLOR),
            )));
        }
        lines
    }

    fn push_note_preview_line(lines: &mut Vec<Line<'_>>, line: &str, content_width: Option<usize>) {
        let raw_indent: String = line.chars().take_while(|ch| ch.is_whitespace()).collect();
        let prefix = format!("  {raw_indent}");
        let content = line.trim_start();
        if content.is_empty() {
            lines.push(Line::from(prefix));
            return;
        }

        let Some(width) = content_width else {
            lines.push(Line::from(format!("  {line}")));
            return;
        };
        let wrapped_width = width.saturating_sub(prefix.chars().count()).max(1);
        for wrapped in wrap_text_for_board_cell(content, wrapped_width) {
            lines.push(Line::from(format!("{prefix}{wrapped}")));
        }
    }

    pub(crate) fn item_info_header_lines_for_item(&self, item: &Item) -> Vec<String> {
        let mut lines = vec![
            "Info".to_string(),
            "f focus | j/k scroll | i summary".to_string(),
            String::new(),
            format!("ID: {}", item.id),
            format!(
                "Suggestions: {}",
                match self.pending_suggestion_count_for_item(item.id) {
                    0 => "-".to_string(),
                    count => format!("{count} pending"),
                }
            ),
            String::new(),
            "Metadata".to_string(),
            format!("  Done: {}", if item.is_done { "yes" } else { "no" }),
            format!(
                "  When: {}",
                item.when_date
                    .map(aglet_core::dates::format_human_datetime)
                    .unwrap_or_else(|| "-".to_string())
            ),
            format!(
                "  Created: {}",
                aglet_core::dates::format_human_timestamp(item.created_at, Timestamp::now())
            ),
            format!(
                "  Modified: {}",
                aglet_core::dates::format_human_timestamp(item.modified_at, Timestamp::now())
            ),
        ];
        if let Some(links) = self.item_links_by_item_id.get(&item.id) {
            lines.push(String::new());
            Self::push_link_summary_section(
                &mut lines,
                "Prereqs",
                self.item_link_preview_labels(&links.depends_on),
            );
            Self::push_link_summary_section(
                &mut lines,
                "Blocks",
                self.item_link_preview_labels(&links.blocks),
            );
            Self::push_link_summary_section(
                &mut lines,
                "Related",
                self.item_link_preview_labels(&links.related),
            );
        }
        lines.push(String::new());
        lines.push("Assignment Provenance".to_string());
        lines
    }

    pub(crate) fn preview_info_line_count_for_selected_item(&self) -> usize {
        let Some(item) = self.selected_item() else {
            return 4;
        };
        let assignment_len = self.inspect_assignment_rows_for_item(item).len().max(1);
        self.item_info_header_lines_for_item(item).len() + assignment_len
    }

    fn push_link_summary_section(lines: &mut Vec<String>, label: &str, rows: Vec<String>) {
        lines.push(label.to_string());
        if rows.is_empty() {
            lines.push("  (none)".to_string());
            return;
        }
        for row in rows {
            lines.push(format!("  {row}"));
        }
    }

    fn item_link_preview_labels(&self, ids: &[ItemId]) -> Vec<String> {
        let mut rows: Vec<(String, String)> = ids
            .iter()
            .map(|id| {
                if let Some(item) = self.all_items.iter().find(|item| item.id == *id) {
                    let sort_key = item.text.to_ascii_lowercase();
                    let status = if item.is_done { "done" } else { "open" };
                    (sort_key, format!("{status} | {}", item.text))
                } else {
                    (id.to_string(), format!("missing | {}", id))
                }
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows.into_iter().map(|(_, label)| label).collect()
    }

    pub(crate) fn render_preview_summary_panel(&self, area_width: u16) -> Paragraph<'_> {
        let content_width = area_width.saturating_sub(2).max(1) as usize;
        let lines = if let Some(item) = self.selected_item() {
            self.item_details_lines_for_item_wrapped(item, content_width)
        } else {
            vec![
                Line::from("Summary"),
                Line::from("f focus | j/k scroll | i info"),
                Line::from(""),
                Line::from("(no selected item)"),
            ]
        };

        Paragraph::new(lines)
            .block(
                Block::default()
                    .title("Preview: Summary")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(
                        if self.normal_focus == NormalFocus::Preview {
                            Color::Cyan
                        } else {
                            Color::Yellow
                        },
                    )),
            )
            .scroll((self.preview_summary_scroll.min(u16::MAX as usize) as u16, 0))
            .wrap(Wrap { trim: false })
    }
}
