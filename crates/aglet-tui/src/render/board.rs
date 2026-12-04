use super::*;

#[derive(Clone, Debug)]
struct InlineBorderSegment {
    start: usize,
    width: usize,
    text: String,
    priority: u8,
    active: bool,
}

/// Table cells, column widths, header segments, and optional numeric summary
/// line for one vertical-flow section.
struct SlotTable {
    widths: Vec<usize>,
    segments: Vec<InlineBorderSegment>,
    rows: Vec<Row<'static>>,
    summary: Option<Line<'static>>,
}

/// Start column of each table column, with `spacing` between columns.
fn board_column_offsets(widths: &[usize], spacing: usize) -> Vec<usize> {
    widths
        .iter()
        .scan(0usize, |cursor, width| {
            let start = *cursor;
            *cursor = cursor.saturating_add(*width).saturating_add(spacing);
            Some(start)
        })
        .collect()
}

/// Header text truncated to leave one `─` after it, with a trailing space
/// when it fits; None when nothing readable fits.
fn format_inline_border_segment_text(text: &str, width: usize) -> Option<String> {
    if width < 2 {
        return None;
    }
    let label = truncate_board_cell(text.trim(), width.saturating_sub(1));
    if label.trim().is_empty() {
        None
    } else if label.chars().count() < width {
        Some(format!("{label} "))
    } else {
        Some(label)
    }
}

/// Section top border with the title and column headers written into the
/// `─` rule. Headers are placed in priority order and skipped when they would
/// overlap an earlier one; the active header renders white and bold.
fn build_segmented_board_border_title_line(
    base_label: &str,
    segments: &[InlineBorderSegment],
    width: usize,
    base_style: Style,
) -> Line<'static> {
    let mut cells = vec![('─', base_style); width];

    // The section title renders first (bold) and always wins over column
    // headers (UX audit P2-8): a header whose column starts under the title
    // is right-shifted within its column span instead of squeezing the title
    // down to a bare count.
    let left_title = truncate_board_cell(base_label, width);
    let title_len = left_title.chars().count();
    let title_style = base_style.add_modifier(Modifier::BOLD);
    for (cell, ch) in cells.iter_mut().zip(left_title.chars()) {
        *cell = (ch, title_style);
    }
    let title_reserved_end = if title_len > 0 {
        (title_len + 2).min(width)
    } else {
        0
    };

    let mut sorted_segments = segments.to_vec();
    sorted_segments.sort_by_key(|segment| (segment.priority, segment.start));
    let mut rendered_ranges: Vec<(usize, usize)> = Vec::new();
    for segment in sorted_segments {
        if segment.width == 0 || segment.text.trim().is_empty() {
            continue;
        }
        let start = segment.start.max(title_reserved_end);
        let end = (segment.start + segment.width).min(width);
        // Empty spans include columns entirely under the title; the title wins.
        if start >= end
            || rendered_ranges
                .iter()
                .any(|&(existing_start, existing_end)| start < existing_end && existing_start < end)
        {
            continue;
        }
        let Some(display) = format_inline_border_segment_text(&segment.text, end - start) else {
            continue;
        };
        let style = if segment.active {
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD)
        } else {
            base_style
        };
        for (cell, ch) in cells[start..].iter_mut().zip(display.chars()) {
            *cell = (ch, style);
        }
        rendered_ranges.push((start, (start + display.chars().count()).min(width)));
    }

    let mut spans: Vec<Span<'static>> = Vec::new();
    for (ch, style) in cells {
        match spans.last_mut() {
            Some(span) if span.style == style => span.content.to_mut().push(ch),
            _ => spans.push(Span::styled(ch.to_string(), style)),
        }
    }
    Line::from(spans)
}

/// Wraps `text` to `width` in multi-line mode, else truncates it to one line.
fn fit_board_cell(text: &str, width: usize, multi_line: bool) -> String {
    if multi_line {
        wrap_text_for_board_cell(text, width).join("\n")
    } else {
        truncate_board_cell(text, width)
    }
}

/// Board row marker: `>` for the cursor row, `+` for a multi-selected row.
fn board_row_marker(focused: bool, marked: bool) -> String {
    match (focused, marked) {
        (true, _) => ">",
        (false, true) => "+",
        (false, false) => " ",
    }
    .to_string()
}

