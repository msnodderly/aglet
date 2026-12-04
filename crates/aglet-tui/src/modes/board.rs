use crate::modes::confirm_delete::DeleteTarget;
use crate::*;

/// Cycle: integer → 1dp → 2dp → 2dp+thousands → currency (2dp+thousands+$) → integer
pub(super) fn cycle_numeric_format_preset(current: &NumericFormat) -> NumericFormat {
    let has_currency = current.currency_symbol.is_some();
    match (
        current.decimal_places,
        current.use_thousands_separator,
        has_currency,
    ) {
        (0, false, false) => NumericFormat {
            decimal_places: 1,
            currency_symbol: None,
            use_thousands_separator: false,
        },
        (1, false, false) => NumericFormat {
            decimal_places: 2,
            currency_symbol: None,
            use_thousands_separator: false,
        },
        (2, false, false) => NumericFormat {
            decimal_places: 2,
            currency_symbol: None,
            use_thousands_separator: true,
        },
        (2, true, false) => NumericFormat {
            decimal_places: 2,
            currency_symbol: Some("$".to_string()),
            use_thousands_separator: true,
        },
        // Currency or any custom state → back to integer
        _ => NumericFormat {
            decimal_places: 0,
            currency_symbol: None,
            use_thousands_separator: false,
        },
    }
}

pub(crate) fn describe_numeric_format(fmt: &NumericFormat) -> &'static str {
    let has_currency = fmt.currency_symbol.is_some();
    match (
        fmt.decimal_places,
        fmt.use_thousands_separator,
        has_currency,
    ) {
        (0, false, false) => "Integer",
        (1, false, false) => "1 decimal place",
        (2, false, false) => "2 decimal places",
        (2, true, false) => "2dp, thousands",
        (_, _, true) => "Currency",
        _ => "Custom",
    }
}

pub(super) enum InlineCreateConfirmKeyAction {
    Confirm,
    Cancel,
    DismissAndContinue,
    None,
}

/// Granularity of a datebook browse step: one bucket interval ({/}) or the
/// full window ((/)) - UX audit P2-9.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DatebookBrowseStep {
    Bucket,
    Window,
}

pub(super) fn inline_create_confirm_key_action(code: KeyCode) -> InlineCreateConfirmKeyAction {
    match code {
        KeyCode::Char('y') => InlineCreateConfirmKeyAction::Confirm,
        KeyCode::Esc => InlineCreateConfirmKeyAction::Cancel,
        KeyCode::Char(_)
        | KeyCode::Backspace
        | KeyCode::Delete
        | KeyCode::Left
        | KeyCode::Right => InlineCreateConfirmKeyAction::DismissAndContinue,
        _ => InlineCreateConfirmKeyAction::None,
    }
}

impl App {
    pub(crate) fn toggle_preview(&mut self) {
        self.show_preview = !self.show_preview;
        if self.show_preview {
            self.preview_mode = PreviewMode::Summary;
            self.normal_focus = NormalFocus::Board;
            self.preview_summary_scroll = 0;
            self.status = "Preview opened (Summary). f to focus pane, i for info".to_string();
        } else {
            self.normal_focus = NormalFocus::Board;
            self.status = "Preview closed".to_string();
        }
    }

    pub(crate) fn toggle_preview_mode(&mut self) {
        if !self.show_preview {
            self.status = "Preview is closed (press p to open)".to_string();
            return;
        }
        self.preview_mode = match self.preview_mode {
            PreviewMode::Summary => PreviewMode::Provenance,
            PreviewMode::Provenance => PreviewMode::Summary,
        };
        self.status = match self.preview_mode {
            PreviewMode::Summary => "Preview mode: Summary".to_string(),
            PreviewMode::Provenance => "Preview mode: Info".to_string(),
        };
    }

    pub(crate) fn scroll_preview(&mut self, delta: i32) {
        if !self.show_preview {
            return;
        }
        match self.preview_mode {
            PreviewMode::Summary => {
                if delta > 0 {
                    self.preview_summary_scroll = self.preview_summary_scroll.saturating_add(1);
                } else {
                    self.preview_summary_scroll = self.preview_summary_scroll.saturating_sub(1);
                }
            }
            PreviewMode::Provenance => {
                if delta > 0 {
                    self.preview_provenance_scroll =
                        self.preview_provenance_scroll.saturating_add(1);
                } else {
                    self.preview_provenance_scroll =
                        self.preview_provenance_scroll.saturating_sub(1);
                }
            }
        }
    }

