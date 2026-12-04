use aglet_core::classification::SemanticProviderKind;

use crate::modes::classification::{
    cycle_value, literal_mode_label, semantic_mode_label, LITERAL_MODES, SEMANTIC_MODES,
};
use crate::*;

/// Semantic providers in settings cycle order.
const SEMANTIC_PROVIDERS: [SemanticProviderKind; 3] = [
    SemanticProviderKind::Ollama,
    SemanticProviderKind::OpenRouter,
    SemanticProviderKind::OpenAi,
];

impl App {
    pub(crate) fn global_settings_visible_rows(&self) -> Vec<GlobalSettingsRow> {
        GlobalSettingsRow::visible_rows(self.classification.ui.config.semantic_provider)
    }

    pub(crate) fn global_settings_selected_row(&self) -> usize {
        self.settings
            .global_settings
            .as_ref()
            .map_or(0, |state| state.selected_row)
    }

    fn set_global_settings_selected_row(&mut self, selected_row: usize) {
        let rows = self.global_settings_visible_rows();
        let selected_row = selected_row.min(rows.len().saturating_sub(1));
        if let Some(state) = self.settings.global_settings.as_mut() {
            state.selected_row = selected_row;
        } else {
            self.settings.global_settings = Some(GlobalSettingsState { selected_row });
        }
    }

    pub(crate) fn global_settings_selected_kind(&self) -> GlobalSettingsRow {
        let rows = self.global_settings_visible_rows();
        let idx = self.global_settings_selected_row();
        rows.get(idx)
            .copied()
            .unwrap_or(GlobalSettingsRow::AutoRefresh)
    }

    /// Saves `config`, reloads, and reports `status`.
    fn save_classification_config(
        &mut self,
        aglet: &Aglet<'_>,
        config: &ClassificationConfig,
        status: String,
    ) -> TuiResult<()> {
        aglet.store().set_classification_config(config)?;
        self.refresh(aglet.store())?;
        self.status = status;
        Ok(())
    }

