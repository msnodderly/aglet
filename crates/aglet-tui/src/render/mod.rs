use crate::modes::category::{
    condition_match_mode_label, date_condition_draft_feedback, draft_match_label,
    draft_uses_range_fields, draft_uses_value_field, draft_value_label, DateDraftMessageSeverity,
};
use crate::*;
use aglet_core::date_rules::render_date_source;
use aglet_core::model::ConditionMatchMode;
use kit::*;

mod board;
mod category_manager;
mod footer;
mod global_settings;
mod input_panel_view;
mod item_assign;
mod item_details;
// Helpers not yet used by any screen are kept for the conversions in progress.
#[allow(dead_code)]
mod kit;
mod link_wizard;
mod pickers;
mod suggestion_review;
mod view_edit;

pub(crate) const MUTED_TEXT_COLOR: Color = Color::Rgb(140, 140, 140);
const CATEGORY_MANAGER_PANE_IDLE: Color = Color::Rgb(82, 92, 112);
const CATEGORY_MANAGER_PANE_FOCUS: Color = Color::LightCyan;
const CATEGORY_MANAGER_TEXT_ENTRY: Color = Color::LightMagenta;
const CATEGORY_MANAGER_EDIT_FOCUS: Color = Color::Yellow;
const ITEM_NOTE_PLACEHOLDER_TEXT: &str = "Notes, context, links, ideas, next actions...";
const CATEGORY_NOTE_PLACEHOLDER_TEXT: &str =
    "Describe the purpose of this category.\nIncluded in AI classification context when enabled.";
const ALSO_MATCH_PLACEHOLDER_TEXT: &str = "One term or phrase per line...";
const FOOTER_HEIGHT: u16 = 4;
const CATEGORY_DETAILS_INFO_HEIGHT: u16 = 5;
const CATEGORY_DETAILS_INFO_HEIGHT_NUMERIC: u16 = 6;

fn clip_text_for_row(
    text: &str,
    cursor: usize,
    width: usize,
    around_cursor: bool,
) -> (String, usize) {
    if width == 0 {
        return (String::new(), 0);
    }
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let cursor = cursor.min(len);
    if len <= width {
        return (text.to_string(), cursor);
    }
    if width == 1 {
        return ("…".to_string(), 0);
    }
    if !around_cursor {
        let keep = width.saturating_sub(1);
        let prefix: String = chars.iter().take(keep).collect();
        return (format!("{prefix}…"), cursor.min(keep.saturating_sub(1)));
    }

    let mut left = cursor
        .saturating_sub(width / 2)
        .min(len.saturating_sub(width));
    let mut right = (left + width).min(len);
    if cursor >= right {
        right = (cursor + 1).min(len);
        left = right.saturating_sub(width);
    }

    let left_ellipsis = left > 0;
    let right_ellipsis = right < len;
    let mut inner_width = width;
    if left_ellipsis {
        inner_width = inner_width.saturating_sub(1);
    }
    if right_ellipsis {
        inner_width = inner_width.saturating_sub(1);
    }

    let mut inner_left = left.min(len.saturating_sub(inner_width));
    if cursor < inner_left {
        inner_left = cursor;
    }
    if cursor >= inner_left.saturating_add(inner_width) {
        inner_left = cursor.saturating_add(1).saturating_sub(inner_width);
    }
    let inner_right = (inner_left + inner_width).min(len);

    let mut out = String::new();
    if left_ellipsis {
        out.push('…');
    }
    out.extend(chars[inner_left..inner_right].iter());
    if right_ellipsis {
        out.push('…');
    }
    let cursor_visible = (if left_ellipsis { 1 } else { 0 })
        + cursor
            .saturating_sub(inner_left)
            .min(inner_width.saturating_sub(1));
    (out, cursor_visible)
}

