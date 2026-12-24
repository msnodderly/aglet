use super::*;
use std::rc::Rc;

/// Text style for reserved (read-only) categories.
const READ_ONLY: Style = Style::new()
    .fg(MUTED_TEXT_COLOR)
    .add_modifier(Modifier::DIM);

/// `READ_ONLY` for reserved categories, default text otherwise.
fn read_only_if(reserved: bool) -> Style {
    if reserved {
        READ_ONLY
    } else {
        Style::default()
    }
}

/// Border color of a top-level manager pane.
fn pane_border(focused: bool) -> Color {
    if focused {
        CATEGORY_MANAGER_PANE_FOCUS
    } else {
        CATEGORY_MANAGER_PANE_IDLE
    }
}

/// Border color of a details section: the edit color while focused.
fn section_border(focused: bool) -> Color {
    if focused {
        CATEGORY_MANAGER_EDIT_FOCUS
    } else {
        CATEGORY_MANAGER_PANE_IDLE
    }
}

/// The condition and action editors: a 60x24 box centered in `area`.
fn editor_overlay_area(area: Rect) -> Rect {
    let (w, h) = (area.width.min(60), area.height.min(24));
    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(h) / 2;
    Rect::new(x, y, w, h)
}

/// Editor title verb for an existing entry (`Some` index) or a new one.
fn edit_verb(index: Option<usize>) -> &'static str {
    if index.is_some() {
        "Edit"
    } else {
        "New"
    }
}

/// Details pane sections. Tag categories:
/// info, flags, also-match, conditions, actions, note, hint.
/// Date categories: the same, with no room for also-match and conditions.
/// Numeric categories: info, numeric format, note, hint.
fn details_layout(inner: Rect, kind: CategoryValueKind, flags_height: u16) -> Rc<[Rect]> {
    if kind == CategoryValueKind::Numeric {
        Layout::vertical([
            Constraint::Length(CATEGORY_DETAILS_INFO_HEIGHT_NUMERIC),
            Constraint::Length(flags_height),
            Constraint::Min(5),
            Constraint::Length(2),
        ])
        .split(inner)
    } else {
        // On a short terminal the other boxes shrink so every flag shows. The
        // parent line goes too; the tree already shows it.
        let roomy = CATEGORY_DETAILS_INFO_HEIGHT + flags_height + 21;
        let (info, also_match, list, note, hint) = if inner.height >= roomy {
            (CATEGORY_DETAILS_INFO_HEIGHT, 6, 4, 5, 2)
        } else {
            (2, 3, 3, 3, 1)
        };
        let (info, also_match, conditions) = match kind {
            CategoryValueKind::Date => (CATEGORY_DETAILS_INFO_HEIGHT, 0, 0),
            _ => (info, also_match, list),
        };
        Layout::vertical([
            Constraint::Length(info),
            Constraint::Length(flags_height),
            Constraint::Length(also_match),
            Constraint::Length(conditions),
            Constraint::Length(list),
            Constraint::Min(note),
            Constraint::Length(hint),
        ])
        .split(inner)
    }
}

/// Bordered top-level manager pane; the border is bold while focused.
fn manager_pane<'a>(title: impl Into<Line<'a>>, border: Color, focused: bool) -> Block<'a> {
    let weight = if focused {
        Modifier::BOLD
    } else {
        Modifier::empty()
    };
    Block::bordered()
        .title(title)
        .border_style(fg(border).add_modifier(weight))
}

/// Condition/action editor body: a header box, a selectable list, and a hint line.
#[allow(clippy::too_many_arguments)]
fn render_editor_list(
    frame: &mut ratatui::Frame<'_>,
    overlay_area: Rect,
    title: String,
    header: String,
    items: Vec<ListItem<'_>>,
    selected: usize,
    list_min_height: u16,
    hint: &str,
) {
    let [header_area, list_area, hint_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(list_min_height),
        Constraint::Length(1),
    ])
    .areas(overlay_area);
    frame.render_widget(
        Paragraph::new(muted_line(header))
            .block(titled_block(title, CATEGORY_MANAGER_PANE_FOCUS))
            .wrap(Wrap { trim: false }),
        header_area,
    );
    let mut state = ListState::default().with_selected(Some(selected));
    frame.render_stateful_widget(
        select_list(items).block(bordered_block(CATEGORY_MANAGER_EDIT_FOCUS)),
        list_area,
        &mut state,
    );
    frame.render_widget(Paragraph::new(muted_line(hint)), hint_area);
}

/// List rows for an editor list, or one muted placeholder row when empty.
/// Returns the rows and the clamped selection.
fn editor_list_items(
    labels: Vec<String>,
    empty: &'static str,
    list_index: usize,
) -> (Vec<ListItem<'static>>, usize) {
    if labels.is_empty() {
        return (vec![ListItem::new(muted_line(empty))], 0);
    }
    let selected = list_index.min(labels.len() - 1);
    let items = labels
        .into_iter()
        .map(|label| ListItem::new(Line::from(label)))
        .collect();
    (items, selected)
}

/// Summary of a profile or date condition; `None` for implicit-string matching.
fn condition_summary(condition: &Condition, names: &HashMap<CategoryId, String>) -> Option<String> {
    match condition {
        Condition::Profile { criteria } => Some(format!(
            "[Profile] {}",
            criteria.format_trigger(&|id| name_or_deleted(names, id))
        )),
        Condition::Date { source, matcher } => Some(format!(
            "[Date] {}",
            aglet_core::date_rules::render_date_condition(
                &source.name(&|id| name_or_deleted(names, id)),
                matcher
            )
        )),
        _ => None,
    }
}

