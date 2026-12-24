use super::*;
use input_panel::{InputPanel, InputPanelFocus, InputPanelKind};

/// Border of the input panel: bold cyan.
const PANEL_BORDER: Style = fg(Color::Cyan).add_modifier(Modifier::BOLD);

/// Border of a focusable pane: bold yellow when focused, cyan otherwise.
pub(super) fn pane_border_style(focused: bool) -> Style {
    if focused {
        fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        fg(Color::Cyan)
    }
}

/// Bordered pane titled `"> label"` when focused, its border from `pane_border_style`.
pub(super) fn focus_pane(label: &str, focused: bool) -> Block<'static> {
    Block::bordered()
        .title(focus_title(label, focused))
        .border_style(pane_border_style(focused))
}

/// Terminal cursor for a one-row field drawn as `prefix_len` columns of
/// label then the clipped buffer text, clamped inside `rect`.
pub(super) fn text_field_cursor(
    rect: Rect,
    prefix_len: usize,
    text: &str,
    cursor: usize,
) -> (u16, u16) {
    let (_, visible_cursor) = clip_text_for_row(
        text,
        cursor,
        (rect.width as usize).saturating_sub(prefix_len),
        true,
    );
    let x = rect
        .x
        .saturating_add(prefix_len.min(u16::MAX as usize) as u16)
        .saturating_add(visible_cursor.min(u16::MAX as usize) as u16)
        .min(rect.x.saturating_add(rect.width.saturating_sub(1)));
    (x, rect.y)
}

/// Label before the main text field, e.g. `"> Name> "` or `"  Description: "`.
fn text_field_prefix(panel: &InputPanel, focused: bool) -> String {
    let label = match panel.kind {
        InputPanelKind::NameInput | InputPanelKind::CategoryCreate => "Name>",
        InputPanelKind::NumericValue => "Value>",
        InputPanelKind::WhenDate => return format!("{}{}: ", row_marker(focused), panel.date_name),
    };
    format!("{}{label} ", row_marker(focused))
}

/// `prefix` (bold yellow when focused) then `buffer` clipped to the rest of `width`.
fn field_spans(
    prefix: String,
    focused: bool,
    buffer: &text_buffer::TextBuffer,
    width: u16,
) -> Vec<Span<'static>> {
    let style = if focused {
        fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    let room = (width as usize).saturating_sub(prefix.chars().count());
    let (visible, _) = clip_text_for_row(buffer.text(), buffer.cursor(), room, focused);
    vec![Span::styled(prefix, style), Span::raw(visible)]
}

impl App {
    pub(crate) fn input_panel_cursor_position(
        &self,
        popup_area: Rect,
        panel: &InputPanel,
    ) -> Option<(u16, u16)> {
        if popup_area.width < 3 || popup_area.height < 3 {
            return None;
        }
        let regions = input_panel_popup_regions(popup_area, panel.kind)?;
        match panel.focus {
            InputPanelFocus::Text => Some(text_field_cursor(
                regions.text,
                text_field_prefix(panel, false).chars().count(),
                panel.text.text(),
                panel.text.cursor(),
            )),
            InputPanelFocus::TypePicker => None,
        }
    }

    pub(crate) fn render_input_panel(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        panel: &InputPanel,
    ) {
        frame.render_widget(Clear, area);

        let title = match panel.kind {
            InputPanelKind::NameInput => "Name",
            InputPanelKind::WhenDate => &format!("Edit {}", panel.date_name),
            InputPanelKind::NumericValue => "Set Value",
            InputPanelKind::CategoryCreate => "Create Category",
        };
        let dirty_marker = if panel.is_dirty() { " *" } else { "" };
        frame.render_widget(
            Block::bordered()
                .title(format!("{title}{dirty_marker}"))
                .title_style(fg(Color::White))
                .border_style(PANEL_BORDER),
            area,
        );

        let Some(regions) = input_panel_popup_regions(area, panel.kind) else {
            return;
        };
        // Text field
        let text_focused = panel.focus == InputPanelFocus::Text;
        let text_prefix = text_field_prefix(panel, text_focused);
        let text_spans = field_spans(text_prefix, text_focused, &panel.text, regions.text.width);
        frame.render_widget(Paragraph::new(Line::from(text_spans)), regions.text);

        // Context row: what the value is for.
        if let Some(context_rect) = regions.context {
            let context = match panel.kind {
                InputPanelKind::NumericValue if !panel.preview_context.is_empty() => {
                    Some((format!("  {}", panel.preview_context), MUTED))
                }
                InputPanelKind::WhenDate => {
                    Some((format!("Item: {}", panel.preview_context), MUTED))
                }
                _ => None,
            };
            if let Some((text, style)) = context {
                frame.render_widget(Paragraph::new(text).style(style), context_rect);
            }
        }

        // Type picker (CategoryCreate only)
        if let Some(type_rect) = regions.type_picker {
            let type_focused = panel.focus == InputPanelFocus::TypePicker;
            let kinds = match panel.value_kind {
                CategoryValueKind::Tag => "[Tag]   Numeric    Date ",
                CategoryValueKind::Numeric => " Tag   [Numeric]   Date ",
                CategoryValueKind::Date => " Tag    Numeric   [Date]",
            };
            let type_style = if type_focused {
                fg(Color::Cyan)
            } else {
                Style::default()
            };
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(format!("{}Type:   ", row_marker(type_focused)), type_style),
                    Span::raw(kinds),
                ])),
                type_rect,
            );
        }

        // Help row
        let base_help = match (panel.focus, panel.kind) {
            (InputPanelFocus::Text, InputPanelKind::NumericValue) => {
                "Type value  Enter/Ctrl-S:save  Esc:cancel"
            }
            (InputPanelFocus::Text, InputPanelKind::NameInput) => {
                "Type name  Enter/Ctrl-S:save  Esc:cancel"
            }
            (InputPanelFocus::Text, InputPanelKind::WhenDate) => "Enter/Ctrl-S:save  Esc:cancel",
            (InputPanelFocus::Text, InputPanelKind::CategoryCreate) => {
                "Type name  Enter/Ctrl-S:save  Esc:cancel  Tab:next"
            }
            (InputPanelFocus::TypePicker, _) => {
                "Space or Left/Right:type  Enter:save  Tab:name  Esc:cancel"
            }
        };
        let when_error = panel.kind == InputPanelKind::WhenDate
            && (self.status.starts_with("Could not parse")
                || self.status.starts_with("Only When can repeat"));
        let (help_text, help_style) = if when_error {
            (self.status.clone(), fg(Color::LightRed))
        } else {
            (base_help.to_string(), Style::default())
        };
        frame.render_widget(Paragraph::new(help_text).style(help_style), regions.help);

        // Second help line for WhenDate: supported format hints. On error it
        // stays blank (line 1 already shows the error).
        if let Some(help2_rect) = regions.help2 {
            let (hint_text, hint_style) = if when_error {
                ("", fg(Color::LightRed))
            } else {
                (
                    if panel.date_name == "When" {
                        "tomorrow, next friday, in 2 weeks, every monday, YYYY-MM-DD"
                    } else {
                        "tomorrow, next friday, in 2 weeks, YYYY-MM-DD. Empty clears it"
                    },
                    MUTED,
                )
            };
            frame.render_widget(Paragraph::new(hint_text).style(hint_style), help2_rect);
        }
    }
}
