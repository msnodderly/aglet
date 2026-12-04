use crate::*;

/// Side-effect-free resolution of Enter in the assign-category input.
enum ItemAssignEnterResolution {
    Existing(CategoryId, String),
    WouldCreate(String),
}

impl App {
    /// Resolves the assign-input Enter without side effects: existing exact
    /// match, unique visible match, or "would create" (the create itself is
    /// gated behind an armed confirm — UX audit P2-6).
    fn resolve_item_assign_category_enter(&self) -> TuiResult<ItemAssignEnterResolution> {
        let name = self.input.trimmed().to_string();
        let exact_match = self
            .categories
            .iter()
            .find(|category| category.name.eq_ignore_ascii_case(&name))
            .map(|category| (category.id, category.name.clone()));
        if exact_match
            .as_ref()
            .is_some_and(|(_, category_name)| is_reserved_category_name(category_name))
        {
            return Err(TuiError::App(format!(
                "Reserved category '{}' cannot be assigned from this menu",
                name
            )));
        }
        let single_visible_match = if exact_match.is_none() {
            let mut matching_rows = self
                .item_assign_visible_category_row_indices()
                .into_iter()
                .filter_map(|row_index| self.category_rows.get(row_index));
            match (matching_rows.next(), matching_rows.next()) {
                (Some(row), None) => Some((row.id, row.name.clone())),
                _ => None,
            }
        } else {
            None
        };
        if let Some((category_id, category_name)) = exact_match.or(single_visible_match) {
            return Ok(ItemAssignEnterResolution::Existing(
                category_id,
                category_name,
            ));
        }
        if is_reserved_category_name(&name) {
            return Err(TuiError::App(format!(
                "Reserved category '{}' cannot be created or assigned here",
                name
            )));
        }
        Ok(ItemAssignEnterResolution::WouldCreate(name))
    }

    fn apply_item_assign_category_by_name(
        &mut self,
        aglet: &Aglet<'_>,
        return_mode: Mode,
        empty_status: &str,
    ) -> TuiResult<bool> {
        let action_item_ids = self.effective_action_item_ids();
        let Some(item_id) = self
            .item_assign_anchor_id()
            .or_else(|| self.selected_item_id())
        else {
            self.close_item_assign_session("Assign failed: no selected item");
            return Ok(false);
        };
        if self.input.trimmed().is_empty() {
            self.mode = return_mode;
            self.clear_input();
            self.status = empty_status.to_string();
            return Ok(false);
        }

        let resolution = match self.resolve_item_assign_category_enter() {
            Ok(result) => result,
            Err(err) => {
                self.mode = return_mode;
                self.clear_input();
                self.status = err.to_string();
                return Ok(false);
            }
        };
        let (category_id, category_name, created_new_category) = match resolution {
            ItemAssignEnterResolution::Existing(category_id, category_name) => {
                self.item_assign_create_confirm = None;
                (category_id, category_name, false)
            }
            ItemAssignEnterResolution::WouldCreate(name) => {
                // First Enter arms a one-shot confirm; only the second Enter
                // (with the query unchanged) actually creates the category.
                if self.item_assign_create_confirm.as_deref() != Some(name.as_str()) {
                    self.item_assign_create_confirm = Some(name.clone());
                    self.mode = Mode::ItemAssignInput;
                    self.status =
                        format!("No match \u{2014} Enter again to create category \"{name}\"");
                    return Ok(false);
                }
                self.item_assign_create_confirm = None;
                let mut category = Category::new(name.clone());
                category.enable_implicit_string = true;
                let new_id = category.id;
                aglet.store().create_category(&category)?;
                (new_id, name, true)
            }
        };

        let mut assigned = 0usize;
        let mut already_had = 0usize;
        let mut failed = 0usize;
        let mut first_error = None;

        for action_item_id in &action_item_ids {
            let item = aglet.store().get_item(*action_item_id)?;
            if item.assignments.contains_key(&category_id) {
                already_had += 1;
                continue;
            }

            match aglet.assign_item_manual(
                *action_item_id,
                category_id,
                Some("manual:tui.assign".to_string()),
            ) {
                Ok(_) => assigned += 1,
                Err(err) => {
                    failed += 1;
                    if first_error.is_none() {
                        first_error = Some(err.to_string());
                    }
                }
            }
        }

        self.refresh(aglet.store())?;
        self.set_item_selection_by_id(item_id);
        self.set_item_assign_category_selection_by_id(category_id);
        self.set_item_selection_by_id(item_id);
        self.mode = return_mode;
        if assigned > 0 && failed == 0 {
            self.item_assign_dirty = true;
        }
        self.clear_input();
        self.status = if action_item_ids.len() > 1 {
            let mut summary = format!(
                "{} category {} to {} items (assigned={}, already={}, failed={})",
                if created_new_category {
                    "Created and applied"
                } else {
                    "Applied"
                },
                category_name,
                action_item_ids.len(),
                assigned,
                already_had,
                failed
            );
            if let Some(err) = first_error {
                summary.push_str(&format!(" first_error={err}"));
            }
            summary
        } else if failed > 0 {
            if created_new_category {
                format!(
                    "Created category {} but could not assign: {}",
                    category_name,
                    first_error.unwrap_or_else(|| "unknown error".to_string())
                )
            } else {
                format!(
                    "Could not assign category {}: {}",
                    category_name,
                    first_error.unwrap_or_else(|| "unknown error".to_string())
                )
            }
        } else if created_new_category {
            format!("Created and assigned category {}", category_name)
        } else if already_had > 0 {
            format!("Category {} already assigned", category_name)
        } else {
            format!("Assigned category {}", category_name)
        };

        Ok(false)
    }