    pub(crate) fn handle_normal_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        if let Some(prefix) = self.normal_mode_prefix.take() {
            match (prefix, code) {
                (NormalModePrefix::G, KeyCode::Char('a')) => {
                    self.jump_to_all_items_view(aglet)?;
                    self.status = "Jumped to All Items view".to_string();
                    return Ok(false);
                }
                (NormalModePrefix::G, KeyCode::Char('/')) => {
                    self.begin_global_search_session(aglet)?;
                    return Ok(false);
                }
                (NormalModePrefix::G, KeyCode::Char('s')) => {
                    self.open_global_settings(aglet.store())?;
                    return Ok(false);
                }
                (NormalModePrefix::G, KeyCode::Esc) => {
                    self.status = "Cancelled g-prefix command".to_string();
                    return Ok(false);
                }
                (NormalModePrefix::G, _) => {
                    self.status = "Unknown g command (use ga, g/, or gs)".to_string();
                    return Ok(false);
                }
            }
        }
        match code {
            KeyCode::Char('q') => return Ok(true),
            KeyCode::Char(' ') => {
                if let Some(item_id) = self.selected_item_id() {
                    let is_selected = self.toggle_selected_item(item_id);
                    let selected_count = self.selected_count();
                    let item_suffix = if selected_count == 1 { "" } else { "s" };
                    self.status = if is_selected {
                        format!(
                            "Selected {selected_count} item{item_suffix} (Space toggles, Esc clears selection)"
                        )
                    } else if selected_count == 0 {
                        "Selection cleared".to_string()
                    } else {
                        format!(
                            "Selected {selected_count} item{item_suffix} (Space toggles, Esc clears selection)"
                        )
                    };
                } else {
                    self.status = "No selected item to toggle".to_string();
                }
            }
            KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.move_selected_item_between_slots(1, aglet)?;
            }
            KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.move_selected_item_between_slots(-1, aglet)?;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.show_preview && self.normal_focus == NormalFocus::Preview {
                    self.scroll_preview(1);
                } else {
                    self.move_item_cursor(1);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.show_preview && self.normal_focus == NormalFocus::Preview {
                    self.scroll_preview(-1);
                } else {
                    self.move_item_cursor(-1);
                }
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if self.is_horizontal_section_flow() {
                    self.move_slot_cursor(1);
                } else {
                    let max_cols = self.current_slot_column_count();
                    if self.column_index < max_cols {
                        self.column_index += 1;
                    } else {
                        self.move_slot_cursor(1);
                    }
                }
            }
            KeyCode::Left | KeyCode::Char('h') => {
                if self.is_horizontal_section_flow() {
                    self.move_slot_cursor(-1);
                } else if self.column_index > 0 {
                    self.column_index -= 1;
                } else {
                    self.move_slot_cursor(-1);
                }
            }
            KeyCode::Char('H') => {
                self.move_current_board_column_relative(-1, aglet)?;
            }
            KeyCode::Char('L') => {
                self.move_current_board_column_relative(1, aglet)?;
            }
            KeyCode::Char('+') => {
                if let Err(err) = self.open_board_add_column_picker(AddColumnDirection::Right) {
                    self.status = err.to_string();
                }
            }
            KeyCode::Char('-') => {
                self.open_remove_current_board_column_confirm();
            }
            KeyCode::Char('n') => {
                self.open_input_panel_add_item();
            }
            KeyCode::Char('?') => {
                self.mode = Mode::HelpPanel { scroll: 0 };
            }
            KeyCode::Char('m') => {
                self.toggle_current_view_section_flow(aglet)?;
            }
            KeyCode::Char('z') => {
                self.cycle_current_board_display_mode(aglet)?;
            }
            KeyCode::Char('s') | KeyCode::Char('<') => {
                self.sort_current_slot_by_active_column(None, aglet)?;
            }
            KeyCode::Char('S') | KeyCode::Char('>') => {
                self.sort_current_slot_by_active_column(Some(SortDirection::Desc), aglet)?;
            }
            KeyCode::Char('F') => {
                self.cycle_column_summary_fn(aglet)?;
            }
            KeyCode::Char('b') => {
                self.open_link_wizard(LinkWizardAction::BlockedBy);
            }
            KeyCode::Char('B') => {
                self.open_link_wizard(LinkWizardAction::Blocks);
            }
            KeyCode::Char('e') => {
                self.open_input_panel_edit_item();
            }
            KeyCode::Char('C') => {
                self.open_suggestion_review(aglet)?;
            }
            KeyCode::Enter => {
                if self.column_index != self.current_slot_item_column_index() {
                    self.open_category_column_editor();
                } else if self.selected_item_id().is_none() {
                    self.open_input_panel_add_item();
                } else {
                    self.open_input_panel_edit_item();
                }
            }
            KeyCode::Char('/') => {
                self.mode = Mode::SearchBarFocused;
                // Load existing filter text if search_buffer is empty
                if self.search_buffer.is_empty() {
                    if let Some(existing) = self
                        .section_filters
                        .get(self.slot_index)
                        .and_then(|f| f.clone())
                    {
                        self.search_buffer.set(existing);
                    }
                }
            }
            KeyCode::Esc => {
                if self.has_selected_items() {
                    let cleared_count = self.clear_selected_items();
                    let item_suffix = if cleared_count == 1 { "" } else { "s" };
                    self.status = format!("Cleared selection ({cleared_count} item{item_suffix})");
                } else if self.global_search_active() {
                    self.restore_global_search_session(aglet)?;
                } else {
                    self.search_buffer.clear();
                    let target = self.slot_index;
                    if target < self.section_filters.len()
                        && self.section_filters[target].take().is_some()
                    {
                        self.refresh(aglet.store())?;
                        self.status = "Filter cleared".to_string();
                    }
                }
            }
            KeyCode::F(8) | KeyCode::Char('v') | KeyCode::Char('V') => {
                self.mode = Mode::ViewPicker {
                    index: self.view_index,
                };
                // Derived from the same table as the footer hint row so the
                // two lines can never advertise different keys.
                self.status = format!(
                    "View palette: {}",
                    keymap::hint_summary(keymap::VIEW_PICKER_HINTS)
                );
            }
            KeyCode::F(10) => {
                self.open_global_settings(aglet.store())?;
            }
            KeyCode::F(9) | KeyCode::Char('c') => {
                self.mode = Mode::CategoryManager;
                self.open_category_manager_session();
                self.status =
                    "Category manager: Enter focuses details pane, e/i/a quick toggles, n/N create, r rename, x delete, J/K move, H/L or <</>> level".to_string();
            }
            KeyCode::Char(',') => {
                self.cycle_view(-1, aglet)?;
            }
            KeyCode::Char('.') => {
                self.cycle_view(1, aglet)?;
            }
            KeyCode::Tab => self.move_slot_cursor(1),
            KeyCode::BackTab => self.move_slot_cursor(-1),
            KeyCode::Char('f') => {
                self.cycle_column_numeric_format(aglet)?;
            }
            KeyCode::Char('g') => {
                self.normal_mode_prefix = Some(NormalModePrefix::G);
                self.status =
                    "g-prefix: ga=All Items, g/=Global search, gs=Global Settings".to_string();
            }
            KeyCode::Char('a') => {
                if self.selected_item_id().is_none() {
                    self.status = "No selected item to edit categories".to_string();
                } else if self.item_assign_visible_category_row_indices().is_empty() {
                    self.status = "No categories available".to_string();
                } else {
                    self.mode = Mode::ItemAssignPicker;
                    self.start_item_assign_session();
                    self.clamp_item_assign_category_index();
                    self.item_assign_pane = ItemAssignPane::Categories;
                    self.view_assign_rows = build_view_assign_rows(&self.views);
                    self.item_assign_view_row_index = 0;
                    self.item_assign_preview = AssignmentPreview::default();
                    self.reload_item_assign_vetoes();
                    self.compute_assignment_preview(aglet);
                    self.clear_input();
                    self.status = if self.has_selected_items() {
                        let selected_count = self.selected_count();
                        let item_suffix = if selected_count == 1 { "" } else { "s" };
                        format!(
                            "Batch categories for {selected_count} selected item{item_suffix}: j/k select, Space apply, n or / type category, Enter apply+close, Esc cancel"
                        )
                    } else {
                        "Item categories: j/k select, Space apply, n or / type category, Enter apply+close, Esc cancel"
                            .to_string()
                    };
                }
            }
            KeyCode::Char('u') => {
                let persisted = self
                    .current_view()
                    .map(|view| view.hide_dependent_items)
                    .unwrap_or(false);
                let next_hide_dependent = !self.effective_hide_dependent_items();
                self.session_hide_dependent_items_override = if next_hide_dependent == persisted {
                    None
                } else {
                    Some(next_hide_dependent)
                };
                self.refresh(aglet.store())?;
                self.status = format!(
                    "Hide dependent items: {} (session-only)",
                    if next_hide_dependent { "ON" } else { "OFF" }
                );
            }
            KeyCode::Char('p') => self.toggle_preview(),
            KeyCode::Char('i') => self.toggle_preview_mode(),
            KeyCode::Char('o') => self.toggle_preview_mode(),
            KeyCode::Char('J') => {
                self.move_slot_cursor(1);
            }
            KeyCode::Char('K') => {
                self.move_slot_cursor(-1);
            }
            KeyCode::Char('r') => {
                if let Some(item_id) = self.selected_item_id() {
                    if let Some(view) = self.current_view().cloned() {
                        aglet.remove_item_from_view(item_id, &view)?;
                        self.refresh(aglet.store())?;
                        self.status = "Removed item from current view".to_string();
                    }
                }
            }
            KeyCode::Char('d') | KeyCode::Char('D') => {
                if self.selected_count() > 1 {
                    self.batch_toggle_selected_items_done(aglet, DoneToggleOrigin::NormalMode)?;
                } else if let Some(item_id) = self.selected_item_id() {
                    self.begin_done_toggle_or_confirm(
                        aglet,
                        item_id,
                        DoneToggleOrigin::NormalMode,
                    )?;
                }
            }
            KeyCode::Char('x') => {
                if self.has_selected_items() {
                    let selected_count = self.selected_count();
                    let item_suffix = if selected_count == 1 { "" } else { "s" };
                    self.mode = Mode::ConfirmDelete(DeleteTarget::Items(
                        self.selected_item_ids_in_view_order(),
                    ));
                    self.status =
                        format!("Delete {selected_count} selected item{item_suffix}? y/n");
                } else if let Some(item_id) = self.selected_item_id() {
                    self.mode = Mode::ConfirmDelete(DeleteTarget::Item(item_id));
                    self.status = "Delete item? y/n".to_string();
                }
            }
            KeyCode::Char(']') => {
                self.move_selected_item_between_slots(1, aglet)?;
            }
            KeyCode::Char('[') => {
                self.move_selected_item_between_slots(-1, aglet)?;
            }
            KeyCode::Char('}') => {
                self.datebook_browse(1, DatebookBrowseStep::Bucket, aglet)?;
            }
            KeyCode::Char('{') => {
                self.datebook_browse(-1, DatebookBrowseStep::Bucket, aglet)?;
            }
            KeyCode::Char(')') => {
                self.datebook_browse(1, DatebookBrowseStep::Window, aglet)?;
            }
            KeyCode::Char('(') => {
                self.datebook_browse(-1, DatebookBrowseStep::Window, aglet)?;
            }
            KeyCode::Char('0') => {
                self.datebook_browse(0, DatebookBrowseStep::Bucket, aglet)?;
            }
            KeyCode::Char('=') => {
                let item_ids: Vec<ItemId> = if self.has_selected_items() {
                    self.selected_item_ids_in_view_order()
                } else {
                    self.selected_item_id().into_iter().collect()
                };
                if item_ids.is_empty() {
                    self.status = "No item selected to classify".to_string();
                } else {
                    let mut submitted = 0usize;
                    let mut already_in_flight = 0usize;
                    let mut no_providers = 0usize;
                    for &item_id in &item_ids {
                        match self.submit_background_classification(aglet, item_id)? {
                            BackgroundClassificationSubmitResult::Submitted => {
                                submitted += 1;
                            }
                            BackgroundClassificationSubmitResult::AlreadyInFlight => {
                                already_in_flight += 1;
                            }
                            BackgroundClassificationSubmitResult::NoProvidersEnabled => {
                                no_providers += 1;
                            }
                        }
                    }
                    if submitted > 0 {
                        // No status message needed — footer shows [classifying N…]
                    } else if already_in_flight > 0 && no_providers == 0 {
                        self.status = "Already classifying selected items".to_string();
                    } else if no_providers > 0 && already_in_flight == 0 {
                        self.status = "Background semantic classification is off".to_string();
                    } else if already_in_flight > 0 && no_providers > 0 {
                        self.status = format!(
                            "{already_in_flight} already classifying, {no_providers} skipped because background semantic classification is off"
                        );
                    } else {
                        self.status = "No classification jobs submitted".to_string();
                    }
                }
            }
            _ => {}
        }

        Ok(false)
    }

    pub(crate) fn done_toggle_return_mode(origin: DoneToggleOrigin) -> Mode {
        match origin {
            DoneToggleOrigin::NormalMode => Mode::Normal,
            DoneToggleOrigin::ItemAssignPicker => Mode::ItemAssignPicker,
        }
    }

    fn done_toggle_status_message(
        origin: DoneToggleOrigin,
        was_done: bool,
        removed_blocker_links: usize,
    ) -> String {
        if was_done {
            return match origin {
                DoneToggleOrigin::NormalMode => "Marked item not-done".to_string(),
                DoneToggleOrigin::ItemAssignPicker => {
                    "Removed category Done (marked not-done)".to_string()
                }
            };
        }

        if removed_blocker_links > 0 {
            let suffix = if removed_blocker_links == 1 { "" } else { "s" };
            return match origin {
                DoneToggleOrigin::NormalMode => format!(
                    "Marked item done and removed {removed_blocker_links} blocking link{suffix}"
                ),
                DoneToggleOrigin::ItemAssignPicker => format!(
                    "Assigned item to category Done (marked done; removed {removed_blocker_links} blocking link{suffix})"
                ),
            };
        }

        match origin {
            DoneToggleOrigin::NormalMode => "Marked item done".to_string(),
            DoneToggleOrigin::ItemAssignPicker => {
                "Assigned item to category Done (marked done)".to_string()
            }
        }
    }

    pub(crate) fn apply_done_toggle_action(
        &mut self,
        aglet: &Aglet<'_>,
        item_id: ItemId,
        was_done: bool,
        origin: DoneToggleOrigin,
        clear_blocked_item_ids: &[ItemId],
    ) -> TuiResult<()> {
        self.push_undo(UndoEntry::ItemDoneToggled { item_id, was_done });
        let result = aglet.toggle_item_done(item_id)?;

        let mut removed_blocker_links = 0usize;
        if !was_done {
            for blocked_id in clear_blocked_item_ids {
                aglet.unlink_items_blocks(item_id, *blocked_id)?;
                removed_blocker_links += 1;
            }
        }

        self.refresh(aglet.store())?;
        self.set_item_selection_by_id(item_id);
        self.mode = Self::done_toggle_return_mode(origin);
        self.status = Self::done_toggle_status_message(origin, was_done, removed_blocker_links);

        // Append successor info for recurring items
        if let Some(successor_id) = result.successor_item_id {
            if let Ok(successor) = aglet.store().get_item(successor_id) {
                let when_str = successor
                    .when_date
                    .map(|dt| dt.date().to_string())
                    .unwrap_or_else(|| "no date".to_string());
                self.status = format!("{}; successor for {}", self.status, when_str);
            }
        }

        Ok(())
    }

    pub(crate) fn begin_done_toggle_or_confirm(
        &mut self,
        aglet: &Aglet<'_>,
        item_id: ItemId,
        origin: DoneToggleOrigin,
    ) -> TuiResult<()> {
        let was_done = self
            .selected_item()
            .map(|item| item.is_done)
            .unwrap_or(false);
        if !was_done && !self.selected_item_has_actionable_assignment() {
            self.status =
                "Done unavailable: item has no actionable category assignments".to_string();
            return Ok(());
        }

        if !was_done {
            let blocked_item_ids = self
                .item_links_by_item_id
                .get(&item_id)
                .map(|links| links.blocks.clone())
                .unwrap_or_default();
            if !blocked_item_ids.is_empty() {
                let blocked_count = blocked_item_ids.len();
                let suffix = if blocked_count == 1 { "" } else { "s" };
                self.mode = Mode::DoneBlocksConfirm(DoneBlocksConfirmState {
                    scope: DoneBlocksConfirmScope::Single {
                        item_id,
                        blocked_item_ids,
                    },
                    origin,
                });
                self.status = format!(
                    "This item blocks {blocked_count} other item{suffix}. Remove that link and mark done?"
                );
                return Ok(());
            }
        }

        self.apply_done_toggle_action(aglet, item_id, was_done, origin, &[])
    }

    pub(crate) fn batch_toggle_selected_items_done(
        &mut self,
        aglet: &Aglet<'_>,
        origin: DoneToggleOrigin,
    ) -> TuiResult<()> {
        let action_item_ids = self.selected_item_ids_in_view_order();
        if action_item_ids.is_empty() {
            self.status = "No selected items to update".to_string();
            return Ok(());
        }

        let mark_done = !action_item_ids.iter().all(|item_id| {
            self.all_items
                .iter()
                .find(|item| item.id == *item_id)
                .is_some_and(|item| item.is_done)
        });
        if mark_done {
            let mut blocking_item_count = 0usize;
            let mut blocked_link_count = 0usize;
            for item_id in &action_item_ids {
                let Some(item) = self
                    .all_items
                    .iter()
                    .find(|candidate| candidate.id == *item_id)
                else {
                    continue;
                };
                if item.is_done {
                    continue;
                }
                let has_actionable_assignment = item.assignments.keys().any(|category_id| {
                    self.categories
                        .iter()
                        .find(|category| category.id == *category_id)
                        .is_some_and(|category| category.is_actionable)
                });
                if !has_actionable_assignment {
                    continue;
                }
                let blocked_count = self
                    .item_links_by_item_id
                    .get(item_id)
                    .map(|links| links.blocks.len())
                    .unwrap_or(0);
                if blocked_count > 0 {
                    blocking_item_count += 1;
                    blocked_link_count += blocked_count;
                }
            }

            if blocked_link_count > 0 {
                let item_suffix = if blocking_item_count == 1 { "" } else { "s" };
                let blocked_suffix = if blocked_link_count == 1 { "" } else { "s" };
                self.mode = Mode::DoneBlocksConfirm(DoneBlocksConfirmState {
                    scope: DoneBlocksConfirmScope::Batch {
                        item_ids: action_item_ids,
                        blocking_item_count,
                        blocked_link_count,
                    },
                    origin,
                });
                self.status = format!(
                    "{blocking_item_count} selected item{item_suffix} blocks {blocked_link_count} other item{blocked_suffix}. Remove those links and mark done?"
                );
                return Ok(());
            }
        }

        self.apply_batch_done_action(aglet, &action_item_ids, false, origin)
    }

    pub(crate) fn apply_batch_done_action(
        &mut self,
        aglet: &Aglet<'_>,
        item_ids: &[ItemId],
        remove_blocking_links: bool,
        origin: DoneToggleOrigin,
    ) -> TuiResult<()> {
        if item_ids.is_empty() {
            self.status = "No selected items to update".to_string();
            self.mode = Self::done_toggle_return_mode(origin);
            return Ok(());
        }

        let mark_done = !item_ids.iter().all(|item_id| {
            self.all_items
                .iter()
                .find(|item| item.id == *item_id)
                .is_some_and(|item| item.is_done)
        });
        let anchor_id = self.selected_item_id().unwrap_or(item_ids[0]);
        let mut changed = 0usize;
        let mut skipped = 0usize;
        let mut failed = 0usize;
        let mut removed_links = 0usize;
        let mut first_error = None;
        let mut toggled_ids: Vec<ItemId> = Vec::new();

        for item_id in item_ids {
            let Some(item) = self
                .all_items
                .iter()
                .find(|candidate| candidate.id == *item_id)
            else {
                failed += 1;
                if first_error.is_none() {
                    first_error = Some(format!("item {} is no longer available", item_id));
                }
                continue;
            };

            if mark_done {
                if item.is_done {
                    skipped += 1;
                    continue;
                }
                let has_actionable_assignment = item.assignments.keys().any(|category_id| {
                    self.categories
                        .iter()
                        .find(|category| category.id == *category_id)
                        .is_some_and(|category| category.is_actionable)
                });
                if !has_actionable_assignment {
                    failed += 1;
                    if first_error.is_none() {
                        first_error = Some(format!(
                            "item '{}' has no actionable category assignments",
                            truncate_board_cell(&item.text, 24)
                        ));
                    }
                    continue;
                }
            } else if !item.is_done {
                skipped += 1;
                continue;
            }

            match aglet.toggle_item_done(*item_id) {
                Ok(_) => {
                    changed += 1;
                    toggled_ids.push(*item_id);
                    if mark_done && remove_blocking_links {
                        let blocked_ids = self
                            .item_links_by_item_id
                            .get(item_id)
                            .map(|links| links.blocks.clone())
                            .unwrap_or_default();
                        for blocked_id in &blocked_ids {
                            aglet.unlink_items_blocks(*item_id, *blocked_id)?;
                            removed_links += 1;
                        }
                    }
                }
                Err(err) => {
                    failed += 1;
                    if first_error.is_none() {
                        first_error = Some(err.to_string());
                    }
                }
            }
        }

        if !toggled_ids.is_empty() {
            self.push_undo(UndoEntry::BatchDone {
                item_ids: toggled_ids,
            });
        }

        self.refresh(aglet.store())?;
        self.set_item_selection_by_id(anchor_id);
        let clear_selection = failed == 0 && changed > 0;
        if clear_selection {
            self.clear_selected_items();
        }

        let mut summary = format!(
            "{} {} selected items {} (changed={changed}, skipped={skipped}, failed={failed}",
            if mark_done { "Marked" } else { "Unmarked" },
            item_ids.len(),
            if mark_done { "done" } else { "not-done" },
        );
        if remove_blocking_links {
            summary.push_str(&format!(", removed_links={removed_links}"));
        }
        summary.push(')');
        if let Some(err) = first_error {
            summary.push_str(&format!(" first_error={err}"));
        }
        self.status = summary;
        self.mode = if clear_selection {
            Mode::Normal
        } else {
            Self::done_toggle_return_mode(origin)
        };
        Ok(())
    }

    fn sort_current_slot_by_active_column(
        &mut self,
        preferred_direction: Option<SortDirection>,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let Some(column) = self.current_slot_sort_column() else {
            self.status = "Cannot sort current lane by this column".to_string();
            return Ok(());
        };
        let selected_item_id = self.selected_item_id();
        if self.slot_sort_keys.len() != self.slots.len() {
            self.slot_sort_keys = vec![Vec::new(); self.slots.len()];
        }
        let slot_index = self
            .slot_index
            .min(self.slot_sort_keys.len().saturating_sub(1));
        {
            let sort_keys = self
                .slot_sort_keys
                .get_mut(slot_index)
                .ok_or("Sort state unavailable".to_string())?;

            if sort_keys.is_empty() {
                sort_keys.push(SlotSortKey {
                    column,
                    direction: preferred_direction.unwrap_or(SortDirection::Asc),
                });
            } else if sort_keys[0].column == column {
                let current_direction = sort_keys[0].direction;
                if let Some(direction) = preferred_direction {
                    if current_direction == direction {
                        sort_keys.remove(0);
                    } else {
                        sort_keys[0].direction = direction;
                    }
                } else {
                    match current_direction {
                        SortDirection::Asc => sort_keys[0].direction = SortDirection::Desc,
                        SortDirection::Desc => {
                            sort_keys.remove(0);
                        }
                    }
                }
            } else if let Some(existing_index) =
                sort_keys.iter().position(|key| key.column == column)
            {
                let mut key = sort_keys.remove(existing_index);
                key.direction = preferred_direction.unwrap_or(SortDirection::Asc);
                sort_keys.insert(0, key);
            } else {
                sort_keys.insert(
                    0,
                    SlotSortKey {
                        column,
                        direction: preferred_direction.unwrap_or(SortDirection::Asc),
                    },
                );
            }
        }

        self.refresh(aglet.store())?;
        if let Some(item_id) = selected_item_id {
            self.set_item_selection_by_id(item_id);
        }
        self.status = self.describe_current_slot_sort("Sorted current lane");
        Ok(())
    }

    fn cycle_column_summary_fn(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let slot = match self.current_slot() {
            Some(s) => s,
            None => return Ok(()),
        };
        let section_index = match slot.context {
            SlotContext::Section { section_index }
            | SlotContext::GeneratedSection { section_index, .. } => section_index,
            SlotContext::Unmatched => {
                self.status = "No columns on unmatched lane".to_string();
                return Ok(());
            }
        };
        let mut view = match self.current_view().cloned() {
            Some(v) => v,
            None => return Ok(()),
        };
        let section = match view.sections.get(section_index) {
            Some(s) => s,
            None => return Ok(()),
        };
        let section_column_index =
            match Self::board_column_to_section_column_index(section, self.column_index) {
                Some(i) => i,
                None => {
                    self.status = "No column selected".to_string();
                    return Ok(());
                }
            };
        let column = match section.columns.get(section_column_index) {
            Some(c) => c,
            None => return Ok(()),
        };
        let is_numeric = self
            .categories
            .iter()
            .find(|c| c.id == column.heading)
            .map(|c| c.value_kind == CategoryValueKind::Numeric)
            .unwrap_or(false);
        if !is_numeric {
            self.status = "Summary functions only apply to numeric columns".to_string();
            return Ok(());
        }
        let current = column.summary_fn.unwrap_or(SummaryFn::None);
        let next = current.next();
        let section_mut = &mut view.sections[section_index];
        section_mut.columns[section_column_index].summary_fn = Some(next);
        aglet.store().update_view(&view)?;
        self.refresh(aglet.store())?;
        self.status = format!("Column summary: {}", next.label());
        Ok(())
    }

    fn cycle_column_numeric_format(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let slot = match self.current_slot() {
            Some(s) => s,
            None => return Ok(()),
        };
        let section_index = match slot.context {
            SlotContext::Section { section_index }
            | SlotContext::GeneratedSection { section_index, .. } => section_index,
            SlotContext::Unmatched => {
                self.status = "No columns on unmatched lane".to_string();
                return Ok(());
            }
        };
        let view = match self.current_view() {
            Some(v) => v,
            None => return Ok(()),
        };
        let section = match view.sections.get(section_index) {
            Some(s) => s,
            None => return Ok(()),
        };
        let section_column_index =
            match Self::board_column_to_section_column_index(section, self.column_index) {
                Some(i) => i,
                None => {
                    self.status = "No column selected".to_string();
                    return Ok(());
                }
            };
        let column = match section.columns.get(section_column_index) {
            Some(c) => c,
            None => return Ok(()),
        };
        let category = match self.categories.iter().find(|c| c.id == column.heading) {
            Some(c) => c,
            None => return Ok(()),
        };
        if category.value_kind != CategoryValueKind::Numeric {
            self.status = "Format cycling only applies to numeric columns".to_string();
            return Ok(());
        }
        let mut updated_cat = category.clone();
        let current = updated_cat.numeric_format.clone().unwrap_or_default();
        let next = cycle_numeric_format_preset(&current);
        updated_cat.numeric_format = Some(next.clone());
        // Use store directly — format-only change needs no reclassification.
        aglet.store().update_category(&updated_cat)?;
        self.refresh(aglet.store())?;
        self.status = format!("Column format: {}", describe_numeric_format(&next));
        Ok(())
    }

    fn cycle_current_board_display_mode(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(mut view) = self.current_view().cloned() else {
            return Ok(());
        };

        let selected_slot_index = self.slot_index;
        let selected_item_id = self.selected_item_id();
        let mut status_prefix = "View card display";
        let next_mode = match self.current_slot().map(|slot| slot.context.clone()) {
            Some(SlotContext::Section { section_index })
            | Some(SlotContext::GeneratedSection { section_index, .. }) => {
                if let Some(section) = view.sections.get_mut(section_index) {
                    if let Some(current) = section.board_display_mode_override {
                        let next = toggle_board_display_mode(current);
                        section.board_display_mode_override = Some(next);
                        status_prefix = "Lane card display";
                        next
                    } else {
                        let next = toggle_board_display_mode(view.board_display_mode);
                        view.board_display_mode = next;
                        next
                    }
                } else {
                    let next = toggle_board_display_mode(view.board_display_mode);
                    view.board_display_mode = next;
                    next
                }
            }
            None | Some(SlotContext::Unmatched) => {
                let next = toggle_board_display_mode(view.board_display_mode);
                view.board_display_mode = next;
                next
            }
        };

        let view_name = view.name.clone();
        aglet.store().update_view(&view)?;
        self.refresh(aglet.store())?;
        self.set_view_selection_by_name(&view_name);
        self.slot_index = selected_slot_index.min(self.slots.len().saturating_sub(1));
        if let Some(item_id) = selected_item_id {
            self.set_item_selection_by_id(item_id);
        }
        self.status = format!(
            "{status_prefix}: {}",
            match next_mode {
                BoardDisplayMode::SingleLine => "single-line",
                BoardDisplayMode::MultiLine => "multi-line",
            }
        );
        Ok(())
    }

    fn toggle_current_view_section_flow(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(mut view) = self.current_view().cloned() else {
            return Ok(());
        };

        let selected_slot_index = self.slot_index;
        let selected_item_id = self.selected_item_id();
        view.section_flow = match view.section_flow {
            SectionFlow::Vertical => SectionFlow::Horizontal,
            SectionFlow::Horizontal => SectionFlow::Vertical,
        };
        let next_flow = view.section_flow;
        let view_name = view.name.clone();

        aglet.store().update_view(&view)?;
        self.refresh(aglet.store())?;
        self.set_view_selection_by_name(&view_name);
        self.slot_index = selected_slot_index.min(self.slots.len().saturating_sub(1));
        if let Some(item_id) = selected_item_id {
            self.set_item_selection_by_id(item_id);
        }
        self.status = format!(
            "Board layout: {}",
            match next_flow {
                SectionFlow::Vertical => "vertical",
                SectionFlow::Horizontal => "horizontal",
            }
        );
        Ok(())
    }

    /// Browse a datebook view forward/backward by one period, or reset to today.
    /// `delta`: +1 = forward, -1 = backward, 0 = reset to today.
    /// Step the datebook window. `DatebookBrowseStep::Bucket` ({/}) moves by
    /// one bucket interval; `DatebookBrowseStep::Window` ((/)) moves by the
    /// full window; delta 0 resets both offsets (UX audit P2-9).
    fn datebook_browse(
        &mut self,
        delta: i32,
        step: DatebookBrowseStep,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        let Some(mut view) = self.current_view().cloned() else {
            return Ok(());
        };
        let Some(config) = &mut view.datebook_config else {
            self.status = "Not a datebook view".to_string();
            return Ok(());
        };
        if delta == 0 {
            config.browse_offset = 0;
            config.browse_interval_offset = 0;
        } else {
            match step {
                DatebookBrowseStep::Bucket => config.browse_interval_offset += delta,
                DatebookBrowseStep::Window => config.browse_offset += delta,
            }
        }
        let offset = config.browse_offset;
        let interval_offset = config.browse_interval_offset;
        let period_label = config.period.label().to_lowercase();
        let (window_start, window_end) =
            aglet_core::query::compute_datebook_window(config, jiff::Zoned::now().date());
        let view_name = view.name.clone();

        aglet.store().update_view(&view)?;
        self.refresh(aglet.store())?;
        self.set_view_selection_by_name(&view_name);

        self.status = if interval_offset != 0 {
            // Bucket offsets have no simple relative phrase; report the
            // visible range instead.
            let range_end = window_end
                .checked_sub(jiff::Span::new().days(1))
                .unwrap_or(window_end);
            format!(
                "Datebook: {} \u{2013} {}",
                window_start.date(),
                range_end.date()
            )
        } else if offset == 0 {
            format!("Datebook: this {period_label}")
        } else if offset == 1 {
            format!("Datebook: next {period_label}")
        } else if offset == -1 {
            format!("Datebook: last {period_label}")
        } else if offset > 0 {
            format!("Datebook: {offset} {period_label}s ahead")
        } else {
            format!("Datebook: {} {period_label}s ago", offset.abs())
        };
        Ok(())
    }

    fn describe_current_slot_sort(&self, prefix: &str) -> String {
        let Some(sort_keys) = self.slot_sort_keys.get(self.slot_index) else {
            return prefix.to_string();
        };
        if sort_keys.is_empty() {
            return format!("{prefix}: none");
        }
        let mut labels = Vec::with_capacity(sort_keys.len());
        for key in sort_keys {
            labels.push(self.sort_key_label(key));
        }
        format!("{prefix}: {}", labels.join(" then "))
    }

    fn sort_key_label(&self, key: &SlotSortKey) -> String {
        let direction_label = match key.direction {
            SortDirection::Asc => "asc",
            SortDirection::Desc => "desc",
        };
        let column_label = match key.column {
            SlotSortColumn::ItemText => "Item".to_string(),
            SlotSortColumn::SectionColumn { heading, .. } => self
                .categories
                .iter()
                .find(|category| category.id == heading)
                .map(|category| category.name.clone())
                .unwrap_or_else(|| heading.to_string()),
        };
        format!("{column_label} {direction_label}")
    }

    pub(crate) fn handle_normal_key_event(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let ctrl_only = key.modifiers.contains(KeyModifiers::CONTROL)
            && !key
                .modifiers
                .intersects(KeyModifiers::ALT | KeyModifiers::SUPER);
        if ctrl_only {
            match key.code {
                KeyCode::Char('l') | KeyCode::Char('L') => {
                    self.refresh(aglet.store())?;
                    self.status = "Reloaded view from store".to_string();
                    return Ok(false);
                }
                KeyCode::Char('z') => {
                    self.apply_undo(aglet)?;
                    return Ok(false);
                }
                KeyCode::Char('Z') => {
                    self.apply_redo(aglet)?;
                    return Ok(false);
                }
                _ => {}
            }
        }
        self.handle_normal_key(key, aglet)
    }

    pub(crate) fn handle_inspect_unassign_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        let rows = self
            .selected_item()
            .map(|item| self.inspect_assignment_rows_for_item(item))
            .unwrap_or_default();

        match code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.status = "Unassign canceled".to_string();
            }
            KeyCode::Down | KeyCode::Char('j') if !rows.is_empty() => {
                self.inspect_assignment_index =
                    next_index(self.inspect_assignment_index, rows.len(), 1);
            }
            KeyCode::Up | KeyCode::Char('k') if !rows.is_empty() => {
                self.inspect_assignment_index =
                    next_index(self.inspect_assignment_index, rows.len(), -1);
            }
            KeyCode::Enter => {
                let Some(item_id) = self.selected_item_id() else {
                    self.mode = Mode::Normal;
                    self.status = "Unassign failed: no selected item".to_string();
                    return Ok(false);
                };
                let Some(row) = rows.get(self.inspect_assignment_index).cloned() else {
                    self.mode = Mode::Normal;
                    self.status = "Unassign failed: no assignment selected".to_string();
                    return Ok(false);
                };

                aglet.unassign_item_manual(item_id, row.category_id)?;
                self.refresh(aglet.store())?;
                self.set_item_selection_by_id(item_id);
                self.mode = Mode::Normal;
                self.status = format!("Unassigned {}", row.category_name);
            }
            _ => {}
        }

        Ok(false)
    }

    pub(crate) fn handle_search_bar_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let code = key.code;
        match code {
            KeyCode::Esc => {
                if self.global_search_active() {
                    self.restore_global_search_session(aglet)?;
                } else {
                    self.search_buffer.clear();
                    if self.slot_index < self.section_filters.len() {
                        self.section_filters[self.slot_index] = None;
                    }
                    self.mode = Mode::Normal;
                    self.refresh(aglet.store())?;
                    self.status = "Search cleared".to_string();
                }
            }
            KeyCode::Enter => {
                let query = self.search_buffer.trimmed().to_string();
                if query.is_empty() {
                    self.mode = Mode::Normal;
                } else if let Some((slot_idx, item_idx)) = self.find_first_visible_search_result() {
                    // Reveal the match instead of opening the edit panel:
                    // Enter navigates, `e` edits — same as everywhere else
                    // (UX audit P2-6). The filter and any global-search
                    // session stay active so Esc still returns to origin.
                    self.slot_index = slot_idx;
                    self.item_index = item_idx;
                    self.mode = Mode::Normal;
                    self.status = "Selected first match \u{2014} e:edit  Esc:back".to_string();
                } else {
                    self.status = format!("No items match '{}'", query);
                }
            }
            KeyCode::Down | KeyCode::Tab => {
                self.mode = Mode::Normal; // keep filter active
            }
            _ => {
                if self.search_buffer.handle_key_event(key, false) {
                    self.apply_search_filter();
                    self.refresh(aglet.store())?;
                }
            }
        }
        Ok(false)
    }

    fn apply_search_filter(&mut self) {
        let text = self.search_buffer.trimmed().to_string();
        let filter = if text.is_empty() { None } else { Some(text) };
        if self.global_search_active() {
            for slot_filter in &mut self.section_filters {
                *slot_filter = filter.clone();
            }
        } else {
            let slot = self.slot_index;
            if slot < self.section_filters.len() {
                self.section_filters[slot] = filter;
            }
        }
    }

    fn find_first_visible_search_result(&self) -> Option<(usize, usize)> {
        if self.global_search_active() {
            self.slots
                .iter()
                .enumerate()
                .find_map(|(slot_index, slot)| (!slot.items.is_empty()).then_some((slot_index, 0)))
        } else {
            self.current_slot()
                .and_then(|slot| (!slot.items.is_empty()).then_some((self.slot_index, 0)))
        }
    }
}

