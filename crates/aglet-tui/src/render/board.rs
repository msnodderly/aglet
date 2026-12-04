use super::*;

#[derive(Clone, Debug)]
struct InlineBorderSegment {
    start: usize,
    width: usize,
    text: String,
    priority: u8,
    active: bool,
}

fn board_column_offsets(widths: &[usize], spacing: usize) -> Vec<usize> {
    let mut offsets = Vec::with_capacity(widths.len());
    let mut cursor = 0usize;
    for (index, width) in widths.iter().copied().enumerate() {
        offsets.push(cursor);
        cursor = cursor.saturating_add(width);
        if index + 1 < widths.len() {
            cursor = cursor.saturating_add(spacing);
        }
    }
    offsets
}

fn format_inline_border_segment_text(text: &str, width: usize) -> Option<String> {
    if width < 2 {
        return None;
    }
    let label = truncate_board_cell(text.trim(), width.saturating_sub(1));
    if label.trim().is_empty() {
        return None;
    }
    let label_width = label.chars().count();
    if label_width < width {
        Some(format!("{label} "))
    } else {
        Some(label)
    }
}

fn build_segmented_board_border_title(
    base_label: &str,
    segments: &[InlineBorderSegment],
    width: usize,
) -> String {
    if width == 0 {
        return String::new();
    }

    let mut chars = vec!['─'; width];
    let mut sorted_segments = segments.to_vec();
    sorted_segments.sort_by_key(|segment| (segment.priority, segment.start));
    let mut rendered_ranges: Vec<(usize, usize)> = Vec::new();

    // The section title renders first and always wins over column headers
    // (UX audit P2-8): a header whose column starts under the title is
    // right-shifted within its column span instead of squeezing the title
    // down to a bare count.
    let left_title = truncate_board_cell(base_label, width);
    let title_len = left_title.chars().count();
    for (idx, ch) in left_title.chars().enumerate() {
        chars[idx] = ch;
    }
    let title_reserved_end = if title_len > 0 {
        (title_len + 2).min(width)
    } else {
        0
    };

    for segment in sorted_segments {
        if segment.width == 0 || segment.text.trim().is_empty() || segment.start >= width {
            continue;
        }
        let zone_start = segment.start;
        let zone_end = (segment.start + segment.width).min(width);
        if zone_end <= zone_start {
            continue;
        }
        let start = zone_start.max(title_reserved_end);
        let end = zone_end;
        if start >= end {
            // Column lies entirely under the title; the title wins.
            continue;
        }
        if rendered_ranges
            .iter()
            .any(|(existing_start, existing_end)| start < *existing_end && *existing_start < end)
        {
            continue;
        }
        let Some(display) = format_inline_border_segment_text(&segment.text, end - start) else {
            continue;
        };
        let display_width = display.chars().count();
        let render_end = (start + display_width).min(width);
        for (offset, ch) in display.chars().enumerate() {
            let pos = start + offset;
            if pos >= width {
                break;
            }
            chars[pos] = ch;
        }
        rendered_ranges.push((start, render_end));
    }

    chars.into_iter().collect()
}

fn build_segmented_board_border_title_line(
    base_label: &str,
    segments: &[InlineBorderSegment],
    width: usize,
    base_style: Style,
    label_style: Style,
    active_label_style: Style,
) -> Line<'static> {
    let text = build_segmented_board_border_title(base_label, segments, width);
    let mut chars: Vec<char> = text.chars().collect();
    let mut styles = vec![base_style; chars.len()];

    let mut sorted_segments = segments.to_vec();
    sorted_segments.sort_by_key(|segment| (segment.priority, segment.start));
    let mut rendered_ranges: Vec<(usize, usize)> = Vec::new();

    // Mirror the text builder: the title renders first (bold, to stand out
    // from column headers) and overlapping headers are right-shifted.
    let title_len = truncate_board_cell(base_label, width).chars().count();
    if title_len > 0 {
        let title_style = base_style.add_modifier(Modifier::BOLD);
        for style in styles.iter_mut().take(title_len.min(width)) {
            *style = title_style;
        }
    }
    let title_reserved_end = if title_len > 0 {
        (title_len + 2).min(width)
    } else {
        0
    };

    for segment in sorted_segments {
        if segment.width == 0 || segment.text.trim().is_empty() || segment.start >= width {
            continue;
        }
        let zone_start = segment.start;
        let zone_end = (segment.start + segment.width).min(width);
        if zone_end <= zone_start {
            continue;
        }
        let start = zone_start.max(title_reserved_end);
        let end = zone_end;
        if start >= end {
            continue;
        }
        if rendered_ranges
            .iter()
            .any(|(existing_start, existing_end)| start < *existing_end && *existing_start < end)
        {
            continue;
        }
        let Some(display) = format_inline_border_segment_text(&segment.text, end - start) else {
            continue;
        };
        let display_width = display.chars().count();
        let render_end = (start + display_width).min(width);
        for pos in start..render_end.min(styles.len()) {
            styles[pos] = if segment.active {
                active_label_style
            } else {
                label_style
            };
        }
        rendered_ranges.push((start, render_end));
    }

    if chars.is_empty() {
        return Line::default();
    }

    let mut spans = Vec::new();
    let mut current_style = styles[0];
    let mut current_text = String::new();
    for (ch, style) in chars.drain(..).zip(styles) {
        if style == current_style {
            current_text.push(ch);
        } else {
            spans.push(Span::styled(current_text, current_style));
            current_text = String::new();
            current_text.push(ch);
            current_style = style;
        }
    }
    if !current_text.is_empty() {
        spans.push(Span::styled(current_text, current_style));
    }
    Line::from(spans)
}

impl App {
    fn inline_border_segment_priority(
        &self,
        slot_index: usize,
        board_column_index: usize,
        column: SlotSortColumn,
        item_column_index: usize,
    ) -> u8 {
        let is_focused = slot_index == self.slot_index && self.column_index == board_column_index;
        let is_sorted = self
            .slot_sort_keys
            .get(slot_index)
            .map(|keys| keys.iter().any(|key| key.column == column))
            .unwrap_or(false);
        if is_focused {
            0
        } else if is_sorted {
            1
        } else if board_column_index == item_column_index {
            2
        } else {
            3
        }
    }

    fn inline_border_segment_text(&self, label: &str) -> String {
        label.to_string()
    }

    fn effective_board_display_mode_for_slot(&self, slot: &Slot) -> BoardDisplayMode {
        let current_view = self.current_view();
        match (&slot.context, current_view) {
            (SlotContext::Section { section_index }, Some(view))
            | (SlotContext::GeneratedSection { section_index, .. }, Some(view)) => view
                .sections
                .get(*section_index)
                .and_then(|section| section.board_display_mode_override)
                .unwrap_or(view.board_display_mode),
            _ => current_view
                .map(|view| view.board_display_mode)
                .unwrap_or(BoardDisplayMode::SingleLine),
        }
    }