    pub(crate) fn open_item_assign_from_edit_panel(&mut self, aglet: &Aglet<'_>) {
        let Some(panel) = self.input_panel.take() else {
            self.status = "Assign failed: no edit panel".to_string();
            return;
        };
        if panel.kind != input_panel::InputPanelKind::EditItem {
            self.input_panel = Some(panel);
            self.status = "Assign failed: edit panel not active".to_string();
            return;
        }
        let Some(item_id) = panel.item_id else {
            self.input_panel = Some(panel);
            self.status = "Assign failed: no selected item".to_string();
            return;
        };
        if self.item_assign_visible_category_row_indices().is_empty() {
            self.input_panel = Some(panel);
            self.status = "No categories available".to_string();
            return;
        }

        self.item_assign_return_target = Some(ItemAssignReturnTarget::EditPanel(panel));
        self.set_item_selection_by_id(item_id);
        self.mode = Mode::ItemAssignPicker;
        self.item_assign_anchor_item_id = Some(item_id);
        self.item_assign_target_item_ids = vec![item_id];
        self.item_assign_dirty = false;
        self.clamp_item_assign_category_index();
        self.item_assign_pane = ItemAssignPane::Categories;
        self.view_assign_rows = build_view_assign_rows(&self.views);
        self.item_assign_view_row_index = 0;
        self.item_assign_preview = AssignmentPreview::default();
        self.compute_assignment_preview(aglet);
        self.clear_input();
        self.status =
            "Edit item categories: type to filter/create, Space apply, n or / type category, Enter resolve/back, Esc back"
                .to_string();
    }

    /// Reload the vetoed-category set for the assign picker's target item
    /// from the refresh-time cache (refresh runs after every mutation, so the
    /// cache is current at every call site).
    pub(crate) fn reload_item_assign_vetoes(&mut self) {
        self.item_assign_vetoes = self
            .selected_item_id()
            .and_then(|item_id| self.vetoes_by_item.get(&item_id).cloned())
            .unwrap_or_default();
    }

    pub(crate) fn handle_item_assign_category_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        // Any key other than Enter disarms a pending create confirm.
        if code != KeyCode::Enter {
            self.item_assign_create_confirm = None;
        }
        // Route to view/section pane handler when that pane is active.
        if self.item_assign_pane == ItemAssignPane::ViewSection {
            return self.handle_item_assign_view_key(key, aglet);
        }