fn toggle_board_display_mode(mode: BoardDisplayMode) -> BoardDisplayMode {
    match mode {
        BoardDisplayMode::SingleLine => BoardDisplayMode::MultiLine,
        BoardDisplayMode::MultiLine => BoardDisplayMode::SingleLine,
    }
}

/// Returns the CategoryIds of all siblings that should be deselected when `row_idx`
/// is selected in an exclusive-parent group.
///
/// Walks backward from `row_idx` to find the parent row (depth = row.depth - 1).
/// If the parent has `is_exclusive = true`, returns all direct children of that parent
/// except the one at `row_idx`.  Returns an empty vec if no exclusivity applies.
pub(crate) fn exclusive_siblings_to_clear(
    rows: &[CategoryListRow],
    row_idx: usize,
) -> Vec<CategoryId> {
    let Some(row) = rows.get(row_idx) else {
        return vec![];
    };
    if row.depth == 0 {
        return vec![];
    }
    let target_depth = row.depth;
    let parent_depth = target_depth - 1;

    // Find the nearest ancestor at parent_depth (depth-first layout, so walk backward).
    let parent_idx = match (0..row_idx).rev().find(|&i| rows[i].depth == parent_depth) {
        Some(i) => i,
        None => return vec![],
    };

    if !rows[parent_idx].is_exclusive {
        return vec![];
    }

    // Collect all direct children of the parent (depth == target_depth) within its subtree.
    let mut siblings = vec![];
    for (i, row) in rows.iter().enumerate().skip(parent_idx + 1) {
        if row.depth <= parent_depth {
            break; // Exited the parent's subtree
        }
        if row.depth == target_depth && i != row_idx {
            siblings.push(row.id);
        }
    }
    siblings
}