/// A board table row from cell texts. Multi-line rows grow to their tallest
/// cell; `focus_cell` is the table index highlighted as the focused cell.
fn board_row(
    texts: Vec<String>,
    multi_line: bool,
    focused: bool,
    marked: bool,
    focus_cell: Option<usize>,
) -> Row<'static> {
    let height = texts
        .iter()
        .map(|text| text.lines().count())
        .max()
        .unwrap_or(0)
        .max(1);
    let cells = texts.into_iter().enumerate().map(|(index, text)| {
        let cell = Cell::from(text);
        if focused && focus_cell == Some(index) {
            cell.style(focused_cell_style())
        } else {
            cell
        }
    });
    let mut row = Row::new(cells);
    if multi_line {
        row = row.height(height.min(u16::MAX as usize) as u16);
    }
    if focused {
        row = row.style(selected_board_row_style());
    } else if marked {
        row = row.style(marked_board_row_style());
    }
    row
}

impl App {
    /// The single placeholder row of an empty section: the empty-slot message
    /// in the item column `message_index`, every other cell blank.
    fn empty_board_row(
        &self,
        slot_index: usize,
        cell_count: usize,
        message_index: usize,
    ) -> Row<'static> {
        let message = self.empty_slot_message(
            slot_index,
            "No items. n:add item  v:switch view  q:quit",
            "No matches. Esc:clear filter",
            "No items in this section.",
        );
        Row::new((0..cell_count).map(|index| {
            if index == message_index {
                Cell::from(Span::styled(message, MUTED))
            } else {
                Cell::from("")
            }
        }))
    }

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

    /// The section's display-mode override, else the view's mode.
    fn effective_board_display_mode_for_slot(&self, slot: &Slot) -> BoardDisplayMode {
        let view = self.current_view();
        slot.context
            .section_index()
            .and_then(|index| view?.sections.get(index)?.board_display_mode_override)
            .or(view.map(|view| view.board_display_mode))
            .unwrap_or(BoardDisplayMode::SingleLine)
    }

    /// Slot border color: cyan when focused, yellow for the datebook's
    /// today slot, else `idle`.
    fn slot_color(&self, slot_index: usize, today_slot: Option<usize>, idle: Color) -> Color {
        if slot_index == self.slot_index {
            Color::Cyan
        } else if today_slot == Some(slot_index) {
            Color::Yellow
        } else {
            idle
        }
    }

    /// `"Title (count)"` plus the slot's active filter, if any.
    fn slot_title(&self, slot_index: usize, slot: &Slot) -> String {
        let filter_suffix = self
            .section_filters
            .get(slot_index)
            .and_then(|f| f.as_deref())
            .map(|needle| format!("  filter:{needle}"))
            .unwrap_or_default();
        format!("{} ({}){}", slot.title, slot.items.len(), filter_suffix)
    }

    /// Picks the empty-slot message: the whole board is empty, the slot is
    /// filtered, or just this slot has no items.
    fn empty_slot_message<T>(&self, slot_index: usize, board: T, filtered: T, slot: T) -> T {
        if self.slots.iter().all(|s| s.items.is_empty()) {
            board
        } else if self
            .section_filters
            .get(slot_index)
            .is_some_and(|f| f.is_some())
        {
            filtered
        } else {
            slot
        }
    }

    fn item_glyphs(&self, item: &Item) -> String {
        item_indicator_glyphs(
            item.is_done,
            self.is_item_blocked(item.id),
            self.pending_suggestion_count_for_item(item.id) > 0,
            self.show_note_glyphs && has_note_text(item.note.as_deref()),
        )
    }

    /// The "All Categories" cell: every displayed category, stacked in
    /// multi-line mode.
    fn all_categories_cell(
        &self,
        item: &Item,
        category_names: &HashMap<CategoryId, String>,
        width: usize,
        multi_line: bool,
    ) -> String {
        let (categories, _) = item_display_category_labels(item, &self.categories, category_names);
        let text = if categories.is_empty() {
            "-".to_string()
        } else if multi_line {
            format_category_values_multi_line(&categories, BOARD_MULTI_CATEGORY_LINE_CAP).join("\n")
        } else {
            categories.join(", ")
        };
        if multi_line {
            text
        } else {
            truncate_board_cell(&text, width)
        }
    }

    /// Cell text for one configured section column.
    fn board_column_cell(
        &self,
        item: &Item,
        column: &BoardColumnSpec,
        category_names: &HashMap<CategoryId, String>,
        multi_line: bool,
    ) -> String {
        let is_numeric_column = column.heading_value_kind == CategoryValueKind::Numeric;
        let value = match column.kind {
            ColumnKind::When => {
                let date_str = item
                    .when_date
                    .map(|dt| dt.date().to_string())
                    .unwrap_or_else(|| "\u{2013}".to_string());
                // Use draft recurrence state from the edit panel when this
                // item is being edited, otherwise fall back to persisted state.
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
            ColumnKind::Standard if is_numeric_column => format_numeric_cell(
                item.assignments
                    .get(&column.heading_id)
                    .and_then(|a| a.numeric_value),
                column.numeric_format.as_ref(),
            ),
            ColumnKind::Standard => standard_column_value(item, &column.child_ids, category_names),
        };
        if multi_line && column.kind == ColumnKind::Standard && !is_numeric_column {
            if value == "\u{2013}" {
                "-".to_string()
            } else {
                let labels: Vec<String> = value.split(", ").map(str::to_string).collect();
                format_category_values_multi_line(&labels, BOARD_MULTI_CATEGORY_LINE_CAP).join("\n")
            }
        } else if is_numeric_column {
            right_pad_cell(&value, column.width)
        } else {
            truncate_board_cell(&value, column.width)
        }
    }

    /// List offset for variable-height rows: keep `preferred_offset` while the
    /// selected row still fits below it, else the largest offset that shows
    /// the selected row at the bottom.
    fn stable_variable_height_list_offset(
        area: Rect,
        item_heights: &[usize],
        selected_index: Option<usize>,
        preferred_offset: usize,
    ) -> usize {
        let preferred = preferred_offset.min(item_heights.len().saturating_sub(1));
        let Some(selected) = selected_index else {
            return preferred;
        };
        let viewport_rows = area.height.saturating_sub(2) as usize;
        if viewport_rows == 0 || item_heights.is_empty() {
            return 0;
        }
        if selected >= preferred
            && item_heights[preferred..selected].iter().sum::<usize>()
                + item_heights[selected].max(1)
                <= viewport_rows
        {
            return preferred;
        }
        let mut offset = selected.min(item_heights.len() - 1);
        let mut used_rows = item_heights[offset].max(1);
        while offset > 0 && used_rows + item_heights[offset - 1].max(1) <= viewport_rows {
            used_rows += item_heights[offset - 1].max(1);
            offset -= 1;
        }
        offset
    }

    /// Scroll offset to draw a slot's list with: `focused(remembered)` for the
    /// focused slot, else the remembered offset clamped to the remembered row.
    fn slot_scroll_offset(
        &self,
        slot_index: usize,
        len: usize,
        focused: impl FnOnce(usize) -> usize,
    ) -> usize {
        let clamp = |value: Option<usize>| value.unwrap_or(0).min(len.saturating_sub(1));
        let remembered_scroll = clamp(
            self.horizontal_slot_scroll_offsets
                .borrow()
                .get(slot_index)
                .copied(),
        );
        if slot_index == self.slot_index {
            focused(remembered_scroll)
        } else {
            remembered_scroll.min(clamp(
                self.horizontal_slot_item_indices.get(slot_index).copied(),
            ))
        }
    }

    fn remember_slot_scroll_offset(&self, slot_index: usize, offset: usize) {
        if let Some(stored) = self
            .horizontal_slot_scroll_offsets
            .borrow_mut()
            .get_mut(slot_index)
        {
            *stored = offset;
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
        let text = self.search_buffer.text();
        let filter = self
            .section_filters
            .get(self.slot_index)
            .and_then(|f| f.as_deref());
        let (text_content, text_style) = match (is_focused, filter) {
            (true, _) if !text.is_empty() => (text, fg(Color::White)),
            (false, Some(filter)) => (filter, fg(Color::Yellow)),
            _ => ("Search or create...", fg(Color::DarkGray)),
        };

        let mut spans = vec![
            Span::styled(label.clone(), fg(Color::Cyan)),
            Span::styled(text_content.to_string(), text_style),
        ];
        if self.section_search_has_no_matches() {
            spans.push(Span::styled("  g/:search all sections", MUTED));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), area);

        // Cursor after the label; clamped to the bar only while text is typed.
        if is_focused {
            let mut x = area.x.saturating_add(label.chars().count() as u16);
            if !text.is_empty() {
                let cursor_offset = self.search_buffer.cursor().min(u16::MAX as usize) as u16;
                x = x
                    .saturating_add(cursor_offset)
                    .min(area.x.saturating_add(area.width.saturating_sub(1)));
            }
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
                .is_some_and(|panel| panel.kind == input_panel::InputPanelKind::CategoryCreate);
        if matches!(self.mode, Mode::CategoryManager) || category_create_panel_open {
            self.render_category_manager(frame, area);
            return;
        }
        if !self.show_preview {
            self.render_board_columns(frame, area);
            return;
        }
        let [board_area, preview_area] =
            Layout::vertical([Constraint::Percentage(60), Constraint::Percentage(40)]).areas(area);
        self.render_board_columns(frame, board_area);
        match self.preview_mode {
            PreviewMode::Summary => {
                let summary_width = preview_area.width;
                frame.render_widget(
                    self.render_preview_summary_panel(summary_width),
                    preview_area,
                );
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
                    preview_area,
                    content_len,
                    self.preview_summary_scroll,
                );
            }
            PreviewMode::Provenance => self.render_preview_provenance_panel(frame, preview_area),
        }
    }

    fn board_section_borders(&self) -> Borders {
        match self.section_border_mode {
            SectionBorderMode::Full => Borders::ALL,
            SectionBorderMode::Compact => Borders::TOP,
        }
    }

    fn board_section_block<'a>(
        &self,
        title: impl Into<Line<'a>>,
        border_color: Color,
    ) -> Block<'a> {
        Block::new()
            .title(title)
            .borders(self.board_section_borders())
            .border_style(fg(border_color))
    }

    /// Rows a section border takes: top and bottom in full mode, top only in compact.
    fn section_border_rows(&self) -> u16 {
        match self.section_border_mode {
            SectionBorderMode::Full => 2,
            SectionBorderMode::Compact => 1,
        }
    }

    /// Estimate the number of terminal rows each slot needs for layout purposes.
    /// Used to determine which slots fit in the visible viewport.
    fn estimate_slot_heights(
        &self,
        empty_mode: EmptySections,
        has_any_non_empty: bool,
    ) -> Vec<u16> {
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
                        self.section_border_rows() + header_row + item_rows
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
        self.section_border_rows() + 1 /* header */ + 1 /* one item row */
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
            if heights[i] == 0 {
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
        let placeholder = |frame: &mut ratatui::Frame<'_>, text: &'static str| {
            frame.render_widget(
                Paragraph::new(vec![Line::from(text)]).block(titled_block("Board", Color::Blue)),
                area,
            );
        };
        if self.slots.is_empty() {
            placeholder(frame, "(no sections)");
            return;
        }

        let empty_sections_mode = self.effective_empty_sections();
        let has_any_non_empty = self.slots.iter().any(|s| !s.items.is_empty());
        let collapse_empty = empty_sections_mode == EmptySections::Collapse && has_any_non_empty;

        let mut category_display_names = category_name_map(&self.categories);
        if let Some(view) = self.current_view() {
            for (category_id, alias) in &view.category_aliases {
                let alias = alias.trim();
                if !alias.is_empty() {
                    category_display_names.insert(*category_id, alias.to_string());
                }
            }
        }
        let today_slot = self.datebook_today_slot_index();

        if self.is_horizontal_section_flow() {
            // Horizontal lanes: use original full-layout approach (no vertical scroll).
            let slot_count = self.slots.len() as u16;
            let constraints = self.slots.iter().map(|slot| {
                let is_empty = slot.items.is_empty();
                match empty_sections_mode {
                    EmptySections::Show => Constraint::Percentage((100 / slot_count).max(1)),
                    EmptySections::Collapse if is_empty && has_any_non_empty => {
                        Constraint::Length(1)
                    }
                    EmptySections::Hide if is_empty && has_any_non_empty => Constraint::Length(0),
                    _ => Constraint::Fill(1),
                }
            });
            let columns = Layout::horizontal(constraints).split(area);
            self.render_horizontal_board_lanes(
                frame,
                &columns,
                &category_display_names,
                today_slot,
                collapse_empty,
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
            placeholder(frame, "(no visible sections)");
            return;
        }

        // Build constraints only for visible slots.
        let constraints = visible_slots.iter().map(|&si| {
            if collapse_empty && self.slots[si].items.is_empty() {
                Constraint::Length(1)
            } else {
                Constraint::Fill(1)
            }
        });
        let columns = Layout::vertical(constraints).split(area);

        // Render viewport-level scrollbar if not all slots are visible.
        if slot_heights.iter().sum::<u16>() > area.height {
            Self::render_vertical_scrollbar(
                frame,
                area,
                self.slots.len(),
                self.board_scroll_offset,
            );
        }

        for (&slot_index, &slot_area) in visible_slots.iter().zip(columns.iter()) {
            let slot = &self.slots[slot_index];
            // Skip hidden slots (zero-height rect from constraint).
            if slot_area.height == 0 {
                continue;
            }
            // Render collapsed empty slots as a single dim header line.
            if slot.items.is_empty() && collapse_empty {
                let style = fg(self.slot_color(slot_index, today_slot, Color::DarkGray));
                let title = format!("{} (0)", slot.title);
                let pad_len = (slot_area.width as usize).saturating_sub(title.len() + 2);
                let line = Line::from(vec![
                    Span::styled("─ ", style),
                    Span::styled(title, style),
                    Span::styled(" ─".to_string() + &"─".repeat(pad_len), style),
                ]);
                frame.render_widget(Paragraph::new(line), slot_area);
                continue;
            }
            self.render_vertical_slot(
                frame,
                slot_area,
                slot_index,
                slot,
                &category_display_names,
                today_slot,
            );
        }
    }

    /// One section of the vertical board: a table under a border carrying
    /// the title and column headers, plus a numeric summary line when any
    /// column has a summary value.
    fn render_vertical_slot(
        &self,
        frame: &mut ratatui::Frame<'_>,
        slot_area: Rect,
        slot_index: usize,
        slot: &Slot,
        category_names: &HashMap<CategoryId, String>,
        today_slot: Option<usize>,
    ) {
        let border_color = self.slot_color(slot_index, today_slot, Color::Blue);
        let inner_width = Block::new()
            .borders(self.board_section_borders())
            .inner(slot_area)
            .width;
        let multi_line =
            self.effective_board_display_mode_for_slot(slot) == BoardDisplayMode::MultiLine;
        let section = slot
            .context
            .section_index()
            .and_then(|index| self.current_view()?.sections.get(index))
            .filter(|section| !section.columns.is_empty());
        let table = match section {
            Some(section) => self.dynamic_slot_table(
                slot_index,
                slot,
                section,
                inner_width,
                category_names,
                multi_line,
            ),
            None => {
                self.legacy_slot_table(slot_index, slot, inner_width, category_names, multi_line)
            }
        };
        // Always lead with "Title (count)" — the item-column label renders as
        // a normal column header and never substitutes for the section's
        // identity (UX audit P2-8).
        let border_title = build_segmented_board_border_title_line(
            &self.slot_title(slot_index, slot),
            &table.segments,
            inner_width as usize,
            fg(border_color),
        );

        // Split the slot area: table on top, optional 1-line summary footer.
        let (table_area, summary) = match table.summary {
            Some(summary) if slot_area.height > 4 => {
                let [table_area, summary_area] =
                    Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).areas(slot_area);
                (table_area, Some((summary_area, summary)))
            }
            _ => (slot_area, None),
        };

        let len = slot.items.len();
        let selected_row =
            (slot_index == self.slot_index && len > 0).then(|| self.item_index.min(len - 1));
        let mut state = Self::table_state_for(table_area, selected_row);
        *state.offset_mut() = self.slot_scroll_offset(slot_index, len, |remembered| {
            Self::stable_table_offset(table_area, selected_row, remembered, len)
        });
        let constraints = table
            .widths
            .iter()
            .map(|width| Constraint::Length((*width).min(u16::MAX as usize) as u16));
        frame.render_stateful_widget(
            Table::new(table.rows, constraints)
                .column_spacing(BOARD_TABLE_COLUMN_SPACING)
                .block(self.board_section_block(border_title, border_color)),
            table_area,
            &mut state,
        );
        self.remember_slot_scroll_offset(slot_index, state.offset());
        if let Some((summary_area, summary)) = summary {
            frame.render_widget(Paragraph::new(summary), summary_area);
        }
        Self::render_vertical_scrollbar(frame, table_area, len, state.offset());
    }

    /// Table for a section with configured columns. Board columns are the
    /// section columns with the item column inserted at its index; table
    /// columns are marker, note, then the board columns, then a synthetic
    /// "All Categories" column when no Standard column is configured and
    /// width allows.
    fn dynamic_slot_table(
        &self,
        slot_index: usize,
        slot: &Slot,
        section: &Section,
        inner_width: u16,
        category_names: &HashMap<CategoryId, String>,
        multi_line: bool,
    ) -> SlotTable {
        let is_selected_slot = slot_index == self.slot_index;
        let item_label = self
            .current_view()
            .and_then(|v| v.item_column_label.clone())
            .filter(|label| !label.trim().is_empty())
            .unwrap_or_else(|| slot.title.clone());
        let layout = compute_board_layout(
            &section.columns,
            &self.categories,
            category_names,
            &item_label,
            inner_width,
        );
        let mut item_width = layout.item;
        let mut synthetic_width = 0usize;
        if !section
            .columns
            .iter()
            .any(|column| column.kind == ColumnKind::Standard)
        {
            let extra_spacing_budget = BOARD_TABLE_COLUMN_SPACING as usize;
            let min_item_width = BOARD_ITEM_MIN_WIDTH.min(item_width);
            let available_for_categories = item_width.saturating_sub(min_item_width);
            if available_for_categories > extra_spacing_budget {
                synthetic_width = BOARD_CATEGORY_TARGET_WIDTH
                    .min(available_for_categories - extra_spacing_budget);
                if synthetic_width > 0 {
                    item_width = item_width.saturating_sub(synthetic_width + extra_spacing_budget);
                }
            }
        }
        let item_column = Self::section_item_column_index(section).min(layout.columns.len());
        let mut widths = vec![layout.marker, layout.note];
        widths.extend(layout.columns.iter().map(|column| column.width));
        widths.insert(2 + item_column, item_width);
        if synthetic_width > 0 {
            widths.push(synthetic_width);
        }

        // Board column `b` sits at table column `2 + b`.
        let offsets = board_column_offsets(&widths, BOARD_TABLE_COLUMN_SPACING as usize);
        let board_index = |col_idx: usize| {
            if col_idx < item_column {
                col_idx
            } else {
                col_idx + 1
            }
        };
        let active = |board_column: usize| is_selected_slot && self.column_index == board_column;
        let mut segments: Vec<InlineBorderSegment> = layout
            .columns
            .iter()
            .enumerate()
            .map(|(col_idx, column)| {
                let board_column = board_index(col_idx);
                InlineBorderSegment {
                    start: offsets[2 + board_column],
                    width: column.width,
                    text: column.label.clone(),
                    priority: self.inline_border_segment_priority(
                        slot_index,
                        board_column,
                        SlotSortColumn::SectionColumn {
                            heading: column.heading_id,
                            kind: column.kind,
                        },
                        item_column,
                    ),
                    active: active(board_column),
                }
            })
            .collect();
        if item_column > 0 {
            segments.push(InlineBorderSegment {
                start: offsets[2 + item_column],
                width: item_width,
                text: layout.item_label.clone(),
                priority: self.inline_border_segment_priority(
                    slot_index,
                    item_column,
                    SlotSortColumn::ItemText,
                    item_column,
                ),
                active: active(item_column),
            });
        }
        if synthetic_width > 0 {
            segments.push(InlineBorderSegment {
                start: *offsets.last().unwrap_or(&0),
                width: synthetic_width,
                text: "All Categories".to_string(),
                priority: 4,
                active: false,
            });
        }

        let rows = if slot.items.is_empty() {
            vec![self.empty_board_row(slot_index, widths.len(), 2 + item_column)]
        } else {
            let focus_cell =
                (self.column_index <= layout.columns.len()).then_some(2 + self.column_index);
            slot.items
                .iter()
                .enumerate()
                .map(|(item_index, item)| {
                    let focused = is_selected_slot && item_index == self.item_index;
                    let marked = self.is_item_selected(item.id);
                    let mut texts = vec![board_row_marker(focused, marked), self.item_glyphs(item)];
                    texts.extend(layout.columns.iter().map(|column| {
                        self.board_column_cell(item, column, category_names, multi_line)
                    }));
                    texts.insert(
                        2 + item_column,
                        fit_board_cell(&board_item_label(item), item_width, multi_line),
                    );
                    if synthetic_width > 0 {
                        texts.push(self.all_categories_cell(
                            item,
                            category_names,
                            synthetic_width,
                            multi_line,
                        ));
                    }
                    board_row(texts, multi_line, focused, marked, focus_cell)
                })
                .collect()
        };

        let summary = Self::summary_line(&slot.items, &layout, &widths, item_column);
        SlotTable {
            widths,
            segments,
            rows,
            summary,
        }
    }

    /// Fixed summary footer for numeric columns with a summary function,
    /// aligned under the table columns. None when no column has a value.
    fn summary_line(
        items: &[Item],
        layout: &BoardColumnLayout,
        widths: &[usize],
        item_column: usize,
    ) -> Option<Line<'static>> {
        let has_summary = |spec: &BoardColumnSpec| {
            spec.heading_value_kind == CategoryValueKind::Numeric
                && spec.summary_fn != SummaryFn::None
        };
        if items.is_empty() || !layout.columns.iter().any(has_summary) {
            return None;
        }
        let item_refs: Vec<&Item> = items.iter().collect();
        let aggregates = compute_column_aggregates(&item_refs, &layout.columns);
        // Only show the footer if at least one column has a computed value.
        let has_any_value = layout.columns.iter().zip(&aggregates).any(|(spec, agg)| {
            spec.summary_fn != SummaryFn::None
                && agg
                    .as_ref()
                    .and_then(|a| a.value_for(spec.summary_fn))
                    .is_some()
        });
        if !has_any_value {
            return None;
        }
        let summary_style = Style::default()
            .fg(Color::White)
            .bg(Color::DarkGray)
            .add_modifier(Modifier::BOLD);
        let pad =
            |width: usize| Span::styled(" ".repeat(width), Style::default().bg(Color::DarkGray));
        let spacing = BOARD_TABLE_COLUMN_SPACING as usize;
        // Pad for marker + note + spacing (border + left padding of block = 1).
        let mut spans = vec![pad(1 + layout.marker + spacing + layout.note + spacing)];
        // Table columns after marker/note: section columns by index, with
        // the item column (and any synthetic column) as `None`.
        let mut table_columns: Vec<Option<usize>> = (0..layout.columns.len()).map(Some).collect();
        table_columns.insert(item_column, None);
        table_columns.resize(widths.len() - 2, None);
        for (position, (column, &width)) in table_columns.iter().zip(&widths[2..]).enumerate() {
            if position > 0 {
                spans.push(pad(spacing));
            }
            let Some(col_idx) = column.filter(|&i| has_summary(&layout.columns[i])) else {
                spans.push(pad(width));
                continue;
            };
            let spec = &layout.columns[col_idx];
            let label = match aggregates[col_idx]
                .as_ref()
                .and_then(|agg| agg.value_for(spec.summary_fn))
            {
                Some(v) => format!(
                    "{}={}",
                    spec.summary_fn.label(),
                    format_numeric_cell(Some(v), spec.numeric_format.as_ref()).trim(),
                ),
                None => format!("{}=-", spec.summary_fn.label()),
            };
            let display = if label.len() > width {
                label[..width].to_string()
            } else {
                format!("{:>width$}", label, width = width)
            };
            spans.push(Span::styled(display, summary_style));
        }
        // Fill remaining width with reversed background.
        spans.push(pad(1));
        Some(Line::from(spans))
    }

    /// Table for a section without configured columns: marker, note, item,
    /// When, and All Categories.
    fn legacy_slot_table(
        &self,
        slot_index: usize,
        slot: &Slot,
        inner_width: u16,
        category_names: &HashMap<CategoryId, String>,
        multi_line: bool,
    ) -> SlotTable {
        let is_selected_slot = slot_index == self.slot_index;
        let w = board_column_widths(inner_width);
        let widths = vec![w.marker, w.note, w.item, w.when, w.categories];
        let offsets = board_column_offsets(&widths, BOARD_TABLE_COLUMN_SPACING as usize);
        let segments = vec![
            InlineBorderSegment {
                start: offsets[3],
                width: w.when,
                text: "When".to_string(),
                priority: 3,
                active: is_selected_slot && self.column_index == 1,
            },
            InlineBorderSegment {
                start: offsets[4],
                width: w.categories,
                text: "All Categories".to_string(),
                priority: 4,
                active: is_selected_slot && self.column_index == 2,
            },
        ];
        let rows = if slot.items.is_empty() {
            vec![self.empty_board_row(slot_index, widths.len(), 2)]
        } else {
            slot.items
                .iter()
                .enumerate()
                .map(|(item_index, item)| {
                    let focused = is_selected_slot && item_index == self.item_index;
                    let marked = self.is_item_selected(item.id);
                    let when = item
                        .when_date
                        .map(|dt| dt.date().to_string())
                        .unwrap_or_else(|| "-".to_string());
                    let texts = vec![
                        board_row_marker(focused, marked),
                        self.item_glyphs(item),
                        fit_board_cell(&board_item_label(item), w.item, multi_line),
                        truncate_board_cell(&when, w.when),
                        self.all_categories_cell(item, category_names, w.categories, multi_line),
                    ];
                    board_row(texts, multi_line, focused, marked, None)
                })
                .collect()
        };
        SlotTable {
            widths,
            segments,
            rows,
            summary: None,
        }
    }

    fn render_horizontal_board_lanes(
        &self,
        frame: &mut ratatui::Frame<'_>,
        columns: &[Rect],
        category_display_names: &HashMap<CategoryId, String>,
        today_slot: Option<usize>,
        collapse_empty: bool,
    ) {
        for (slot_index, slot) in self.slots.iter().enumerate() {
            let slot_area = columns[slot_index];
            // Skip hidden slots (zero-width rect).
            if slot_area.width == 0 {
                continue;
            }
            // Collapsed empty lane: render a thin vertical border.
            if slot.items.is_empty() && collapse_empty {
                let color = self.slot_color(slot_index, today_slot, Color::DarkGray);
                frame.render_widget(
                    Block::new().borders(Borders::LEFT).border_style(fg(color)),
                    slot_area,
                );
                continue;
            }
            let block = self.board_section_block(
                self.slot_title(slot_index, slot),
                self.slot_color(slot_index, today_slot, Color::Blue),
            );
            let inner = block.inner(slot_area);

            if slot.items.is_empty() {
                let [first, second] = self.empty_slot_message(
                    slot_index,
                    ["empty board", "n:add item  v:views  q:quit"],
                    ["no matches", "Esc:clear filter"],
                    ["empty lane", "n:add item"],
                );
                frame.render_widget(block, slot_area);
                let top_padding = inner.height.saturating_sub(2) / 2;
                let centered_area = Rect {
                    y: inner.y.saturating_add(top_padding),
                    height: 2.min(inner.height),
                    ..inner
                };
                frame.render_widget(
                    Paragraph::new(vec![muted_line(first), muted_line(second)])
                        .alignment(ratatui::layout::Alignment::Center),
                    centered_area,
                );
                continue;
            }

            let multi_line =
                self.effective_board_display_mode_for_slot(slot) == BoardDisplayMode::MultiLine;
            let card_width = inner.width.saturating_sub(2) as usize;
            let title_width = card_width.saturating_sub(1).max(1);
            let meta_width = card_width.saturating_sub(3).max(1);
            let is_selected_slot = slot_index == self.slot_index;
            let (cards, card_heights): (Vec<ListItem<'_>>, Vec<usize>) = slot
                .items
                .iter()
                .enumerate()
                .map(|(item_index, item)| {
                    let is_focused_item = is_selected_slot && item_index == self.item_index;
                    let is_marked_selected = self.is_item_selected(item.id);
                    let marker_prefix = if is_marked_selected && !is_focused_item {
                        "+ "
                    } else {
                        ""
                    };
                    let label = format!("{marker_prefix}{}", board_item_label(item));
                    let glyphs = self.item_glyphs(item);
                    let lines = if multi_line {
                        let meta = self.card_meta(item, glyphs, meta_width, category_display_names);
                        let mut lines: Vec<Line<'_>> =
                            wrap_text_for_board_cell_clamped(&label, title_width, 2)
                                .into_iter()
                                .map(|line| Line::from(format!(" {line}")))
                                .collect();
                        lines.push(muted_line(format!("   {meta}")));
                        if item_index + 1 < slot.items.len() {
                            lines.push(muted_line(format!(" {}", "-".repeat(title_width))));
                        }
                        lines
                    } else if glyphs.is_empty() {
                        vec![Line::from(truncate_board_cell(&label, title_width))]
                    } else {
                        let glyph_prefix = format!("{glyphs} ");
                        let reserved_glyph_width = glyph_prefix.chars().count();
                        vec![Line::from(if title_width > reserved_glyph_width {
                            format!(
                                "{glyph_prefix}{}",
                                truncate_board_cell(&label, title_width - reserved_glyph_width)
                            )
                        } else {
                            truncate_board_cell(&glyph_prefix, title_width)
                        })]
                    };
                    let height = lines.len().max(1);
                    let mut card = ListItem::new(lines);
                    if !is_focused_item && is_marked_selected {
                        card = card.style(marked_board_row_style());
                    }
                    (card, height)
                })
                .unzip();

            let selected_row = is_selected_slot.then(|| self.item_index.min(cards.len() - 1));
            let mut list_state = ListState::default().with_selected(selected_row);
            *list_state.offset_mut() =
                self.slot_scroll_offset(slot_index, cards.len(), |remembered| {
                    Self::stable_variable_height_list_offset(
                        slot_area,
                        &card_heights,
                        selected_row,
                        remembered,
                    )
                });
            self.remember_slot_scroll_offset(slot_index, list_state.offset());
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

    /// Muted meta line of a multi-line lane card: due date, glyphs, and
    /// category count.
    fn card_meta(
        &self,
        item: &Item,
        glyphs: String,
        width: usize,
        category_display_names: &HashMap<CategoryId, String>,
    ) -> String {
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
        if !glyphs.is_empty() {
            meta_parts.push(glyphs);
        }
        if category_count > 0 {
            let noun = if category_count == 1 {
                "category"
            } else {
                "categories"
            };
            meta_parts.push(format!("{category_count} {noun}"));
        }
        truncate_board_cell(&meta_parts.join("  "), width)
    }
}