        match code {
            KeyCode::Tab | KeyCode::BackTab => {
                self.item_assign_pane = ItemAssignPane::ViewSection;
                // Advance past any leading ViewHeader rows.
                self.item_assign_view_row_index = self
                    .view_assign_rows
                    .iter()
                    .position(|r| matches!(r, ViewAssignRow::SectionRow { .. }))
                    .unwrap_or(0);
                self.item_assign_preview = AssignmentPreview::default();
                self.compute_assignment_preview(aglet);
            }
            KeyCode::Esc => {
                self.close_item_assign_session("Assign canceled");
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let visible_len = self.item_assign_visible_category_row_indices().len();
                if visible_len > 0 {
                    let current_visible_index =
                        self.item_assign_selected_category_row_index().unwrap_or(0);
                    self.set_item_assign_category_visible_selection(next_index(
                        current_visible_index,
                        visible_len,
                        1,
                    ));
                    self.compute_assignment_preview(aglet);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let visible_len = self.item_assign_visible_category_row_indices().len();
                if visible_len > 0 {
                    let current_visible_index =
                        self.item_assign_selected_category_row_index().unwrap_or(0);
                    self.set_item_assign_category_visible_selection(next_index(
                        current_visible_index,
                        visible_len,
                        -1,
                    ));
                    self.compute_assignment_preview(aglet);
                }
            }
            KeyCode::Char('n') => {
                self.mode = Mode::ItemAssignInput;
                self.clear_input();
                self.clamp_item_assign_category_index();
                self.compute_assignment_preview(aglet);
                self.status =
                    "Type category name: Enter assign/create, Tab/\u{2193} to list, Esc back"
                        .to_string();
            }
            KeyCode::Char('/') => {
                // Keep any existing filter text so returning to search refines it.
                self.mode = Mode::ItemAssignInput;
                self.status =
                    "Type category name: Enter assign/create, Tab/\u{2193} to list, Esc back"
                        .to_string();
            }
            KeyCode::Char(' ') => {
                let batch_mode = self.has_selected_items();
                let action_item_ids = self.effective_action_item_ids();
                let Some(item_id) = self
                    .item_assign_anchor_id()
                    .or_else(|| self.selected_item_id())
                else {
                    self.close_item_assign_session("Assign failed: no selected item");
                    return Ok(false);
                };
                let Some(row) = self.item_assign_selected_category_row().cloned() else {
                    self.status = "Assign failed: no category selected".to_string();
                    return Ok(false);
                };

                if row.name.eq_ignore_ascii_case("Done") {
                    if batch_mode && action_item_ids.len() > 1 {
                        if let Err(err) = self.batch_toggle_selected_items_done(
                            aglet,
                            DoneToggleOrigin::ItemAssignPicker,
                        ) {
                            self.status = format!("Done toggle failed: {}", err);
                        }
                        return Ok(false);
                    }
                    if let Err(err) = self.begin_done_toggle_or_confirm(
                        aglet,
                        item_id,
                        DoneToggleOrigin::ItemAssignPicker,
                    ) {
                        self.status = format!("Done toggle failed: {}", err);
                    }
                    return Ok(false);
                }

                if batch_mode && action_item_ids.len() > 1 {
                    let (assigned_count, total_count) =
                        self.effective_action_assignment_counts(row.id);
                    let should_unassign = assigned_count == total_count;
                    let mut changed = 0usize;
                    let mut failed = 0usize;
                    let mut first_error = None;

                    for action_item_id in &action_item_ids {
                        let result = if should_unassign {
                            aglet
                                .unassign_item_manual(*action_item_id, row.id)
                                .map(|_| ())
                                .map_err(|err| err.to_string())
                        } else {
                            aglet
                                .assign_item_manual(
                                    *action_item_id,
                                    row.id,
                                    Some("manual:tui.assign".to_string()),
                                )
                                .map(|_| ())
                                .map_err(|err| err.to_string())
                        };
                        match result {
                            Ok(()) => changed += 1,
                            Err(err) => {
                                failed += 1;
                                if first_error.is_none() {
                                    first_error = Some(err);
                                }
                            }
                        }
                    }

                    self.refresh(aglet.store())?;
                    self.set_item_selection_by_id(item_id);
                    if changed > 0 && failed == 0 {
                        self.item_assign_dirty = true;
                    }
                    self.status = if failed == 0 {
                        if should_unassign {
                            format!("Removed category {} from {} items", row.name, changed)
                        } else {
                            format!("Applied category {} to {} items", row.name, changed)
                        }
                    } else {
                        let mut summary = if should_unassign {
                            format!(
                                "Removed category {} from {} items (failed={failed})",
                                row.name, changed
                            )
                        } else {
                            format!(
                                "Applied category {} to {} items (failed={failed})",
                                row.name, changed
                            )
                        };
                        if let Some(err) = first_error {
                            summary.push_str(&format!(" first_error={err}"));
                        }
                        summary
                    };
                } else if self.selected_item_has_assignment(row.id) {
                    // Capture old assignment for undo
                    let old_assignment = self
                        .all_items
                        .iter()
                        .find(|i| i.id == item_id)
                        .and_then(|i| i.assignments.get(&row.id))
                        .cloned();
                    match aglet.unassign_item_manual(item_id, row.id) {
                        Ok(result) => {
                            if let Some(assignment) = old_assignment {
                                self.push_undo(UndoEntry::CategoryUnassigned {
                                    item_id,
                                    category_id: row.id,
                                    old_assignment: assignment,
                                });
                            }
                            self.item_assign_dirty = true;
                            self.refresh(aglet.store())?;
                            self.set_item_selection_by_id(item_id);
                            self.reload_item_assign_vetoes();
                            self.status = self
                                .assignment_event_status_summary(&result)
                                .unwrap_or_else(|| format!("Removed category {}", row.name));
                        }
                        Err(err) => {
                            self.status = format!("Cannot remove {}: {}", row.name, err);
                        }
                    }
                } else {
                    let result = aglet.assign_item_manual(
                        item_id,
                        row.id,
                        Some("manual:tui.assign".to_string()),
                    )?;
                    self.push_undo(UndoEntry::CategoryAssigned {
                        item_id,
                        category_id: row.id,
                    });
                    self.item_assign_dirty = true;
                    self.refresh(aglet.store())?;
                    self.set_item_selection_by_id(item_id);
                    self.reload_item_assign_vetoes();
                    self.status = self
                        .assignment_event_status_summary(&result)
                        .unwrap_or_else(|| {
                            format!(
                                "Added category {} (new_assignments={})",
                                row.name,
                                result.new_assignments.len()
                            )
                        });
                }
            }
            KeyCode::Enter => {
                if !self.input.trimmed().is_empty() {
                    self.apply_item_assign_category_by_name(
                        aglet,
                        Mode::ItemAssignPicker,
                        "Category name entry canceled (empty)",
                    )?;
                    // An armed create confirm keeps the session open for the
                    // confirming second Enter.
                    if self.mode == Mode::ItemAssignPicker
                        && self.item_assign_create_confirm.is_none()
                    {
                        self.close_item_assign_session(self.status.clone());
                    }
                    return Ok(false);
                }
                if self.item_assign_dirty {
                    self.close_item_assign_session(self.status.clone());
                } else {
                    self.handle_item_assign_category_key(KeyCode::Char(' ').into(), aglet)?;
                    if self.mode == Mode::ItemAssignPicker {
                        self.close_item_assign_session(self.status.clone());
                    }
                }
            }
            _ => {}
        }

        Ok(false)
    }

