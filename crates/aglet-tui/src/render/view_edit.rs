use super::*;
use crate::modes::view_edit::{SettingsField, SETTINGS_COLUMNS};
use aglet_core::query::ViewSectionResult;

const FOCUSED_BORDER: Color = Color::Cyan;
const INACTIVE_BORDER: Color = Color::Rgb(60, 70, 90);
/// Visible mid-gray for dimmed text.
const DIM: Color = Color::Rgb(110, 118, 138);
/// Inline help under the section layout and date range fields.
const HELP: Style = fg(Color::Rgb(170, 178, 198));
/// Label column width in the details pane.
const PAD: usize = 26;
/// Label column width in the compact view settings pane.
const SETTINGS_PAD: usize = 22;
const RULE: &str = "  ─────────────────────────────────────────";

fn border(focused: bool) -> Color {
    if focused {
        FOCUSED_BORDER
    } else {
        INACTIVE_BORDER
    }
}

/// Pane block titled `"> X "` when focused and `" X "` otherwise.
fn pane_block<'a>(label: &str, focused: bool) -> Block<'a> {
    titled_block(
        format!("{} {label} ", if focused { ">" } else { "" }),
        border(focused),
    )
}

/// Glyph, label, and color for a criterion mode.
fn criterion_mode_display(mode: CriterionMode) -> (&'static str, &'static str, Color) {
    match mode {
        CriterionMode::And => ("+", "Require", Color::Green),
        CriterionMode::Not => ("-", "Exclude", Color::Red),
        CriterionMode::Or => ("*", "Or", Color::Yellow),
    }
}

fn display_mode_label(mode: BoardDisplayMode) -> &'static str {
    match mode {
        BoardDisplayMode::SingleLine => "single-line",
        BoardDisplayMode::MultiLine => "multi-line",
    }
}

fn category_name(names: &HashMap<CategoryId, String>, id: &CategoryId) -> String {
    names
        .get(id)
        .cloned()
        .unwrap_or_else(|| "(deleted)".to_string())
}

/// `"Require: Work"`-style text for each criterion, in query order.
fn criteria_lines(
    query: &Query,
    names: &HashMap<CategoryId, String>,
) -> Vec<(CriterionMode, String)> {
    query
        .criteria
        .iter()
        .map(|criterion| {
            let (_, label, _) = criterion_mode_display(criterion.mode);
            let name = category_name(names, &criterion.category_id);
            (criterion.mode, format!("{label}: {name}"))
        })
        .collect()
}

/// Sorted category names, or `(none)` for an empty set.
fn category_set_summary(set: &HashSet<CategoryId>, names: &HashMap<CategoryId, String>) -> String {
    if set.is_empty() {
        return "(none)".to_string();
    }
    let mut names: Vec<String> = set.iter().map(|id| category_name(names, id)).collect();
    names.sort_by_key(|s| s.to_ascii_lowercase());
    names.join(", ")
}

/// Bucket labels in canonical order, or `empty` for an empty set.
fn bucket_summary(set: &HashSet<WhenBucket>, empty: &str) -> String {
    if set.is_empty() {
        return empty.to_string();
    }
    when_bucket_options()
        .iter()
        .filter(|bucket| set.contains(*bucket))
        .map(|bucket| when_bucket_label(*bucket))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Items in a resolved section, counting generated subsections when present.
fn resolved_item_count(section: &ViewSectionResult) -> usize {
    if section.subsections.is_empty() {
        section.items.len()
    } else {
        section.subsections.iter().map(|s| s.items.len()).sum()
    }
}

/// `"{marker}{label:<pad}{value}"`, highlighted and marked when `selected`.
fn field_row(label: &str, value: &str, pad: usize, selected: bool) -> ListItem<'static> {
    ListItem::new(Line::from(format!(
        "{}{label:<pad$}{value}",
        row_marker(selected)
    )))
    .style(row_style(selected))
}

/// Field row whose value is being edited inline after `arrow`.
fn inline_field_row(
    label: &str,
    pad: usize,
    arrow: &str,
    buf: &text_buffer::TextBuffer,
    marked: bool,
    style: Style,
) -> ListItem<'static> {
    let prefix = format!("{}{label:<pad$}{arrow}", row_marker(marked));
    ListItem::new(Line::from(inline_edit_spans(
        &prefix,
        buf.text(),
        buf.cursor(),
        style,
        style,
    )))
    .style(style)
}

/// Places the terminal cursor `cursor` columns into text that starts `prefix`
/// columns into row `line` of a bordered list, when that row is visible.
fn set_list_cursor(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    offset: usize,
    line: usize,
    prefix: usize,
    cursor: usize,
) {
    if line < offset {
        return;
    }
    let y = area.y + 1 + (line - offset) as u16;
    if y < area.y + area.height.saturating_sub(1) {
        let x = area.x + 1 + prefix as u16 + cursor as u16;
        let max_x = area.x + area.width.saturating_sub(2);
        frame.set_cursor_position((x.min(max_x), y));
    }
}

