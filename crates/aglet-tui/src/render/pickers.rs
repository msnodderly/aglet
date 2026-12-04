//! The board's category pickers: column direct edit, the column category
//! picker, and the add-column picker. Each is a cyan popup split by a fixed
//! vertical layout; the renderer and its cursor function share that layout.
use super::*;
use std::rc::Rc;

/// Direct edit: context, scope, assigned rows, input, suggestions, help.
const DIRECT_EDIT_LAYOUT: [Constraint; 6] = [
    Constraint::Length(1),
    Constraint::Length(1),
    Constraint::Length(6),
    Constraint::Length(3),
    Constraint::Min(6),
    Constraint::Length(2),
];

/// Column picker: header, item context, search input, list, help.
const COLUMN_PICKER_LAYOUT: [Constraint; 5] = [
    Constraint::Length(2),
    Constraint::Length(5),
    Constraint::Length(4),
    Constraint::Min(4),
    Constraint::Length(2),
];

/// Add-column picker: header, input, list, help.
const ADD_COLUMN_LAYOUT: [Constraint; 4] = [
    Constraint::Length(2),
    Constraint::Length(3),
    Constraint::Min(5),
    Constraint::Length(2),
];

/// Clears `area`, draws the titled cyan frame, and returns the layout chunks
/// inside it, or `None` when the popup is too small to fill.
fn picker_frame(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    title: String,
    layout: &[Constraint],
) -> Option<Rc<[Rect]>> {
    frame.render_widget(Clear, area);
    frame.render_widget(titled_block(title, Color::Cyan), area);
    (area.width >= 4 && area.height >= 6).then(|| Layout::vertical(layout).split(inner_area(area)))
}

/// Cursor after `prefix` in the input box at chunk `input` of `layout`.
fn picker_cursor(
    area: Rect,
    layout: &[Constraint],
    input: usize,
    prefix: &str,
    cursor: usize,
) -> Option<(u16, u16)> {
    if area.width < 4 || area.height < 4 {
        return None;
    }
    let chunks = Layout::vertical(layout).split(inner_area(area));
    Some(boxed_input_cursor(chunks[input], prefix, cursor))
}

/// Bordered pane with a cyan border when focused.
fn picker_pane(title: &str, focused: bool) -> Block<'_> {
    let border = if focused {
        fg(Color::Cyan)
    } else {
        Style::default()
    };
    Block::bordered().title(title).border_style(border)
}

/// Yellow input prefix followed by the typed text.
fn prefixed_input<'a>(prefix: &'a str, text: &'a str) -> Line<'a> {
    Line::from(vec![
        Span::styled(prefix, fg(Color::Yellow)),
        Span::raw(text),
    ])
}

/// Muted help text, wrapped.
fn muted_help<'a>(text: impl Into<ratatui::text::Text<'a>>) -> Paragraph<'a> {
    Paragraph::new(text).style(MUTED).wrap(Wrap { trim: true })
}

/// List rows for `ids` built by `label`, or one `empty` row; plus the
/// selection, `index` clamped to the ids.
fn category_rows<'a>(
    ids: &[CategoryId],
    empty: &'a str,
    index: usize,
    label: impl Fn(CategoryId) -> String,
) -> (Vec<ListItem<'a>>, Option<usize>) {
    if ids.is_empty() {
        return (vec![ListItem::new(empty)], None);
    }
    let rows = ids.iter().map(|id| ListItem::new(label(*id))).collect();
    (rows, Some(index.min(ids.len() - 1)))
}

/// Name of the category `id`, or `missing`.
fn category_name<'a>(categories: &'a [Category], id: CategoryId, missing: &'a str) -> &'a str {
    categories
        .iter()
        .find(|c| c.id == id)
        .map_or(missing, |c| c.name.as_str())
}