#[cfg(test)]
mod tests {
    use super::*;
    use aglet_core::dates::{BasicDateParser, DateParser};
    use aglet_core::model::CategoryId;
    use jiff::civil::Date;

    fn make_row(id: CategoryId, depth: usize, is_exclusive: bool) -> CategoryListRow {
        CategoryListRow {
            id,
            name: id.to_string(),
            depth,
            is_reserved: false,
            has_note: false,
            is_exclusive,
            is_actionable: false,
            enable_implicit_string: false,
            enable_semantic_classification: false,
            match_category_name: true,
            value_kind: CategoryValueKind::Tag,
            condition_count: 0,
            action_count: 0,
        }
    }

    fn direct_edit_state_with_rows(count: usize) -> CategoryDirectEditState {
        CategoryDirectEditState {
            anchor: CategoryDirectEditAnchor {
                slot_index: 0,
                section_index: 0,
                section_column_index: 0,
                board_column_index: 1,
                is_generated_section: false,
            },
            parent_id: CategoryId::new_v4(),
            parent_name: "Parent".to_string(),
            item_id: ItemId::new_v4(),
            item_label: "Demo".to_string(),
            rows: (0..count)
                .map(|idx| CategoryDirectEditRow {
                    input: text_buffer::TextBuffer::new(format!("row{idx}")),
                    category_id: None,
                })
                .collect(),
            active_row: 0,
            focus: CategoryDirectEditFocus::Input,
            suggest_index: 0,
            create_confirm_name: None,
            original_category_ids: vec![None; count],
        }
    }

