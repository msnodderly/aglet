use super::*;

const SUMMARY_HEADER: [&str; 3] = ["Summary", "f focus | j/k scroll | i info", ""];
const INFO_HEADER: [&str; 3] = ["Info", "f focus | j/k scroll | i summary", ""];

impl App {
    /// Preview pane block: cyan border while the preview has focus.
    fn preview_block(&self, title: &'static str) -> Block<'static> {
        let border = if self.normal_focus == NormalFocus::Preview {
            Color::Cyan
        } else {
            Color::Yellow
        };
        titled_block(title, border)
    }

    pub(crate) fn render_preview_provenance_panel(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
    ) {
        let mut lines: Vec<String> = Vec::new();
        let mut selected_line = None;
        if let Some(item) = self.selected_item() {
            lines = self.item_info_header_lines_for_item(item);
            let rows = self.inspect_assignment_rows_for_item(item);
            if rows.is_empty() {
                lines.push("(no assignments)".to_string());
            }
            let picker_mode = self.mode == Mode::InspectUnassign;
            for (index, row) in rows.iter().enumerate() {
                if picker_mode && index == self.inspect_assignment_index {
                    selected_line = Some(lines.len());
                }
                lines.push(format!(
                    "{} | source={} | origin={}",
                    row.category_name, row.source_label, row.origin_label
                ));
                if let Some(explanation) = &row.explanation_label {
                    lines.push(format!("  {explanation}"));
                }
            }
            if let Some(vetoed) = self.vetoes_by_item.get(&item.id).filter(|v| !v.is_empty()) {
                let mut names: Vec<String> = vetoed
                    .iter()
                    .map(|id| {
                        self.category_by_id(*id)
                            .map_or_else(|| id.to_string(), |c| c.name.clone())
                    })
                    .collect();
                names.sort();
                lines.push(format!("vetoed (never auto-assign): {}", names.join(", ")));
            }
        } else {
            lines.extend(INFO_HEADER.map(str::to_string));
            lines.push("(no selected item)".to_string());
        }
        let item_count = lines.len();
        let items: Vec<ListItem<'_>> = lines
            .into_iter()
            .map(|line| ListItem::new(Line::from(line)))
            .collect();
        let mut state = Self::list_state_for(area, selected_line);
        *state.offset_mut() = self.preview_provenance_scroll;
        frame.render_stateful_widget(
            select_list(items).block(self.preview_block("Preview: Info")),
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

    fn suggestions_line(&self, item: &Item) -> String {
        match self.pending_suggestion_count_for_item(item.id) {
            0 => "Suggestions: -".to_string(),
            count => format!("Suggestions: {count} pending"),
        }
    }

    fn item_details_lines_for_item_inner(
        &self,
        item: &Item,
        content_width: Option<usize>,
    ) -> Vec<Line<'_>> {
        let category_names = category_name_map(&self.categories);
        let (categories, hidden_category_count) =
            item_display_category_labels(item, &self.categories, &category_names);
        let mut lines: Vec<Line<'_>> = SUMMARY_HEADER.map(Line::from).into();
        lines.extend([
            Line::from(format!("ID: {}", item.id)),
            Line::from(self.suggestions_line(item)),
            Line::from(""),
            Line::from("Note"),
        ]);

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
            lines.push(muted_line(format!(
                "  (+{hidden_category_count} more via rules \u{2014} i:info)"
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
        let now = Timestamp::now();
        let mut lines: Vec<String> = INFO_HEADER.map(str::to_string).into();
        lines.extend([
            format!("ID: {}", item.id),
            self.suggestions_line(item),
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
                aglet_core::dates::format_human_timestamp(item.created_at, now)
            ),
            format!(
                "  Modified: {}",
                aglet_core::dates::format_human_timestamp(item.modified_at, now)
            ),
        ]);
        if let Some(links) = self.item_links_by_item_id.get(&item.id) {
            lines.push(String::new());
            for (label, ids) in [
                ("Prereqs", &links.depends_on),
                ("Blocks", &links.blocks),
                ("Related", &links.related),
            ] {
                lines.push(label.to_string());
                let rows = self.item_link_preview_labels(ids);
                if rows.is_empty() {
                    lines.push("  (none)".to_string());
                }
                lines.extend(rows.into_iter().map(|row| format!("  {row}")));
            }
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

    /// `"open | text"` / `"done | text"` rows for linked items, sorted by text.
    fn item_link_preview_labels(&self, ids: &[ItemId]) -> Vec<String> {
        let mut rows: Vec<(String, String)> = ids
            .iter()
            .map(|id| {
                if let Some(item) = self.item_by_id(*id) {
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

    pub(crate) fn render_preview_summary_panel(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let content_width = area.width.saturating_sub(2).max(1) as usize;
        let lines: Vec<Line<'_>> = match self.selected_item() {
            Some(item) => self.item_details_lines_for_item_wrapped(item, content_width),
            None => SUMMARY_HEADER
                .into_iter()
                .chain(["(no selected item)"])
                .map(Line::from)
                .collect(),
        };
        let content_len = lines.len();
        frame.render_widget(
            Paragraph::new(lines)
                .block(self.preview_block("Preview: Summary"))
                .scroll((self.preview_summary_scroll.min(u16::MAX as usize) as u16, 0))
                .wrap(Wrap { trim: false }),
            area,
        );
        Self::render_vertical_scrollbar(frame, area, content_len, self.preview_summary_scroll);
    }
}
