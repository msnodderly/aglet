//! Draws one item, in the side pane or full screen (`modes/item_pane.rs`).

use super::*;
use crate::modes::item_pane::{FieldEdit, PaneField};

/// Narrowest main area that fits the board and the pane side by side.
const BESIDE_MIN_WIDTH: u16 = 100;
/// Widest line of text in the full screen layout.
const FULL_SCREEN_TEXT_WIDTH: u16 = 100;
const MATCH_ROWS: usize = 8;

/// Where the board and the side pane go.
pub(crate) struct MainSplit {
    pub(crate) board: Rect,
    pub(crate) pane: Option<Rect>,
    /// The pane is to the right of the board, so the board gives up columns.
    pub(crate) beside: bool,
}

/// One `label value` property of an item.
struct Property {
    label: String,
    value: Vec<Span<'static>>,
}

impl Property {
    fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: vec![Span::raw(value.into())],
        }
    }

    fn width(&self) -> usize {
        let value: usize = self
            .value
            .iter()
            .map(|span| span.content.chars().count())
            .sum();
        self.label.chars().count() + 1 + value
    }
}

/// `text` wrapped to `width` line by line, keeping each line's indent.
fn wrap_note(text: &str, width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let indent: String = line.chars().take_while(|ch| ch.is_whitespace()).collect();
        let room = width.saturating_sub(indent.chars().count()).max(1);
        for wrapped in wrap_text_for_board_cell(line.trim_start(), room) {
            lines.push(Line::from(format!("{indent}{wrapped}")));
        }
    }
    lines
}

/// The text being typed with its cursor, clipped to `width`.
fn typed_spans(edit: &FieldEdit, width: usize) -> Vec<Span<'static>> {
    if edit.replace_on_type {
        let selected = Style::new().fg(Color::Black).bg(Color::White);
        return vec![Span::styled(edit.buffer.text().to_string(), selected)];
    }
    let (text, cursor) = clip_text_for_row(
        edit.buffer.text(),
        edit.buffer.cursor(),
        width.saturating_sub(1),
        true,
    );
    let style = Style::default();
    inline_edit_spans("", &text, cursor, style, style)
}

impl App {
    /// The full screen layout has replaced the board, also behind the help
    /// and done popups opened from it.
    pub(crate) fn item_open_full_screen(&self) -> bool {
        self.item_pane.as_ref().is_some_and(|pane| pane.full_screen)
    }

    /// The side pane is shown while `p` has it on, and during an edit.
    fn side_pane_visible(&self) -> bool {
        self.show_pane || self.item_pane.is_some()
    }

    /// The side pane goes beside the board when there is room, and under it on
    /// a narrow terminal or with horizontal lanes.
    pub(crate) fn split_main_area(&self, area: Rect) -> MainSplit {
        if !self.side_pane_visible() {
            return MainSplit {
                board: area,
                pane: None,
                beside: false,
            };
        }
        if area.width >= BESIDE_MIN_WIDTH && !self.is_horizontal_section_flow() {
            let pane_width = (area.width * 45 / 100).min(72);
            let [board, pane] =
                Layout::horizontal([Constraint::Min(1), Constraint::Length(pane_width)])
                    .areas(area);
            return MainSplit {
                board,
                pane: Some(pane),
                beside: true,
            };
        }
        let [board, pane] =
            Layout::vertical([Constraint::Percentage(60), Constraint::Percentage(40)]).areas(area);
        MainSplit {
            board,
            pane: Some(pane),
            beside: false,
        }
    }

    pub(crate) fn render_side_pane(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        beside: bool,
    ) {
        let edge = if beside { Borders::LEFT } else { Borders::TOP };
        let block = Block::new().borders(edge).border_style(MUTED);
        let mut inner = block.inner(area);
        frame.render_widget(block, area);
        inner.x += 1;
        inner.width = inner.width.saturating_sub(1);
        self.render_item(frame, inner, false);
    }