    #[test]
    fn exclusive_siblings_cleared_when_parent_is_exclusive() {
        // Priority (depth=0, exclusive=true)
        //   High   (depth=1)
        //   Medium (depth=1)
        //   Low    (depth=1)
        let p = CategoryId::new_v4();
        let high = CategoryId::new_v4();
        let medium = CategoryId::new_v4();
        let low = CategoryId::new_v4();
        let rows = vec![
            make_row(p, 0, true),
            make_row(high, 1, false),
            make_row(medium, 1, false),
            make_row(low, 1, false),
        ];
        // Selecting "Medium" (idx=2) should return High and Low as siblings to clear.
        let to_clear = exclusive_siblings_to_clear(&rows, 2);
        assert!(to_clear.contains(&high));
        assert!(to_clear.contains(&low));
        assert!(!to_clear.contains(&medium));
    }

    #[test]
    fn exclusive_siblings_empty_when_parent_is_not_exclusive() {
        let p = CategoryId::new_v4();
        let a = CategoryId::new_v4();
        let b = CategoryId::new_v4();
        let rows = vec![
            make_row(p, 0, false), // NOT exclusive
            make_row(a, 1, false),
            make_row(b, 1, false),
        ];
        assert!(exclusive_siblings_to_clear(&rows, 1).is_empty());
    }