/// Build spans for inline-edited text with a visible block cursor.
/// `prefix` is rendered with `prefix_style`, the text around the cursor in `text_style`,
/// and the cursor character itself with inverted fg/bg so it stands out against any background.
fn inline_edit_spans<'a>(
    prefix: &str,
    text: &str,
    cursor_pos: usize,
    prefix_style: Style,
    text_style: Style,
) -> Vec<Span<'a>> {
    let chars: Vec<char> = text.chars().collect();
    let pos = cursor_pos.min(chars.len());
    let before: String = chars[..pos].iter().collect();
    let cursor_char: String = if pos < chars.len() {
        chars[pos].to_string()
    } else {
        " ".to_string()
    };
    let after: String = if pos < chars.len() {
        chars[pos + 1..].iter().collect()
    } else {
        String::new()
    };
    let cursor_style = Style::default()
        .fg(Color::Black)
        .bg(Color::White)
        .add_modifier(Modifier::BOLD);
    let mut spans = vec![Span::styled(prefix.to_string(), prefix_style)];
    if !before.is_empty() {
        spans.push(Span::styled(before, text_style));
    }
    spans.push(Span::styled(cursor_char, cursor_style));
    if !after.is_empty() {
        spans.push(Span::styled(after, text_style));
    }
    spans
}

impl App {
    pub(crate) fn list_state_for(area: Rect, selected_line: Option<usize>) -> ListState {
        let mut state = ListState::default().with_selected(selected_line);
        *state.offset_mut() = list_scroll_for_selected_line(area, selected_line) as usize;
        state
    }

    fn table_state_for(area: Rect, selected_row: Option<usize>) -> TableState {
        let mut state = TableState::default().with_selected(selected_row);
        *state.offset_mut() = list_scroll_for_selected_line(area, selected_row) as usize;
        state
    }

    fn stable_table_offset(
        area: Rect,
        selected_row: Option<usize>,
        preferred_offset: usize,
        item_count: usize,
    ) -> usize {
        if item_count == 0 {
            return 0;
        }
        let clamped_preferred = preferred_offset.min(item_count.saturating_sub(1));
        let Some(selected_row) = selected_row else {
            return clamped_preferred;
        };
        let viewport_rows = area.height.saturating_sub(2) as usize;
        if viewport_rows == 0 {
            return 0;
        }
        let selected_visible = selected_row >= clamped_preferred
            && selected_row < clamped_preferred.saturating_add(viewport_rows);
        if selected_visible {
            clamped_preferred
        } else {
            list_scroll_for_selected_line(area, Some(selected_row)) as usize
        }
    }

    fn stable_list_offset(
        area: Rect,
        selected_line: Option<usize>,
        preferred_offset: usize,
        item_count: usize,
    ) -> usize {
        if item_count == 0 {
            return 0;
        }
        let clamped_preferred = preferred_offset.min(item_count.saturating_sub(1));
        let Some(selected_line) = selected_line else {
            return clamped_preferred;
        };
        let viewport_rows = area.height.saturating_sub(2) as usize;
        if viewport_rows == 0 {
            return 0;
        }
        let selected_visible = selected_line >= clamped_preferred
            && selected_line < clamped_preferred.saturating_add(viewport_rows);
        if selected_visible {
            clamped_preferred
        } else {
            list_scroll_for_selected_line(area, Some(selected_line)) as usize
        }
    }