    /// `"open | text"` / `"done | text"` rows for linked items, sorted by text.
    fn item_link_labels(&self, ids: &[ItemId]) -> Vec<String> {
        let mut rows: Vec<(String, String)> = ids
            .iter()
            .map(|id| match self.item_by_id(*id) {
                Some(item) => (
                    item.text.to_ascii_lowercase(),
                    format!("{} | {}", item.status_label(), item.text),
                ),
                None => (id.to_string(), format!("missing | {id}")),
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows.into_iter().map(|(_, label)| label).collect()
    }

    pub(crate) fn render_item_full_screen(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let area = Rect {
            x: area.x + 1,
            width: area.width.saturating_sub(2).min(FULL_SCREEN_TEXT_WIDTH),
            ..area
        };
        self.render_item(frame, area, true);
    }

    fn render_item(&self, frame: &mut ratatui::Frame<'_>, area: Rect, full_screen: bool) {
        self.pane_scroll_max.set(0);
        if area.is_empty() {
            return;
        }
        let Some(item) = self.pane_item() else {
            frame.render_widget(Paragraph::new(muted_line("No item selected")), area);
            return;
        };
        // The last column is kept for the scrollbar.
        let text_area = Rect {
            width: area.width.saturating_sub(1),
            ..area
        };
        let width = text_area.width as usize;
        let edit = self.pane_edit();
        if self.pane_info && edit.is_none() {
            self.render_item_lines(frame, area, self.item_info_lines(item, width), None);
            return;
        }
        let mut lines = self.item_head_lines(item, edit, width, full_screen);

        if let Some(edit) = edit.filter(|edit| edit.field == PaneField::Note) {
            let head_height = (lines.len() as u16).min(area.height / 2);
            let [head_area, note_area] =
                Layout::vertical([Constraint::Length(head_height), Constraint::Min(1)])
                    .areas(text_area);
            frame.render_widget(Paragraph::new(lines), head_area);
            render_text_input(frame, note_area, edit, Style::default());
            return;
        }

        match item.note.as_deref() {
            Some(note) if !note.trim().is_empty() => lines.extend(wrap_note(note, width)),
            _ if self.adding_item() => {}
            _ if edit.is_some() => lines.push(muted_line("No note")),
            _ => lines.push(muted_line("No note. o to write one")),
        }
        lines.extend(self.item_tail_lines(item, width, full_screen));

        let mut lines_area = area;
        if let Some(edit) = edit.filter(|edit| edit.field == PaneField::Title) {
            let rows = edit.buffer.wrapped_rows(text_area.width);
            let rows = rows.clamp(1, (area.height / 2).max(1));
            let title_area = Rect {
                height: rows,
                ..text_area
            };
            if edit.buffer.text().is_empty() {
                frame.render_widget(Paragraph::new(muted_line("  Title")), title_area);
                let cursor = Rect {
                    width: 1,
                    ..title_area
                };
                render_text_input(frame, cursor, edit, TITLE);
            } else {
                render_text_input(frame, title_area, edit, TITLE);
            }
            lines_area.y += rows;
            lines_area.height -= rows;
        }
        self.render_item_lines(frame, lines_area, lines, edit);
    }

    /// Draws `lines` in `area`, scrolled unless a field is being edited: the
    /// fields are at the top. The last column is for the scrollbar.
    fn render_item_lines(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        lines: Vec<Line<'_>>,
        edit: Option<&FieldEdit>,
    ) {
        let text_area = Rect {
            width: area.width.saturating_sub(1),
            ..area
        };
        let height = area.height as usize;
        let total = lines.len();
        self.pane_scroll_max.set(total.saturating_sub(height));
        let offset = if edit.is_some() {
            0
        } else {
            self.pane_scroll_offset()
        };
        let shown: Vec<Line<'_>> = lines.into_iter().skip(offset).take(height).collect();
        frame.render_widget(Paragraph::new(shown), text_area);
        if total > height {
            Self::render_vertical_scrollbar(frame, area, total, offset);
        }
    }

    /// Title and properties, up to the blank line above the note. A title
    /// being edited is left out: it is drawn as a text input above these.
    fn item_head_lines(
        &self,
        item: &Item,
        edit: Option<&FieldEdit>,
        width: usize,
        full_screen: bool,
    ) -> Vec<Line<'static>> {
        let editing = |field| edit.filter(|edit| edit.field == field);
        let mut lines: Vec<Line<'static>> = match editing(PaneField::Title) {
            Some(_) => Vec::new(),
            None => title_lines(item, width),
        };
        if !full_screen {
            lines.push(Line::default());
        }

        let properties = self.item_properties(item);
        let label_width = properties
            .iter()
            .map(|property| property.label.chars().count())
            .fold("When".len(), usize::max)
            .min(width / 3);
        // Values start here in the side pane; full screen packs them instead.
        let value_column = if full_screen { 0 } else { label_width + 2 };

        let when_edit = editing(PaneField::When);
        let when = Property {
            label: "When".to_string(),
            value: match when_edit {
                Some(edit) => {
                    typed_spans(edit, width.saturating_sub(value_column.max("When ".len())))
                }
                None => vec![Span::raw(when_text(item))],
            },
        };
        let feedback = when_edit.and_then(when_feedback);
        if full_screen {
            // An edited date gets its own line, with the feedback under it.
            let mut rest = properties;
            if when_edit.is_some() {
                lines.extend(packed_property_lines(vec![when], width));
                lines.extend(feedback);
            } else {
                rest.insert(0, when);
            }
            lines.extend(packed_property_lines(rest, width));
        } else {
            lines.push(property_row(when, label_width));
            lines.extend(feedback.map(|line| {
                let mut spans = vec![Span::raw(" ".repeat(value_column))];
                spans.extend(line.spans);
                Line::from(spans)
            }));
            for property in properties {
                lines.push(property_row(property, label_width));
            }
        }
        if let Some(edit) = editing(PaneField::Categories) {
            lines.extend(self.category_input_lines(edit, width, value_column));
        }
        lines.push(Line::default());
        lines
    }