/// List rows plus the last row marked selected (the scroll and cursor target).
#[derive(Default)]
struct Rows {
    items: Vec<ListItem<'static>>,
    selected: Option<usize>,
}

impl Rows {
    fn push(&mut self, item: ListItem<'static>, selected: bool) {
        if selected {
            self.selected = Some(self.items.len());
        }
        self.items.push(item);
    }

    /// A row styled and marked as selected when `selected`.
    fn row(&mut self, line: impl Into<Line<'static>>, selected: bool) {
        self.push(
            ListItem::new(line.into()).style(row_style(selected)),
            selected,
        );
    }

    fn text(&mut self, line: impl Into<Line<'static>>) {
        self.items.push(ListItem::new(line.into()));
    }

    fn field(&mut self, label: &str, value: &str, selected: bool) {
        self.push(field_row(label, value, PAD, selected), selected);
    }

    fn rule(&mut self) {
        self.text(Span::styled(RULE, fg(DIM)));
    }

    /// Renders a bordered list scrolled to the selected row, with a scrollbar.
    /// Returns the scroll offset.
    fn render(self, frame: &mut ratatui::Frame<'_>, area: Rect, block: Block<'static>) -> usize {
        let content_len = self.items.len();
        let mut list_state = App::list_state_for(area, self.selected);
        frame.render_stateful_widget(List::new(self.items).block(block), area, &mut list_state);
        App::render_vertical_scrollbar(frame, area, content_len, list_state.offset());
        list_state.offset()
    }
}

/// Value text for a view settings field. `compact` is the two-column
/// settings pane, which shows `Show unmatched` without the label.
fn settings_value(state: &ViewEditState, field: SettingsField, compact: bool) -> String {
    let draft = &state.draft;
    match field {
        SettingsField::Name => draft.name.clone(),
        SettingsField::ViewType => {
            let kind = if draft.datebook_config.is_some() {
                "Datebook"
            } else {
                "Board"
            };
            if state.is_new_view {
                kind.to_string()
            } else {
                format!("{kind} (locked)")
            }
        }
        SettingsField::Criteria => String::new(),
        SettingsField::DateInclude => bucket_summary(&draft.criteria.virtual_include, "(all)"),
        SettingsField::DateExclude => bucket_summary(&draft.criteria.virtual_exclude, "(none)"),
        SettingsField::DisplayMode => display_mode_label(draft.board_display_mode).to_string(),
        SettingsField::SectionFlow => match draft.section_flow {
            SectionFlow::Vertical => "vertical (stacked lanes)".to_string(),
            SectionFlow::Horizontal => "horizontal (kanban lanes)".to_string(),
        },
        SettingsField::EmptySections => draft.empty_sections.label().to_string(),
        SettingsField::Aliases => {
            let count = draft
                .category_aliases
                .values()
                .filter(|alias| !alias.trim().is_empty())
                .count();
            if count == 0 {
                "(none)".to_string()
            } else {
                format!("{count} configured")
            }
        }
        SettingsField::ShowUnmatched => match (draft.show_unmatched, compact) {
            (false, _) => "hidden".to_string(),
            (true, true) => "shown".to_string(),
            (true, false) => format!("yes, as \"{}\"", draft.unmatched_label),
        },
        SettingsField::HideDependent => if draft.hide_dependent_items {
            "yes"
        } else {
            "no"
        }
        .to_string(),
        SettingsField::UnmatchedLabel => format!("\"{}\"", draft.unmatched_label),
    }
}

/// Whether a settings field shows as selected while its pane is `focused`.
/// The panes differ in how a name edit and the Criteria row interact with the
/// Name/View type focus flags.
fn settings_field_selected(
    state: &ViewEditState,
    field: SettingsField,
    focused: bool,
    compact: bool,
) -> bool {
    let editing_name = matches!(state.inline_input, Some(ViewEditInlineInput::ViewName));
    match field {
        SettingsField::Name => {
            focused && state.name_focused || editing_name && (focused || !compact)
        }
        SettingsField::ViewType => focused && state.view_type_focused && (compact || !editing_name),
        SettingsField::Criteria => {
            focused
                && state.region == ViewEditRegion::Criteria
                && (!compact || !state.name_focused && !state.view_type_focused)
        }
        _ => {
            focused
                && state.region == ViewEditRegion::Unmatched
                && field.unmatched_index() == Some(state.unmatched_field_index)
        }
    }
}

/// Whether a rule (details pane) or blank line (compact pane) precedes `field`.
/// The compact pane splits columns at Display mode instead.
fn starts_settings_group(field: SettingsField, compact: bool) -> bool {
    match field {
        SettingsField::Criteria | SettingsField::DateInclude => true,
        SettingsField::DisplayMode | SettingsField::ShowUnmatched => !compact,
        _ => false,
    }
}

