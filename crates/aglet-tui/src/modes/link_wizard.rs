use crate::*;
use aglet_core::error::AgletError;

impl App {
    pub(crate) fn open_link_wizard(&mut self, default_action: LinkWizardAction) {
        let Some(anchor_item_id) = self.selected_item_id() else {
            self.status = "No selected item to link".to_string();
            return;
        };
        let source_item_ids = self.effective_action_item_ids();
        self.link_wizard = Some(LinkWizardState {
            anchor_item_id,
            source_item_ids: source_item_ids.clone(),
            focus: LinkWizardFocus::ScopeAction,
            action_index: default_action.index(),
            target_filter: text_buffer::TextBuffer::empty(),
            target_index: 0,
        });
        self.mode = Mode::LinkWizard;
        let anchor_label = self
            .selected_item()
            .map(board_item_label)
            .unwrap_or_else(|| anchor_item_id.to_string());
        self.status = if source_item_ids.len() > 1 {
            format!(
                "Link wizard for {} selected items: choose relation, target, then Enter to apply",
                source_item_ids.len()
            )
        } else {
            format!(
                "Link wizard for '{}': choose relation, target, then Enter to apply",
                truncate_board_cell(&anchor_label, 40)
            )
        };
    }

    pub(crate) fn link_wizard_state(&self) -> Option<&LinkWizardState> {
        self.link_wizard.as_ref()
    }

    fn link_wizard_state_mut(&mut self) -> Option<&mut LinkWizardState> {
        self.link_wizard.as_mut()
    }

    pub(crate) fn link_wizard_selected_action(&self) -> Option<LinkWizardAction> {
        self.link_wizard_state()
            .map(|state| LinkWizardAction::from_index(state.action_index))
    }

    pub(crate) fn link_wizard_anchor_item(&self) -> Option<&Item> {
        let anchor_id = self.link_wizard_state()?.anchor_item_id;
        self.all_items.iter().find(|item| item.id == anchor_id)
    }

    pub(crate) fn link_wizard_source_count(&self) -> usize {
        self.link_wizard_state()
            .map(|state| state.source_item_ids.len())
            .unwrap_or(0)
    }

    pub(crate) fn link_wizard_target_matches(&self) -> Vec<ItemId> {
        let Some(state) = self.link_wizard_state() else {
            return Vec::new();
        };
        let query = state.target_filter.trimmed();
        let query_lower = query.to_ascii_lowercase();
        let closed_category_ids: HashSet<CategoryId> = self
            .categories
            .iter()
            .filter(|category| {
                category.name.eq_ignore_ascii_case("Done")
                    || category.name.eq_ignore_ascii_case("Complete")
            })
            .map(|category| category.id)
            .collect();
        let mut rows: Vec<(String, ItemId, String)> = self
            .all_items
            .iter()
            .filter(|item| !state.source_item_ids.contains(&item.id))
            .filter(|item| !item.is_done)
            .filter(|item| {
                !item
                    .assignments
                    .keys()
                    .any(|category_id| closed_category_ids.contains(category_id))
            })
            .map(|item| (item.text.to_ascii_lowercase(), item.id, item.text.clone()))
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        if query.is_empty() {
            return rows.into_iter().map(|(_, id, _)| id).collect();
        }
        if self.search_mode == SearchMode::Substring {
            return rows
                .into_iter()
                .filter(|(_, id, text)| {
                    text.to_ascii_lowercase().contains(&query_lower)
                        || id.to_string().contains(&query_lower)
                })
                .map(|(_, id, _)| id)
                .collect();
        }

        crate::fuzzy::ranked_indices_with_substring_fallback(
            &rows,
            query,
            |(_, _, text)| text.clone(),
            |(_, id, _), needle| id.to_string().contains(needle),
        )
        .into_iter()
        .filter_map(|index| rows.get(index).map(|(_, id, _)| *id))
        .collect()
    }

    fn clamp_link_wizard_target_index(&mut self) {
        let len = self.link_wizard_target_matches().len();
        if let Some(state) = self.link_wizard_state_mut() {
            state.target_index = if len == 0 {
                0
            } else {
                state.target_index.min(len - 1)
            };
            if !LinkWizardAction::from_index(state.action_index).requires_target()
                && state.focus == LinkWizardFocus::Target
            {
                state.focus = LinkWizardFocus::Confirm;
            }
        }
    }

    fn set_link_wizard_action(&mut self, action: LinkWizardAction) {
        if let Some(state) = self.link_wizard_state_mut() {
            state.action_index = action.index();
            if !action.requires_target() && state.focus == LinkWizardFocus::Target {
                state.focus = LinkWizardFocus::Confirm;
            }
        }
        self.clamp_link_wizard_target_index();
    }