    /// Done state, one entry per category parent, numbers, and suggestions,
    /// in category order.
    fn item_properties(&self, item: &Item) -> Vec<Property> {
        let mut properties = Vec::new();
        if item.is_done {
            let date = item.done_date.map(aglet_core::dates::format_human_datetime);
            properties.push(Property::new("Done", date.unwrap_or("yes".to_string())));
        }
        let shown = aglet_core::query::display_category_ids(item, &self.categories);
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        let assigned = self
            .category_rows
            .iter()
            .filter(|row| shown.contains(&row.id))
            .filter_map(|row| self.category_by_id(row.id));
        for category in assigned {
            let (label, value) = if category.value_kind == CategoryValueKind::Numeric {
                let value = item.assignments[&category.id].numeric_value;
                let text = format_numeric_cell(value, category.numeric_format.as_ref());
                (category.name.clone(), text)
            } else if let Some(date) = item.assignments[&category.id].date_value {
                (
                    category.name.clone(),
                    aglet_core::dates::format_human_datetime(date),
                )
            } else {
                let parent = category.parent.and_then(|id| self.category_name(id));
                let label = parent.unwrap_or("Categories").to_string();
                (label, category.name.clone())
            };
            match groups.iter_mut().find(|(existing, _)| *existing == label) {
                Some((_, values)) => values.push(value),
                None => groups.push((label, vec![value])),
            }
        }
        properties.extend(
            groups
                .into_iter()
                .map(|(label, values)| Property::new(label, values.join(", "))),
        );
        let pending = self.pending_suggestion_count_for_item(item.id);
        if pending > 0 {
            properties.push(Property::new(
                "Suggested",
                format!("{pending}, C to review"),
            ));
        }
        properties
    }

    /// The category input and its matches, windowed around the highlighted one.
    fn category_input_lines(
        &self,
        edit: &FieldEdit,
        width: usize,
        value_column: usize,
    ) -> Vec<Line<'static>> {
        let prompt = format!("{:<value_column$}", "Category ");
        let typed = typed_spans(edit, width.saturating_sub(prompt.len()));
        let mut input = vec![Span::styled(prompt, MUTED)];
        input.extend(typed);
        let mut lines = vec![Line::from(input)];
        let matches = self.pane_category_matches();
        let first = edit
            .match_index
            .map_or(0, |index| (index + 1).saturating_sub(MATCH_ROWS));
        let name_width = matches
            .iter()
            .skip(first)
            .take(MATCH_ROWS)
            .map(|m| m.name.chars().count())
            .max()
            .unwrap_or(0)
            .min(width / 2);
        for (index, row) in matches.iter().enumerate().skip(first).take(MATCH_ROWS) {
            let name = truncate_board_cell(&row.name, name_width);
            let selected = edit.match_index == Some(index);
            let detail_style = if selected { SELECTED_BOLD } else { MUTED };
            let text = format!("{}{name:<name_width$}  ", row_marker(selected));
            lines.push(Line::from(vec![
                Span::styled(text, row_style(selected)),
                Span::styled(row.detail.clone(), detail_style),
            ]));
        }
        if matches.len() > first + MATCH_ROWS {
            let more = matches.len() - first - MATCH_ROWS;
            lines.push(muted_line(format!("  {more} more")));
        }
        lines
    }

    /// The `i` view: id, times, and why the item has each category.
    fn item_info_lines(&self, item: &Item, width: usize) -> Vec<Line<'static>> {
        let time = |at: Timestamp| aglet_core::dates::format_human_timestamp(at, Timestamp::now());
        let mut lines = title_lines(item, width);
        lines.push(Line::default());
        for property in [
            Property::new("ID", item.id.to_string()),
            Property::new("Created", time(item.created_at)),
            Property::new("Modified", time(item.modified_at)),
        ] {
            lines.push(property_row(property, "Modified".len()));
        }
        lines.push(Line::default());
        let bold = Style::new().add_modifier(Modifier::BOLD);
        lines.push(Line::from(Span::styled("Why it has its categories", bold)));
        let rows = self.inspect_assignment_rows_for_item(item);
        if rows.is_empty() {
            lines.push(muted_line("No categories"));
        }
        for row in rows {
            lines.push(Line::from(row.category_name));
            let source = format!("({}, {})", row.source_label, row.origin_label);
            let why = match row.explanation_label {
                Some(explanation) => format!("{explanation} {source}"),
                None => source,
            };
            for wrapped in wrap_text_for_board_cell(&why, width.saturating_sub(2).max(1)) {
                lines.push(muted_line(format!("  {wrapped}")));
            }
        }
        if let Some(vetoed) = self.vetoes_by_item.get(&item.id).filter(|v| !v.is_empty()) {
            let name = |id: &CategoryId| self.category_name(*id).map(str::to_string);
            let mut names: Vec<String> = vetoed.iter().filter_map(name).collect();
            names.sort();
            lines.push(Line::default());
            let text = format!("Never assigned automatically: {}", names.join(", "));
            for wrapped in wrap_text_for_board_cell(&text, width) {
                lines.push(Line::from(wrapped));
            }
        }
        lines
    }

    /// Linked items, and in full screen the creation time.
    fn item_tail_lines(&self, item: &Item, width: usize, full_screen: bool) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        if let Some(links) = self.item_links_by_item_id.get(&item.id) {
            for (label, ids) in [
                ("Blocked by", &links.depends_on),
                ("Blocks", &links.blocks),
                ("Related", &links.related),
            ] {
                for row in self.item_link_labels(ids) {
                    let room = width.saturating_sub(12);
                    lines.push(Line::from(vec![
                        Span::styled(format!("{label:<12}"), MUTED),
                        Span::raw(truncate_board_cell(&row, room)),
                    ]));
                }
            }
        }
        if full_screen {
            let created =
                aglet_core::dates::format_human_timestamp(item.created_at, Timestamp::now());
            lines.push(muted_line(format!("{:<12}{created}", "Created")));
        }
        if !lines.is_empty() {
            lines.insert(0, Line::default());
        }
        lines
    }
}