impl App {
    pub(crate) fn render_category_direct_edit_picker(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
    ) {
        let state = self.category_direct_edit_state();
        let dirty = state.is_some_and(|state| {
            let current = state.rows.iter().map(|r| r.category_id);
            current.ne(state.original_category_ids.iter().copied())
        });
        let title = format!("Set Category{}", if dirty { " *" } else { "" });
        let Some(chunks) = picker_frame(frame, area, title, &DIRECT_EDIT_LAYOUT) else {
            return;
        };
        // Direct edit always opens with its state; there is nothing to draw without it.
        let Some(state) = state else {
            return;
        };
        let focus = state.focus;
        frame.render_widget(
            Paragraph::new(format!(
                "Column: {}  Item: {}  Row: {}/{}  Focus: {}",
                state.parent_name,
                truncate_board_cell(&state.item_label, 28),
                state.active_row.saturating_add(1),
                state.rows.len(),
                Self::category_direct_edit_focus_label(focus),
            ))
            .style(MUTED),
            chunks[0],
        );
        let exclusive = self
            .categories
            .iter()
            .find(|c| c.id == state.parent_id)
            .map_or("?", |c| if c.is_exclusive { "yes" } else { "no" });
        frame.render_widget(
            Paragraph::new(format!(
                "Scope: This column only  Parent: {} (exclusive: {exclusive})",
                state.parent_name
            ))
            .style(MUTED),
            chunks[1],
        );

        let rows: Vec<ListItem<'_>> = state
            .rows
            .iter()
            .enumerate()
            .map(|(idx, row)| {
                let label = if row.input.trimmed().is_empty() {
                    "(new row)"
                } else {
                    row.input.text()
                };
                let unresolved = if row.category_id.is_some() { "" } else { " *" };
                let style = if idx == state.active_row && focus != CategoryDirectEditFocus::Entries
                {
                    fg(Color::Cyan)
                } else {
                    Style::default()
                };
                ListItem::new(format!("{:>2}. {label}{unresolved}", idx + 1)).style(style)
            })
            .collect();
        let entries = picker_pane(
            "Assigned In This Column",
            focus == CategoryDirectEditFocus::Entries,
        );
        let mut entries_state = Self::list_state_for(chunks[2], Some(state.active_row));
        frame.render_stateful_widget(
            select_list(rows).block(entries),
            chunks[2],
            &mut entries_state,
        );

        let active_input = state.active_row().map_or("", |row| row.input.text());
        frame.render_widget(
            Paragraph::new(prefixed_input("Category> ", active_input)).block(picker_pane(
                "Edit Active Row",
                focus == CategoryDirectEditFocus::Input,
            )),
            chunks[3],
        );

        if let Some(name) = state.create_confirm_name.as_deref() {
            frame.render_widget(
                Paragraph::new(format!(
                    "Create \"{name}\" as a new child category in this column?\ny:confirm  Esc:cancel"
                ))
                .style(MUTED)
                .block(picker_pane("Create Category", false)),
                chunks[4],
            );
            frame.render_widget(
                Paragraph::new("S save draft  Esc cancel draft").style(MUTED),
                chunks[5],
            );
            return;
        }

        let matches = self.get_current_suggest_matches();
        let help_text = if active_input.trim().is_empty() {
            "Empty row: Enter removes row (or keeps one blank). S saves draft. Esc cancels draft."
        } else if matches.is_empty() {
            "No match: Enter opens create confirm. S saves only resolved rows. Esc cancels draft."
        } else {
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
        };
        let block = picker_pane(
            "Suggested Categories",
            focus == CategoryDirectEditFocus::Suggestions,
        );
        if matches.is_empty() {
            let empty_msg = if active_input.trim().is_empty() {
                "(no suggestions yet)"
            } else {
                "(no matches)"
            };
            frame.render_widget(Paragraph::new(empty_msg).block(block), chunks[4]);
        } else {
            let (items, selected) = category_rows(&matches, "", state.suggest_index, |id| {
                category_name(&self.categories, id, "?").to_string()
            });
            let mut list_state = Self::list_state_for(chunks[4], selected);
            frame.render_stateful_widget(
                select_list(items).block(block),
                chunks[4],
                &mut list_state,
            );
            Self::render_vertical_scrollbar(frame, chunks[4], matches.len(), list_state.offset());
        }
        frame.render_widget(muted_help(help_text), chunks[5]);
    }

    pub(crate) fn category_direct_edit_cursor_position(&self, area: Rect) -> Option<(u16, u16)> {
        if self.mode != Mode::CategoryDirectEdit {
            return None;
        }
        let cursor = self
            .active_category_direct_edit_row()
            .map_or_else(|| self.input.cursor(), |row| row.input.cursor());
        picker_cursor(area, &DIRECT_EDIT_LAYOUT, 3, "Category> ", cursor)
    }

