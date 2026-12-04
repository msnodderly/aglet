use super::*;

impl App {
    pub(crate) fn render_global_settings(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        self.render_board_columns(frame, area);

        let popup_area = centered_rect(62, 55, area);
        frame.render_widget(Clear, popup_area);
        let block = titled_block(" Global Settings ", CATEGORY_MANAGER_PANE_FOCUS);
        let [intro_area, list_area, hint_area] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(4),
            Constraint::Length(1),
        ])
        .areas(block.inner(popup_area));
        frame.render_widget(block, popup_area);

        frame.render_widget(
            Paragraph::new(vec![
                muted_line("Settings apply immediately."),
                muted_line("Open workflow rows with Enter to choose or clear categories."),
            ]),
            intro_area,
        );

        let rows: Vec<ListItem> = self
            .global_settings_visible_rows()
            .into_iter()
            .map(|row| ListItem::new(Line::from(self.global_settings_row_text(row))))
            .collect();
        let mut list_state =
            Self::list_state_for(list_area, Some(self.global_settings_selected_row()));
        frame.render_stateful_widget(
            select_list(rows).block(titled_block(" Settings ", CATEGORY_MANAGER_EDIT_FOCUS)),
            list_area,
            &mut list_state,
        );

        frame.render_widget(
            Paragraph::new(muted_line(
                "j/k:move  Space/←/→:cycle/toggle  Enter:pick/edit  Esc:close",
            )),
            hint_area,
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

    /// One settings row: the padded label, then the value.
    fn global_settings_row_text(&self, row: GlobalSettingsRow) -> String {
        use modes::classification::{literal_mode_label, semantic_mode_label};
        use GlobalSettingsRow::*;
        let config = &self.classification.ui.config;
        let cycle = |value: &str| format!("< {value} >");
        let (label, value) = match row {
            AutoRefresh => (
                "Auto-refresh        ",
                cycle(self.auto_refresh_mode_label()),
            ),
            SearchMode => ("Search mode         ", cycle(self.search_mode_label())),
            SectionBorders => (
                "Section borders     ",
                cycle(self.section_border_mode_label()),
            ),
            NoteGlyphs => ("Note glyphs         ", cycle(self.show_note_glyphs_label())),
            LiteralClassificationMode => {
                let value = cycle(literal_mode_label(config.literal_mode));
                ("Literal classify    ", value)
            }
            SemanticClassificationMode => {
                let value = cycle(semantic_mode_label(config.semantic_mode));
                ("Semantic classify   ", value)
            }
            SemanticProvider => {
                let provider =
                    modes::global_settings::semantic_provider_label(config.semantic_provider);
                let mut value = cycle(provider);
                // Env-var check only; provider reachability is out of
                // scope. This is the fixable place, so warn here
                // instead of on every save.
                let endpoint = config.semantic_endpoint();
                let missing_key_var = endpoint
                    .api_key_env
                    .filter(|_| endpoint.api_key().is_none());
                if let Some(var) = missing_key_var {
                    value.push_str(&format!("   \u{26A0} {var} not set"));
                }
                ("Semantic provider   ", value)
            }
            OllamaBaseUrl => ("  Base URL          ", config.ollama.base_url.clone()),
            OllamaModel => ("  Model             ", config.ollama.model.clone()),
            OllamaTimeout => (
                "  Timeout           ",
                format!("{}s", config.ollama.timeout_secs),
            ),
            OpenRouterModel => ("  Model             ", config.openrouter.model.clone()),
            OpenRouterTimeout => {
                let value = format!("{}s", config.openrouter.timeout_secs);
                ("  Timeout           ", value)
            }
            OpenAiModel => ("  Model             ", config.openai.model.clone()),
            OpenAiTimeout => (
                "  Timeout           ",
                format!("{}s", config.openai.timeout_secs),
            ),
            WorkflowReady => {
                let name = self.category_name_or_unset(self.workflow_config.ready_category_id);
                ("Ready category       ", name.to_string())
            }
            WorkflowClaim => {
                let name = self.category_name_or_unset(self.workflow_config.claim_category_id);
                ("Claim category       ", name.to_string())
            }
        };
        format!("{label}{value}")
    }

    /// Name of the category with `id`, or `"(unset)"`.
    fn category_name_or_unset(&self, id: Option<CategoryId>) -> &str {
        id.and_then(|id| self.categories.iter().find(|c| c.id == id))
            .map(|c| c.name.as_str())
            .unwrap_or("(unset)")
    }

    fn render_ollama_model_picker_overlay(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        picker: &OllamaModelPickerState,
    ) {
        let height = (picker.models.len() as u16 + 6).min(area.height.saturating_sub(4));
        let width = 50u16.min(area.width.saturating_sub(4));
        let popup_area = overlay(frame, area, width, height);
        let block = titled_block(" Pick Ollama Model ", CATEGORY_MANAGER_PANE_FOCUS);
        let [current_area, list_area, hint_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(block.inner(popup_area));
        frame.render_widget(block, popup_area);

        let current_model = &self.classification.ui.config.ollama.model;
        frame.render_widget(
            Paragraph::new(muted_line(format!("Current: {current_model}"))),
            current_area,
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
        let mut list_state = Self::list_state_for(list_area, Some(picker.selected_index));
        frame.render_stateful_widget(select_list(rows), list_area, &mut list_state);

        frame.render_widget(
            Paragraph::new(muted_line("j/k:navigate  Enter:select  Esc:cancel")),
            hint_area,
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
        let (role_label, current_id) = if picker.role_index == 0 {
            ("Ready Queue", self.workflow_config.ready_category_id)
        } else {
            ("Claim Result", self.workflow_config.claim_category_id)
        };
        let current_name = self.category_name_or_unset(current_id);
        let overlay_area = overlay(frame, area, area.width.min(64), area.height.min(22));
        let [intro_area, list_area, hint_area] = Layout::vertical([
            Constraint::Length(5),
            Constraint::Min(8),
            Constraint::Length(1),
        ])
        .areas(overlay_area);

        frame.render_widget(
            Paragraph::new(vec![
                muted_line(format!("Choose the category used as {role_label}.")),
                muted_line(format!("Current: {current_name}")),
                Line::from(""),
                muted_line("Only normal tag categories can be used here."),
            ])
            .block(titled_block(
                format!(" Pick {role_label} "),
                CATEGORY_MANAGER_PANE_FOCUS,
            ))
            .wrap(Wrap { trim: false }),
            intro_area,
        );

        let items: Vec<ListItem<'_>> = if row_indices.is_empty() {
            vec![ListItem::new(muted_line("(no eligible categories)"))]
        } else {
            row_indices
                .iter()
                .filter_map(|row_index| self.category_rows.get(*row_index))
                .map(|row| {
                    let suffixes: Vec<&str> = [
                        (row.is_exclusive, "exclusive"),
                        (
                            self.workflow_config.ready_category_id == Some(row.id),
                            "ready",
                        ),
                        (
                            self.workflow_config.claim_category_id == Some(row.id),
                            "claim",
                        ),
                    ]
                    .into_iter()
                    .filter_map(|(on, suffix)| on.then_some(suffix))
                    .collect();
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
            list_area,
            selected_row,
            picker.scroll_offset.get(),
            items.len(),
        );
        picker.scroll_offset.set(stable_offset);
        *state.offset_mut() = stable_offset;
        frame.render_stateful_widget(
            select_list(items).block(bordered_block(CATEGORY_MANAGER_EDIT_FOCUS)),
            list_area,
            &mut state,
        );
        Self::render_vertical_scrollbar(frame, list_area, row_indices.len(), state.offset());

        frame.render_widget(
            Paragraph::new(muted_line("j/k:select  Enter:assign  x:clear  Esc:back")),
            hint_area,
        );
    }
}
