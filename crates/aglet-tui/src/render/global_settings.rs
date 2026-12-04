use super::*;

impl App {
    pub(crate) fn render_global_settings(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        self.render_board_columns(frame, area);

        let popup_area = centered_rect(62, 55, area);
        frame.render_widget(Clear, popup_area);

        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(2),
                Constraint::Min(4),
                Constraint::Length(1),
            ])
            .split(
                Block::default()
                    .title(" Global Settings ")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS))
                    .inner(popup_area),
            );

        frame.render_widget(
            Block::default()
                .title(" Global Settings ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS)),
            popup_area,
        );

        let ready_name = self
            .workflow_config
            .ready_category_id
            .and_then(|id| self.categories.iter().find(|c| c.id == id))
            .map(|c| c.name.as_str())
            .unwrap_or("(unset)");
        let claim_name = self
            .workflow_config
            .claim_category_id
            .and_then(|id| self.categories.iter().find(|c| c.id == id))
            .map(|c| c.name.as_str())
            .unwrap_or("(unset)");

        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    "Settings apply immediately.",
                    Style::default().fg(MUTED_TEXT_COLOR),
                )),
                Line::from(Span::styled(
                    "Open workflow rows with Enter to choose or clear categories.",
                    Style::default().fg(MUTED_TEXT_COLOR),
                )),
            ]),
            outer[0],
        );

        let selected_row = self.global_settings_selected_row();
        let visible = self.global_settings_visible_rows();
        let rows: Vec<ListItem> = visible
            .iter()
            .map(|row| {
                let text = match row {
                    GlobalSettingsRow::AutoRefresh => {
                        format!("Auto-refresh        < {} >", self.auto_refresh_mode_label())
                    }
                    GlobalSettingsRow::SearchMode => {
                        format!("Search mode         < {} >", self.search_mode_label())
                    }
                    GlobalSettingsRow::SectionBorders => {
                        format!(
                            "Section borders     < {} >",
                            self.section_border_mode_label()
                        )
                    }
                    GlobalSettingsRow::NoteGlyphs => {
                        format!("Note glyphs         < {} >", self.show_note_glyphs_label())
                    }
                    GlobalSettingsRow::LiteralClassificationMode => {
                        format!(
                            "Literal classify    < {} >",
                            modes::classification::literal_mode_label(
                                self.classification.ui.config.literal_mode
                            )
                        )
                    }
                    GlobalSettingsRow::SemanticClassificationMode => {
                        format!(
                            "Semantic classify   < {} >",
                            modes::classification::semantic_mode_label(
                                self.classification.ui.config.semantic_mode
                            )
                        )
                    }
                    GlobalSettingsRow::SemanticProvider => {
                        let mut text = format!(
                            "Semantic provider   < {} >",
                            modes::global_settings::semantic_provider_label(
                                self.classification.ui.config.semantic_provider
                            )
                        );
                        // Env-var check only; provider reachability is out of
                        // scope. This is the fixable place, so warn here
                        // instead of on every save.
                        let endpoint = self.classification.ui.config.semantic_endpoint();
                        let missing_key_var = endpoint
                            .api_key_env
                            .filter(|_| endpoint.api_key().is_none());
                        if let Some(var) = missing_key_var {
                            text.push_str(&format!("   \u{26A0} {var} not set"));
                        }
                        text
                    }
                    GlobalSettingsRow::OllamaBaseUrl => {
                        format!(
                            "  Base URL          {}",
                            self.classification.ui.config.ollama.base_url
                        )
                    }
                    GlobalSettingsRow::OllamaModel => {
                        format!(
                            "  Model             {}",
                            self.classification.ui.config.ollama.model
                        )
                    }
                    GlobalSettingsRow::OllamaTimeout => {
                        format!(
                            "  Timeout           {}s",
                            self.classification.ui.config.ollama.timeout_secs
                        )
                    }
                    GlobalSettingsRow::OpenRouterModel => {
                        format!(
                            "  Model             {}",
                            self.classification.ui.config.openrouter.model
                        )
                    }
                    GlobalSettingsRow::OpenRouterTimeout => {
                        format!(
                            "  Timeout           {}s",
                            self.classification.ui.config.openrouter.timeout_secs
                        )
                    }
                    GlobalSettingsRow::OpenAiModel => {
                        format!(
                            "  Model             {}",
                            self.classification.ui.config.openai.model
                        )
                    }
                    GlobalSettingsRow::OpenAiTimeout => {
                        format!(
                            "  Timeout           {}s",
                            self.classification.ui.config.openai.timeout_secs
                        )
                    }
                    GlobalSettingsRow::WorkflowReady => {
                        format!("Ready category       {ready_name}")
                    }
                    GlobalSettingsRow::WorkflowClaim => {
                        format!("Claim category       {claim_name}")
                    }
                };
                ListItem::new(Line::from(text))
            })
            .collect();
        let mut list_state = Self::list_state_for(outer[1], Some(selected_row));
        frame.render_stateful_widget(
            List::new(rows)
                .highlight_symbol("> ")
                .highlight_style(selected_row_style())
                .block(
                    Block::default()
                        .title(" Settings ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(CATEGORY_MANAGER_EDIT_FOCUS)),
                ),
            outer[1],
            &mut list_state,
        );

        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "j/k:move  Space/←/→:cycle/toggle  Enter:pick/edit  Esc:close",
                Style::default().fg(MUTED_TEXT_COLOR),
            ))),
            outer[2],
        );

        if self
            .settings
            .workflow_role_picker
            .as_ref()
            .is_some_and(|picker| picker.origin == WorkflowRolePickerOrigin::GlobalSettings)
        {
            self.render_workflow_role_picker_overlay(frame, area);
        }

        if let Some(picker) = &self.settings.ollama_model_picker {
            self.render_ollama_model_picker_overlay(frame, area, picker);
        }
    }

    fn render_ollama_model_picker_overlay(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        picker: &OllamaModelPickerState,
    ) {
        let height = (picker.models.len() as u16 + 6).min(area.height.saturating_sub(4));
        let width = 50u16.min(area.width.saturating_sub(4));
        let x = area.x + (area.width.saturating_sub(width)) / 2;
        let y = area.y + (area.height.saturating_sub(height)) / 2;
        let popup_area = Rect::new(x, y, width, height);
        frame.render_widget(Clear, popup_area);

        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(1),
                Constraint::Length(1),
            ])
            .split(
                Block::default()
                    .title(" Pick Ollama Model ")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS))
                    .inner(popup_area),
            );

        frame.render_widget(
            Block::default()
                .title(" Pick Ollama Model ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS)),
            popup_area,
        );

        let current_model = &self.classification.ui.config.ollama.model;
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!("Current: {current_model}"),
                Style::default().fg(MUTED_TEXT_COLOR),
            ))),
            outer[0],
        );

        let rows: Vec<ListItem<'_>> = picker
            .models
            .iter()
            .map(|model| {
                let suffix = if model == current_model {
                    " [current]"
                } else {
                    ""
                };
                ListItem::new(Line::from(format!("{model}{suffix}")))
            })
            .collect();

        let mut list_state = Self::list_state_for(outer[1], Some(picker.selected_index));
        frame.render_stateful_widget(
            List::new(rows)
                .highlight_symbol("> ")
                .highlight_style(selected_row_style()),
            outer[1],
            &mut list_state,
        );

        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "j/k:navigate  Enter:select  Esc:cancel",
                Style::default().fg(MUTED_TEXT_COLOR),
            ))),
            outer[2],
        );
    }

    pub(crate) fn render_workflow_role_picker_overlay(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
    ) {
        let Some(picker) = &self.settings.workflow_role_picker else {
            return;
        };
        let row_indices = self.workflow_role_picker_row_indices();
        let role_label = if picker.role_index == 0 {
            "Ready Queue"
        } else {
            "Claim Result"
        };
        let current_name = if picker.role_index == 0 {
            self.workflow_config
                .ready_category_id
                .and_then(|id| self.categories.iter().find(|c| c.id == id))
                .map(|c| c.name.as_str())
                .unwrap_or("(unset)")
        } else {
            self.workflow_config
                .claim_category_id
                .and_then(|id| self.categories.iter().find(|c| c.id == id))
                .map(|c| c.name.as_str())
                .unwrap_or("(unset)")
        };
        let w = area.width.min(64);
        let h = area.height.min(22);
        let x = area.x + area.width.saturating_sub(w) / 2;
        let y = area.y + area.height.saturating_sub(h) / 2;
        let overlay_area = Rect::new(x, y, w, h);
        frame.render_widget(Clear, overlay_area);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(5),
                Constraint::Min(8),
                Constraint::Length(1),
            ])
            .split(overlay_area);

        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    format!("Choose the category used as {role_label}."),
                    Style::default().fg(MUTED_TEXT_COLOR),
                )),
                Line::from(Span::styled(
                    format!("Current: {current_name}"),
                    Style::default().fg(MUTED_TEXT_COLOR),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "Only normal tag categories can be used here.",
                    Style::default().fg(MUTED_TEXT_COLOR),
                )),
            ])
            .block(
                Block::default()
                    .title(format!(" Pick {role_label} "))
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(CATEGORY_MANAGER_PANE_FOCUS)),
            )
            .wrap(Wrap { trim: false }),
            chunks[0],
        );

        let items: Vec<ListItem<'_>> = if row_indices.is_empty() {
            vec![ListItem::new(Line::from(Span::styled(
                "(no eligible categories)",
                Style::default().fg(MUTED_TEXT_COLOR),
            )))]
        } else {
            row_indices
                .iter()
                .filter_map(|row_index| self.category_rows.get(*row_index))
                .map(|row| {
                    let mut suffixes = Vec::new();
                    if row.is_exclusive {
                        suffixes.push("exclusive");
                    }
                    if self.workflow_config.ready_category_id == Some(row.id) {
                        suffixes.push("ready");
                    }
                    if self.workflow_config.claim_category_id == Some(row.id) {
                        suffixes.push("claim");
                    }
                    let suffix = if suffixes.is_empty() {
                        String::new()
                    } else {
                        format!(" [{}]", suffixes.join(","))
                    };
                    let text = format!(
                        "{}{}{}",
                        "  ".repeat(row.depth),
                        with_note_marker(row.name.clone(), self.show_note_glyphs && row.has_note),
                        suffix
                    );
                    ListItem::new(Line::from(text))
                })
                .collect()
        };

        let selected_row = if row_indices.is_empty() {
            None
        } else {
            Some(picker.row_index.min(row_indices.len().saturating_sub(1)))
        };
        let mut state = ListState::default().with_selected(selected_row);
        let stable_offset = Self::stable_list_offset(
            chunks[1],
            selected_row,
            picker.scroll_offset.get(),
            items.len(),
        );
        picker.scroll_offset.set(stable_offset);
        *state.offset_mut() = stable_offset;
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("> ")
                .highlight_style(selected_row_style())
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(CATEGORY_MANAGER_EDIT_FOCUS)),
                ),
            chunks[1],
            &mut state,
        );
        Self::render_vertical_scrollbar(frame, chunks[1], row_indices.len(), state.offset());

        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "j/k:select  Enter:assign  x:clear  Esc:back",
                Style::default().fg(MUTED_TEXT_COLOR),
            ))),
            chunks[2],
        );
    }
}