    /// Handle key input when the View/Section pane is active inside the assign panel.
    fn handle_item_assign_view_key(&mut self, key: KeyEvent, aglet: &Aglet<'_>) -> TuiResult<bool> {
        let code = key.code;
        // Helper: advance view_row_index by `delta`, skipping ViewHeader rows.
        fn next_section_row(rows: &[ViewAssignRow], current: usize, delta: i32) -> usize {
            let navigable: Vec<usize> = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| matches!(r, ViewAssignRow::SectionRow { .. }))
                .map(|(i, _)| i)
                .collect();
            if navigable.is_empty() {
                return current;
            }
            let pos = navigable.iter().position(|&i| i == current).unwrap_or(0);
            let next_pos = next_index(pos, navigable.len(), delta);
            navigable[next_pos]
        }

        match code {
            KeyCode::Tab | KeyCode::BackTab => {
                // Switch back to Categories pane.
                self.item_assign_pane = ItemAssignPane::Categories;
                self.item_assign_preview = AssignmentPreview::default();
                self.compute_assignment_preview(aglet);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.item_assign_view_row_index =
                    next_section_row(&self.view_assign_rows, self.item_assign_view_row_index, 1);
                self.compute_assignment_preview(aglet);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.item_assign_view_row_index =
                    next_section_row(&self.view_assign_rows, self.item_assign_view_row_index, -1);
                self.compute_assignment_preview(aglet);
            }
            KeyCode::Char(' ') => {
                let Some(row) = self
                    .view_assign_rows
                    .get(self.item_assign_view_row_index)
                    .cloned()
                else {
                    return Ok(false);
                };
                let ViewAssignRow::SectionRow {
                    view_idx,
                    section_idx,
                    ..
                } = row
                else {
                    return Ok(false);
                };
                let Some(view) = self.views.get(view_idx).cloned() else {
                    return Ok(false);
                };
                let to_section = section_idx.and_then(|si| view.sections.get(si)).cloned();
                let action_ids = self.effective_action_item_ids();
                if action_ids.is_empty() {
                    return Ok(false);
                }
                let focused_item_id = match self
                    .item_assign_anchor_id()
                    .or_else(|| self.selected_item_id())
                {
                    Some(id) => id,
                    None => return Ok(false),
                };
                let reference_date = jiff::Zoned::now().date();
                let result = resolve_view(&view, &self.all_items, &self.categories, reference_date);

                let mut changed = 0usize;
                let mut first_error: Option<String> = None;

                for item_id in &action_ids {
                    let current_placement = Self::item_membership_in_view_result(*item_id, &result);

                    let (res, did_change) = match current_placement {
                        Some(Some(from_section_idx)) => match section_idx {
                            Some(target_section_idx) if from_section_idx == target_section_idx => {
                                (Ok(()), false)
                            }
                            Some(_) => {
                                let from_sec =
                                    view.sections.get(from_section_idx).cloned().unwrap();
                                let to_sec = to_section.as_ref().unwrap();
                                (
                                    aglet
                                        .move_item_between_sections(
                                            *item_id, &view, &from_sec, to_sec,
                                        )
                                        .map(|_| ()),
                                    true,
                                )
                            }
                            None => {
                                let from_sec =
                                    view.sections.get(from_section_idx).cloned().unwrap();
                                (
                                    aglet
                                        .remove_item_from_section(*item_id, &view, &from_sec)
                                        .map(|_| ()),
                                    true,
                                )
                            }
                        },
                        Some(None) => match section_idx {
                            Some(_) => {
                                let to_sec = to_section.as_ref().unwrap();
                                (
                                    aglet
                                        .insert_item_in_section(*item_id, &view, to_sec)
                                        .map(|_| ()),
                                    true,
                                )
                            }
                            None => (Ok(()), false),
                        },
                        None => match section_idx {
                            Some(_) => {
                                let to_sec = to_section.as_ref().unwrap();
                                (
                                    aglet
                                        .insert_item_in_section(*item_id, &view, to_sec)
                                        .map(|_| ()),
                                    true,
                                )
                            }
                            None => (
                                aglet.insert_item_in_unmatched(*item_id, &view).map(|_| ()),
                                true,
                            ),
                        },
                    };

                    match res {
                        Ok(()) => {
                            if did_change {
                                changed += 1;
                            }
                        }
                        Err(err) => {
                            if first_error.is_none() {
                                first_error = Some(err.to_string());
                            }
                        }
                    }
                }

                self.refresh(aglet.store())?;
                self.set_item_selection_by_id(focused_item_id);
                self.view_assign_rows = build_view_assign_rows(&self.views);
                self.item_assign_dirty = true;
                self.compute_assignment_preview(aglet);

                self.status = match first_error {
                    None => format!("Moved {changed} item(s) to section"),
                    Some(err) => format!("Partial move ({changed} ok): {err}"),
                };
            }
            KeyCode::Char('r') => {
                let Some(row) = self
                    .view_assign_rows
                    .get(self.item_assign_view_row_index)
                    .cloned()
                else {
                    return Ok(false);
                };
                let ViewAssignRow::SectionRow { view_idx, .. } = row else {
                    return Ok(false);
                };
                let Some(view) = self.views.get(view_idx).cloned() else {
                    return Ok(false);
                };
                let action_ids = self.effective_action_item_ids();
                let focused_item_id = match self
                    .item_assign_anchor_id()
                    .or_else(|| self.selected_item_id())
                {
                    Some(id) => id,
                    None => return Ok(false),
                };
                let reference_date = jiff::Zoned::now().date();
                let result = resolve_view(&view, &self.all_items, &self.categories, reference_date);
                let mut changed = 0usize;
                let mut first_error: Option<String> = None;
                for item_id in &action_ids {
                    if Self::item_membership_in_view_result(*item_id, &result).is_none() {
                        continue;
                    }

                    match aglet.remove_item_from_view(*item_id, &view) {
                        Ok(_) => changed += 1,
                        Err(err) => {
                            if first_error.is_none() {
                                first_error = Some(err.to_string());
                            }
                        }
                    }
                }
                self.refresh(aglet.store())?;
                self.set_item_selection_by_id(focused_item_id);
                self.view_assign_rows = build_view_assign_rows(&self.views);
                self.item_assign_dirty = true;
                self.compute_assignment_preview(aglet);
                self.status = match first_error {
                    None => format!("Removed {changed} item(s) from view"),
                    Some(err) => format!("Partial remove ({changed} ok): {err}"),
                };
            }
            KeyCode::Enter => {
                if self.item_assign_dirty {
                    self.close_item_assign_session(self.status.clone());
                } else {
                    self.handle_item_assign_view_key(KeyCode::Char(' ').into(), aglet)?;
                    if self.mode == Mode::ItemAssignPicker {
                        self.close_item_assign_session(self.status.clone());
                    }
                }
            }
            KeyCode::Esc => {
                self.close_item_assign_session("Assign canceled");
            }
            _ => {}
        }