    fn variable_height_list_offset(
        area: Rect,
        item_heights: &[usize],
        selected_index: Option<usize>,
    ) -> usize {
        let Some(selected_index) = selected_index else {
            return 0;
        };
        let viewport_rows = area.height.saturating_sub(2) as usize;
        if viewport_rows == 0 || item_heights.is_empty() {
            return 0;
        }

        let mut offset = selected_index.min(item_heights.len().saturating_sub(1));
        let mut used_rows = item_heights[offset].max(1);
        while offset > 0 {
            let next_rows = item_heights[offset - 1].max(1);
            if used_rows + next_rows > viewport_rows {
                break;
            }
            used_rows += next_rows;
            offset -= 1;
        }
        offset
    }

    fn selected_item_visible_with_offset(
        area: Rect,
        item_heights: &[usize],
        selected_index: usize,
        offset: usize,
    ) -> bool {
        let viewport_rows = area.height.saturating_sub(2) as usize;
        if viewport_rows == 0 || item_heights.is_empty() || selected_index < offset {
            return false;
        }

        let row_start = item_heights
            .iter()
            .skip(offset)
            .take(selected_index.saturating_sub(offset))
            .sum::<usize>();
        let row_end = row_start + item_heights[selected_index].max(1);
        row_end <= viewport_rows
    }

    fn stable_variable_height_list_offset(
        area: Rect,
        item_heights: &[usize],
        selected_index: Option<usize>,
        preferred_offset: usize,
    ) -> usize {
        let Some(selected_index) = selected_index else {
            return preferred_offset.min(item_heights.len().saturating_sub(1));
        };
        let clamped_preferred = preferred_offset.min(item_heights.len().saturating_sub(1));
        if Self::selected_item_visible_with_offset(
            area,
            item_heights,
            selected_index,
            clamped_preferred,
        ) {
            clamped_preferred
        } else {
            Self::variable_height_list_offset(area, item_heights, Some(selected_index))
        }
    }