    fn move_link_wizard_action_cursor(&mut self, delta: i32) {
        if let Some(state) = self.link_wizard_state_mut() {
            state.action_index = next_index(state.action_index, LinkWizardAction::ALL.len(), delta);
        }
        self.clamp_link_wizard_target_index();
    }

    fn move_link_wizard_target_cursor(&mut self, delta: i32) {
        let len = self.link_wizard_target_matches().len();
        if len == 0 {
            if let Some(state) = self.link_wizard_state_mut() {
                state.target_index = 0;
            }
            return;
        }
        if let Some(state) = self.link_wizard_state_mut() {
            state.target_index = next_index_clamped(state.target_index, len, delta);
        }
    }

    pub(crate) fn link_wizard_selected_target_id(&self) -> Option<ItemId> {
        let state = self.link_wizard_state()?;
        let matches = self.link_wizard_target_matches();
        matches
            .get(state.target_index.min(matches.len().saturating_sub(1)))
            .copied()
    }

    fn close_link_wizard(&mut self, status: &str) {
        self.mode = Mode::Normal;
        self.link_wizard = None;
        self.status = status.to_string();
    }

    fn apply_link_action_to_sources<F>(
        &self,
        source_item_ids: &[ItemId],
        mut apply: F,
    ) -> (usize, usize, usize, Option<String>)
    where
        F: FnMut(ItemId) -> Result<bool, AgletError>,
    {
        let mut created = 0usize;
        let mut skipped = 0usize;
        let mut failed = 0usize;
        let mut first_error = None;

        for source_item_id in source_item_ids {
            match apply(*source_item_id) {
                Ok(true) => created += 1,
                Ok(false) => skipped += 1,
                Err(err) => {
                    failed += 1;
                    if first_error.is_none() {
                        first_error = Some(err.to_string());
                    }
                }
            }
        }

        (created, skipped, failed, first_error)
    }