impl App {
    /// Pushes the rows for view settings `fields`, in the compact settings
    /// pane or the details pane.
    fn push_settings_rows(
        &self,
        rows: &mut Rows,
        state: &ViewEditState,
        fields: &[SettingsField],
        focused: bool,
        compact: bool,
        names: &HashMap<CategoryId, String>,
    ) {
        let pad = if compact { SETTINGS_PAD } else { PAD };
        for &field in fields {
            if starts_settings_group(field, compact) {
                if compact {
                    rows.text("");
                } else {
                    rows.rule();
                }
            }
            let selected = settings_field_selected(state, field, focused, compact);
            let editing = match field {
                SettingsField::Name => {
                    matches!(state.inline_input, Some(ViewEditInlineInput::ViewName))
                }
                SettingsField::UnmatchedLabel => {
                    !compact
                        && matches!(
                            state.inline_input,
                            Some(ViewEditInlineInput::UnmatchedLabel)
                        )
                }
                _ => false,
            };
            if editing {
                let arrow = if compact { "< " } else { "◀ " };
                let item = inline_field_row(
                    field.label(),
                    pad,
                    arrow,
                    &state.inline_buf,
                    selected || !compact,
                    row_style(selected),
                );
                rows.push(item, selected);
            } else if field == SettingsField::Criteria {
                rows.text("  Filter criteria:");
                self.push_view_criteria_rows(rows, state, selected, compact, names);
            } else {
                let value = settings_value(state, field, compact);
                rows.push(field_row(field.label(), &value, pad, selected), selected);
            }
            if field == SettingsField::Aliases && !compact {
                // Configured aliases as display-only sub-rows.
                for (id, alias) in &state.draft.category_aliases {
                    if !alias.trim().is_empty() {
                        let name = names.get(id).map_or("?", String::as_str);
                        rows.text(Span::styled(
                            format!("      {name} \u{2192} {alias}"),
                            MUTED,
                        ));
                    }
                }
            }
        }
    }

    /// The view criteria: one summary row (compact) or one colored row per
    /// criterion (details).
    fn push_view_criteria_rows(
        &self,
        rows: &mut Rows,
        state: &ViewEditState,
        selected: bool,
        compact: bool,
        names: &HashMap<CategoryId, String>,
    ) {
        let lines = criteria_lines(&state.draft.criteria, names);
        if compact {
            let summary = if lines.is_empty() {
                "(no criteria - matches all items)".to_string()
            } else {
                let texts: Vec<String> = lines.into_iter().map(|(_, text)| text).collect();
                texts.join("; ")
            };
            rows.row(format!("{}{summary}", row_marker(selected)), selected);
        } else if lines.is_empty() {
            let line = format!(
                "{}  (no criteria — matches all items)",
                row_marker(selected)
            );
            rows.row(line, selected);
        } else {
            for (i, (mode, text)) in lines.into_iter().enumerate() {
                let is_selected = selected && i == state.criteria_index;
                let (_, _, color) = criterion_mode_display(mode);
                let line = Line::from(vec![
                    Span::raw(format!("{}  ", row_marker(is_selected))),
                    Span::styled(text, fg(if is_selected { Color::Black } else { color })),
                ]);
                rows.row(line, is_selected);
            }
        }
    }