        Ok(false)
    }

    pub(crate) fn handle_item_assign_category_input_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        // Any key other than Enter disarms a pending create confirm.
        if code != KeyCode::Enter {
            self.item_assign_create_confirm = None;
        }
        match code {
            KeyCode::Esc => {
                self.mode = Mode::ItemAssignPicker;
                self.clear_input();
                self.status = "Category name entry canceled".to_string();
            }
            KeyCode::Enter => {
                return self.apply_item_assign_category_by_name(
                    aglet,
                    Mode::ItemAssignPicker,
                    "Category name entry canceled (empty)",
                );
            }
            // Tab/arrows hand focus back to the (still narrowed) category
            // list so the filtered results can be navigated and applied —
            // the filter text stays active until Esc or apply clears it.
            KeyCode::Tab | KeyCode::BackTab => {
                self.leave_item_assign_input_for_list(aglet);
            }
            KeyCode::Down | KeyCode::Up => {
                self.leave_item_assign_input_for_list(aglet);
                return self.handle_item_assign_category_key(key, aglet);
            }
            _ if self.handle_text_input_key(key) => {
                self.clamp_item_assign_category_index();
                self.compute_assignment_preview(aglet);
            }
            _ => {}
        }

        Ok(false)
    }

    fn leave_item_assign_input_for_list(&mut self, aglet: &Aglet<'_>) {
        self.mode = Mode::ItemAssignPicker;
        self.clamp_item_assign_category_index();
        self.compute_assignment_preview(aglet);
        self.status = if self.input.trimmed().is_empty() {
            "Item categories: j/k select, Space apply, n or / type category, Enter apply+close, Esc cancel".to_string()
        } else {
            "Filtered categories: j/k select, Space apply, / edit filter, Enter apply+close, Esc cancel"
                .to_string()
        };
    }
}