    pub(crate) fn render_header(&self) -> Paragraph<'_> {
        let current_view = self.current_view();
        let view_name = self
            .global_search_session
            .as_ref()
            .and_then(|session| session.return_view_name.as_deref())
            .or_else(|| current_view.map(|view| view.name.as_str()))
            .unwrap_or("(none)");
        let search = if self.global_search_active() {
            " search:global"
        } else {
            ""
        };
        let active_filters = self.section_filters.iter().filter(|f| f.is_some()).count();
        let filter = if active_filters > 0 {
            format!(" filters:{active_filters}")
        } else {
            String::new()
        };
        let view_flags = if self.effective_hide_dependent_items() {
            " dep:hidden"
        } else {
            ""
        };
        let workflow_hint = self.ready_queue_header_hint().unwrap_or_default();
        Paragraph::new(Line::raw(format!(
            "view:{view_name}{view_flags}{workflow_hint}{search}{filter}"
        )))
    }

    pub(crate) fn section_search_has_no_matches(&self) -> bool {
        if self.global_search_active() || self.search_buffer.trimmed().is_empty() {
            return false;
        }
        self.section_filters
            .get(self.slot_index)
            .and_then(|filter| filter.as_deref())
            .is_some_and(|filter| !filter.trim().is_empty())
            && self
                .current_slot()
                .is_some_and(|slot| slot.items.is_empty())
    }

    pub(crate) fn render_search_bar(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let section_name = if self.global_search_active() {
            "Global/All Items"
        } else {
            self.current_slot()
                .map(|s| s.title.as_str())
                .unwrap_or("section")
        };
        let label = format!("[{section_name}] ");
        let is_focused = self.mode == Mode::SearchBarFocused;

        let label_style = Style::default().fg(Color::Cyan);
        let (text_content, text_style) = if is_focused {
            let text = self.search_buffer.text();
            if text.is_empty() {
                (
                    "Search or create...".to_string(),
                    Style::default().fg(Color::DarkGray),
                )
            } else {
                (text.to_string(), Style::default().fg(Color::White))
            }
        } else {
            let filter = self
                .section_filters
                .get(self.slot_index)
                .and_then(|f| f.as_deref());
            if let Some(text) = filter {
                (text.to_string(), Style::default().fg(Color::Yellow))
            } else {
                (
                    "Search or create...".to_string(),
                    Style::default().fg(Color::DarkGray),
                )
            }
        };

        let mut spans = vec![
            Span::styled(label.clone(), label_style),
            Span::styled(text_content, text_style),
        ];
        if self.section_search_has_no_matches() {
            spans.push(Span::styled(
                "  g/:search all sections",
                Style::default().fg(MUTED_TEXT_COLOR),
            ));
        }
        let line = Line::from(spans);
        frame.render_widget(Paragraph::new(line), area);

        // Position cursor when focused
        if is_focused && !self.search_buffer.text().is_empty() {
            let label_len = label.chars().count() as u16;
            let cursor_offset = self.search_buffer.cursor().min(u16::MAX as usize) as u16;
            let x = area
                .x
                .saturating_add(label_len)
                .saturating_add(cursor_offset);
            let x = x.min(area.x.saturating_add(area.width.saturating_sub(1)));
            frame.set_cursor_position((x, area.y));
        } else if is_focused {
            // Empty buffer but focused: cursor at start of text area
            let label_len = label.chars().count() as u16;
            let x = area.x.saturating_add(label_len);
            frame.set_cursor_position((x, area.y));
        }
    }

    pub(crate) fn render_main(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        if self.mode == Mode::ViewEdit {
            self.render_view_edit_screen(frame, area);
            return;
        }
        if self.mode == Mode::GlobalSettings {
            self.render_global_settings(frame, area);
            return;
        }
        let category_create_panel_open = self.mode == Mode::InputPanel
            && self.name_input_context == Some(NameInputContext::CategoryCreate)
            && self
                .input_panel
                .as_ref()
                .map(|panel| panel.kind == input_panel::InputPanelKind::CategoryCreate)
                .unwrap_or(false);
        if matches!(self.mode, Mode::CategoryManager) || category_create_panel_open {
            self.render_category_manager(frame, area);
            return;
        }
        if self.show_preview {
            let split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
                .split(area);
            self.render_board_columns(frame, split[0]);
            match self.preview_mode {
                PreviewMode::Summary => {
                    let summary_width = split[1].width;
                    frame.render_widget(self.render_preview_summary_panel(summary_width), split[1]);
                    let content_len = self
                        .selected_item()
                        .map(|item| {
                            let content_width = summary_width.saturating_sub(2).max(1) as usize;
                            self.item_details_lines_for_item_wrapped(item, content_width)
                                .len()
                        })
                        .unwrap_or(4);
                    Self::render_vertical_scrollbar(
                        frame,
                        split[1],
                        content_len,
                        self.preview_summary_scroll,
                    );
                }
                PreviewMode::Provenance => {
                    self.render_preview_provenance_panel(frame, split[1]);
                }
            }
        } else {
            self.render_board_columns(frame, area);
        }
    }

    fn board_section_borders(&self) -> Borders {
        match self.section_border_mode {
            SectionBorderMode::Full => Borders::ALL,
            SectionBorderMode::Compact => Borders::TOP,
        }
    }

    fn board_section_block<'a>(&self, title: String, border_color: Color) -> Block<'a> {
        Block::default()
            .title(title)
            .borders(self.board_section_borders())
            .border_style(Style::default().fg(border_color))
    }

    fn board_section_block_with_line(
        &self,
        title: Line<'static>,
        border_color: Color,
    ) -> Block<'static> {
        Block::default()
            .title(title)
            .borders(self.board_section_borders())
            .border_style(Style::default().fg(border_color))
    }

    /// Estimate the number of terminal rows each slot needs for layout purposes.
    /// Used to determine which slots fit in the visible viewport.
    fn estimate_slot_heights(
        &self,
        empty_mode: EmptySections,
        has_any_non_empty: bool,
    ) -> Vec<u16> {
        let border_rows: u16 = match self.section_border_mode {
            SectionBorderMode::Full => 2,    // top + bottom border
            SectionBorderMode::Compact => 1, // top border only
        };
        let header_row: u16 = 1; // column header row in Table widget

        self.slots
            .iter()
            .map(|slot| {
                let is_empty = slot.items.is_empty();
                match empty_mode {
                    EmptySections::Hide if is_empty && has_any_non_empty => 0,
                    EmptySections::Collapse if is_empty && has_any_non_empty => 1,
                    _ => {
                        let item_rows = slot.items.len().max(1) as u16; // at least 1 for empty msg
                        border_rows + header_row + item_rows
                    }
                }
            })
            .collect()
    }

    /// Given pre-computed slot heights and a scroll offset, return the logical
    /// slot indices that fit within `viewport_height` rows.
    ///
    /// Each visible slot is rendered with `Constraint::Fill(1)`, so the viewport
    /// is shared equally among the included slots regardless of their item
    /// counts. We therefore decide inclusion using a minimum per-slot height
    /// (borders + header + 1 item row), not each slot's full estimated height —
    /// otherwise a tall section like a 60-item Overdue would consume the entire
    /// visibility budget and hide later sections that would have fit fine
    /// under equal-share rendering.
    pub(crate) fn visible_slot_window(
        heights: &[u16],
        scroll_offset: usize,
        viewport_height: u16,
        min_slot_height: u16,
    ) -> Vec<usize> {
        let min_slot_height = min_slot_height.max(1);
        let mut remaining = viewport_height;
        let mut visible = Vec::new();
        for (i, &h) in heights.iter().enumerate().skip(scroll_offset) {
            if h == 0 {
                // Hidden slots don't consume space but are still logically present;
                // skip them in the visible list.
                continue;
            }
            if remaining < min_slot_height {
                break;
            }
            visible.push(i);
            remaining = remaining.saturating_sub(min_slot_height);
        }
        visible
    }

    fn min_slot_height(&self) -> u16 {
        let border_rows: u16 = match self.section_border_mode {
            SectionBorderMode::Full => 2,
            SectionBorderMode::Compact => 1,
        };
        border_rows + 1 /* header */ + 1 /* one item row */
    }

    /// Adjust `board_scroll_offset` so the focused slot (`self.slot_index`) is
    /// within the visible window. Called from `draw()` before immutable rendering.
    pub(crate) fn ensure_focused_slot_visible(&mut self, viewport_height: u16) {
        if self.slots.is_empty() || self.is_horizontal_section_flow() {
            return;
        }
        let empty_mode = self.effective_empty_sections();
        let has_any_non_empty = self.slots.iter().any(|s| !s.items.is_empty());
        let heights = self.estimate_slot_heights(empty_mode, has_any_non_empty);

        // If the focused slot is hidden (height 0), no scroll adjustment needed.
        if heights.get(self.slot_index).copied().unwrap_or(0) == 0 {
            return;
        }

        // If focused slot is before the scroll offset, scroll up to it.
        if self.slot_index < self.board_scroll_offset {
            self.board_scroll_offset = self.slot_index;
            return;
        }

        // Check if focused slot is within the current visible window.
        let min_slot_height = self.min_slot_height();
        let visible = Self::visible_slot_window(
            &heights,
            self.board_scroll_offset,
            viewport_height,
            min_slot_height,
        );
        if visible.contains(&self.slot_index) {
            return;
        }

        // Focused slot is below the visible window. Walk backward from the
        // focused slot using min_slot_height (matching the windowing logic) to
        // find the new scroll offset that keeps the focused slot visible.
        let mut remaining = viewport_height;
        let mut new_offset = self.slot_index;
        for i in (0..=self.slot_index).rev() {
            let h = heights[i];
            if h == 0 {
                continue; // hidden slots don't consume space
            }
            if min_slot_height > remaining {
                break;
            }
            remaining = remaining.saturating_sub(min_slot_height);
            new_offset = i;
        }
        self.board_scroll_offset = new_offset;
    }

    pub(crate) fn render_board_columns(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        if self.slots.is_empty() {
            frame.render_widget(
                Paragraph::new(vec![Line::from("(no sections)")]).block(
                    Block::default()
                        .title("Board")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Blue)),
                ),
                area,
            );
            return;
        }

        let empty_sections_mode = self.effective_empty_sections();
        let has_any_non_empty = self.slots.iter().any(|s| !s.items.is_empty());

        let current_view = self.current_view().cloned();
        let mut category_display_names = category_name_map(&self.categories);
        if let Some(view) = current_view.as_ref() {
            for (category_id, alias) in &view.category_aliases {
                let alias = alias.trim();
                if !alias.is_empty() {
                    category_display_names.insert(*category_id, alias.to_string());
                }
            }
        }
        let explicit_item_label = current_view
            .as_ref()
            .and_then(|v| v.item_column_label.clone())
            .filter(|label| !label.trim().is_empty());
        let today_slot = self.datebook_today_slot_index();

        if self.is_horizontal_section_flow() {
            // Horizontal lanes: use original full-layout approach (no vertical scroll).
            let constraints: Vec<Constraint> = self
                .slots
                .iter()
                .map(|slot| {
                    let is_empty = slot.items.is_empty();
                    match empty_sections_mode {
                        EmptySections::Show => {
                            let slot_count = self.slots.len() as u16;
                            Constraint::Percentage((100 / slot_count).max(1))
                        }
                        EmptySections::Collapse if is_empty && has_any_non_empty => {
                            Constraint::Length(1)
                        }
                        EmptySections::Hide if is_empty && has_any_non_empty => {
                            Constraint::Length(0)
                        }
                        _ => Constraint::Fill(1),
                    }
                })
                .collect();
            let columns = Layout::default()
                .direction(Direction::Horizontal)
                .constraints(constraints)
                .split(area);
            self.render_horizontal_board_lanes(
                frame,
                &columns,
                &category_display_names,
                today_slot,
            );
            return;
        }

        // ── Vertical board: windowed slot rendering ──────────────────────
        let slot_heights = self.estimate_slot_heights(empty_sections_mode, has_any_non_empty);
        let visible_slots = Self::visible_slot_window(
            &slot_heights,
            self.board_scroll_offset,
            area.height,
            self.min_slot_height(),
        );

        if visible_slots.is_empty() {
            frame.render_widget(
                Paragraph::new(vec![Line::from("(no visible sections)")]).block(
                    Block::default()
                        .title("Board")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Blue)),
                ),
                area,
            );
            return;
        }

        // Build constraints only for visible slots.
        let constraints: Vec<Constraint> = visible_slots
            .iter()
            .map(|&si| {
                let slot = &self.slots[si];
                let is_empty = slot.items.is_empty();
                match empty_sections_mode {
                    EmptySections::Collapse if is_empty && has_any_non_empty => {
                        Constraint::Length(1)
                    }
                    _ => Constraint::Fill(1),
                }
            })
            .collect();
        let columns = Layout::default()
            .direction(Direction::Vertical)
            .constraints(constraints)
            .split(area);

        // Render viewport-level scrollbar if not all slots are visible.
        let total_height: u16 = slot_heights.iter().sum();
        if total_height > area.height {
            let scroll_position = self.board_scroll_offset;
            let content_len = self.slots.len();
            Self::render_vertical_scrollbar(frame, area, content_len, scroll_position);
        }

        for (vis_idx, &slot_index) in visible_slots.iter().enumerate() {
            let slot = &self.slots[slot_index];
            // Skip hidden slots (zero-height rect from constraint).
            if columns[vis_idx].height == 0 {
                continue;
            }
            // Render collapsed empty slots as a single dim header line.
            if slot.items.is_empty()
                && empty_sections_mode == EmptySections::Collapse
                && has_any_non_empty
            {
                let is_selected_slot = slot_index == self.slot_index;
                let is_today_slot = today_slot == Some(slot_index);
                let border_color = if is_selected_slot {
                    Color::Cyan
                } else if is_today_slot {
                    Color::Yellow
                } else {
                    Color::DarkGray
                };
                let title = format!("{} (0)", slot.title);
                let avail = columns[vis_idx].width as usize;
                let pad_len = avail.saturating_sub(title.len() + 2);
                let line = Line::from(vec![
                    Span::styled("─ ", Style::default().fg(border_color)),
                    Span::styled(title, Style::default().fg(border_color)),
                    Span::styled(
                        " ─".to_string() + &"─".repeat(pad_len),
                        Style::default().fg(border_color),
                    ),
                ]);
                frame.render_widget(Paragraph::new(line), columns[vis_idx]);
                continue;
            }

            let effective_display_mode = match (&slot.context, current_view.as_ref()) {
                (SlotContext::Section { section_index }, Some(view))
                | (SlotContext::GeneratedSection { section_index, .. }, Some(view)) => view
                    .sections
                    .get(*section_index)
                    .and_then(|section| section.board_display_mode_override)
                    .unwrap_or(view.board_display_mode),
                _ => current_view
                    .as_ref()
                    .map(|v| v.board_display_mode)
                    .unwrap_or(BoardDisplayMode::SingleLine),
            };
            let is_selected_slot = slot_index == self.slot_index;
            let selected_row = if is_selected_slot && !slot.items.is_empty() {
                Some(self.item_index.min(slot.items.len().saturating_sub(1)))
            } else {
                None
            };
            let filter_suffix = self
                .section_filters
                .get(slot_index)
                .and_then(|f| f.as_deref())
                .map(|needle| format!("  filter:{needle}"))
                .unwrap_or_default();
            let title = format!("{} ({}){}", slot.title, slot.items.len(), filter_suffix);
            let slot_item_label = explicit_item_label
                .clone()
                .unwrap_or_else(|| slot.title.clone());
            let is_today_slot = today_slot == Some(slot_index);
            let border_color = if is_selected_slot {
                Color::Cyan
            } else if is_today_slot {
                Color::Yellow
            } else {
                Color::Blue
            };
            let slot_block = self.board_section_block(title.clone(), border_color);
            let inner_width = slot_block.inner(columns[vis_idx]).width;
            let (slot_columns_owned, slot_item_column_index) =
                match (&slot.context, current_view.as_ref()) {
                    (SlotContext::Section { section_index }, Some(view))
                    | (SlotContext::GeneratedSection { section_index, .. }, Some(view)) => view
                        .sections
                        .get(*section_index)
                        .map(|section| {
                            (
                                section.columns.clone(),
                                Self::section_item_column_index(section),
                            )
                        })
                        .unwrap_or_default(),
                    _ => (Vec::new(), 0),
                };
            let use_dynamic = !slot_columns_owned.is_empty();
            let include_all_categories_in_dynamic = use_dynamic
                && !slot_columns_owned
                    .iter()
                    .any(|column| column.kind == ColumnKind::Standard);
            if use_dynamic {
                let layout = compute_board_layout(
                    &slot_columns_owned,
                    &self.categories,
                    &category_display_names,
                    &slot_item_label,
                    inner_width,
                );
                let mut item_width = layout.item;
                let mut synthetic_categories_width = 0usize;
                if include_all_categories_in_dynamic {
                    let extra_spacing_budget = BOARD_TABLE_COLUMN_SPACING as usize;
                    let min_item_width = BOARD_ITEM_MIN_WIDTH.min(item_width);
                    let available_for_categories = item_width.saturating_sub(min_item_width);
                    if available_for_categories > extra_spacing_budget {
                        synthetic_categories_width = BOARD_CATEGORY_TARGET_WIDTH
                            .min(available_for_categories - extra_spacing_budget);
                        if synthetic_categories_width > 0 {
                            item_width = item_width
                                .saturating_sub(synthetic_categories_width + extra_spacing_budget);
                        }
                    }
                }
                let item_board_column_index = slot_item_column_index.min(layout.columns.len());
                let mut constraints = vec![
                    Constraint::Length(layout.marker.min(u16::MAX as usize) as u16),
                    Constraint::Length(layout.note.min(u16::MAX as usize) as u16),
                ];
                let mut column_widths = vec![layout.marker, layout.note];
                constraints.extend(
                    layout.columns[..item_board_column_index]
                        .iter()
                        .map(|column| {
                            Constraint::Length(column.width.min(u16::MAX as usize) as u16)
                        }),
                );
                column_widths.extend(
                    layout.columns[..item_board_column_index]
                        .iter()
                        .map(|column| column.width),
                );
                constraints.push(Constraint::Length(item_width.min(u16::MAX as usize) as u16));
                column_widths.push(item_width);
                constraints.extend(
                    layout.columns[item_board_column_index..]
                        .iter()
                        .map(|column| {
                            Constraint::Length(column.width.min(u16::MAX as usize) as u16)
                        }),
                );
                column_widths.extend(
                    layout.columns[item_board_column_index..]
                        .iter()
                        .map(|column| column.width),
                );
                if synthetic_categories_width > 0 {
                    constraints.push(Constraint::Length(
                        synthetic_categories_width.min(u16::MAX as usize) as u16,
                    ));
                    column_widths.push(synthetic_categories_width);
                }
                let offsets =
                    board_column_offsets(&column_widths, BOARD_TABLE_COLUMN_SPACING as usize);
                let mut border_segments = Vec::new();
                for (col_idx, column) in layout.columns.iter().enumerate() {
                    let board_column_index = if col_idx < item_board_column_index {
                        col_idx
                    } else {
                        col_idx + 1
                    };
                    let table_col_idx = if col_idx < item_board_column_index {
                        2 + col_idx
                    } else {
                        3 + col_idx
                    };
                    border_segments.push(InlineBorderSegment {
                        start: offsets.get(table_col_idx).copied().unwrap_or(0),
                        width: column.width,
                        text: self.inline_border_segment_text(&column.label),
                        priority: self.inline_border_segment_priority(
                            slot_index,
                            board_column_index,
                            SlotSortColumn::SectionColumn {
                                heading: column.heading_id,
                                kind: column.kind,
                            },
                            item_board_column_index,
                        ),
                        active: slot_index == self.slot_index
                            && self.column_index == board_column_index,
                    });
                }
                if item_board_column_index > 0 {
                    border_segments.push(InlineBorderSegment {
                        start: offsets
                            .get(2 + item_board_column_index)
                            .copied()
                            .unwrap_or(0),
                        width: item_width,
                        text: self.inline_border_segment_text(&layout.item_label),
                        priority: self.inline_border_segment_priority(
                            slot_index,
                            item_board_column_index,
                            SlotSortColumn::ItemText,
                            item_board_column_index,
                        ),
                        active: slot_index == self.slot_index
                            && self.column_index == item_board_column_index,
                    });
                }
                if synthetic_categories_width > 0 {
                    border_segments.push(InlineBorderSegment {
                        start: *offsets.last().unwrap_or(&0),
                        width: synthetic_categories_width,
                        text: "All Categories".to_string(),
                        priority: 4,
                        active: false,
                    });
                }
                // Always lead with "Title (count)" — the item-column label
                // renders as a normal column header and never substitutes
                // for the section's identity (UX audit P2-8).
                let border_title = build_segmented_board_border_title_line(
                    &title,
                    &border_segments,
                    inner_width as usize,
                    Style::default().fg(border_color),
                    Style::default().fg(border_color),
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                );

                let rows: Vec<Row<'_>> = if slot.items.is_empty() {
                    let has_filter = self
                        .section_filters
                        .get(slot_index)
                        .map(|f| f.is_some())
                        .unwrap_or(false);
                    let all_slots_empty = self.slots.iter().all(|s| s.items.is_empty());
                    let empty_msg = if all_slots_empty {
                        "No items. n:add item  v:switch view  q:quit"
                    } else if has_filter {
                        "No matches. Esc:clear filter"
                    } else {
                        "No items in this section."
                    };
                    let mut cells = vec![Cell::from(String::new()), Cell::from(String::new())];
                    cells.extend(
                        layout.columns[..item_board_column_index]
                            .iter()
                            .map(|_| Cell::from(String::new())),
                    );
                    cells.push(Cell::from(Span::styled(
                        empty_msg,
                        Style::default().fg(MUTED_TEXT_COLOR),
                    )));
                    cells.extend(
                        layout.columns[item_board_column_index..]
                            .iter()
                            .map(|_| Cell::from(String::new())),
                    );
                    if synthetic_categories_width > 0 {
                        cells.push(Cell::from(String::new()));
                    }
                    vec![Row::new(cells)]
                } else {
                    slot.items
                        .iter()
                        .enumerate()
                        .map(|(item_index, item)| {
                            let is_focused_item = is_selected_slot && item_index == self.item_index;
                            let is_marked_selected = self.is_item_selected(item.id);
                            let marker_cell = match (is_focused_item, is_marked_selected) {
                                (true, _) => ">",
                                (false, true) => "+",
                                (false, false) => " ",
                            };
                            let note_cell = item_indicator_glyphs(
                                item.is_done,
                                self.is_item_blocked(item.id),
                                self.pending_suggestion_count_for_item(item.id) > 0,
                                self.show_note_glyphs && has_note_text(item.note.as_deref()),
                            );
                            let item_cell_content =
                                if effective_display_mode == BoardDisplayMode::MultiLine {
                                    wrap_text_for_board_cell(&board_item_label(item), item_width)
                                        .join("\n")
                                } else {
                                    truncate_board_cell(&board_item_label(item), item_width)
                                };
                            let mut row_height = item_cell_content.lines().count().max(1);
                            let item_cell = {
                                let mut cell = Cell::from(item_cell_content);
                                if is_focused_item && self.column_index == item_board_column_index {
                                    cell = cell.style(focused_cell_style());
                                }
                                cell
                            };
                            let mut category_cells: Vec<Cell<'_>> = layout
                                .columns
                                .iter()
                                .enumerate()
                                .map(|(col_idx, column)| {
                                    let is_numeric_column =
                                        column.heading_value_kind == CategoryValueKind::Numeric;
                                    let value = match column.kind {
                                        ColumnKind::When => {
                                            let date_str = item
                                                .when_date
                                                .map(|dt| dt.date().to_string())
                                                .unwrap_or_else(|| "\u{2013}".to_string());
                                            // Use draft recurrence state from the edit
                                            // panel when this item is being edited,
                                            // otherwise fall back to persisted state.
                                            let has_recurrence = self
                                                .input_panel
                                                .as_ref()
                                                .filter(|p| p.item_id == Some(item.id))
                                                .map(|p| p.parsed_recurrence_rule.is_some())
                                                .unwrap_or_else(|| item.recurrence_rule.is_some());
                                            if has_recurrence {
                                                format!("{} \u{21BB}", date_str)
                                            } else {
                                                date_str
                                            }
                                        }
                                        ColumnKind::Standard if is_numeric_column => {
                                            let numeric_val = item
                                                .assignments
                                                .get(&column.heading_id)
                                                .and_then(|a| a.numeric_value);
                                            format_numeric_cell(
                                                numeric_val,
                                                column.numeric_format.as_ref(),
                                            )
                                        }
                                        ColumnKind::Standard => standard_column_value(
                                            item,
                                            &column.child_ids,
                                            &category_display_names,
                                        ),
                                    };
                                    let content = if effective_display_mode
                                        == BoardDisplayMode::MultiLine
                                        && column.kind == ColumnKind::Standard
                                        && !is_numeric_column
                                    {
                                        let lines = if value == "\u{2013}" {
                                            vec!["-".to_string()]
                                        } else {
                                            let labels: Vec<String> =
                                                value.split(", ").map(str::to_string).collect();
                                            format_category_values_multi_line(
                                                &labels,
                                                BOARD_MULTI_CATEGORY_LINE_CAP,
                                            )
                                        };
                                        lines.join("\n")
                                    } else if is_numeric_column {
                                        right_pad_cell(&value, column.width)
                                    } else {
                                        truncate_board_cell(&value, column.width)
                                    };
                                    row_height = row_height.max(content.lines().count().max(1));
                                    let mut cell = Cell::from(content);
                                    let board_column_index = if col_idx < item_board_column_index {
                                        col_idx
                                    } else {
                                        col_idx + 1
                                    };
                                    if is_focused_item && self.column_index == board_column_index {
                                        cell = cell.style(focused_cell_style());
                                    }
                                    cell
                                })
                                .collect();
                            let mut cells = vec![Cell::from(marker_cell), Cell::from(note_cell)];
                            let right_cells = category_cells.split_off(item_board_column_index);
                            cells.extend(category_cells);
                            cells.push(item_cell);
                            cells.extend(right_cells);
                            if synthetic_categories_width > 0 {
                                let (categories, _) = item_display_category_labels(
                                    item,
                                    &self.categories,
                                    &category_display_names,
                                );
                                let categories_text = if categories.is_empty() {
                                    "-".to_string()
                                } else if effective_display_mode == BoardDisplayMode::MultiLine {
                                    format_category_values_multi_line(
                                        &categories,
                                        BOARD_MULTI_CATEGORY_LINE_CAP,
                                    )
                                    .join("\n")
                                } else {
                                    categories.join(", ")
                                };
                                let content =
                                    if effective_display_mode == BoardDisplayMode::MultiLine {
                                        categories_text
                                    } else {
                                        truncate_board_cell(
                                            &categories_text,
                                            synthetic_categories_width,
                                        )
                                    };
                                row_height = row_height.max(content.lines().count().max(1));
                                cells.push(Cell::from(content));
                            }
                            let mut row = Row::new(cells);
                            if effective_display_mode == BoardDisplayMode::MultiLine {
                                row = row.height(row_height.min(u16::MAX as usize) as u16);
                            }
                            if is_focused_item {
                                row = row.style(selected_board_row_style());
                            } else if is_marked_selected {
                                row = row.style(marked_board_row_style());
                            }
                            row
                        })
                        .collect()
                };

                // Build a fixed summary footer line for numeric columns,
                // aligned to match column positions in the table above.
                let has_summary_columns = layout.columns.iter().any(|c| {
                    c.heading_value_kind == CategoryValueKind::Numeric
                        && c.summary_fn != SummaryFn::None
                });
                let summary_spans: Option<Vec<Span>> = if has_summary_columns
                    && !slot.items.is_empty()
                {
                    let item_refs: Vec<&Item> = slot.items.iter().collect();
                    let aggregates = compute_column_aggregates(&item_refs, &layout.columns);
                    let summary_style = Style::default()
                        .fg(Color::White)
                        .bg(Color::DarkGray)
                        .add_modifier(Modifier::BOLD);
                    let pad_style = Style::default().bg(Color::DarkGray);
                    let spacing = BOARD_TABLE_COLUMN_SPACING as usize;
                    let mut spans: Vec<Span> = Vec::new();
                    // Pad for marker + note + spacing (border + left padding of block = 1)
                    let prefix_width = 1 + layout.marker + spacing + layout.note + spacing;
                    spans.push(Span::styled(" ".repeat(prefix_width), pad_style));
                    for (col_idx, spec) in layout.columns.iter().enumerate() {
                        // Item column appears at item_board_column_index; add its width
                        if col_idx == item_board_column_index {
                            let w = item_width + spacing;
                            spans.push(Span::styled(" ".repeat(w), pad_style));
                        }
                        let col_w = spec.width;
                        if spec.summary_fn != SummaryFn::None
                            && spec.heading_value_kind == CategoryValueKind::Numeric
                        {
                            let value = aggregates[col_idx]
                                .as_ref()
                                .and_then(|agg| agg.value_for(spec.summary_fn));
                            let label = if let Some(v) = value {
                                format!(
                                    "{}={}",
                                    spec.summary_fn.label(),
                                    format_numeric_cell(Some(v), spec.numeric_format.as_ref())
                                        .trim(),
                                )
                            } else {
                                format!("{}=-", spec.summary_fn.label())
                            };
                            let display = if label.len() > col_w {
                                label[..col_w].to_string()
                            } else {
                                format!("{:>width$}", label, width = col_w)
                            };
                            spans.push(Span::styled(display, summary_style));
                        } else {
                            spans.push(Span::styled(" ".repeat(col_w), pad_style));
                        }
                        // Add inter-column spacing
                        if col_idx < layout.columns.len() - 1 || synthetic_categories_width > 0 {
                            spans.push(Span::styled(" ".repeat(spacing), pad_style));
                        }
                    }
                    // Item column after all category columns
                    if item_board_column_index >= layout.columns.len() {
                        let w = item_width + spacing;
                        spans.push(Span::styled(" ".repeat(w), pad_style));
                    }
                    if synthetic_categories_width > 0 {
                        spans.push(Span::styled(
                            " ".repeat(synthetic_categories_width),
                            pad_style,
                        ));
                    }
                    // Fill remaining width with reversed background
                    spans.push(Span::styled(" ", pad_style));
                    // Only show footer if at least one column has a computed value
                    let has_any_value = aggregates.iter().enumerate().any(|(i, agg)| {
                        let spec = &layout.columns[i];
                        spec.summary_fn != SummaryFn::None
                            && agg
                                .as_ref()
                                .and_then(|a| a.value_for(spec.summary_fn))
                                .is_some()
                    });
                    if has_any_value {
                        Some(spans)
                    } else {
                        None
                    }
                } else {
                    None
                };

                // Split the slot area: table on top, optional 1-line summary footer.
                let slot_area = columns[vis_idx];
                let (table_area, summary_area) = if summary_spans.is_some() && slot_area.height > 4
                {
                    let split = Layout::default()
                        .direction(ratatui::layout::Direction::Vertical)
                        .constraints([Constraint::Min(3), Constraint::Length(1)])
                        .split(slot_area);
                    (split[0], Some(split[1]))
                } else {
                    (slot_area, None)
                };

                let mut state = Self::table_state_for(table_area, selected_row);
                let remembered_index = self
                    .horizontal_slot_item_indices
                    .get(slot_index)
                    .copied()
                    .unwrap_or(0)
                    .min(slot.items.len().saturating_sub(1));
                let remembered_scroll_offset = self
                    .horizontal_slot_scroll_offsets
                    .borrow()
                    .get(slot_index)
                    .copied()
                    .unwrap_or(0)
                    .min(slot.items.len().saturating_sub(1));
                *state.offset_mut() = if is_selected_slot {
                    Self::stable_table_offset(
                        table_area,
                        selected_row,
                        remembered_scroll_offset,
                        slot.items.len(),
                    )
                } else {
                    remembered_scroll_offset.min(remembered_index)
                };
                frame.render_stateful_widget(
                    Table::new(rows, constraints)
                        .column_spacing(BOARD_TABLE_COLUMN_SPACING)
                        .block(self.board_section_block_with_line(border_title, border_color)),
                    table_area,
                    &mut state,
                );
                if let Some(stored) = self
                    .horizontal_slot_scroll_offsets
                    .borrow_mut()
                    .get_mut(slot_index)
                {
                    *stored = state.offset();
                }
                if let (Some(area), Some(spans)) = (summary_area, summary_spans) {
                    frame.render_widget(Paragraph::new(Line::from(spans)), area);
                }
                Self::render_vertical_scrollbar(
                    frame,
                    table_area,
                    slot.items.len(),
                    state.offset(),
                );
            } else {
                let widths = board_column_widths(inner_width);
                let legacy_column_widths = vec![
                    widths.marker,
                    widths.note,
                    widths.item,
                    widths.when,
                    widths.categories,
                ];
                let offsets = board_column_offsets(
                    &legacy_column_widths,
                    BOARD_TABLE_COLUMN_SPACING as usize,
                );
                let border_title = build_segmented_board_border_title_line(
                    &title,
                    &[
                        InlineBorderSegment {
                            start: offsets.get(3).copied().unwrap_or(0),
                            width: widths.when,
                            text: self.inline_border_segment_text("When"),
                            priority: 3,
                            active: slot_index == self.slot_index && self.column_index == 1,
                        },
                        InlineBorderSegment {
                            start: offsets.get(4).copied().unwrap_or(0),
                            width: widths.categories,
                            text: self.inline_border_segment_text("All Categories"),
                            priority: 4,
                            active: slot_index == self.slot_index && self.column_index == 2,
                        },
                    ],
                    inner_width as usize,
                    Style::default().fg(border_color),
                    Style::default().fg(border_color),
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                );
                let constraints = vec![
                    Constraint::Length(widths.marker.min(u16::MAX as usize) as u16),
                    Constraint::Length(widths.note.min(u16::MAX as usize) as u16),
                    Constraint::Length(widths.item.min(u16::MAX as usize) as u16),
                    Constraint::Length(widths.when.min(u16::MAX as usize) as u16),
                    Constraint::Length(widths.categories.min(u16::MAX as usize) as u16),
                ];
                let rows: Vec<Row<'_>> = if slot.items.is_empty() {
                    let has_filter = self
                        .section_filters
                        .get(slot_index)
                        .map(|f| f.is_some())
                        .unwrap_or(false);
                    let all_slots_empty = self.slots.iter().all(|s| s.items.is_empty());
                    let empty_msg = if all_slots_empty {
                        "No items. n:add item  v:switch view  q:quit"
                    } else if has_filter {
                        "No matches. Esc:clear filter"
                    } else {
                        "No items in this section."
                    };
                    vec![Row::new(vec![
                        Cell::from(String::new()),
                        Cell::from(String::new()),
                        Cell::from(Span::styled(
                            empty_msg,
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )),
                        Cell::from(String::new()),
                        Cell::from(String::new()),
                    ])]
                } else {
                    slot.items
                        .iter()
                        .enumerate()
                        .map(|(item_index, item)| {
                            let is_selected = is_selected_slot && item_index == self.item_index;
                            let when = item
                                .when_date
                                .map(|dt| dt.date().to_string())
                                .unwrap_or_else(|| "-".to_string());
                            let is_marked_selected = self.is_item_selected(item.id);
                            let marker_cell = match (is_selected, is_marked_selected) {
                                (true, _) => ">",
                                (false, true) => "+",
                                (false, false) => " ",
                            };
                            let note_cell = item_indicator_glyphs(
                                item.is_done,
                                self.is_item_blocked(item.id),
                                self.pending_suggestion_count_for_item(item.id) > 0,
                                self.show_note_glyphs && has_note_text(item.note.as_deref()),
                            );
                            let item_text = board_item_label(item);
                            let (categories, _) = item_display_category_labels(
                                item,
                                &self.categories,
                                &category_display_names,
                            );
                            let categories_text = if categories.is_empty() {
                                "-".to_string()
                            } else if effective_display_mode == BoardDisplayMode::MultiLine {
                                format_category_values_multi_line(
                                    &categories,
                                    BOARD_MULTI_CATEGORY_LINE_CAP,
                                )
                                .join("\n")
                            } else {
                                categories.join(", ")
                            };
                            let when_text = truncate_board_cell(&when, widths.when);
                            let item_cell_text =
                                if effective_display_mode == BoardDisplayMode::MultiLine {
                                    wrap_text_for_board_cell(&item_text, widths.item).join("\n")
                                } else {
                                    truncate_board_cell(&item_text, widths.item)
                                };
                            let categories_cell_text =
                                if effective_display_mode == BoardDisplayMode::MultiLine {
                                    categories_text
                                } else {
                                    truncate_board_cell(&categories_text, widths.categories)
                                };
                            let row_height = item_cell_text
                                .lines()
                                .count()
                                .max(categories_cell_text.lines().count())
                                .max(1);
                            let mut row = Row::new(vec![
                                Cell::from(marker_cell),
                                Cell::from(note_cell),
                                Cell::from(item_cell_text),
                                Cell::from(when_text),
                                Cell::from(categories_cell_text),
                            ]);
                            if effective_display_mode == BoardDisplayMode::MultiLine {
                                row = row.height(row_height.min(u16::MAX as usize) as u16);
                            }
                            if is_selected {
                                row = row.style(selected_board_row_style());
                            } else if is_marked_selected {
                                row = row.style(marked_board_row_style());
                            }
                            row
                        })
                        .collect()
                };
                let mut state = Self::table_state_for(columns[vis_idx], selected_row);
                let remembered_index = self
                    .horizontal_slot_item_indices
                    .get(slot_index)
                    .copied()
                    .unwrap_or(0)
                    .min(slot.items.len().saturating_sub(1));
                let remembered_scroll_offset = self
                    .horizontal_slot_scroll_offsets
                    .borrow()
                    .get(slot_index)
                    .copied()
                    .unwrap_or(0)
                    .min(slot.items.len().saturating_sub(1));
                *state.offset_mut() = if is_selected_slot {
                    Self::stable_table_offset(
                        columns[vis_idx],
                        selected_row,
                        remembered_scroll_offset,
                        slot.items.len(),
                    )
                } else {
                    remembered_scroll_offset.min(remembered_index)
                };
                frame.render_stateful_widget(
                    Table::new(rows, constraints)
                        .column_spacing(BOARD_TABLE_COLUMN_SPACING)
                        .block(self.board_section_block_with_line(border_title, border_color)),
                    columns[vis_idx],
                    &mut state,
                );
                if let Some(stored) = self
                    .horizontal_slot_scroll_offsets
                    .borrow_mut()
                    .get_mut(slot_index)
                {
                    *stored = state.offset();
                }
                Self::render_vertical_scrollbar(
                    frame,
                    columns[vis_idx],
                    slot.items.len(),
                    state.offset(),
                );
            }
        }
    }

    fn render_horizontal_board_lanes(
        &self,
        frame: &mut ratatui::Frame<'_>,
        columns: &[Rect],
        category_display_names: &HashMap<CategoryId, String>,
        today_slot: Option<usize>,
    ) {
        let empty_sections_mode = self.effective_empty_sections();
        let has_any_non_empty = self.slots.iter().any(|s| !s.items.is_empty());
        let all_slots_empty = !has_any_non_empty;
        for (slot_index, slot) in self.slots.iter().enumerate() {
            let slot_area = columns[slot_index];
            // Skip hidden slots (zero-width rect).
            if slot_area.width == 0 {
                continue;
            }
            // Collapsed empty lane: render a thin vertical border.
            if slot.items.is_empty()
                && empty_sections_mode == EmptySections::Collapse
                && has_any_non_empty
            {
                let is_selected = slot_index == self.slot_index;
                let is_today = today_slot == Some(slot_index);
                let color = if is_selected {
                    Color::Cyan
                } else if is_today {
                    Color::Yellow
                } else {
                    Color::DarkGray
                };
                let block = Block::default()
                    .borders(Borders::LEFT)
                    .border_style(Style::default().fg(color));
                frame.render_widget(block, slot_area);
                continue;
            }
            let is_selected_slot = slot_index == self.slot_index;
            let selected_row = if is_selected_slot && !slot.items.is_empty() {
                Some(self.item_index.min(slot.items.len().saturating_sub(1)))
            } else {
                None
            };
            let filter_suffix = self
                .section_filters
                .get(slot_index)
                .and_then(|f| f.as_deref())
                .map(|needle| format!("  filter:{needle}"))
                .unwrap_or_default();
            let title = format!("{} ({}){}", slot.title, slot.items.len(), filter_suffix);
            let is_today_slot = today_slot == Some(slot_index);
            let border_color = if is_selected_slot {
                Color::Cyan
            } else if is_today_slot {
                Color::Yellow
            } else {
                Color::Blue
            };
            let block = self.board_section_block(title.clone(), border_color);
            let effective_display_mode = self.effective_board_display_mode_for_slot(slot);
            let card_width = block.inner(slot_area).width.saturating_sub(2) as usize;

            if slot.items.is_empty() {
                let has_filter = self
                    .section_filters
                    .get(slot_index)
                    .map(|f| f.is_some())
                    .unwrap_or(false);
                let empty_lines = if all_slots_empty {
                    vec![
                        Line::from(Span::styled(
                            "empty board",
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )),
                        Line::from(Span::styled(
                            "n:add item  v:views  q:quit",
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )),
                    ]
                } else if has_filter {
                    vec![
                        Line::from(Span::styled(
                            "no matches",
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )),
                        Line::from(Span::styled(
                            "Esc:clear filter",
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )),
                    ]
                } else {
                    vec![
                        Line::from(Span::styled(
                            "empty lane",
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )),
                        Line::from(Span::styled(
                            "n:add item",
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )),
                    ]
                };
                let inner = block.inner(slot_area);
                frame.render_widget(block, slot_area);
                let content_height = empty_lines.len() as u16;
                let top_padding = inner.height.saturating_sub(content_height) / 2;
                let y = inner.y.saturating_add(top_padding);
                let centered_area = Rect {
                    x: inner.x,
                    y,
                    width: inner.width,
                    height: content_height.min(inner.height),
                };
                frame.render_widget(
                    Paragraph::new(empty_lines).alignment(ratatui::layout::Alignment::Center),
                    centered_area,
                );
                continue;
            }

            let title_width = card_width.saturating_sub(1).max(1);
            let meta_width = card_width.saturating_sub(3).max(1);
            let separator_width = card_width.saturating_sub(1).max(1);
            let mut cards: Vec<ListItem<'_>> = Vec::with_capacity(slot.items.len());
            let mut card_heights: Vec<usize> = Vec::with_capacity(slot.items.len());

            for (item_index, item) in slot.items.iter().enumerate() {
                let is_focused_item = is_selected_slot && item_index == self.item_index;
                let is_marked_selected = self.is_item_selected(item.id);
                let marker_prefix = if is_marked_selected && !is_focused_item {
                    "+ "
                } else {
                    ""
                };
                let item_text = board_item_label(item);
                let category_count =
                    item_display_category_labels(item, &self.categories, category_display_names)
                        .0
                        .len();
                let mut meta_parts = vec![format!(
                    "due:{}",
                    item.when_date
                        .map(|dt| dt.date().to_string())
                        .unwrap_or_else(|| "none".to_string())
                )];
                let glyphs = item_indicator_glyphs(
                    item.is_done,
                    self.is_item_blocked(item.id),
                    self.pending_suggestion_count_for_item(item.id) > 0,
                    self.show_note_glyphs && has_note_text(item.note.as_deref()),
                );
                if !glyphs.is_empty() {
                    meta_parts.push(glyphs.clone());
                }
                if category_count > 0 {
                    meta_parts.push(format!(
                        "{category_count} {}",
                        if category_count == 1 {
                            "category"
                        } else {
                            "categories"
                        }
                    ));
                }
                let meta = truncate_board_cell(&meta_parts.join("  "), meta_width);

                let mut lines = Vec::new();
                match effective_display_mode {
                    BoardDisplayMode::SingleLine => {
                        let single_line_text = if glyphs.is_empty() {
                            truncate_board_cell(&format!("{marker_prefix}{item_text}"), title_width)
                        } else {
                            let glyph_prefix = format!("{glyphs} ");
                            let reserved_glyph_width = glyph_prefix.chars().count();
                            if title_width > reserved_glyph_width {
                                format!(
                                    "{}{}",
                                    glyph_prefix,
                                    truncate_board_cell(
                                        &format!("{marker_prefix}{item_text}"),
                                        title_width.saturating_sub(reserved_glyph_width),
                                    )
                                )
                            } else {
                                truncate_board_cell(&glyph_prefix, title_width)
                            }
                        };
                        lines.push(Line::from(single_line_text));
                    }
                    BoardDisplayMode::MultiLine => {
                        for line in wrap_text_for_board_cell_clamped(
                            &format!("{marker_prefix}{item_text}"),
                            title_width,
                            2,
                        ) {
                            lines.push(Line::from(format!(" {}", line)));
                        }
                        lines.push(Line::from(Span::styled(
                            format!("   {}", meta),
                            Style::default().fg(MUTED_TEXT_COLOR),
                        )));
                        if item_index + 1 < slot.items.len() {
                            lines.push(Line::from(Span::styled(
                                format!(" {}", "-".repeat(separator_width)),
                                Style::default().fg(MUTED_TEXT_COLOR),
                            )));
                        }
                    }
                }

                card_heights.push(lines.len().max(1));
                let mut card = ListItem::new(lines);
                if !is_focused_item && is_marked_selected {
                    card = card.style(marked_board_row_style());
                }
                cards.push(card);
            }

            let mut list_state = ListState::default().with_selected(selected_row);
            let remembered_index = self
                .horizontal_slot_item_indices
                .get(slot_index)
                .copied()
                .unwrap_or(0)
                .min(cards.len().saturating_sub(1));
            let remembered_scroll_offset = self
                .horizontal_slot_scroll_offsets
                .borrow()
                .get(slot_index)
                .copied()
                .unwrap_or(0)
                .min(cards.len().saturating_sub(1));
            *list_state.offset_mut() = if is_selected_slot {
                Self::stable_variable_height_list_offset(
                    slot_area,
                    &card_heights,
                    selected_row,
                    remembered_scroll_offset,
                )
            } else {
                remembered_scroll_offset.min(remembered_index)
            };
            if let Some(stored) = self
                .horizontal_slot_scroll_offsets
                .borrow_mut()
                .get_mut(slot_index)
            {
                *stored = list_state.offset();
            }
            let scroll_position = card_heights.iter().take(list_state.offset()).sum::<usize>();
            let total_card_height = card_heights.iter().sum::<usize>();

            frame.render_stateful_widget(
                List::new(cards)
                    .block(block)
                    .highlight_style(selected_board_row_style())
                    .highlight_symbol("> ")
                    .highlight_spacing(ratatui::widgets::HighlightSpacing::Always)
                    .repeat_highlight_symbol(false),
                slot_area,
                &mut list_state,
            );
            Self::render_vertical_scrollbar(
                frame,
                slot_area,
                total_card_height.max(1),
                scroll_position,
            );
        }
    }
}