    /// Detail rows for the selected section; fields are numbered by
    /// `section_details_field_index`.
    fn push_section_detail_rows(
        &self,
        rows: &mut Rows,
        state: &ViewEditState,
        section: &Section,
        focused: bool,
        names: &HashMap<CategoryId, String>,
    ) {
        let sel = |field: usize| {
            focused
                && state.region == ViewEditRegion::Sections
                && state.section_details_field_index == field
        };

        // ── Identity ──
        let editing_title = matches!(
            state.inline_input,
            Some(ViewEditInlineInput::SectionTitle { section_index, .. })
            if section_index == state.section_index
        );
        if editing_title {
            let item = inline_field_row(
                "Title",
                PAD,
                "◀ ",
                &state.inline_buf,
                true,
                row_style(sel(0)),
            );
            rows.push(item, sel(0));
        } else {
            rows.field("Title", &section.title, sel(0));
        }
        let criteria = criteria_lines(&section.criteria, names);
        if criteria.is_empty() {
            rows.field("Filter", "(none)", sel(1));
        } else {
            let mut spans = vec![Span::raw(format!(
                "{}{:<PAD$}",
                row_marker(sel(1)),
                "Filter"
            ))];
            for (idx, (mode, text)) in criteria.into_iter().enumerate() {
                if idx > 0 {
                    spans.push(Span::raw("; "));
                }
                let (_, _, color) = criterion_mode_display(mode);
                spans.push(Span::styled(
                    text,
                    fg(if sel(1) { Color::Black } else { color }),
                ));
            }
            rows.row(spans, sel(1));
        }
        rows.rule();

        // ── Display ──
        let columns = if section.columns.is_empty() {
            "(none)".to_string()
        } else {
            let names: Vec<String> = section
                .columns
                .iter()
                .map(|column| category_name(names, &column.heading))
                .collect();
            names.join(", ")
        };
        rows.field("Columns", &columns, sel(2));
        let mode = section
            .board_display_mode_override
            .map_or("(use view default)", display_mode_label);
        rows.field("Display mode", mode, sel(3));
        rows.rule();

        // ── Automation / Behavior ──
        let mut auto_assign = category_set_summary(&section.on_insert_assign, names);
        if auto_assign_outside_criteria(
            &section.on_insert_assign,
            &section.criteria,
            &self.categories,
        ) {
            auto_assign.push_str("  \u{26A0} not in section criteria");
        }
        rows.field("Auto-assign on add", &auto_assign, sel(4));
        let auto_unassign = category_set_summary(&section.on_remove_unassign, names);
        rows.field("Auto-unassign on remove", &auto_unassign, sel(5));
        let layout = self.view_edit_section_layout_value(section);
        rows.field("Section layout", &layout, sel(6));
        if sel(6) {
            for help in [
                "    Behavior:",
                "    - Flat: keeps one section",
                "    - Split: creates child lanes + \"(Other)\"",
                "    Requirements: single Include parent, no Exclude/Any/Text/Date filters.",
            ] {
                rows.text(Span::styled(help, HELP));
            }
        }

        // ── Date range (subset of view's date range) ──
        rows.rule();
        let include = bucket_summary(&section.criteria.virtual_include, "(inherit view)");
        rows.field("Date range (include)", &include, sel(7));
        let exclude = bucket_summary(&section.criteria.virtual_exclude, "(none)");
        rows.field("Date range (exclude)", &exclude, sel(8));
        if sel(7) || sel(8) {
            let view_range = bucket_summary(&state.draft.criteria.virtual_include, "any");
            rows.text(Span::styled(
                format!("    Section options limited to view range: {view_range}"),
                HELP,
            ));
        }
    }