const TITLE: Style = Style::new().add_modifier(Modifier::BOLD);

fn title_lines(item: &Item, width: usize) -> Vec<Line<'static>> {
    wrap_text_for_board_cell(&item.text, width)
        .into_iter()
        .map(|line| Line::from(Span::styled(line, TITLE)))
        .collect()
}

/// The text being typed, wrapped, with its cursor and selection.
fn render_text_input(frame: &mut ratatui::Frame<'_>, area: Rect, edit: &FieldEdit, style: Style) {
    let mut input = edit.buffer.widget().clone();
    input.set_style(style);
    input.set_cursor_line_style(style);
    input.set_cursor_style(Style::new().fg(Color::Black).bg(Color::White));
    frame.render_widget(&input, area);
}

fn when_text(item: &Item) -> String {
    let Some(date) = item.when_date else {
        return "none".to_string();
    };
    let mut text = format!(
        "{} {}",
        date.strftime("%a"),
        aglet_core::dates::format_human_datetime(date)
    );
    if let Some(rule) = &item.recurrence_rule {
        text.push_str(&format!("  \u{21BB} {}", rule.display()));
    }
    text
}

/// What the typed date means, or that it is not one yet.
fn when_feedback(edit: &FieldEdit) -> Option<Line<'static>> {
    if edit.replace_on_type {
        return None;
    }
    let (text, color) = match App::parse_when_datetime_input(edit.buffer.text()) {
        Ok(None) => ("no date".to_string(), Color::Green),
        Ok(Some((date, rule))) => {
            let mut text = format!(
                "{} {}",
                date.strftime("%A"),
                aglet_core::dates::format_human_datetime(date)
            );
            if let Some(rule) = rule {
                text.push_str(&format!("  \u{21BB} {}", rule.display()));
            }
            (text, Color::Green)
        }
        Err(_) => ("not a date yet".to_string(), Color::Yellow),
    };
    Some(Line::from(Span::styled(text, fg(color))))
}

fn property_row(property: Property, label_width: usize) -> Line<'static> {
    let label = truncate_board_cell(&property.label, label_width);
    let mut spans = vec![Span::styled(format!("{label:<label_width$}  "), MUTED)];
    spans.extend(property.value);
    Line::from(spans)
}

/// Properties side by side, three spaces apart, on as many lines as needed.
fn packed_property_lines(properties: Vec<Property>, width: usize) -> Vec<Line<'static>> {
    const GAP: usize = 3;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut used = 0;
    for property in properties {
        let property_width = property.width();
        if lines.is_empty() || used + GAP + property_width > width {
            lines.push(Line::default());
            used = 0;
        }
        let Some(line) = lines.last_mut() else {
            continue;
        };
        if used > 0 {
            line.push_span(Span::raw(" ".repeat(GAP)));
            used += GAP;
        }
        line.push_span(Span::styled(format!("{} ", property.label), MUTED));
        for span in property.value {
            line.push_span(span);
        }
        used += property_width;
    }
    lines
}