    pub(crate) fn render_vertical_scrollbar(
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        content_len: usize,
        position: usize,
    ) {
        let mut scrollbar_state = ScrollbarState::new(content_len.max(1))
            .position(position.min(content_len.saturating_sub(1)));
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight),
            area,
            &mut scrollbar_state,
        );
    }

    pub(crate) fn draw(&mut self, frame: &mut ratatui::Frame<'_>) {
        let show_search_bar = !(matches!(
            self.mode,
            Mode::ViewEdit | Mode::CategoryManager | Mode::GlobalSettings
        ) || self.mode == Mode::InputPanel
            && self.name_input_context == Some(NameInputContext::CategoryCreate));

        let layout = if show_search_bar {
            Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(1),
                    Constraint::Length(1),
                    Constraint::Min(1),
                    Constraint::Length(FOOTER_HEIGHT),
                ])
                .split(frame.area())
        } else {
            Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(1),
                    Constraint::Min(1),
                    Constraint::Length(FOOTER_HEIGHT),
                ])
                .split(frame.area())
        };

        let header = self.render_header();
        frame.render_widget(header, layout[0]);

        let (main_area, footer_area) = if show_search_bar {
            self.render_search_bar(frame, layout[1]);
            (layout[2], layout[3])
        } else {
            (layout[1], layout[2])
        };

        // Auto-scroll the board so the focused slot is visible.
        let board_viewport_height = if self.show_preview {
            // Preview splits main_area 60/40; board gets the top 60%.
            main_area.height * 60 / 100
        } else {
            main_area.height
        };
        self.ensure_focused_slot_visible(board_viewport_height);

        self.render_main(frame, main_area);

        let footer = self.render_footer(footer_area.width);
        frame.render_widget(footer, footer_area);
        if let Some((x, y)) = self.input_cursor_position(footer_area) {
            frame.set_cursor_position((x, y));
        }
        if self.mode == Mode::InputPanel {
            if let Some(mut panel) = self.input_panel.take() {
                let popup_area = input_panel_popup_area(frame.area(), panel.kind);
                self.render_input_panel(frame, popup_area, &mut panel);
                if panel.details_popup_open {
                    self.render_input_panel_details_popup(
                        frame,
                        centered_rect(58, 68, frame.area()),
                        &panel,
                    );
                } else if let Some((x, y)) = self.input_panel_cursor_position(popup_area, &panel) {
                    frame.set_cursor_position((x, y));
                }
                self.input_panel = Some(panel);
            }
        }
        if let Mode::ViewPicker { index } | Mode::ViewDeleteConfirm { index } = self.mode {
            modes::view_picker::render(
                frame,
                centered_rect(60, 60, frame.area()),
                &self.views,
                index,
            );
        }
        if matches!(self.mode, Mode::ItemAssignPicker | Mode::ItemAssignInput) {
            let popup_area = centered_rect(88, 72, frame.area());
            self.render_item_assign_picker(frame, popup_area);
            if let Some((x, y)) = self.item_assign_input_cursor_position(popup_area) {
                frame.set_cursor_position((x, y));
            }
        }
        if self.mode == Mode::LinkWizard {
            let popup_area = centered_rect(72, 72, frame.area());
            self.render_link_wizard(frame, popup_area);
            if let Some((x, y)) = self.link_wizard_cursor_position(popup_area) {
                frame.set_cursor_position((x, y));
            }
        }
        if self.mode == Mode::CategoryDirectEdit {
            let popup_area = centered_rect(64, 62, frame.area());
            self.render_category_direct_edit_picker(frame, popup_area);
            if let Some((x, y)) = self.category_direct_edit_cursor_position(popup_area) {
                frame.set_cursor_position((x, y));
            }
        }
        if self.mode == Mode::CategoryColumnPicker {
            let popup_area = centered_rect(62, 58, frame.area());
            self.render_category_column_picker(frame, popup_area);
            if let Some((x, y)) = self.category_column_picker_cursor_position(popup_area) {
                frame.set_cursor_position((x, y));
            }
        }
        if self.mode == Mode::BoardAddColumnPicker {
            let popup_area = centered_rect(58, 56, frame.area());
            self.render_board_add_column_picker(frame, popup_area);
            if let Some((x, y)) = self.board_add_column_cursor_position(popup_area) {
                frame.set_cursor_position((x, y));
            }
        }
        self.render_confirm_popup(frame, frame.area());
        if let Mode::HelpPanel { scroll } = self.mode {
            // Wide terminals get a wider popup so the help content can render
            // in two side-by-side columns.
            let width_pct = if frame.area().width >= 160 { 72 } else { 52 };
            modes::help_panel::render(frame, centered_rect(width_pct, 90, frame.area()), scroll);
        }
        if self.mode == Mode::SuggestionReview {
            self.render_suggestion_review(frame, centered_rect(80, 70, frame.area()));
        }
    }
}