    // -------------------------------------------------------------------------
    // ViewEdit (unified view editor)
    // -------------------------------------------------------------------------
    pub(crate) fn render_view_edit_screen(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let Some(state) = &self.view_edit_state else {
            return;
        };

        let view_settings_height = if area.height >= 28 {
            13
        } else if area.height >= 18 {
            9
        } else {
            0
        };
        let (view_settings_area, sections_root_area) = if view_settings_height > 0 {
            let [settings, rest] =
                Layout::vertical([Constraint::Length(view_settings_height), Constraint::Min(1)])
                    .areas(area);
            (Some(settings), rest)
        } else {
            (None, area)
        };

        let preview_three_column = state.preview_visible
            && sections_root_area.width >= 120
            && sections_root_area.height >= 12;
        let (sections_area, details_area, preview_area) = if preview_three_column {
            let [sections, details, preview] = Layout::horizontal([
                Constraint::Percentage(36),
                Constraint::Percentage(42),
                Constraint::Percentage(22),
            ])
            .areas(sections_root_area);
            (sections, details, Some(preview))
        } else {
            let [sections, right] =
                Layout::horizontal([Constraint::Percentage(42), Constraint::Percentage(58)])
                    .areas(sections_root_area);
            if state.preview_visible {
                let [details, preview] =
                    Layout::vertical([Constraint::Percentage(68), Constraint::Percentage(32)])
                        .areas(right);
                (sections, details, Some(preview))
            } else {
                (sections, right, None)
            }
        };

        let names = category_name_map(&self.categories);
        let datebook_mode = state.draft.datebook_config.is_some();
        let resolve = || {
            resolve_view(
                &state.draft,
                &self.all_items,
                &self.categories,
                jiff::Zoned::now().date(),
            )
        };

        if let Some(settings_area) = view_settings_area {
            let focused = state.pane_focus == ViewEditPaneFocus::Details
                && state.region != ViewEditRegion::Sections;
            frame.render_widget(pane_block("VIEW SETTINGS", focused), settings_area);
            let inner = inner_area(settings_area);
            if inner.width > 8 && inner.height > 0 {
                let columns =
                    Layout::horizontal([Constraint::Percentage(52), Constraint::Percentage(48)])
                        .split(inner);
                for (fields, column) in SETTINGS_COLUMNS.iter().zip(columns.iter()) {
                    let mut rows = Rows::default();
                    self.push_settings_rows(&mut rows, state, fields, focused, true, &names);
                    frame.render_widget(List::new(rows.items), *column);
                }
                let editing_name =
                    matches!(state.inline_input, Some(ViewEditInlineInput::ViewName));
                if editing_name && focused {
                    let text_start = columns[0].x + 2 + SETTINGS_PAD as u16 + 2;
                    let cursor_x = text_start + state.inline_buf.cursor() as u16;
                    let max_x = columns[0].x + columns[0].width.saturating_sub(1);
                    frame.set_cursor_position((cursor_x.min(max_x), columns[0].y));
                }
            }
        }

        // ── Details pane (row-based, view or selected section) ──────────────
        {
            let show_view_details = view_settings_area.is_none()
                && (state.region != ViewEditRegion::Sections
                    || state.sections_view_row_selected
                    || state.draft.sections.get(state.section_index).is_none());
            let focused = state.pane_focus == ViewEditPaneFocus::Details
                && (view_settings_area.is_none() || state.region == ViewEditRegion::Sections);
            let mut rows = Rows::default();
            if datebook_mode {
                let resolved = resolve();
                if resolved.sections.is_empty() {
                    rows.text("  (no generated periods)");
                }
                for (idx, section) in resolved.sections.iter().enumerate() {
                    let count = resolved_item_count(section);
                    let selected =
                        focused && idx == state.section_index.min(resolved.sections.len() - 1);
                    let line = format!(
                        "{}{:<24}{} item{}",
                        row_marker(selected),
                        section.title,
                        count,
                        if count == 1 { "" } else { "s" }
                    );
                    rows.row(line, selected);
                }
            } else {
                let section = state.draft.sections.get(state.section_index);
                // Context banner: full-width colored bar distinguishing view vs section.
                let banner = if show_view_details {
                    Span::styled(
                        format!(" VIEW: {} ", state.draft.name),
                        Style::new().fg(Color::Black).bg(Color::Cyan),
                    )
                } else {
                    Span::styled(
                        format!(" SECTION: {} ", section.map_or("?", |s| s.title.as_str())),
                        Style::new().fg(Color::Black).bg(Color::Green),
                    )
                };
                rows.text(banner);
                if show_view_details {
                    let fields = SETTINGS_COLUMNS.concat();
                    self.push_settings_rows(&mut rows, state, &fields, focused, false, &names);
                } else if let Some(section) = section {
                    self.push_section_detail_rows(&mut rows, state, section, focused, &names);
                } else {
                    rows.text("  No selection");
                }
            }

            let title = if datebook_mode {
                "GENERATED PERIODS"
            } else {
                "DETAILS"
            };
            let selected_line = rows.selected;
            let offset = rows.render(frame, details_area, pane_block(title, focused));
            // Position the terminal cursor on the active inline text input.
            if let (Some(_), Some(line)) = (&state.inline_input, selected_line) {
                let cursor = state.inline_buf.cursor();
                set_list_cursor(frame, details_area, offset, line, 2 + PAD + 2, cursor);
            }
        }

        // ── Sections region ──────────────────────────────────────────────────
        {
            let inline_editing_section = match state.inline_input {
                Some(ViewEditInlineInput::SectionTitle { section_index, .. }) => {
                    Some(section_index)
                }
                _ => None,
            };
            let filter_editing = matches!(
                state.inline_input,
                Some(ViewEditInlineInput::SectionsFilter)
            );
            let dirty_marker = if state.dirty { " *" } else { "" };
            let view_label = if datebook_mode {
                "DATEBOOK RULES".to_string()
            } else {
                format!("SECTIONS: {}", state.draft.name)
            };
            let filter = &state.sections_filter_buf;
            let title = if filter_editing {
                let prefix = format!(" {view_label}{dirty_marker}  /");
                let style = Style::default();
                Line::from(inline_edit_spans(
                    &prefix,
                    filter.text(),
                    filter.cursor(),
                    style,
                    style,
                ))
            } else if !filter.trimmed().is_empty() {
                Line::from(format!(" {view_label}{dirty_marker}  /{} ", filter.text()))
            } else {
                Line::from(format!(" {view_label}{dirty_marker} "))
            };
            let pane_focused = state.pane_focus == ViewEditPaneFocus::Sections;
            let query = filter.trimmed().to_ascii_lowercase();
            let visible: Vec<usize> = (0..state.draft.sections.len())
                .filter(|&i| {
                    state.draft.sections[i]
                        .title
                        .to_ascii_lowercase()
                        .contains(&query)
                })
                .collect();

            let mut rows = Rows::default();
            if let Some(config) = &state.draft.datebook_config {
                let fields = [
                    ("Period", config.period.label()),
                    ("Interval", config.interval.label()),
                    ("Anchor", config.anchor.label()),
                    ("Date source", config.date_source.label()),
                ];
                for (idx, (label, value)) in fields.into_iter().enumerate() {
                    let selected = pane_focused
                        && state.region == ViewEditRegion::Datebook
                        && state.datebook_field_index == idx;
                    let line = format!("{}{:<18}{}", row_marker(selected), label, value);
                    rows.row(line, selected);
                }
                rows.text("");
                rows.text(Span::styled("  Generated from item dates.", fg(DIM)));
                rows.text(Span::styled(
                    "  No manual section add/delete/reorder.",
                    fg(DIM),
                ));
            } else if state.draft.sections.is_empty() {
                rows.text("  (no sections — n:add)");
            } else if visible.is_empty() {
                rows.text("  (no matching sections)");
            } else {
                for i in visible {
                    let active = i == state.section_index && !state.sections_view_row_selected;
                    let cursor = if active && state.region == ViewEditRegion::Sections {
                        "▸"
                    } else {
                        " "
                    };
                    let style = if active && pane_focused {
                        SELECTED_BOLD
                    } else if active {
                        Style::default().add_modifier(Modifier::REVERSED)
                    } else {
                        Style::default()
                    };
                    let prefix = format!(" {cursor} {}. ", i + 1);
                    let line = if inline_editing_section == Some(i) {
                        let buf = &state.inline_buf;
                        Line::from(inline_edit_spans(
                            &prefix,
                            buf.text(),
                            buf.cursor(),
                            style,
                            style,
                        ))
                    } else {
                        Line::from(format!("{prefix}{}", state.draft.sections[i].title))
                    };
                    rows.push(ListItem::new(line).style(style), active);
                }
            }

            let selected_line = rows.selected;
            let block = titled_block(title, border(pane_focused));
            let offset = rows.render(frame, sections_area, block);
            // Position cursor for section title inline editing: " ▸ N. text".
            if let (Some(section_idx), Some(line)) = (inline_editing_section, selected_line) {
                let prefix = 1 + 1 + 1 + format!("{}.", section_idx + 1).len() + 1;
                let cursor = state.inline_buf.cursor();
                set_list_cursor(frame, sections_area, offset, line, prefix, cursor);
            }
            // Position cursor for sections filter in title bar: " LABEL{dirty}  /{filter}".
            if filter_editing {
                let prefix_len = 1 + view_label.len() + dirty_marker.len() + 2 + 1;
                let cursor_x = sections_area.x + 1 + prefix_len as u16 + filter.cursor() as u16;
                let max_x = sections_area.x + sections_area.width.saturating_sub(2);
                frame.set_cursor_position((cursor_x.min(max_x), sections_area.y));
            }
        }

        // ── Preview pane (optional) ─────────────────────────────────────────
        if let Some(preview_area) = preview_area {
            let focused = state.pane_focus == ViewEditPaneFocus::Preview;
            let resolved = resolve();
            let mut items: Vec<ListItem<'_>> = vec![
                ListItem::new(Line::from(format!("  Matches: {}", state.preview_count))),
                ListItem::new(Line::from(format!(
                    "  Sections: {} configured",
                    state.draft.sections.len()
                ))),
                ListItem::new(Line::from("")),
            ];
            if resolved.sections.is_empty() {
                items.push(ListItem::new(Line::from("  (no section lanes)")));
            }
            let sample_limit = 3usize;
            for section in &resolved.sections {
                let count = resolved_item_count(section);
                items.push(ListItem::new(Line::from(format!(
                    "  {}: {}",
                    section.title, count
                ))));
                if !section.subsections.is_empty() {
                    items.push(ListItem::new(Line::from(format!(
                        "    generated: {}",
                        section.subsections.len()
                    ))));
                }
                for item in section.items.iter().take(sample_limit) {
                    let truncated = if item.text.len() > 30 {
                        format!("{}…", &item.text[..29])
                    } else {
                        item.text.clone()
                    };
                    items.push(ListItem::new(Line::from(Span::styled(
                        format!("    {truncated}"),
                        fg(DIM),
                    ))));
                }
                if count > sample_limit {
                    let more = format!("    ({} more)", count - sample_limit);
                    items.push(ListItem::new(Line::from(Span::styled(more, fg(DIM)))));
                }
            }
            let unmatched_count = resolved.unmatched.as_ref().map_or(0, Vec::len);
            let unmatched = if state.draft.show_unmatched {
                "shown"
            } else {
                "hidden"
            };
            let dependent = if state.draft.hide_dependent_items {
                "hidden"
            } else {
                "shown"
            };
            items.push(ListItem::new(Line::from("")));
            items.push(ListItem::new(Line::from(format!(
                "  Unmatched: {unmatched} ({unmatched_count})"
            ))));
            items.push(ListItem::new(Line::from(format!(
                "  Dependent items: {dependent}"
            ))));

            let content_len = items.len();
            let selected = state.preview_scroll.min(content_len - 1);
            let mut list_state = Self::list_state_for(preview_area, Some(selected));
            frame.render_stateful_widget(
                List::new(items)
                    .block(titled_block(" PREVIEW ", border(focused)))
                    .highlight_style(row_style(focused)),
                preview_area,
                &mut list_state,
            );
            Self::render_vertical_scrollbar(frame, preview_area, content_len, list_state.offset());
        }