/// One field row of the date condition editor. The renderer and the cursor
/// position both read these, so the two agree on prefixes and clipping.
struct DateEditorRow {
    field: DateConditionField,
    /// Focus marker plus label, e.g. `"> Source:   "`.
    prefix: String,
    value: String,
    focused: bool,
    /// Cursor column within `value`, where the terminal cursor may sit.
    cursor: Option<usize>,
}

/// Field rows of the date editor for a box `text_width` cells wide.
fn date_editor_rows(
    draft: &DateConditionDraft,
    source: String,
    text_width: usize,
) -> Vec<DateEditorRow> {
    let row = |field, label: &str, value: String, cursor: Option<usize>| {
        let focused = draft.field_focus == field;
        DateEditorRow {
            field,
            prefix: format!("{}{label}", row_marker(focused)),
            value,
            focused,
            cursor,
        }
    };
    // Source and Match show their whole value; the cursor rests at its end.
    let fixed = |field, label: &str, value: String| {
        let len = value.chars().count();
        row(field, label, value, Some(len))
    };
    // Text inputs are clipped around the cursor while focused.
    let input = |field, label: &str, input: &text_buffer::TextBuffer, editable: bool| {
        let mut row = row(field, label, String::new(), None);
        let width = text_width.saturating_sub(row.prefix.chars().count());
        let (value, cursor) = clip_text_for_row(input.text(), input.cursor(), width, row.focused);
        row.value = value;
        row.cursor = editable.then_some(cursor);
        row
    };
    let mut rows = vec![
        fixed(DateConditionField::Source, "Source:   ", source),
        fixed(
            DateConditionField::Match,
            "Match:    ",
            draft_match_label(draft.kind),
        ),
    ];
    if draft_uses_range_fields(draft.kind) {
        rows.push(input(
            DateConditionField::From,
            "From:     ",
            &draft.from_input,
            true,
        ));
        rows.push(input(
            DateConditionField::Through,
            "Through:  ",
            &draft.through_input,
            true,
        ));
    } else {
        rows.push(input(
            DateConditionField::Value,
            &format!("{}:    ", draft_value_label(draft.kind)),
            &draft.value_input,
            draft_uses_value_field(draft.kind),
        ));
    }
    rows
}

impl App {
    pub(crate) fn category_manager_action_cursor_position(&self, area: Rect) -> Option<(u16, u16)> {
        if self.mode != Mode::CategoryManager || area.width < 3 || area.height < 3 {
            return None;
        }
        match self.cm().and_then(|state| state.inline_action.as_ref()) {
            Some(CategoryInlineAction::Rename { buf, .. }) => {
                Some(boxed_input_cursor(area, "Rename> ", buf.cursor()))
            }
            Some(CategoryInlineAction::DeleteConfirm { .. }) => None,
            None if self.category_manager_focus() == Some(CategoryManagerFocus::Filter)
                && self.cm().is_some_and(|state| state.filter_editing) =>
            {
                let cursor = self
                    .category_manager
                    .as_ref()
                    .map_or(0, |state| state.filter.cursor());
                Some(boxed_input_cursor(area, "Filter: ", cursor))
            }
            None => None,
        }
    }

    pub(crate) fn category_manager_details_cursor_position(
        &self,
        area: Rect,
    ) -> Option<(u16, u16)> {
        if self.mode != Mode::CategoryManager || area.width < 3 || area.height < 3 {
            return None;
        }
        if self.category_manager_focus() != Some(CategoryManagerFocus::Details) {
            return None;
        }
        let input = self.cm()?.details_inline_input.as_ref()?;
        if !self.selected_category_is_numeric() {
            return None;
        }
        let flags = details_layout(inner_area(area), CategoryValueKind::Numeric, 7)[1];
        if flags.width < 3 || flags.height < 3 {
            return None;
        }
        let (line_offset, prefix) = match input.field {
            CategoryManagerDetailsFocus::DecimalPlaces => (1, "  Decimal places: "),
            _ => (2, "  Currency symbol: "),
        };
        let (x, y) = boxed_input_cursor(flags, prefix, input.buffer.cursor());
        Some((x, y.saturating_add(line_offset)))
    }

    pub(crate) fn category_manager_condition_cursor_position(
        &self,
        area: Rect,
    ) -> Option<(u16, u16)> {
        if self.mode != Mode::CategoryManager || area.width < 3 || area.height < 3 {
            return None;
        }
        let edit = self.category_manager_condition_edit()?;
        if !edit.picker_open || !matches!(edit.editor_kind, ConditionEditorKind::DateEditor) {
            return None;
        }
        // Note: this split differs from the renderer's [3, Min(10), 2].
        let fields = Layout::vertical([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(1),
        ])
        .split(editor_overlay_area(area))[1];
        if fields.width < 3 || fields.height < 3 {
            return None;
        }
        let source = self.date_source_name(edit.draft_date.source);
        let rows = date_editor_rows(&edit.draft_date, source, usize::from(fields.width - 2));
        let (line_offset, row) = rows
            .iter()
            .enumerate()
            .find(|(_, row)| row.field == edit.draft_date.field_focus)?;
        let (x, y) = boxed_input_cursor(fields, &row.prefix, row.cursor?);
        Some((x, y.saturating_add(line_offset as u16)))
    }