    #[test]
    fn exclusive_siblings_empty_for_top_level_row() {
        let a = CategoryId::new_v4();
        let rows = vec![make_row(a, 0, true)];
        assert!(exclusive_siblings_to_clear(&rows, 0).is_empty());
    }

    #[test]
    fn exclusive_siblings_respects_subtree_boundary() {
        // Priority (depth=0, exclusive)
        //   High   (depth=1)
        //   Low    (depth=1)
        // Status  (depth=0, exclusive)
        //   Open   (depth=1)
        let priority = CategoryId::new_v4();
        let high = CategoryId::new_v4();
        let low = CategoryId::new_v4();
        let status = CategoryId::new_v4();
        let open = CategoryId::new_v4();
        let rows = vec![
            make_row(priority, 0, true),
            make_row(high, 1, false),
            make_row(low, 1, false),
            make_row(status, 0, true),
            make_row(open, 1, false),
        ];
        // Selecting "High" (idx=1) should only return "Low", not "Open".
        let to_clear = exclusive_siblings_to_clear(&rows, 1);
        assert_eq!(to_clear, vec![low]);
        assert!(!to_clear.contains(&open));
    }

    #[test]
    fn direct_edit_focus_cycles_forward_and_back() {
        let mut app = App {
            category_direct_edit: Some(direct_edit_state_with_rows(1)),
            ..App::default()
        };

        assert_eq!(
            app.active_category_direct_edit_focus(),
            Some(CategoryDirectEditFocus::Input)
        );

        app.cycle_category_direct_edit_focus(true);
        assert_eq!(
            app.active_category_direct_edit_focus(),
            Some(CategoryDirectEditFocus::Suggestions)
        );

        app.cycle_category_direct_edit_focus(true);
        assert_eq!(
            app.active_category_direct_edit_focus(),
            Some(CategoryDirectEditFocus::Entries)
        );

        app.cycle_category_direct_edit_focus(false);
        assert_eq!(
            app.active_category_direct_edit_focus(),
            Some(CategoryDirectEditFocus::Suggestions)
        );
    }

    #[test]
    fn direct_edit_row_navigation_clamps_and_syncs_active_input() {
        let mut state = direct_edit_state_with_rows(3);
        state.active_row = 1;
        let mut app = App {
            category_direct_edit: Some(state),
            ..App::default()
        };

        app.move_category_direct_edit_active_row(1);
        assert_eq!(
            app.category_direct_edit_state().map(|s| s.active_row),
            Some(2)
        );
        assert_eq!(app.active_category_direct_edit_input_text(), Some("row2"));

        app.move_category_direct_edit_active_row(1);
        assert_eq!(
            app.category_direct_edit_state().map(|s| s.active_row),
            Some(2)
        );

        app.move_category_direct_edit_active_row(-99);
        assert_eq!(
            app.category_direct_edit_state().map(|s| s.active_row),
            Some(0)
        );
        assert_eq!(app.active_category_direct_edit_input_text(), Some("row0"));
    }