        // ── Picker overlay ───────────────────────────────────────────────────
        if let Some(overlay) = &state.overlay {
            let overlay_area = centered_rect(64, 72, area);
            frame.render_widget(Clear, overlay_area);
            match overlay {
                ViewEditOverlay::CategoryPicker { target } => {
                    self.render_view_edit_category_picker(frame, overlay_area, state, *target);
                }
                ViewEditOverlay::BucketPicker { target } => {
                    let selected_set = match target {
                        BucketEditTarget::ViewVirtualInclude => {
                            Some(&state.draft.criteria.virtual_include)
                        }
                        BucketEditTarget::ViewVirtualExclude => {
                            Some(&state.draft.criteria.virtual_exclude)
                        }
                        BucketEditTarget::SectionVirtualInclude => state
                            .draft
                            .sections
                            .get(state.section_index)
                            .map(|s| &s.criteria.virtual_include),
                        BucketEditTarget::SectionVirtualExclude => state
                            .draft
                            .sections
                            .get(state.section_index)
                            .map(|s| &s.criteria.virtual_exclude),
                    };
                    let items: Vec<ListItem<'_>> = Self::view_edit_bucket_options(state, *target)
                        .into_iter()
                        .enumerate()
                        .map(|(i, bucket)| {
                            let checked = selected_set.is_some_and(|set| set.contains(&bucket));
                            let mark = if checked { "[x]" } else { "[ ]" };
                            let label = format!("  {} {}", mark, when_bucket_label(bucket));
                            ListItem::new(Line::from(label))
                                .style(row_style(i == state.picker_index))
                        })
                        .collect();
                    let title = match target {
                        BucketEditTarget::ViewVirtualInclude => " View date range — include ",
                        BucketEditTarget::ViewVirtualExclude => " View date range — exclude ",
                        BucketEditTarget::SectionVirtualInclude => " Section date range — include ",
                        BucketEditTarget::SectionVirtualExclude => " Section date range — exclude ",
                    };
                    let block = titled_block(title, Color::Yellow)
                        .title_bottom(" Space:toggle  C:clear  Esc:close ");
                    let mut list_state =
                        Self::list_state_for(overlay_area, Some(state.picker_index));
                    frame.render_stateful_widget(
                        List::new(items).block(block),
                        overlay_area,
                        &mut list_state,
                    );
                }
            }
        }