    /// Cycles (or toggles) the selected row's value and saves it. Returns
    /// false for rows edited with a picker or text input instead.
    fn cycle_global_setting(&mut self, aglet: &Aglet<'_>, forward: bool) -> TuiResult<bool> {
        let store = aglet.store();
        let mut config = self.classification.ui.config.clone();
        match self.global_settings_selected_kind() {
            GlobalSettingsRow::AutoRefresh => {
                let next = if forward {
                    self.auto_refresh_interval.next()
                } else {
                    self.auto_refresh_interval.prev()
                };
                self.set_auto_refresh_interval(next);
                self.persist_auto_refresh_interval(store)?;
                self.status = format!("Auto-refresh interval: {}", self.auto_refresh_mode_label());
            }
            GlobalSettingsRow::SearchMode => self.cycle_search_mode(store, forward)?,
            GlobalSettingsRow::SectionBorders => {
                let next = if forward {
                    self.section_border_mode.next()
                } else {
                    self.section_border_mode.prev()
                };
                self.set_section_border_mode(next);
                self.persist_section_border_mode(store)?;
                self.status = format!("Section borders: {}", self.section_border_mode_label());
            }
            GlobalSettingsRow::NoteGlyphs => {
                self.show_note_glyphs = !self.show_note_glyphs;
                self.persist_show_note_glyphs(store)?;
                self.status = format!("Note glyphs: {}", self.show_note_glyphs_label());
            }
            GlobalSettingsRow::LiteralClassificationMode => {
                config.literal_mode = cycle_value(&LITERAL_MODES, config.literal_mode, forward);
                config.sync_enabled_flag();
                let label = literal_mode_label(config.literal_mode);
                let status = format!("Literal classification: {label}");
                self.save_classification_config(aglet, &config, status)?;
            }
            GlobalSettingsRow::SemanticClassificationMode => {
                config.semantic_mode = cycle_value(&SEMANTIC_MODES, config.semantic_mode, forward);
                config.sync_enabled_flag();
                let label = semantic_mode_label(config.semantic_mode);
                let status = format!("Semantic classification: {label}");
                self.save_classification_config(aglet, &config, status)?;
            }
            GlobalSettingsRow::SemanticProvider => {
                let provider = cycle_value(&SEMANTIC_PROVIDERS, config.semantic_provider, forward);
                config.semantic_provider = provider;
                let status = format!("Semantic provider: {}", semantic_provider_label(provider));
                self.save_classification_config(aglet, &config, status)?;
                // Re-clamp cursor: the row count changes when the provider switches.
                self.set_global_settings_selected_row(self.global_settings_selected_row());
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(crate) fn open_global_settings_text_input(&mut self, context: NameInputContext) {
        use NameInputContext as Ctx;
        let config = &self.classification.ui.config;
        let (current_value, label) = match context {
            Ctx::OllamaBaseUrl => (config.ollama.base_url.clone(), "Ollama base URL"),
            Ctx::OllamaModel => (config.ollama.model.clone(), "Ollama model"),
            Ctx::OllamaTimeout => (
                config.ollama.timeout_secs.to_string(),
                "Ollama timeout (seconds)",
            ),
            Ctx::OpenRouterModel => (config.openrouter.model.clone(), "OpenRouter model"),
            Ctx::OpenRouterTimeout => (
                config.openrouter.timeout_secs.to_string(),
                "OpenRouter timeout (seconds)",
            ),
            Ctx::OpenAiModel => (config.openai.model.clone(), "OpenAI model"),
            Ctx::OpenAiTimeout => (
                config.openai.timeout_secs.to_string(),
                "OpenAI timeout (seconds)",
            ),
            _ => return,
        };
        self.input_panel = Some(input_panel::InputPanel::new_name_input(
            &current_value,
            label,
        ));
        self.name_input_context = Some(context);
        self.mode = Mode::InputPanel;
        self.status = format!("{label}: edit text and press Enter to save");
    }

    /// Enter on a row that is not cycled: opens its picker or text input.
    fn edit_global_setting(&mut self) {
        use GlobalSettingsRow as Row;
        use NameInputContext as Ctx;
        let kind = self.global_settings_selected_kind();
        let context = match kind {
            Row::OllamaModel => return self.open_ollama_model_picker(),
            Row::WorkflowReady | Row::WorkflowClaim => {
                let role_index = usize::from(kind == Row::WorkflowClaim);
                let origin = WorkflowRolePickerOrigin::GlobalSettings;
                return self.open_workflow_role_picker_with_origin(role_index, origin);
            }
            Row::OllamaBaseUrl => Ctx::OllamaBaseUrl,
            Row::OllamaTimeout => Ctx::OllamaTimeout,
            Row::OpenRouterModel => Ctx::OpenRouterModel,
            Row::OpenRouterTimeout => Ctx::OpenRouterTimeout,
            Row::OpenAiModel => Ctx::OpenAiModel,
            Row::OpenAiTimeout => Ctx::OpenAiTimeout,
            _ => return,
        };
        self.open_global_settings_text_input(context);
    }

    pub(crate) fn handle_global_settings_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        if self.settings.ollama_model_picker.is_some() {
            self.handle_ollama_model_picker_key(key, aglet)?;
            return Ok(false);
        }
        if self
            .settings
            .workflow_role_picker
            .as_ref()
            .is_some_and(|picker| picker.origin == WorkflowRolePickerOrigin::GlobalSettings)
        {
            self.handle_workflow_role_picker_key(key, aglet)?;
            return Ok(false);
        }

        match key.code {
            KeyCode::Esc => {
                self.settings.workflow_role_picker = None;
                self.settings.global_settings = None;
                self.mode = Mode::Normal;
                self.status = "Closed Global Settings".to_string();
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Up | KeyCode::Char('k') => {
                let delta = if matches!(key.code, KeyCode::Up | KeyCode::Char('k')) {
                    -1
                } else {
                    1
                };
                let row_count = self.global_settings_visible_rows().len();
                let next =
                    next_index_clamped(self.global_settings_selected_row(), row_count, delta);
                self.set_global_settings_selected_row(next);
            }
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                self.cycle_global_setting(aglet, true)?;
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.cycle_global_setting(aglet, false)?;
            }
            KeyCode::Enter => {
                let cycled = self.cycle_global_setting(aglet, true)?;
                if !cycled {
                    self.edit_global_setting();
                }
            }
            _ => {}
        }
        Ok(false)
    }

    fn open_ollama_model_picker(&mut self) {
        let config = &self.classification.ui.config.ollama;
        match aglet_core::classification::list_ollama_models(config) {
            Ok(models) if !models.is_empty() => {
                let selected_index = models.iter().position(|m| *m == config.model).unwrap_or(0);
                self.settings.ollama_model_picker = Some(OllamaModelPickerState {
                    models,
                    selected_index,
                });
                self.status = "Pick a model: j/k navigate, Enter select, Esc cancel".to_string();
            }
            Ok(_) => {
                self.status = "No models found. Falling back to text input.".to_string();
                self.open_global_settings_text_input(NameInputContext::OllamaModel);
            }
            Err(err) => {
                self.status = format!("Could not reach Ollama: {err}");
                self.open_global_settings_text_input(NameInputContext::OllamaModel);
            }
        }
    }

    fn handle_ollama_model_picker_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let Some(picker) = self.settings.ollama_model_picker.as_mut() else {
            return Ok(());
        };
        match key.code {
            KeyCode::Esc => {
                self.settings.ollama_model_picker = None;
                self.status = "Model selection cancelled".to_string();
            }
            KeyCode::Down | KeyCode::Char('j')
                if picker.selected_index + 1 < picker.models.len() =>
            {
                picker.selected_index += 1;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                picker.selected_index = picker.selected_index.saturating_sub(1);
            }
            KeyCode::Enter => {
                let selected = picker.models[picker.selected_index].clone();
                self.settings.ollama_model_picker = None;
                let mut config = self.classification.ui.config.clone();
                config.ollama.model = selected.clone();
                let status = format!("Ollama model set to '{selected}'");
                self.save_classification_config(aglet, &config, status)?;
            }
            _ => {}
        }
        Ok(())
    }
}

pub(crate) fn semantic_provider_label(kind: SemanticProviderKind) -> &'static str {
    match kind {
        SemanticProviderKind::Ollama => "Ollama",
        SemanticProviderKind::OpenRouter => "OpenRouter",
        SemanticProviderKind::OpenAi => "OpenAI",
    }
}