    #[test]
    fn direct_edit_remove_row_keeps_single_blank_row() {
        let mut app = App {
            category_direct_edit: Some(direct_edit_state_with_rows(1)),
            ..App::default()
        };

        app.remove_active_category_direct_edit_row();

        let state = app.category_direct_edit_state().expect("state");
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.active_row, 0);
        assert!(state.rows[0].input.text().is_empty());
        assert!(app.status.contains("last row"));
    }

    #[test]
    fn current_column_parent_is_exclusive_detects_parent_flag() {
        let mut parent = Category::new("Status".to_string());
        parent.is_exclusive = true;
        let mut child = Category::new("Pending".to_string());
        child.parent = Some(parent.id);
        parent.children = vec![child.id];
        let item = Item::new("Demo".to_string());

        let mut view = View::new("Board".to_string());
        view.sections.push(Section {
            title: "Main".to_string(),
            criteria: Query::default(),
            columns: vec![Column {
                kind: ColumnKind::Standard,
                heading: parent.id,
                width: 12,
                summary_fn: None,
            }],
            item_column_index: 0,
            on_insert_assign: HashSet::new(),
            on_remove_unassign: HashSet::new(),
            show_children: false,
            board_display_mode_override: None,
        });

        let app = App {
            categories: vec![parent.clone(), child],
            views: vec![view],
            slots: vec![Slot {
                title: "Main".to_string(),
                items: vec![item],
                context: SlotContext::Section { section_index: 0 },
            }],
            view_index: 0,
            slot_index: 0,
            item_index: 0,
            column_index: 1,
            ..App::default()
        };

        assert!(app.current_column_parent_is_exclusive());
    }

    #[test]
    fn add_blank_row_guard_blocks_second_row_for_exclusive_parent() {
        let parent_id = CategoryId::new_v4();
        let item_id = ItemId::new_v4();

        let mut app = App {
            categories: vec![{
                let mut c = Category::new("Priority".to_string());
                c.id = parent_id;
                c.is_exclusive = true;
                c
            }],
            category_direct_edit: Some(CategoryDirectEditState {
                anchor: CategoryDirectEditAnchor {
                    slot_index: 0,
                    section_index: 0,
                    section_column_index: 0,
                    board_column_index: 1,
                    is_generated_section: false,
                },
                parent_id,
                parent_name: "Priority".to_string(),
                item_id,
                item_label: "Demo".to_string(),
                rows: vec![CategoryDirectEditRow::blank()],
                active_row: 0,
                focus: CategoryDirectEditFocus::Input,
                suggest_index: 0,
                create_confirm_name: None,
                original_category_ids: vec![None],
            }),
            ..App::default()
        };

        // Build enough board context for the current-column helper path.
        let mut view = View::new("Board".to_string());
        view.sections.push(Section {
            title: "Main".to_string(),
            criteria: Query::default(),
            columns: vec![Column {
                kind: ColumnKind::Standard,
                heading: parent_id,
                width: 12,
                summary_fn: None,
            }],
            item_column_index: 0,
            on_insert_assign: HashSet::new(),
            on_remove_unassign: HashSet::new(),
            show_children: false,
            board_display_mode_override: None,
        });
        app.views = vec![view];
        app.slots = vec![Slot {
            title: "Main".to_string(),
            items: vec![Item {
                id: item_id,
                ..Item::new("Demo".to_string())
            }],
            context: SlotContext::Section { section_index: 0 },
        }];
        app.view_index = 0;
        app.slot_index = 0;
        app.item_index = 0;
        app.column_index = 1;

        assert!(!app.category_direct_edit_add_blank_row_guarded());
        let state = app.category_direct_edit_state().expect("state");
        assert_eq!(state.rows.len(), 1);
        assert!(app.status.contains("exclusive"));
    }

    #[test]
    fn add_blank_row_guard_allows_non_exclusive_parent() {
        let parent_id = CategoryId::new_v4();
        let item_id = ItemId::new_v4();

        let mut app = App {
            categories: vec![{
                let mut c = Category::new("Tags".to_string());
                c.id = parent_id;
                c.is_exclusive = false;
                c
            }],
            category_direct_edit: Some(CategoryDirectEditState {
                anchor: CategoryDirectEditAnchor {
                    slot_index: 0,
                    section_index: 0,
                    section_column_index: 0,
                    board_column_index: 1,
                    is_generated_section: false,
                },
                parent_id,
                parent_name: "Tags".to_string(),
                item_id,
                item_label: "Demo".to_string(),
                rows: vec![CategoryDirectEditRow::blank()],
                active_row: 0,
                focus: CategoryDirectEditFocus::Input,
                suggest_index: 0,
                create_confirm_name: None,
                original_category_ids: vec![None],
            }),
            ..App::default()
        };

        let mut view = View::new("Board".to_string());
        view.sections.push(Section {
            title: "Main".to_string(),
            criteria: Query::default(),
            columns: vec![Column {
                kind: ColumnKind::Standard,
                heading: parent_id,
                width: 12,
                summary_fn: None,
            }],
            item_column_index: 0,
            on_insert_assign: HashSet::new(),
            on_remove_unassign: HashSet::new(),
            show_children: false,
            board_display_mode_override: None,
        });
        app.views = vec![view];
        app.slots = vec![Slot {
            title: "Main".to_string(),
            items: vec![Item {
                id: item_id,
                ..Item::new("Demo".to_string())
            }],
            context: SlotContext::Section { section_index: 0 },
        }];
        app.view_index = 0;
        app.slot_index = 0;
        app.item_index = 0;
        app.column_index = 1;

        assert!(app.category_direct_edit_add_blank_row_guarded());
        let state = app.category_direct_edit_state().expect("state");
        assert_eq!(state.rows.len(), 2);
        assert_eq!(state.active_row, 1);
    }

    #[test]
    fn input_panel_category_filter_narrows_rows_and_toggles_match() {
        let store = Store::open_memory().expect("open store");
        let classifier = SubstringClassifier;
        let aglet = Aglet::new(&store, &classifier);

        let alpha = Category::new("Alpha".to_string());
        let beta = Category::new("Beta".to_string());
        let gamma = Category::new("Gamma".to_string());

        let mut app = App {
            categories: vec![alpha.clone(), beta.clone(), gamma.clone()],
            ..App::default()
        };
        app.category_rows = build_category_rows(&app.categories);
        app.input_panel = Some(input_panel::InputPanel::new_add_item(
            "Main",
            &HashSet::new(),
            &[],
        ));
        app.mode = Mode::InputPanel;
        if let Some(panel) = &mut app.input_panel {
            panel.focus = input_panel::InputPanelFocus::Categories;
        }

        app.handle_input_panel_key(KeyCode::Char('/').into(), &aglet)
            .expect("open filter");
        app.handle_input_panel_key(KeyCode::Char('b').into(), &aglet)
            .expect("type filter");
        assert_eq!(
            app.input_panel_visible_category_row_indices().len(),
            1,
            "filter should narrow rows to a single match"
        );
        assert_eq!(
            app.input_panel_selected_category_row()
                .map(|selection| selection.row.name),
            Some("Beta".to_string())
        );

        app.handle_input_panel_key(KeyCode::Enter.into(), &aglet)
            .expect("finish filter editing");
        app.handle_input_panel_key(KeyCode::Char(' ').into(), &aglet)
            .expect("toggle selected category");

        let panel = app.input_panel.as_ref().expect("panel");
        assert!(panel.categories.contains(&beta.id));
        assert!(!panel.categories.contains(&alpha.id));
        assert!(!panel.categories.contains(&gamma.id));
    }

    #[test]
    fn input_panel_filter_esc_exits_filter_editing_in_one_step() {
        let store = Store::open_memory().expect("open store");
        let classifier = SubstringClassifier;
        let aglet = Aglet::new(&store, &classifier);

        let alpha = Category::new("Alpha".to_string());
        let beta = Category::new("Beta".to_string());
        let mut app = App {
            categories: vec![alpha, beta],
            ..App::default()
        };
        app.category_rows = build_category_rows(&app.categories);
        app.input_panel = Some(input_panel::InputPanel::new_add_item(
            "Main",
            &HashSet::new(),
            &[],
        ));
        app.mode = Mode::InputPanel;
        if let Some(panel) = &mut app.input_panel {
            panel.focus = input_panel::InputPanelFocus::Categories;
        }

        app.handle_input_panel_key(KeyCode::Char('/').into(), &aglet)
            .expect("open filter");
        app.handle_input_panel_key(KeyCode::Char('b').into(), &aglet)
            .expect("type filter");

        app.handle_input_panel_key(KeyCode::Esc.into(), &aglet)
            .expect("exit filter editing");
        let panel = app.input_panel.as_ref().expect("panel");
        assert!(!panel.category_filter_editing);
        assert_eq!(panel.category_filter.text(), "b");
        assert_eq!(app.mode, Mode::InputPanel);

        app.handle_input_panel_key(KeyCode::Esc.into(), &aglet)
            .expect("cancel panel");
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn input_panel_selection_skips_hidden_reserved_rows() {
        let when = Category::new("When".to_string());
        let entry = Category::new("Entry".to_string());
        let done = Category::new("Done".to_string());

        let issue_type = Category::new("Issue type".to_string());
        let mut bug = Category::new("Bug".to_string());
        bug.parent = Some(issue_type.id);

        let status = Category::new("Status".to_string());

        let mut app = App {
            categories: vec![
                when,
                entry,
                done,
                issue_type.clone(),
                bug.clone(),
                status.clone(),
            ],
            ..App::default()
        };
        app.category_rows = build_category_rows(&app.categories);
        app.input_panel = Some(input_panel::InputPanel::new_edit_item(
            ItemId::new_v4(),
            "Test".to_string(),
            String::new(),
            String::new(),
            HashSet::from([bug.id]),
            HashMap::new(),
            HashMap::new(),
        ));
        app.mode = Mode::InputPanel;
        if let Some(panel) = &mut app.input_panel {
            panel.focus = input_panel::InputPanelFocus::Categories;
            panel.category_cursor = 1;
        }

        let selection = app
            .input_panel_selected_category_row()
            .expect("visible category selection");
        assert_eq!(selection.row.name, "Bug");
        assert_eq!(selection.row.id, bug.id);
        assert_ne!(selection.row.id, status.id);
    }

    #[test]
    fn detached_input_panel_helpers_still_hide_reserved_rows() {
        let when = Category::new("When".to_string());
        let entry = Category::new("Entry".to_string());
        let done = Category::new("Done".to_string());
        let todo = Category::new("TODO".to_string());
        let motorcycles = Category::new("Motorcycles".to_string());

        let mut app = App {
            categories: vec![when, entry, done, todo.clone(), motorcycles.clone()],
            ..App::default()
        };
        app.category_rows = build_category_rows(&app.categories);

        let mut panel = input_panel::InputPanel::new_add_item("Test", &HashSet::new(), &[]);
        panel.focus = input_panel::InputPanelFocus::Categories;
        panel.category_cursor = 1;

        let visible_names: Vec<String> = app
            .input_panel_visible_category_row_indices_for(&panel)
            .into_iter()
            .filter_map(|row_index| app.category_rows.get(row_index))
            .map(|row| row.name.clone())
            .collect();

        assert_eq!(
            visible_names,
            vec!["TODO".to_string(), "Motorcycles".to_string()]
        );

        let selection = app
            .input_panel_selected_category_row_for(&panel)
            .expect("selection should resolve against non-reserved rows");
        assert_eq!(selection.row.id, motorcycles.id);
    }

    #[test]
    fn ctrl_g_sets_pending_external_edit_for_text() {
        let mut app = App {
            input_panel: Some(input_panel::InputPanel::new_add_item(
                "Main",
                &HashSet::new(),
                &[],
            )),
            mode: Mode::InputPanel,
            ..App::default()
        };

        let store = Store::open_memory().expect("open store");
        let classifier = SubstringClassifier;
        let aglet = Aglet::new(&store, &classifier);
        app.handle_input_panel_key(
            KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL),
            &aglet,
        )
        .expect("ctrl+g");
        assert_eq!(
            app.transient.pending_external_edit,
            Some(ExternalEditorTarget::Text)
        );
    }

    #[test]
    fn ctrl_g_sets_pending_external_edit_for_note() {
        let mut panel = input_panel::InputPanel::new_add_item("Main", &HashSet::new(), &[]);
        panel.focus = input_panel::InputPanelFocus::Note;
        let mut app = App {
            input_panel: Some(panel),
            mode: Mode::InputPanel,
            ..App::default()
        };

        let store = Store::open_memory().expect("open store");
        let classifier = SubstringClassifier;
        let aglet = Aglet::new(&store, &classifier);
        app.handle_input_panel_key(
            KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL),
            &aglet,
        )
        .expect("ctrl+g");
        assert_eq!(
            app.transient.pending_external_edit,
            Some(ExternalEditorTarget::Note)
        );
    }

    #[test]
    fn ctrl_g_allowed_from_text_focus_in_name_input() {
        let mut app = App {
            input_panel: Some(input_panel::InputPanel::new_name_input("test", "label")),
            mode: Mode::InputPanel,
            ..App::default()
        };

        let store = Store::open_memory().expect("open store");
        let classifier = SubstringClassifier;
        let aglet = Aglet::new(&store, &classifier);
        app.handle_input_panel_key(
            KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL),
            &aglet,
        )
        .expect("ctrl+g");
        assert_eq!(
            app.transient.pending_external_edit,
            Some(ExternalEditorTarget::Text)
        );
    }

    #[test]
    fn add_item_in_ready_section_with_no_children_assigns_ready_category() {
        let store = Store::open_memory().expect("open store");
        let classifier = SubstringClassifier;
        let aglet = Aglet::new(&store, &classifier);

        let aglet_cat = Category::new("Aglet".to_string());
        let mut status = Category::new("Status".to_string());
        status.is_exclusive = true;
        let mut ready = Category::new("Ready".to_string());
        ready.parent = Some(status.id);

        store.create_category(&aglet_cat).expect("create Aglet");
        store.create_category(&status).expect("create Status");
        store.create_category(&ready).expect("create Ready");

        let mut view = View::new("Aglet Board".to_string());
        view.criteria
            .set_criterion(CriterionMode::And, aglet_cat.id);
        let mut ready_criteria = Query::default();
        ready_criteria.set_criterion(CriterionMode::And, ready.id);
        view.sections.push(Section {
            title: "Ready".to_string(),
            criteria: ready_criteria,
            columns: Vec::new(),
            item_column_index: 0,
            on_insert_assign: HashSet::new(),
            on_remove_unassign: HashSet::new(),
            show_children: true,
            board_display_mode_override: None,
        });
        store.create_view(&view).expect("create view");

        let mut app = App::default();
        app.refresh(&store).expect("refresh");
        app.set_view_selection_by_name("Aglet Board");
        app.refresh(&store).expect("refresh aglet board");
        assert!(matches!(
            app.slots.first().map(|slot| &slot.context),
            Some(SlotContext::Section { .. })
        ));

        app.open_input_panel_add_item();
        if let Some(panel) = &mut app.input_panel {
            panel.text.set("Ready task".to_string());
            panel.focus = input_panel::InputPanelFocus::Categories;
        }
        // Capital S saves from Categories focus
        app.handle_input_panel_key(KeyCode::Char('S').into(), &aglet)
            .expect("save add item");

        let created = store
            .list_items()
            .expect("list items")
            .into_iter()
            .find(|item| item.text == "Ready task")
            .expect("created item");
        let assignments = store
            .get_assignments_for_item(created.id)
            .expect("load assignments");
        assert!(
            assignments.contains_key(&ready.id),
            "Ready should be assigned"
        );
        assert!(
            assignments.contains_key(&aglet_cat.id),
            "view include should be assigned"
        );
    }

    #[test]
    fn parse_when_datetime_input_supports_core_relative_phrase_forms() {
        let reference = Date::new(2026, 2, 16).expect("valid date");
        let input = "next Tuesday at 3pm";
        let expected = BasicDateParser::default()
            .parse(input, reference)
            .expect("core parser should parse")
            .datetime;

        let (parsed, rule) = App::parse_when_datetime_input_with_reference_date(input, reference)
            .expect("input should parse")
            .expect("should return datetime");

        assert_eq!(parsed, expected);
        assert!(
            rule.is_none(),
            "one-time date should have no recurrence rule"
        );
    }

    #[test]
    fn parse_when_datetime_input_reports_unparsable_input() {
        let reference = Date::new(2026, 2, 16).expect("valid date");
        let err = App::parse_when_datetime_input_with_reference_date("next weem", reference)
            .expect_err("invalid phrase should return error");
        let err_msg = err.to_string();
        assert!(
            err_msg.contains("Could not parse"),
            "unexpected parse error: {err_msg}"
        );
        assert!(
            err_msg.contains("next weem"),
            "error should echo invalid input for debugging: {err_msg}"
        );
    }
}