    fn apply_link_wizard(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(state) = self.link_wizard_state().cloned() else {
            self.mode = Mode::Normal;
            return Ok(());
        };

        let action = LinkWizardAction::from_index(state.action_index);
        let anchor_id = state.anchor_item_id;
        let source_item_ids = state.source_item_ids.clone();
        let anchor_label = self
            .all_items
            .iter()
            .find(|item| item.id == anchor_id)
            .map(board_item_label)
            .unwrap_or_else(|| anchor_id.to_string());
        let source_label = if source_item_ids.len() > 1 {
            format!("{} selected items", source_item_ids.len())
        } else {
            anchor_label.clone()
        };
        let batch_mode = source_item_ids.len() > 1;

        let (status, clear_selection) = match action {
            LinkWizardAction::BlockedBy => {
                let target_id = self
                    .link_wizard_selected_target_id()
                    .ok_or("No target selected".to_string())?;
                let target_label = self
                    .all_items
                    .iter()
                    .find(|item| item.id == target_id)
                    .map(board_item_label)
                    .unwrap_or_else(|| target_id.to_string());
                let (created, skipped, failed, first_error) =
                    self.apply_link_action_to_sources(&source_item_ids, |source_item_id| {
                        aglet
                            .link_items_depends_on(source_item_id, target_id)
                            .map(|result| result.created)
                    });
                if batch_mode {
                    let mut summary = format!(
                        "Linked {} blocked by '{}' (created={created}, skipped={skipped}, failed={failed})",
                        source_label,
                        truncate_board_cell(&target_label, 30)
                    );
                    if let Some(err) = first_error {
                        summary.push_str(&format!(" first_error={err}"));
                    }
                    (summary, failed == 0)
                } else if failed > 0 {
                    (
                        format!(
                            "Link failed: {}",
                            first_error.unwrap_or_else(|| "unknown error".to_string())
                        ),
                        false,
                    )
                } else if created > 0 {
                    (
                        format!(
                            "Linked '{}' blocked by '{}'",
                            truncate_board_cell(&anchor_label, 30),
                            truncate_board_cell(&target_label, 30)
                        ),
                        true,
                    )
                } else {
                    ("Link already exists".to_string(), true)
                }
            }
            LinkWizardAction::DependsOn => {
                let target_id = self
                    .link_wizard_selected_target_id()
                    .ok_or("No target selected".to_string())?;
                let target_label = self
                    .all_items
                    .iter()
                    .find(|item| item.id == target_id)
                    .map(board_item_label)
                    .unwrap_or_else(|| target_id.to_string());
                let (created, skipped, failed, first_error) =
                    self.apply_link_action_to_sources(&source_item_ids, |source_item_id| {
                        aglet
                            .link_items_depends_on(source_item_id, target_id)
                            .map(|result| result.created)
                    });
                if batch_mode {
                    let mut summary = format!(
                        "Linked {} depends on '{}' (created={created}, skipped={skipped}, failed={failed})",
                        source_label,
                        truncate_board_cell(&target_label, 30)
                    );
                    if let Some(err) = first_error {
                        summary.push_str(&format!(" first_error={err}"));
                    }
                    (summary, failed == 0)
                } else if failed > 0 {
                    (
                        format!(
                            "Link failed: {}",
                            first_error.unwrap_or_else(|| "unknown error".to_string())
                        ),
                        false,
                    )
                } else if created > 0 {
                    ("Linked depends-on".to_string(), true)
                } else {
                    ("Link already exists".to_string(), true)
                }
            }
            LinkWizardAction::Blocks => {
                let target_id = self
                    .link_wizard_selected_target_id()
                    .ok_or("No target selected".to_string())?;
                let target_label = self
                    .all_items
                    .iter()
                    .find(|item| item.id == target_id)
                    .map(board_item_label)
                    .unwrap_or_else(|| target_id.to_string());
                let (created, skipped, failed, first_error) =
                    self.apply_link_action_to_sources(&source_item_ids, |source_item_id| {
                        aglet
                            .link_items_blocks(source_item_id, target_id)
                            .map(|result| result.created)
                    });
                if batch_mode {
                    let mut summary = format!(
                        "Linked {} blocks '{}' (created={created}, skipped={skipped}, failed={failed})",
                        source_label,
                        truncate_board_cell(&target_label, 30)
                    );
                    if let Some(err) = first_error {
                        summary.push_str(&format!(" first_error={err}"));
                    }
                    (summary, failed == 0)
                } else if failed > 0 {
                    (
                        format!(
                            "Link failed: {}",
                            first_error.unwrap_or_else(|| "unknown error".to_string())
                        ),
                        false,
                    )
                } else if created > 0 {
                    (
                        format!(
                            "Linked '{}' blocks '{}'",
                            truncate_board_cell(&anchor_label, 30),
                            truncate_board_cell(&target_label, 30)
                        ),
                        true,
                    )
                } else {
                    ("Link already exists".to_string(), true)
                }
            }
            LinkWizardAction::RelatedTo => {
                let target_id = self
                    .link_wizard_selected_target_id()
                    .ok_or("No target selected".to_string())?;
                let target_label = self
                    .all_items
                    .iter()
                    .find(|item| item.id == target_id)
                    .map(board_item_label)
                    .unwrap_or_else(|| target_id.to_string());
                let (created, skipped, failed, first_error) =
                    self.apply_link_action_to_sources(&source_item_ids, |source_item_id| {
                        aglet
                            .link_items_related(source_item_id, target_id)
                            .map(|result| result.created)
                    });
                if batch_mode {
                    let mut summary = format!(
                        "Linked {} related to '{}' (created={created}, skipped={skipped}, failed={failed})",
                        source_label,
                        truncate_board_cell(&target_label, 30)
                    );
                    if let Some(err) = first_error {
                        summary.push_str(&format!(" first_error={err}"));
                    }
                    (summary, failed == 0)
                } else if failed > 0 {
                    (
                        format!(
                            "Link failed: {}",
                            first_error.unwrap_or_else(|| "unknown error".to_string())
                        ),
                        false,
                    )
                } else if created > 0 {
                    ("Linked related items".to_string(), true)
                } else {
                    ("Link already exists".to_string(), true)
                }
            }
            LinkWizardAction::ClearDependencies => {
                let mut total_prereqs = 0usize;
                let mut total_dependents = 0usize;
                for source_item_id in &source_item_ids {
                    let prereqs = aglet.immediate_prereq_ids(*source_item_id)?;
                    let dependents = aglet.immediate_dependent_ids(*source_item_id)?;
                    total_prereqs += prereqs.len();
                    total_dependents += dependents.len();
                    for dependency_id in &prereqs {
                        aglet.unlink_items_depends_on(*source_item_id, *dependency_id)?;
                    }
                    for blocked_id in &dependents {
                        aglet.unlink_items_blocks(*source_item_id, *blocked_id)?;
                    }
                }
                if source_item_ids.len() > 1 {
                    (
                        format!(
                            "Cleared dependencies for {} (prereqs={}, blocks={})",
                            source_label, total_prereqs, total_dependents
                        ),
                        true,
                    )
                } else {
                    (
                        format!(
                            "Cleared dependencies for '{}' (prereqs={}, blocks={})",
                            truncate_board_cell(&anchor_label, 30),
                            total_prereqs,
                            total_dependents
                        ),
                        true,
                    )
                }
            }
        };

        self.refresh(aglet.store())?;
        self.set_item_selection_by_id(anchor_id);
        if batch_mode && clear_selection {
            self.clear_selected_items();
        }
        self.close_link_wizard(&status);
        Ok(())
    }

    pub(crate) fn handle_link_wizard_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        let Some(state) = self.link_wizard_state().cloned() else {
            self.mode = Mode::Normal;
            return Ok(false);
        };
        let in_target_focus = state.focus == LinkWizardFocus::Target;