    pub(crate) fn render_category_column_picker(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let layout = &COLUMN_PICKER_LAYOUT;
        let Some(chunks) = picker_frame(frame, area, "Set Category".into(), layout) else {
            return;
        };
        let Some(state) = self.category_column_picker.as_ref() else {
            return;
        };

        let selected_names: Vec<&str> = self
            .categories
            .iter()
            .filter(|c| state.selected_ids.contains(&c.id))
            .map(|c| c.name.as_str())
            .collect();
        let selected_display = if selected_names.is_empty() {
            "(none)".to_string()
        } else {
            selected_names.join(", ")
        };
        let mode = if state.is_exclusive {
            "single"
        } else {
            "multi"
        };
        frame.render_widget(
            muted_help(format!(
                "Column: {}  Mode: {mode}\nSelected: {}",
                state.parent_name,
                truncate_board_cell(&selected_display, 56),
            )),
            chunks[0],
        );

        frame.render_widget(
            Paragraph::new(state.item_label.as_str())
                .style(MUTED)
                .block(picker_pane("Item Context", false))
                .wrap(Wrap { trim: false })
                .scroll((state.item_preview_scroll, 0)),
            chunks[1],
        );

        frame.render_widget(
            Paragraph::new(vec![
                prefixed_input("Search or create> ", state.filter.text()),
                muted_line(
                    "Enter reuses an exact match or creates a new child category and saves it.",
                ),
            ])
            .block(picker_pane(
                "Search or Create",
                state.focus == CategoryColumnPickerFocus::FilterInput,
            )),
            chunks[2],
        );

        let matches = self.category_column_picker_matches();
        let empty = if state.filter.text().trim().is_empty() {
            "(type to search existing child categories)"
        } else {
            "(no exact match yet; Enter will create this as a new child)"
        };
        let (items, selected) = category_rows(&matches, empty, state.list_index, |id| {
            let mark = match (state.is_exclusive, state.selected_ids.contains(&id)) {
                (true, true) => "(*)",
                (true, false) => "( )",
                (false, true) => "[x]",
                (false, false) => "[ ]",
            };
            format!(
                "{mark} {}",
                category_name(&self.categories, id, "(missing)")
            )
        });
        let mut list_state = Self::list_state_for(chunks[3], selected);
        let list_focused = state.focus == CategoryColumnPickerFocus::List;
        frame.render_stateful_widget(
            select_list(items).block(picker_pane("Categories", list_focused)),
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
            muted_help(
                "Type to search or name a new category | Tab list | Space toggle in list | Enter use/create+save | Esc cancel",
            ),
            chunks[4],
        );
    }

    pub(crate) fn category_column_picker_cursor_position(&self, area: Rect) -> Option<(u16, u16)> {
        if self.mode != Mode::CategoryColumnPicker {
            return None;
        }
        let state = self
            .category_column_picker
            .as_ref()
            .filter(|state| state.focus == CategoryColumnPickerFocus::FilterInput)?;
        let (prefix, cursor) = ("Search or create> ", state.filter.cursor());
        picker_cursor(area, &COLUMN_PICKER_LAYOUT, 2, prefix, cursor)
    }

    pub(crate) fn render_board_add_column_picker(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
    ) {
        let Some(chunks) = picker_frame(frame, area, "Add Column".into(), &ADD_COLUMN_LAYOUT)
        else {
            return;
        };
        let state = self.board_add_column.as_ref();
        let header = state.map_or_else(
            || "Insert a category column".to_string(),
            |state| {
                let dir = match state.anchor.direction {
                    AddColumnDirection::Left => "left",
                    AddColumnDirection::Right => "right",
                };
                let section = self
                    .current_view()
                    .and_then(|v| v.sections.get(state.anchor.section_index))
                    .map_or("(missing)", |s| s.title.as_str());
                format!(
                    "Section: {section}  Insert {dir} of current column  Index: {}",
                    state.anchor.insert_index
                )
            },
        );
        frame.render_widget(muted_help(header), chunks[0]);

        let input_text = self.board_add_column_input_text().unwrap_or("");
        frame.render_widget(
            Paragraph::new(prefixed_input("Category> ", input_text))
                .block(picker_pane("Typeahead", false)),
            chunks[1],
        );

        let matches = self.get_board_add_column_suggest_matches();
        let empty = if input_text.trim().is_empty() {
            "(type to filter categories)"
        } else {
            "(no matches)"
        };
        let (items, selected) = category_rows(
            &matches,
            empty,
            state.map_or(0, |s| s.suggest_index),
            |id| category_name(&self.categories, id, "(missing)").to_string(),
        );
        let mut list_state = Self::list_state_for(chunks[2], state.and(selected));
        frame.render_stateful_widget(
            select_list(items).block(picker_pane("Categories", false)),
            chunks[2],
            &mut list_state,
        );

        frame.render_widget(
            muted_help(
                "Type filter | Up/Down select | Tab autocomplete | Enter insert | Esc cancel",
            ),
            chunks[3],
        );
    }

    pub(crate) fn board_add_column_cursor_position(&self, area: Rect) -> Option<(u16, u16)> {
        if self.mode != Mode::BoardAddColumnPicker {
            return None;
        }
        let cursor = self
            .board_add_column
            .as_ref()
            .map_or(0, |s| s.input.cursor());
        picker_cursor(area, &ADD_COLUMN_LAYOUT, 1, "Category> ", cursor)
    }
}
