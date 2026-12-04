//! Shared render helpers for the styles, blocks, and rect math that screens
//! repeat. Every helper produces exactly what the long form it replaces did.
//!
//! Ratatui already has short forms for two other repeated patterns; use them:
//! - `Layout::vertical([..]).split(area)` (or `.areas(area)` to destructure)
//!   equals `Layout::default().direction(Direction::Vertical).constraints([..]).split(area)`.
//! - `Block::bordered()` equals `Block::default().borders(Borders::ALL)`.
use super::*;
use std::borrow::Cow;

/// Muted gray text style for hints and secondary copy.
pub(crate) const MUTED: Style = fg(MUTED_TEXT_COLOR);

/// Selected-row style: black on cyan, bold.
pub(crate) const SELECTED_BOLD: Style = Style::new()
    .fg(Color::Black)
    .bg(Color::Cyan)
    .add_modifier(Modifier::BOLD);

/// Same as `Style::default().fg(color)`.
pub(crate) const fn fg(color: Color) -> Style {
    Style::new().fg(color)
}

/// One line of muted text.
pub(crate) fn muted_line<'a>(text: impl Into<Cow<'a, str>>) -> Line<'a> {
    Line::from(Span::styled(text, MUTED))
}

/// Bordered block with a title and a border color.
pub(crate) fn titled_block<'a>(title: impl Into<Line<'a>>, border: Color) -> Block<'a> {
    bordered_block(border).title(title)
}

/// Bordered block with a border color and no title.
pub(crate) fn bordered_block<'a>(border: Color) -> Block<'a> {
    Block::bordered().border_style(fg(border))
}

/// Pane title: `"> label"` when focused, `"label"` otherwise.
pub(crate) fn focus_title(label: &str, focused: bool) -> String {
    if focused {
        format!("> {label}")
    } else {
        label.to_string()
    }
}

/// Row marker: `"> "` when active, two spaces otherwise.
pub(crate) fn row_marker(active: bool) -> &'static str {
    if active {
        "> "
    } else {
        "  "
    }
}

/// Row style: `SELECTED_BOLD` when active, default otherwise.
pub(crate) fn row_style(active: bool) -> Style {
    if active {
        SELECTED_BOLD
    } else {
        Style::default()
    }
}

/// List with the standard `"> "` highlight symbol and selected-row style.
pub(crate) fn select_list<'a>(items: Vec<ListItem<'a>>) -> List<'a> {
    List::new(items)
        .highlight_symbol("> ")
        .highlight_style(selected_row_style())
}

/// Area inside a one-cell border. Not `Block::inner`, which differs on empty rects.
pub(crate) fn inner_area(area: Rect) -> Rect {
    Rect {
        x: area.x.saturating_add(1),
        y: area.y.saturating_add(1),
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}

/// Centers a `width` x `height` overlay in `area` (no clamping), clears it, returns it.
pub(crate) fn overlay(frame: &mut ratatui::Frame<'_>, area: Rect, width: u16, height: u16) -> Rect {
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    let rect = Rect::new(x, y, width, height);
    frame.render_widget(Clear, rect);
    rect
}

/// Cursor for text typed after `prefix` in a bordered input box, clamped inside the box.
pub(crate) fn boxed_input_cursor(input_box: Rect, prefix: &str, cursor: usize) -> (u16, u16) {
    let prefix_len = prefix.chars().count().min(u16::MAX as usize) as u16;
    let cursor_chars = cursor.min(u16::MAX as usize) as u16;
    let max_x = input_box
        .x
        .saturating_add(input_box.width.saturating_sub(2));
    let x = input_box
        .x
        .saturating_add(1)
        .saturating_add(prefix_len)
        .saturating_add(cursor_chars)
        .min(max_x);
    (x, input_box.y.saturating_add(1))
}

/// Name of category `id` from a name map, or `"(deleted)"`.
pub(crate) fn name_or_deleted(names: &HashMap<CategoryId, String>, id: CategoryId) -> String {
    names
        .get(&id)
        .cloned()
        .unwrap_or_else(|| "(deleted)".to_string())
}