        match code {
            KeyCode::Esc => {
                self.close_link_wizard("Link wizard canceled");
            }
            KeyCode::Tab => {
                if let Some(wizard) = self.link_wizard_state_mut() {
                    wizard.focus = wizard.focus.next();
                }
                if self
                    .link_wizard_selected_action()
                    .is_some_and(|action| !action.requires_target())
                    && self
                        .link_wizard_state()
                        .is_some_and(|wizard| wizard.focus == LinkWizardFocus::Target)
                {
                    if let Some(wizard) = self.link_wizard_state_mut() {
                        wizard.focus = LinkWizardFocus::Confirm;
                    }
                }
            }
            KeyCode::BackTab => {
                if let Some(wizard) = self.link_wizard_state_mut() {
                    wizard.focus = wizard.focus.prev();
                }
                if self
                    .link_wizard_selected_action()
                    .is_some_and(|action| !action.requires_target())
                    && self
                        .link_wizard_state()
                        .is_some_and(|wizard| wizard.focus == LinkWizardFocus::Target)
                {
                    if let Some(wizard) = self.link_wizard_state_mut() {
                        wizard.focus = LinkWizardFocus::ScopeAction;
                    }
                }
            }
            KeyCode::Char('b') if !in_target_focus => {
                self.set_link_wizard_action(LinkWizardAction::BlockedBy)
            }
            KeyCode::Char('B') if !in_target_focus => {
                self.set_link_wizard_action(LinkWizardAction::Blocks)
            }
            KeyCode::Char('d') | KeyCode::Char('D') if !in_target_focus => {
                self.set_link_wizard_action(LinkWizardAction::DependsOn)
            }
            KeyCode::Char('r') | KeyCode::Char('R') if !in_target_focus => {
                self.set_link_wizard_action(LinkWizardAction::RelatedTo)
            }
            KeyCode::Char('c') | KeyCode::Char('C') if !in_target_focus => {
                self.set_link_wizard_action(LinkWizardAction::ClearDependencies)
            }
            KeyCode::Down | KeyCode::Char('j') => match state.focus {
                LinkWizardFocus::ScopeAction => self.move_link_wizard_action_cursor(1),
                LinkWizardFocus::Target => self.move_link_wizard_target_cursor(1),
                LinkWizardFocus::Confirm => {}
            },
            KeyCode::Up | KeyCode::Char('k') => match state.focus {
                LinkWizardFocus::ScopeAction => self.move_link_wizard_action_cursor(-1),
                LinkWizardFocus::Target => self.move_link_wizard_target_cursor(-1),
                LinkWizardFocus::Confirm => {}
            },
            KeyCode::Char('/') => {
                if self
                    .link_wizard_selected_action()
                    .is_some_and(|action| action.requires_target())
                {
                    if let Some(wizard) = self.link_wizard_state_mut() {
                        wizard.focus = LinkWizardFocus::Target;
                    }
                }
            }
            KeyCode::Enter => match state.focus {
                LinkWizardFocus::ScopeAction => {
                    if self
                        .link_wizard_selected_action()
                        .is_some_and(|action| action.requires_target())
                    {
                        if let Some(wizard) = self.link_wizard_state_mut() {
                            wizard.focus = LinkWizardFocus::Target;
                        }
                    } else if let Some(wizard) = self.link_wizard_state_mut() {
                        wizard.focus = LinkWizardFocus::Confirm;
                    }
                }
                LinkWizardFocus::Target => {
                    if self
                        .link_wizard_selected_action()
                        .is_some_and(|action| action.requires_target())
                    {
                        if self.link_wizard_selected_target_id().is_some() {
                            if let Some(wizard) = self.link_wizard_state_mut() {
                                wizard.focus = LinkWizardFocus::Confirm;
                            }
                        } else {
                            self.status = "No target selected".to_string();
                        }
                    } else if let Some(wizard) = self.link_wizard_state_mut() {
                        wizard.focus = LinkWizardFocus::Confirm;
                    }
                }
                LinkWizardFocus::Confirm => {
                    self.apply_link_wizard(aglet)?;
                }
            },
            _ => {
                let requires_target = self
                    .link_wizard_selected_action()
                    .is_some_and(|action| action.requires_target());
                if requires_target
                    && self
                        .link_wizard_state()
                        .is_some_and(|wizard| wizard.focus == LinkWizardFocus::Target)
                {
                    let text_key = key;
                    let consumed = if let Some(wizard) = self.link_wizard_state_mut() {
                        wizard.target_filter.handle_key_event(text_key, false)
                    } else {
                        false
                    };
                    if consumed {
                        self.clamp_link_wizard_target_index();
                    }
                }
            }
        }
        Ok(false)
    }
}