    /// Category rows offered by an editor picker, styled by `mark(row, is_self)`
    /// (prefix and color), and the position of `picker_index` among them.
    fn editor_picker_items(
        &self,
        picker_index: usize,
        mark: impl Fn(&CategoryListRow, bool) -> (&'static str, Color),
    ) -> (Vec<ListItem<'static>>, usize) {
        let (indices, selected) = self.editor_picker_rows(picker_index);
        let self_id = self.selected_category().map(|category| category.id);
        let items = indices
            .iter()
            .filter_map(|idx| self.category_rows.get(*idx))
            .map(|row| {
                let is_self = Some(row.id) == self_id;
                let (prefix, color) = mark(row, is_self);
                let label = format!(
                    "{}{prefix}{}{}",
                    "  ".repeat(row.depth),
                    row.name,
                    if is_self { " (self)" } else { "" }
                );
                ListItem::new(Line::from(Span::styled(label, fg(color))))
            })
            .collect();
        (items, selected)
    }

    /// Clears the editor box; returns it, the selected category's name, and
    /// the category name map.
    fn editor_overlay(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
    ) -> (Rect, String, HashMap<CategoryId, String>) {
        let category_name = self
            .selected_category_row()
            .map(|r| r.name.clone())
            .unwrap_or_default();
        let overlay_area = editor_overlay_area(area);
        frame.render_widget(Clear, overlay_area);
        (
            overlay_area,
            category_name,
            category_name_map(&self.categories),
        )
    }

    fn render_condition_edit_overlay(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let Some(edit) = self.category_manager_condition_edit() else {
            return;
        };
        let (overlay_area, category_name, names) = self.editor_overlay(frame, area);
        let category = self.selected_category();
        let verb = edit_verb(edit.condition_index);

        match (edit.picker_open, &edit.editor_kind) {
            (true, ConditionEditorKind::ProfilePicker) => {
                let summary = if edit.draft_query.criteria.is_empty() {
                    "(no criteria selected yet)".to_string()
                } else {
                    let trigger = edit
                        .draft_query
                        .format_trigger(&|id| name_or_deleted(&names, id));
                    format!("{trigger} -> {category_name}")
                };
                let (items, selected) =
                    self.editor_picker_items(edit.picker_index, |row, is_self| {
                        match (is_self, edit.draft_query.mode_for(row.id)) {
                            (true, Some(_)) => ("[!] ", MUTED_TEXT_COLOR),
                            (true, None) => ("[ ] ", MUTED_TEXT_COLOR),
                            (false, Some(CriterionMode::And)) => ("[+] ", Color::Green),
                            (false, Some(CriterionMode::Not)) => ("[-] ", Color::Red),
                            (false, Some(CriterionMode::Or)) => ("[*] ", Color::Yellow),
                            (false, None) => ("    ", Color::White),
                        }
                    });
                render_editor_list(
                    frame,
                    overlay_area,
                    format!(" {verb} Condition: {category_name} "),
                    summary,
                    items,
                    selected,
                    8,
                    "Space:cycle  +/-/3:set  0:clear  Enter:save  Esc:cancel",
                );
            }
            (true, ConditionEditorKind::DateEditor) => {
                let title = format!(" {verb} Date Condition: {category_name} ");
                self.render_date_condition_editor(frame, area, overlay_area, title, &category_name);
            }
            (false, _) => {
                let labels = category
                    .map(|cat| {
                        cat.conditions
                            .iter()
                            .filter_map(|condition| condition_summary(condition, &names))
                            .enumerate()
                            .map(|(i, summary)| format!("{}. {summary} -> {category_name}", i + 1))
                            .collect()
                    })
                    .unwrap_or_default();
                let (items, selected) = editor_list_items(
                    labels,
                    "(no rules — press 'a' for profile or 'd' for date)",
                    edit.list_index,
                );
                let mode = category.map_or(ConditionMatchMode::Any, |cat| cat.condition_match_mode);
                let mode_label = condition_match_mode_label(mode);
                let rules = if mode == ConditionMatchMode::Any {
                    "rule"
                } else {
                    "rules"
                };
                let needs_text = category
                    .is_some_and(|cat| cat.needs_all_conditions() && cat.enable_implicit_string);
                let and_text = if needs_text {
                    " and whose text matches (Auto-match)"
                } else {
                    ""
                };
                render_editor_list(
                    frame,
                    overlay_area,
                    format!(" Rules: {category_name} [{mode_label}] "),
                    format!("Items matching {mode_label} {rules}{and_text} get assigned:"),
                    items,
                    selected,
                    5,
                    "m:toggle any/all  a:add profile  d:add date  Enter:edit  x:delete  Esc:close",
                );
            }
        }
    }

    fn render_date_condition_editor(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        overlay_area: Rect,
        title: String,
        category_name: &str,
    ) {
        let Some(edit) = self.category_manager_condition_edit() else {
            return;
        };
        let source = self.date_source_name(edit.draft_date.source);
        let feedback = date_condition_draft_feedback(&edit.draft_date, &source, category_name);
        let [header_area, fields_area, hint_area] = Layout::vertical([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(2),
        ])
        .areas(overlay_area);
        let has_error = feedback
            .messages
            .iter()
            .any(|m| m.severity == DateDraftMessageSeverity::Error);
        let preview_color = if has_error {
            Color::LightRed
        } else {
            MUTED_TEXT_COLOR
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                feedback.preview,
                fg(preview_color),
            )))
            .block(titled_block(title, CATEGORY_MANAGER_PANE_FOCUS)),
            header_area,
        );

        let focused_label = fg(Color::Yellow).add_modifier(Modifier::BOLD);
        let text_width = usize::from(fields_area.width.saturating_sub(2));
        let mut lines: Vec<Line<'_>> = date_editor_rows(&edit.draft_date, source, text_width)
            .into_iter()
            .map(|row| {
                let style = if row.focused {
                    focused_label
                } else {
                    Style::default()
                };
                Line::from(vec![Span::styled(row.prefix, style), Span::raw(row.value)])
            })
            .collect();
        lines.push(muted_line(match edit.draft_date.kind {
            DateConditionDraftKind::TodayAfter | DateConditionDraftKind::TodayBefore => {
                "  Examples: 1pm, 1:00pm, 1:00pm today"
            }
            DateConditionDraftKind::ThisAfternoon => {
                "  Fixed shortcut: from 1:00pm today through today"
            }
            _ => "  Examples: today, tomorrow, may 10, 1990-11-12, 12:00pm today",
        }));
        for message in feedback.messages.iter().take(3) {
            let color = match message.severity {
                DateDraftMessageSeverity::Error => Color::LightRed,
                DateDraftMessageSeverity::Warning => Color::Yellow,
                DateDraftMessageSeverity::Info => Color::Green,
            };
            lines.push(Line::from(Span::styled(
                format!("  {}", message.text),
                fg(color),
            )));
        }
        frame.render_widget(
            Paragraph::new(lines)
                .block(bordered_block(CATEGORY_MANAGER_EDIT_FOCUS))
                .wrap(Wrap { trim: false }),
            fields_area,
        );
        frame.render_widget(
            Paragraph::new(vec![
                muted_line("Tab/Shift-Tab or Up/Down: field  Source/Match h/l: cycle"),
                muted_line("Enter:save  Esc:cancel"),
            ])
            .wrap(Wrap { trim: false }),
            hint_area,
        );
        if let Some(position) = self.category_manager_condition_cursor_position(area) {
            frame.set_cursor_position(position);
        }
    }

    fn render_action_edit_overlay(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let Some(edit) = self.category_manager_action_edit() else {
            return;
        };
        let (overlay_area, category_name, names) = self.editor_overlay(frame, area);

        if edit.picker_open {
            let verb = edit_verb(edit.action_index);
            let action_name = edit.draft_kind.label();
            let summary = if edit.draft_targets.is_empty() {
                format!("{action_name} (no targets selected yet)")
            } else {
                format!(
                    "{action_name} {}",
                    format_action_targets(&edit.draft_targets, &names)
                )
            };
            let (items, selected) = self.editor_picker_items(edit.picker_index, |row, is_self| {
                if is_self {
                    ("[!] ", MUTED_TEXT_COLOR)
                } else if edit.draft_targets.contains(&row.id) {
                    let color = match edit.draft_kind {
                        ActionEditKind::Assign => Color::Green,
                        ActionEditKind::Remove => Color::Red,
                        // Target-less kinds keep any leftover selections
                        // visually neutral.
                        ActionEditKind::MarkDone | ActionEditKind::Delete => MUTED_TEXT_COLOR,
                    };
                    ("[x] ", color)
                } else {
                    ("[ ] ", Color::White)
                }
            });
            render_editor_list(
                frame,
                overlay_area,
                format!(" {verb} Action: {category_name} "),
                summary,
                items,
                selected,
                8,
                "Space:toggle target  1:Assign  2:Remove  Enter:save  Esc:cancel",
            );
        } else {
            let labels = self
                .selected_category()
                .map(|cat| {
                    cat.actions
                        .iter()
                        .enumerate()
                        .map(|(i, action)| {
                            format!("{}. {}", i + 1, format_category_action(action, &names))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let (items, selected) =
                editor_list_items(labels, "(no actions — press 'a' to add)", edit.list_index);
            render_editor_list(
                frame,
                overlay_area,
                format!(" Actions: {category_name} "),
                "Actions fire when this category is assigned:".to_string(),
                items,
                selected,
                5,
                "a:add  Enter:edit  x:delete  Esc:close",
            );
        }
    }

    pub(crate) fn render_category_manager(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        frame.render_widget(Clear, area);

        let [summary_area, main_area] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(area);
        let manager_focus = self
            .category_manager
            .as_ref()
            .map_or(CategoryManagerFocus::Tree, |state| state.focus);
        let filter_text = self
            .category_manager
            .as_ref()
            .map(|state| state.filter.text().to_string())
            .unwrap_or_default();
        let filter_editing = self.cm().is_some_and(|state| state.filter_editing);

        // Summary line: classification modes, then workflow roles once set.
        let config = &self.classification.ui.config;
        let mut segments = vec![
            (
                "Literal",
                modes::classification::literal_mode_label(config.literal_mode),
            ),
            (
                "Semantic",
                modes::classification::semantic_mode_label(config.semantic_mode),
            ),
        ];
        let role_name = |id: Option<CategoryId>| {
            id.and_then(|id| self.categories.iter().find(|c| c.id == id))
                .map(|c| c.name.as_str())
                .filter(|name| *name != "(unset)")
        };
        // Claim-workflow segments are jargon for non-claim users; show them
        // only once the workflow categories are actually configured.
        segments.extend(
            role_name(self.workflow_config.ready_category_id).map(|name| ("Ready queue", name)),
        );
        segments.extend(
            role_name(self.workflow_config.claim_category_id).map(|name| ("Claim result", name)),
        );
        let mut summary_spans = Vec::new();
        for (i, (label, value)) in segments.into_iter().enumerate() {
            if i > 0 {
                summary_spans.push(Span::styled(" | ", MUTED));
            }
            summary_spans.extend([
                Span::styled(label, MUTED),
                Span::raw(": "),
                Span::styled(value, Style::new().add_modifier(Modifier::BOLD)),
            ]);
        }
        frame.render_widget(
            Paragraph::new(Line::from(summary_spans))
                .style(fg(CATEGORY_MANAGER_PANE_FOCUS))
                .wrap(Wrap { trim: false }),
            summary_area,
        );

        let [left_area, details_area] =
            Layout::horizontal([Constraint::Percentage(62), Constraint::Percentage(38)])
                .areas(main_area);
        let [filter_area, table_area] =
            Layout::vertical([Constraint::Length(3), Constraint::Min(1)]).areas(left_area);

        let filter_focused = manager_focus == CategoryManagerFocus::Filter;
        let inline_action = self.cm().and_then(|state| state.inline_action.as_ref());
        let filter_line = match inline_action {
            Some(CategoryInlineAction::Rename { buf, .. }) => format!("Rename> {}", buf.text()),
            Some(CategoryInlineAction::DeleteConfirm { category_name, .. }) => {
                format!("Delete '{}'? y:confirm Esc:cancel", category_name)
            }
            None if (filter_focused && filter_editing) || !filter_text.trim().is_empty() => {
                format!("Filter: {}", filter_text)
            }
            None => "Press / to filter categories. Use g s or F10 for Global Settings.".to_string(),
        };
        let filter_title = match (inline_action, filter_editing) {
            (Some(_), _) => "> Action".to_string(),
            (None, true) => "> Filter (editing)".to_string(),
            (None, false) => focus_title("Filter", filter_focused),
        };
        let filter_border = if filter_editing {
            CATEGORY_MANAGER_TEXT_ENTRY
        } else {
            pane_border(filter_focused)
        };
        frame.render_widget(
            Paragraph::new(filter_line).block(manager_pane(
                filter_title,
                filter_border,
                filter_focused,
            )),
            filter_area,
        );
        if let Some(position) = self.category_manager_action_cursor_position(filter_area) {
            frame.set_cursor_position(position);
        }

        self.render_category_tree(frame, table_area, manager_focus, &filter_text);

        let details_active = manager_focus == CategoryManagerFocus::Details;
        frame.render_widget(
            manager_pane(
                focus_title("Details", details_active),
                pane_border(details_active),
                details_active,
            ),
            details_area,
        );
        let details_inner = inner_area(details_area);
        if details_inner.width > 0 && details_inner.height > 0 {
            if let Some(row) = self.selected_category_row() {
                self.render_category_details(frame, details_area, row, details_active);
            } else {
                frame.render_widget(
                    Paragraph::new(vec![
                        Line::from("No category selected"),
                        Line::from(""),
                        Line::from("Select a category to edit flags and note."),
                    ])
                    .wrap(Wrap { trim: false }),
                    details_inner,
                );
            }
        }

        if self.cm().is_some_and(|state| state.discard_confirm) {
            let confirm_area = overlay(frame, area, area.width.min(48), 5);
            frame.render_widget(
                Paragraph::new(vec![
                    Line::from("Save changes before closing?"),
                    Line::from(""),
                    Line::from("y: save and close   n: discard   Esc: keep editing"),
                ])
                .block(titled_block(" Confirm ", CATEGORY_MANAGER_EDIT_FOCUS))
                .wrap(Wrap { trim: false }),
                confirm_area,
            );
        }
        if self.settings.workflow_role_picker.is_some() {
            self.render_workflow_role_picker_overlay(frame, area);
        }
        self.render_condition_edit_overlay(frame, area);
        self.render_action_edit_overlay(frame, area);
    }

    fn render_category_tree(
        &self,
        frame: &mut ratatui::Frame<'_>,
        table_area: Rect,
        manager_focus: CategoryManagerFocus,
        filter_text: &str,
    ) {
        // Filtered tree renders flat + breadcrumb (P2-5).
        let filtered_flat = !filter_text.trim().is_empty();
        let visible_row_indices: Vec<usize> = self
            .category_manager_visible_row_indices()
            .map(|rows| rows.to_vec())
            .unwrap_or_else(|| (0..self.category_rows.len()).collect());
        let rows: Vec<Row<'_>> = if visible_row_indices.is_empty() {
            vec![Row::new(vec![Cell::from("(no categories)")])]
        } else {
            visible_row_indices
                .iter()
                .filter_map(|idx| self.category_rows.get(*idx))
                .map(|row| {
                    let indent = if filtered_flat { 0 } else { row.depth };
                    let label = format!("{}{}", "  ".repeat(indent), row.name);
                    let mut label = with_note_marker(label, self.show_note_glyphs && row.has_note);
                    let tag = row.value_kind == CategoryValueKind::Tag;
                    let workflow = &self.workflow_config;
                    let badges = [
                        (row.is_reserved, "reserved"),
                        (row.value_kind == CategoryValueKind::Numeric, "numeric"),
                        (row.value_kind == CategoryValueKind::Date, "date"),
                        (tag && row.is_exclusive, "exclusive"),
                        (
                            tag && workflow.ready_category_id == Some(row.id),
                            "ready-queue",
                        ),
                        (
                            tag && workflow.claim_category_id == Some(row.id),
                            "claim-target",
                        ),
                    ];
                    for (_, badge) in badges.into_iter().filter(|(on, _)| *on) {
                        label.push_str(&format!(" [{badge}]"));
                    }
                    for (count, noun) in [
                        (row.condition_count, "condition"),
                        (row.action_count, "action"),
                    ] {
                        if count > 0 {
                            let plural = if count == 1 { "" } else { "s" };
                            label.push_str(&format!(" [{count} {noun}{plural}]"));
                        }
                    }
                    let breadcrumb = filtered_flat
                        .then(|| category_breadcrumb(row.id, &self.categories))
                        .flatten();
                    let cell = match breadcrumb {
                        Some(crumb) => Cell::from(Line::from(vec![
                            Span::raw(label),
                            Span::styled(format!("  \u{2014} {crumb}"), MUTED),
                        ])),
                        None => Cell::from(label),
                    };
                    Row::new(vec![cell]).style(read_only_if(row.is_reserved))
                })
                .collect()
        };
        let highlight = if self.selected_category_is_reserved() {
            READ_ONLY.bg(Color::DarkGray)
        } else {
            selected_row_style()
        };
        let row_count = rows.len();
        let selected = (!visible_row_indices.is_empty()).then(|| {
            self.cm()
                .map_or(0, |state| state.tree_index)
                .min(visible_row_indices.len() - 1)
        });
        let mut state = Self::table_state_for(table_area, selected);
        let tree_focused = manager_focus == CategoryManagerFocus::Tree;
        frame.render_stateful_widget(
            Table::new(rows, vec![Constraint::Min(20)])
                .header(
                    Row::new(vec![Cell::from("Category")])
                        .style(Style::new().add_modifier(Modifier::BOLD)),
                )
                .highlight_symbol("> ")
                .row_highlight_style(highlight)
                .block(manager_pane(
                    focus_title("Category Manager", tree_focused),
                    pane_border(tree_focused),
                    tree_focused,
                )),
            table_area,
            &mut state,
        );
        Self::render_vertical_scrollbar(frame, table_area, row_count, state.offset());
    }

    /// Details pane contents for the selected category, inside the pane's
    /// border at `details_area`.
    fn render_category_details(
        &self,
        frame: &mut ratatui::Frame<'_>,
        details_area: Rect,
        row: &CategoryListRow,
        details_active: bool,
    ) {
        use CategoryManagerDetailsFocus as Field;
        let details_focus = self
            .category_manager_details_focus()
            .unwrap_or(Field::Exclusive);
        let reserved = row.is_reserved;
        let category = self.categories.iter().find(|c| c.id == row.id);
        let parent_name = category
            .and_then(|c| c.parent)
            .and_then(|parent_id| self.categories.iter().find(|c| c.id == parent_id))
            .map_or("(root)", |parent| parent.name.as_str());
        let child_count = category.map_or(0, |c| c.children.len());
        let is_numeric = row.value_kind == CategoryValueKind::Numeric;
        let numeric_format = if is_numeric {
            category
                .and_then(|c| c.numeric_format.clone())
                .unwrap_or_default()
        } else {
            NumericFormat::default()
        };
        let integer_mode = is_numeric && numeric_format.decimal_places == 0;
        let is_ready_queue_role = self.selected_category_is_ready_queue_role();
        let is_claim_target_role = self.selected_category_is_claim_target_role();
        // Two rows per role are reserved although each role prints three lines.
        let flags = Field::sections(row.value_kind)[0];
        let flags_height = if is_numeric {
            7
        } else {
            let roles = u16::from(is_ready_queue_role) + u16::from(is_claim_target_role);
            flags.len() as u16 + 2 + 2 * roles
        };
        let chunks = details_layout(inner_area(details_area), row.value_kind, flags_height);

        let assigned_item_count = self
            .category_assignment_counts
            .get(&row.id)
            .copied()
            .unwrap_or(0);
        let mut info_lines = vec![
            Line::from(format!("Selected: {}", row.name)),
            Line::from(format!(
                "Depth: {}    Children: {}    Items: {}",
                row.depth, child_count, assigned_item_count
            )),
            Line::from(format!("Parent: {}", parent_name)),
            Line::from(if reserved {
                "Reserved: yes (read-only config)"
            } else {
                "Reserved: no"
            }),
        ];
        if row.value_kind == CategoryValueKind::Date {
            info_lines.push(Line::from(
                "Type: Date. Entering a date assigns it; text never does",
            ));
        }
        if is_numeric {
            let preview = format_numeric_cell(
                Some(rust_decimal::Decimal::new(123456, 2)),
                Some(&numeric_format),
            );
            info_lines.push(Line::from(format!(
                "Format: {} ({}dp)",
                preview.trim(),
                numeric_format.decimal_places
            )));
        }
        frame.render_widget(
            Paragraph::new(info_lines).wrap(Wrap { trim: false }),
            chunks[0],
        );

        // One details row; `dim` greys it out like a reserved category.
        let field_line = |field: Field, text: String, dim: bool| {
            let active = details_active && details_focus == field;
            let style = if active && !dim && !reserved {
                focused_cell_style()
            } else {
                read_only_if(dim || reserved)
            };
            Line::from(Span::styled(
                format!("{}{text}", row_marker(active && !reserved)),
                style,
            ))
        };
        let checkbox = |on: bool| if on { "[x]" } else { "[ ]" };
        let flag_lines = if is_numeric {
            let inline_value = |field| {
                self.cm()
                    .and_then(|state| state.details_inline_input.as_ref())
                    .filter(|input| input.field == field)
                    .map(|input| input.buffer.text().to_string())
            };
            let decimals = if integer_mode {
                "(disabled in Integer mode)".to_string()
            } else {
                inline_value(Field::DecimalPlaces)
                    .unwrap_or_else(|| numeric_format.decimal_places.to_string())
            };
            let currency = inline_value(Field::CurrencySymbol)
                .unwrap_or_else(|| numeric_format.currency_symbol.clone().unwrap_or_default());
            vec![
                field_line(
                    Field::Integer,
                    format!("{} Integer", checkbox(integer_mode)),
                    false,
                ),
                field_line(
                    Field::DecimalPlaces,
                    format!(
                        "Decimal places: {}",
                        if decimals.is_empty() { "_" } else { &decimals }
                    ),
                    integer_mode,
                ),
                field_line(
                    Field::CurrencySymbol,
                    format!(
                        "Currency symbol: {}",
                        if currency.is_empty() {
                            "(none)"
                        } else {
                            &currency
                        }
                    ),
                    false,
                ),
                field_line(
                    Field::ThousandsSeparator,
                    format!(
                        "{} Thousands separator",
                        checkbox(numeric_format.use_thousands_separator)
                    ),
                    false,
                ),
            ]
        } else {
            let labels = [
                (Field::Exclusive, "Exclusive", row.is_exclusive),
                (Field::AutoMatch, "Auto-match", row.enable_implicit_string),
                (
                    Field::SemanticMatch,
                    "Semantic Match",
                    row.enable_semantic_classification,
                ),
                (
                    Field::MatchCategoryName,
                    "Match category name",
                    row.match_category_name,
                ),
                (Field::Actionable, "Actionable", row.is_actionable),
            ];
            let mut lines: Vec<Line<'_>> = labels
                .into_iter()
                .filter(|(field, ..)| flags.contains(field))
                .map(|(field, label, on)| {
                    field_line(field, format!("{} {label}", checkbox(on)), false)
                })
                .collect();
            for (is_role, role, note) in [
                (
                    is_ready_queue_role,
                    "Ready Queue",
                    "(items need this to be claimable)",
                ),
                (
                    is_claim_target_role,
                    "Claim Result",
                    "(assigned by the CLI claim workflow)",
                ),
            ] {
                if is_role {
                    lines.extend([
                        Line::from(Span::styled(
                            format!("  Workflow: {role}"),
                            fg(CATEGORY_MANAGER_PANE_FOCUS),
                        )),
                        muted_line("  Configured in Global Settings (g s / F10)"),
                        muted_line(format!("  {note}")),
                    ]);
                }
            }
            lines
        };
        let flags_focused = details_active
            && !reserved
            && !matches!(
                details_focus,
                Field::Note | Field::AlsoMatch | Field::Conditions | Field::Actions
            );
        let flags_title = if is_numeric {
            "Numeric Format"
        } else {
            "Flags"
        };
        // Keep the focused flag in view when the box is too short for all.
        let focused_flag = match details_focus {
            Field::AutoMatch | Field::DecimalPlaces => 1,
            Field::SemanticMatch | Field::CurrencySymbol => 2,
            Field::MatchCategoryName | Field::ThousandsSeparator => 3,
            Field::Actionable => flags.len() as u16 - 1,
            _ => 0,
        };
        let scroll = (focused_flag + 1u16).saturating_sub(chunks[1].height.saturating_sub(2));
        frame.render_widget(
            Paragraph::new(flag_lines)
                .scroll((if flags_focused { scroll } else { 0 }, 0))
                .block(titled_block(
                    focus_title(flags_title, flags_focused),
                    section_border(flags_focused),
                )),
            chunks[1],
        );

        let section_focused = |field| details_active && !reserved && details_focus == field;
        if !is_numeric {
            self.render_details_text(
                frame,
                chunks[2],
                false,
                section_focused(Field::AlsoMatch),
                reserved,
            );

            let names = category_name_map(&self.categories);
            let mode = condition_match_mode_label(
                category.map_or(ConditionMatchMode::Any, |c| c.condition_match_mode),
            );
            let conditions = category.map_or(&[][..], |c| c.conditions.as_slice());
            let editable_count = conditions
                .iter()
                .filter(|condition| !matches!(condition, Condition::ImplicitString))
                .count();
            let summaries = conditions
                .iter()
                .filter_map(|condition| condition_summary(condition, &names))
                .map(|summary| format!("  {summary} -> {}", row.name));
            let (conditions_text, conditions_title) = if editable_count == 0 {
                (
                    format!("  Mode: {mode}\n  (none — Enter to add)"),
                    format!("Conditions [{mode}]"),
                )
            } else {
                (
                    std::iter::once(format!("  Mode: {mode}"))
                        .chain(summaries)
                        .collect::<Vec<_>>()
                        .join("\n"),
                    format!("Conditions [{mode}] (Enter to edit)"),
                )
            };
            let actions: Vec<String> = category
                .into_iter()
                .flat_map(|c| &c.actions)
                .map(|action| format!("  {}", format_category_action(action, &names)))
                .collect();
            let actions_text = if actions.is_empty() {
                "  (none — Enter to add)".to_string()
            } else {
                actions.join("\n")
            };
            for (text, title, field, rect) in [
                (
                    conditions_text,
                    conditions_title,
                    Field::Conditions,
                    chunks[3],
                ),
                (
                    actions_text,
                    "Actions (Enter to edit)".to_string(),
                    Field::Actions,
                    chunks[4],
                ),
            ] {
                let focused = section_focused(field);
                frame.render_widget(
                    Paragraph::new(text)
                        .style(read_only_if(reserved))
                        .block(titled_block(
                            focus_title(&title, focused),
                            section_border(focused),
                        )),
                    rect,
                );
            }
        }

        self.render_details_text(
            frame,
            chunks[if is_numeric { 2 } else { 5 }],
            true,
            section_focused(Field::Note),
            reserved,
        );

        let details_hint = if !details_active {
            "Enter or Tab: change these"
        } else if reserved {
            "Built in; cannot be changed"
        } else if self.category_manager_details_note_editing() {
            "Esc:save"
        } else if self.category_manager_details_also_match_editing() {
            "One term per line  Esc:save"
        } else {
            match details_focus {
                Field::Exclusive => "On: an item can have only one child",
                Field::AutoMatch => "Assign when the text names the category",
                Field::SemanticMatch => "Let the language model suggest it",
                Field::MatchCategoryName => "Match the name as well as the terms below",
                Field::Actionable => "Items need one of these to be marked done",
                Field::AlsoMatch => "Enter: other words that assign it",
                Field::Integer => "Space: whole numbers only",
                Field::DecimalPlaces if integer_mode => "Off while Integer is on",
                Field::DecimalPlaces => "Enter: set decimal places",
                Field::CurrencySymbol => "Enter: set the symbol; empty clears it",
                Field::ThousandsSeparator => "Space: 1,000 or 1000",
                Field::Conditions => "Enter: rules that assign it",
                Field::Actions => "Enter: what happens when it is assigned",
                Field::Note => "Enter: write the note",
            }
        };
        frame.render_widget(
            Paragraph::new(details_hint),
            chunks[if is_numeric { 3 } else { 6 }],
        );
        if let Some(position) = self.category_manager_details_cursor_position(details_area) {
            frame.set_cursor_position(position);
        }
    }

    /// The Note (`is_note`) or Also Match text area. The title shows the
    /// draft's read-only/editing/unsaved state.
    fn render_details_text(
        &self,
        frame: &mut ratatui::Frame<'_>,
        rect: Rect,
        is_note: bool,
        focused: bool,
        reserved: bool,
    ) {
        let (label, text) = if is_note {
            ("Note", DetailsText::Note)
        } else {
            ("Also Match", DetailsText::AlsoMatch)
        };
        let draft = self.details_draft(text);
        let editing = draft.is_some_and(|draft| draft.editing);
        let dirty = draft.is_some_and(|draft| draft.dirty);
        let buffer = draft.map(|draft| &draft.buffer);
        let title = if reserved {
            format!("{label} (read-only)")
        } else if editing {
            format!("{label} (editing)")
        } else if dirty {
            format!("{label} (unsaved)")
        } else {
            label.to_string()
        };
        let Some(buffer) = buffer else {
            // Only the note shows an empty box without a session.
            if is_note {
                frame.render_widget(
                    Paragraph::new("").block(titled_block(title, CATEGORY_MANAGER_PANE_IDLE)),
                    rect,
                );
            }
            return;
        };
        let border = if editing && !reserved {
            CATEGORY_MANAGER_EDIT_FOCUS
        } else {
            pane_border(focused && !reserved)
        };
        let mut widget = buffer.widget().clone();
        widget.set_placeholder_style(MUTED);
        widget.set_style(read_only_if(reserved));
        widget.set_cursor_line_style(Style::default());
        widget.set_cursor_style(if editing && !reserved {
            focused_cell_style()
        } else {
            Style::default()
        });
        let block = titled_block(focus_title(&title, focused), border);
        if is_note {
            // The note's placeholder wraps, so it is drawn as a paragraph.
            let block = block.padding(Padding::new(0, 1, 0, 0));
            let note_inner = block.inner(rect);
            widget.set_placeholder_text("");
            widget.set_block(block);
            frame.render_widget(&widget, rect);
            if !editing && buffer.text().is_empty() {
                frame.render_widget(
                    Paragraph::new(CATEGORY_NOTE_PLACEHOLDER_TEXT)
                        .style(MUTED)
                        .wrap(Wrap { trim: false }),
                    note_inner,
                );
            }
        } else {
            widget.set_placeholder_text(ALSO_MATCH_PLACEHOLDER_TEXT);
            widget.set_block(block);
            frame.render_widget(&widget, rect);
        }
        let scroll = list_scroll_for_selected_line(rect, Some(buffer.line_col().0));
        Self::render_vertical_scrollbar(
            frame,
            rect,
            buffer.text().lines().count().max(1),
            scroll as usize,
        );
    }
}
