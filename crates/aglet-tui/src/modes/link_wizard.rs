use crate::modes::confirm_delete::{batch_status, plural};
use crate::*;

impl App {
    pub(crate) fn open_link_wizard(&mut self, default_action: LinkWizardAction) {
        let Some(anchor_item_id) = self.selected_item_id() else {
            self.status = "No selected item to link".to_string();
            return;
        };
        let source_item_ids = self.effective_action_item_ids();
        let source_count = source_item_ids.len();
        self.link_wizard = Some(LinkWizardState {
            anchor_item_id,
            source_item_ids,
            // `b` and `B` already chose the relation.
            focus: LinkWizardFocus::Target,
            action_index: default_action.index(),
            target_filter: text_buffer::TextBuffer::empty(),
            target_index: 0,
        });
        self.mode = Mode::LinkWizard;
        let anchor_label = self
            .selected_item()
            .map(board_item_label)
            .unwrap_or_else(|| anchor_item_id.to_string());
        self.status = if source_count > 1 {
            format!(
                "Link wizard for {source_count} selected items: type to find the other item, Enter links it"
            )
        } else {
            format!(
                "Link '{}': type to find the other item, Enter links it",
                truncate_board_cell(&anchor_label, 40)
            )
        };
    }

    pub(crate) fn link_wizard_state(&self) -> Option<&LinkWizardState> {
        self.link_wizard.as_ref()
    }

    pub(crate) fn link_wizard_source_count(&self) -> usize {
        self.link_wizard_state()
            .map(|state| state.source_item_ids.len())
            .unwrap_or(0)
    }

    /// Board label of a loaded item, or its id when it is not loaded.
    pub(crate) fn link_item_label(&self, item_id: ItemId) -> String {
        self.item_by_id(item_id)
            .map(board_item_label)
            .unwrap_or_else(|| item_id.to_string())
    }

    /// Open, not-closed items other than the sources, sorted by text and
    /// filtered by the target query (substring or fuzzy per search mode).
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
        let by_text = self.search_mode == SearchMode::Substring || query.is_empty();
        let matches_text = |lower: &str, item: &Item| {
            lower.contains(&query_lower) || item.id.to_string().contains(&query_lower)
        };
        let mut rows: Vec<(String, &Item)> = self
            .all_items
            .iter()
            .filter(|item| {
                !state.source_item_ids.contains(&item.id)
                    && !item.is_done
                    && !item
                        .assignments
                        .keys()
                        .any(|category_id| closed_category_ids.contains(category_id))
            })
            .map(|item| (item.text.to_ascii_lowercase(), item.as_ref()))
            .filter(|(lower, item)| !by_text || matches_text(lower, item))
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        if by_text {
            return rows.into_iter().map(|(_, item)| item.id).collect();
        }