        // ── Confirmation overlays ────────────────────────────────────────────
        let confirm = |frame: &mut ratatui::Frame<'_>, w: u16, title, lines: Vec<Line<'_>>| {
            let h = lines.len() as u16 + 2;
            let overlay_area = overlay(frame, area, area.width.min(w), h);
            frame.render_widget(
                Paragraph::new(lines)
                    .block(titled_block(title, Color::Yellow))
                    .wrap(Wrap { trim: false }),
                overlay_area,
            );
        };
        if state.discard_confirm {
            confirm(
                frame,
                48,
                " Confirm ",
                vec![
                    Line::from("Save changes before closing?"),
                    Line::from(""),
                    Line::from("y: save and close   n: discard   Esc: keep editing"),
                ],
            );
        }
        if let Some(section_index) = state.section_delete_confirm {
            let section_name = state
                .draft
                .sections
                .get(section_index)
                .map_or("(missing)", |s| s.title.as_str());
            confirm(
                frame,
                64,
                " Confirm Delete ",
                vec![
                    Line::from("Delete section?"),
                    Line::from(format!("\"{section_name}\"")),
                    Line::from(""),
                    Line::from("y:confirm  Esc:cancel"),
                ],
            );
        }
    }

    fn render_view_edit_category_picker(
        &self,
        frame: &mut ratatui::Frame<'_>,
        overlay_area: Rect,
        state: &ViewEditState,
        target: CategoryEditTarget,
    ) {
        let filtered_indices = self.view_edit_filtered_category_row_indices(state);
        let selected_filtered_index = filtered_indices
            .iter()
            .position(|&i| i == state.picker_index)
            .unwrap_or(0);
        let is_criteria_picker = matches!(
            target,
            CategoryEditTarget::ViewCriteria | CategoryEditTarget::SectionCriteria
        );
        let is_alias_picker = target == CategoryEditTarget::ViewAliases;
        let section = state.draft.sections.get(state.section_index);
        let section_name = section.map_or("?", |s| s.title.as_str());
        let context_label = match target {
            CategoryEditTarget::ViewCriteria => "View criteria".to_string(),
            CategoryEditTarget::ViewAliases => "View aliases".to_string(),
            CategoryEditTarget::SectionCriteria => format!("Section \"{section_name}\" criteria"),
            CategoryEditTarget::SectionColumns => format!("Section \"{section_name}\" columns"),
            CategoryEditTarget::SectionOnInsertAssign => {
                format!("Section \"{section_name}\" auto-assign")
            }
            CategoryEditTarget::SectionOnRemoveUnassign => {
                format!("Section \"{section_name}\" auto-unassign")
            }
        };
        let hint = if is_alias_picker {
            "A/Enter edit alias, Esc done"
        } else if is_criteria_picker {
            "Sp:cycle +/-:req/exc 0:clr Enter/Tab done"
        } else {
            "Space/Enter toggle, Esc done"
        };
        let title = format!(
            " {context_label}  {}/{}  ({hint}) ",
            (selected_filtered_index + 1).min(filtered_indices.len().max(1)),
            filtered_indices.len()
        );
        let query = match target {
            CategoryEditTarget::ViewCriteria => Some(&state.draft.criteria),
            CategoryEditTarget::SectionCriteria => section.map(|s| &s.criteria),
            _ => None,
        };
        let items: Vec<ListItem<'_>> = self
            .category_rows
            .iter()
            .enumerate()
            .filter(|(i, _)| filtered_indices.contains(i))
            .map(|(i, row)| {
                let indent = "  ".repeat(row.depth);
                let is_selected = i == state.picker_index;
                let selected_style = row_style(is_selected);
                if is_criteria_picker {
                    let (glyph, label, glyph_color) = match query.and_then(|q| q.mode_for(row.id)) {
                        None => (" ", String::new(), DIM),
                        Some(mode) => {
                            let (glyph, label, color) = criterion_mode_display(mode);
                            (glyph, format!(" {label}"), color)
                        }
                    };
                    let (glyph_style, label_style, name_style) = if is_selected {
                        (fg(Color::Black), fg(Color::Black), fg(Color::Black))
                    } else {
                        (
                            fg(glyph_color),
                            fg(glyph_color).add_modifier(Modifier::DIM),
                            Style::default(),
                        )
                    };
                    ListItem::new(Line::from(vec![
                        Span::raw(indent),
                        Span::styled(format!("[{glyph}]"), glyph_style),
                        Span::styled(format!(" {}", row.name), name_style),
                        Span::styled(label, label_style),
                    ]))
                    .style(selected_style)
                } else if is_alias_picker {
                    let editing = matches!(
                        state.inline_input,
                        Some(ViewEditInlineInput::CategoryAlias { category_id })
                        if category_id == row.id
                    );
                    let line = if editing {
                        let prefix = format!("{indent}{}  alias: ", row.name);
                        let buf = &state.inline_buf;
                        let spans = inline_edit_spans(
                            &prefix,
                            buf.text(),
                            buf.cursor(),
                            selected_style,
                            selected_style,
                        );
                        Line::from(spans)
                    } else {
                        let alias = state
                            .draft
                            .category_aliases
                            .get(&row.id)
                            .filter(|alias| !alias.trim().is_empty())
                            .map_or("(none)", String::as_str);
                        Line::from(format!("{indent}{}  alias: {alias}", row.name))
                    };
                    ListItem::new(line).style(selected_style)
                } else {
                    let checked = section.is_some_and(|section| match target {
                        CategoryEditTarget::SectionColumns => {
                            section.columns.iter().any(|col| col.heading == row.id)
                        }
                        CategoryEditTarget::SectionOnInsertAssign => {
                            section.on_insert_assign.contains(&row.id)
                        }
                        CategoryEditTarget::SectionOnRemoveUnassign => {
                            section.on_remove_unassign.contains(&row.id)
                        }
                        _ => false,
                    });
                    let invalid = target == CategoryEditTarget::SectionColumns
                        && self
                            .categories
                            .iter()
                            .find(|cat| cat.id == row.id)
                            .and_then(column_heading_ineligibility_reason)
                            .is_some();
                    let checkbox = if invalid {
                        "-"
                    } else if checked {
                        "x"
                    } else {
                        " "
                    };
                    let text_style = if invalid && !is_selected {
                        fg(DIM)
                    } else {
                        Style::default()
                    };
                    ListItem::new(Line::from(vec![
                        Span::raw(indent),
                        Span::styled(format!("[{checkbox}] "), text_style),
                        Span::styled(row.name.clone(), text_style),
                    ]))
                    .style(selected_style)
                }
            })
            .collect();
        let mut list_state = Self::list_state_for(
            overlay_area,
            (!filtered_indices.is_empty()).then_some(selected_filtered_index),
        );
        frame.render_stateful_widget(
            List::new(items).block(titled_block(title, Color::Yellow)),
            overlay_area,
            &mut list_state,
        );

        // Position cursor for alias inline editing inside the overlay.
        if let (true, Some(ViewEditInlineInput::CategoryAlias { category_id })) =
            (is_alias_picker, &state.inline_input)
        {
            if let Some(row) = self.category_rows.iter().find(|r| r.id == *category_id) {
                let prefix = 2 * row.depth + row.name.len() + "  alias: ".len();
                set_list_cursor(
                    frame,
                    overlay_area,
                    list_state.offset(),
                    selected_filtered_index,
                    prefix,
                    state.inline_buf.cursor(),
                );
            }
        }
    }
}