        crate::fuzzy::ranked_indices_with_substring_fallback(
            &rows,
            query,
            |(_, item)| item.text.clone(),
            |(_, item), needle| item.id.to_string().contains(needle),
        )
        .into_iter()
        .filter_map(|index| rows.get(index).map(|(_, item)| item.id))
        .collect()
    }

    /// Clamps the target cursor to the matches and moves focus off the
    /// target pane when the action takes no target.
    fn clamp_link_wizard_target_index(&mut self) {
        let len = self.link_wizard_target_matches().len();
        if let Some(state) = self.link_wizard.as_mut() {
            state.target_index = state.target_index.min(len.saturating_sub(1));
            if !LinkWizardAction::from_index(state.action_index).requires_target()
                && state.focus == LinkWizardFocus::Target
            {
                state.focus = LinkWizardFocus::Confirm;
            }
        }
    }

    fn set_link_wizard_action(&mut self, action: LinkWizardAction) {
        if let Some(state) = self.link_wizard.as_mut() {
            state.action_index = action.index();
        }
        self.clamp_link_wizard_target_index();
    }

    fn set_link_wizard_focus(&mut self, focus: LinkWizardFocus) {
        if let Some(state) = self.link_wizard.as_mut() {
            state.focus = focus;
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

    fn apply_link_wizard(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(state) = self.link_wizard_state().cloned() else {
            self.mode = Mode::Normal;
            return Ok(());
        };

        let action = LinkWizardAction::from_index(state.action_index);
        let anchor_id = state.anchor_item_id;
        let source_item_ids = state.source_item_ids;
        let anchor_label = self.link_item_label(anchor_id);
        let batch_mode = source_item_ids.len() > 1;
        let source_label = format!("{} selected items", source_item_ids.len());

        let (status, clear_selection) = if action == LinkWizardAction::ClearDependencies {
            let mut total_prereqs = 0usize;
            let mut total_dependents = 0usize;
            aglet.transaction(|| -> TuiResult<()> {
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
                Ok(())
            })?;
            let sources = if batch_mode {
                source_label
            } else {
                format!("'{}'", truncate_board_cell(&anchor_label, 30))
            };
            (
                format!(
                    "Cleared dependencies for {sources} (prereqs={total_prereqs}, blocks={total_dependents})"
                ),
                true,
            )
        } else {
            let target_id = self
                .link_wizard_selected_target_id()
                .ok_or("No target selected".to_string())?;
            let target_label = truncate_board_cell(&self.link_item_label(target_id), 30);
            let (mut created, mut skipped, mut failed) = (0usize, 0usize, 0usize);
            let mut first_error = None;
            aglet.transaction(|| -> TuiResult<()> {
                for source_item_id in &source_item_ids {
                    let result = match action {
                        LinkWizardAction::Blocks => {
                            aglet.link_items_blocks(*source_item_id, target_id)
                        }
                        LinkWizardAction::RelatedTo => {
                            aglet.link_items_related(*source_item_id, target_id)
                        }
                        // Blocked-by stores the same depends-on link as depends-on.
                        _ => aglet.link_items_depends_on(*source_item_id, target_id),
                    };
                    match result {
                        Ok(result) if result.created => created += 1,
                        Ok(_) => skipped += 1,
                        Err(err) => {
                            failed += 1;
                            first_error.get_or_insert(err.to_string());
                        }
                    }
                }
                Ok(())
            })?;
            if batch_mode {
                let what = format!(
                    "Linked {created} item{}: {} '{target_label}'",
                    plural(created),
                    action.label()
                );
                (
                    batch_status(what, skipped, failed, first_error),
                    failed == 0,
                )
            } else if failed > 0 {
                (
                    format!(
                        "Link failed: {}",
                        first_error.unwrap_or_else(|| "unknown error".to_string())
                    ),
                    false,
                )
            } else if created > 0 {
                let status = match action {
                    LinkWizardAction::DependsOn => "Linked depends-on".to_string(),
                    LinkWizardAction::RelatedTo => "Linked related items".to_string(),
                    _ => format!(
                        "Linked '{}' {} '{target_label}'",
                        truncate_board_cell(&anchor_label, 30),
                        action.label()
                    ),
                };
                (status, true)
            } else {
                ("Link already exists".to_string(), true)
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
        let Some(state) = self.link_wizard_state().cloned() else {
            self.mode = Mode::Normal;
            return Ok(false);
        };
        let in_target_focus = state.focus == LinkWizardFocus::Target;
        let requires_target = LinkWizardAction::from_index(state.action_index).requires_target();

        match key.code {
            KeyCode::Esc => self.close_link_wizard("Link wizard canceled"),
            // Focus skips the target pane when the action takes no target.
            KeyCode::Tab => self.set_link_wizard_focus(match state.focus.next() {
                LinkWizardFocus::Target if !requires_target => LinkWizardFocus::Confirm,
                focus => focus,
            }),
            KeyCode::BackTab => self.set_link_wizard_focus(match state.focus.prev() {
                LinkWizardFocus::Target if !requires_target => LinkWizardFocus::ScopeAction,
                focus => focus,
            }),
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
            KeyCode::Down => self.move_link_wizard_cursor(state.focus, 1),
            KeyCode::Up => self.move_link_wizard_cursor(state.focus, -1),
            KeyCode::Char('j') if !in_target_focus => self.move_link_wizard_cursor(state.focus, 1),
            KeyCode::Char('k') if !in_target_focus => self.move_link_wizard_cursor(state.focus, -1),
            KeyCode::Char('/') if requires_target && !in_target_focus => {
                self.set_link_wizard_focus(LinkWizardFocus::Target)
            }
            KeyCode::Enter => match state.focus {
                LinkWizardFocus::ScopeAction if requires_target => {
                    self.set_link_wizard_focus(LinkWizardFocus::Target)
                }
                LinkWizardFocus::Target
                    if requires_target && self.link_wizard_selected_target_id().is_none() =>
                {
                    self.status = "No target selected".to_string();
                }
                LinkWizardFocus::ScopeAction => {
                    self.set_link_wizard_focus(LinkWizardFocus::Confirm)
                }
                LinkWizardFocus::Target | LinkWizardFocus::Confirm => {
                    self.apply_link_wizard(aglet)?
                }
            },
            _ if requires_target && in_target_focus => {
                let consumed = self
                    .link_wizard
                    .as_mut()
                    .is_some_and(|wizard| wizard.target_filter.handle_key_event(key, false));
                if consumed {
                    self.clamp_link_wizard_target_index();
                }
            }
            _ => {}
        }
        Ok(false)
    }

    /// j/k: moves the action cursor (wrapping) or the target cursor (clamped).
    fn move_link_wizard_cursor(&mut self, focus: LinkWizardFocus, delta: i32) {
        match focus {
            LinkWizardFocus::ScopeAction => {
                if let Some(state) = self.link_wizard.as_mut() {
                    state.action_index =
                        next_index(state.action_index, LinkWizardAction::ALL.len(), delta);
                }
                self.clamp_link_wizard_target_index();
            }
            LinkWizardFocus::Target => {
                let len = self.link_wizard_target_matches().len();
                if let Some(state) = self.link_wizard.as_mut() {
                    state.target_index = next_index_clamped(state.target_index, len, delta);
                }
            }
            LinkWizardFocus::Confirm => {}
        }
    }
}
