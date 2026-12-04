use super::*;

impl App {
    pub(crate) fn input_prompt_prefix(&self) -> Option<String> {
        match self.mode {
            Mode::SearchBarFocused => None, // cursor rendered by search bar, not footer
            Mode::ItemAssignInput => None,  // cursor rendered inside the assign popup
            Mode::Normal
            | Mode::GlobalSettings
            | Mode::HelpPanel { .. }
            | Mode::SuggestionReview
            | Mode::InputPanel
            | Mode::LinkWizard
            | Mode::ItemAssignPicker
            | Mode::InspectUnassign
            | Mode::ViewPicker { .. }
            | Mode::ViewEdit
            | Mode::ViewDeleteConfirm { .. }
            | Mode::ConfirmDelete(_)
            | Mode::DoneBlocksConfirm(_)
            | Mode::BoardColumnDeleteConfirm { .. }
            | Mode::CategoryManager
            | Mode::CategoryDirectEdit
            | Mode::CategoryColumnPicker
            | Mode::BoardAddColumnPicker => None,
        }
    }

    pub(crate) fn input_cursor_position(&self, footer_area: Rect) -> Option<(u16, u16)> {
        let prefix = self.input_prompt_prefix()?;
        if footer_area.width < 3 || footer_area.height < 3 {
            return None;
        }

        let inner_x = footer_area.x.saturating_add(1);
        let inner_y = footer_area.y.saturating_add(1);
        let max_inner_x = footer_area
            .x
            .saturating_add(footer_area.width.saturating_sub(2));

        let input_chars = self.clamped_input_cursor().min(u16::MAX as usize) as u16;
        let prefix_chars = prefix.chars().count().min(u16::MAX as usize) as u16;
        let raw_x = inner_x
            .saturating_add(prefix_chars)
            .saturating_add(input_chars);
        let cursor_x = raw_x.min(max_inner_x);

        Some((cursor_x, inner_y))
    }

    pub(crate) fn render_footer(&self, width: u16) -> Paragraph<'_> {
        let status = self.footer_status_text();
        let hint_pairs = self.footer_hint_pairs();
        // Build width-aware hint line with styled key:desc spans
        let available = width.saturating_sub(4) as usize; // borders + padding
        let help_suffix = "?:help";
        let help_suffix_len = help_suffix.len();
        let mut spans: Vec<Span<'_>> = Vec::new();
        let mut used = 0usize;
        for (key, desc) in &hint_pairs {
            let entry = format!("{}:{}", key, desc);
            let entry_len = entry.len() + if spans.is_empty() { 0 } else { 2 }; // "  " separator
                                                                                // Reserve space for help suffix if not already the help entry
            let reserve = if *key != "?" { help_suffix_len + 2 } else { 0 };
            if used + entry_len + reserve > available && !spans.is_empty() {
                break;
            }
            if !spans.is_empty() {
                spans.push(Span::raw("  "));
                used += 2;
            }
            spans.push(Span::styled(
                format!("{}:", key),
                Style::default().fg(Color::LightCyan),
            ));
            spans.push(Span::styled(
                desc.to_string(),
                Style::default().fg(MUTED_TEXT_COLOR),
            ));
            used += entry_len;
        }
        // Add ?:help if not already present
        if !hint_pairs.iter().any(|(k, _)| *k == "?") {
            if !spans.is_empty() {
                spans.push(Span::raw("  "));
            }
            spans.push(Span::styled("?:", Style::default().fg(Color::LightCyan)));
            spans.push(Span::styled("help", Style::default().fg(MUTED_TEXT_COLOR)));
        }
        let text = ratatui::text::Text::from(vec![
            ratatui::text::Line::from(status),
            ratatui::text::Line::from(spans),
        ]);
        Paragraph::new(text).block(Block::default().borders(Borders::ALL))
    }

    fn footer_status_text(&self) -> String {
        match &self.mode {
            Mode::SearchBarFocused => {
                let section_name = self
                    .slots
                    .get(self.slot_index)
                    .map(|s| s.title.as_str())
                    .unwrap_or("section");
                let match_count = self.current_slot().map(|s| s.items.len()).unwrap_or(0);
                format!(
                    "[{section_name}] {match_count} matches ({})",
                    self.search_mode_label()
                )
            }
            Mode::DoneBlocksConfirm(confirm) => {
                modes::confirm_delete::done_blocks_message(&confirm.scope)
            }
            Mode::ConfirmDelete(modes::confirm_delete::DeleteTarget::Items(item_ids)) => {
                let selected_count = item_ids.len();
                let item_suffix = if selected_count == 1 { "" } else { "s" };
                format!("Delete {selected_count} selected item{item_suffix}? y:confirm Esc:cancel")
            }
            Mode::ConfirmDelete(_) => "Delete item? y:confirm Esc:cancel".to_string(),
            Mode::BoardColumnDeleteConfirm { label } => {
                format!("Delete column '{label}'? y:confirm Esc:cancel")
            }
            Mode::ViewDeleteConfirm { .. } => "Delete view? y:confirm Esc:cancel".to_string(),
            Mode::ItemAssignPicker => {
                "Assign categories (type to filter/create; Enter resolves+closes; Space toggles; Esc closes)".to_string()
            }
            // Query text renders inside the assign popup; the footer keeps
            // only the mode status/hints (UX audit P2-3).
            Mode::ItemAssignInput => self.status.clone(),
            Mode::LinkWizard => {
                if let Some(state) = self.link_wizard_state() {
                    let action = LinkWizardAction::from_index(state.action_index);
                    if action.requires_target() {
                        format!(
                            "Link wizard ({}) target> {}",
                            action.label(),
                            state.target_filter.text()
                        )
                    } else {
                        format!("Link wizard ({})", action.label())
                    }
                } else {
                    "Link wizard".to_string()
                }
            }
            Mode::BoardAddColumnPicker => {
                format!(
                    "Add column> {}",
                    self.board_add_column_input_text().unwrap_or("")
                )
            }
            Mode::InspectUnassign => "Select assignment".to_string(),
            Mode::InputPanel => {
                if let Some(panel) = &self.input_panel {
                    if panel.discard_confirm {
                        // Show the confirm prompt as status text
                        "Save changes? y:save  n:discard  Esc:keep editing".to_string()
                    } else {
                        use input_panel::InputPanelFocus;
                        format!(
                            "{} (focus: {})",
                            match panel.kind {
                                input_panel::InputPanelKind::AddItem => "Add item",
                                input_panel::InputPanelKind::EditItem => "Edit item",
                                input_panel::InputPanelKind::NameInput => "Name input",
                                input_panel::InputPanelKind::WhenDate => "When editor",
                                input_panel::InputPanelKind::NumericValue => "Set value",
                                input_panel::InputPanelKind::CategoryCreate => "Create category",
                            },
                            match panel.focus {
                                InputPanelFocus::Text => "Text",
                                InputPanelFocus::When => "When",
                                InputPanelFocus::Note => "Note",
                                InputPanelFocus::Categories => "Categories",
                                InputPanelFocus::TypePicker => "Type",
                            }
                        )
                    }
                } else {
                    self.status.clone()
                }
            }
            Mode::SuggestionReview | Mode::GlobalSettings => self.status.clone(),
            Mode::Normal => self
                .active_transient_status_text()
                .map(str::to_string)
                .unwrap_or_else(|| {
                    let mut parts = vec![self.status.clone()];
                    if !self.classification.in_flight_classifications.is_empty() {
                        let n = self.classification.in_flight_classifications.len();
                        parts.push(format!("[classifying {n}…]"));
                    }
                    if let Some(suffix) = self.classification_pending_suffix() {
                        if !self.status.contains("classification suggestion") {
                            parts.push(suffix);
                        }
                    }
                    parts.join(" | ")
                }),
            Mode::HelpPanel { .. }
            | Mode::ViewPicker { .. }
            | Mode::ViewEdit
            | Mode::CategoryManager
            | Mode::CategoryDirectEdit
            | Mode::CategoryColumnPicker => self.status.clone(),
        }
    }

    fn footer_hint_pairs(&self) -> Vec<(&'static str, &'static str)> {
        match self.mode {
            Mode::HelpPanel { .. } => HELP_PANEL_HINTS.to_vec(),
            Mode::SuggestionReview => SUGGESTION_REVIEW_HINTS.to_vec(),
            Mode::GlobalSettings => {
                if self
                    .settings
                    .workflow_role_picker
                    .as_ref()
                    .is_some_and(|picker| picker.origin == WorkflowRolePickerOrigin::GlobalSettings)
                {
                    vec![
                        ("j/k", "pick"),
                        ("Enter", "assign"),
                        ("x", "clear"),
                        ("Esc", "back"),
                    ]
                } else {
                    vec![
                        ("j/k", "move"),
                        ("←/→", "cycle"),
                        ("Space", "cycle"),
                        ("Enter", "pick"),
                        ("Esc", "close"),
                    ]
                }
            }
            Mode::CategoryManager => {
                if self.category_manager_discard_confirm() {
                    DISCARD_CONFIRM_HINTS.to_vec()
                } else if self.settings.classification_mode_picker_open {
                    vec![("j/k", "mode"), ("Enter", "apply"), ("Esc", "close")]
                } else if self.settings.workflow_role_picker.is_some() {
                    vec![
                        ("j/k", "pick"),
                        ("Enter", "assign"),
                        ("x", "clear"),
                        ("Esc", "back"),
                    ]
                } else if self.workflow_setup_open {
                    vec![
                        ("j/k", "role"),
                        ("Enter", "choose"),
                        ("x", "clear"),
                        ("Esc", "close"),
                    ]
                } else if self.category_manager_details_note_editing() {
                    vec![("Tab", "next section"), ("Esc", "stop edit")]
                } else if self.category_manager_details_also_match_editing() {
                    vec![
                        ("Type", "edit"),
                        ("Enter", "newline"),
                        ("Tab", "next section"),
                        ("Esc", "stop edit"),
                    ]
                } else if let Some(action) = self.category_manager_inline_action() {
                    match action {
                        CategoryInlineAction::Rename { .. } => {
                            vec![("Enter", "apply"), ("Esc", "cancel")]
                        }
                        CategoryInlineAction::DeleteConfirm { .. } => CONFIRM_HINTS.to_vec(),
                    }
                } else if self.category_manager_filter_editing()
                    || self.category_manager_focus() == Some(CategoryManagerFocus::Filter)
                {
                    vec![
                        ("Type", "filter"),
                        ("Esc", "clear"),
                        ("Tab", "tree"),
                        ("Enter", "details"),
                    ]
                } else if self.category_manager_focus() == Some(CategoryManagerFocus::Details) {
                    vec![
                        ("j/k", "field"),
                        ("Enter", "apply+back"),
                        ("Space", "toggle"),
                        ("Tab", "section"),
                        ("Esc", "close"),
                    ]
                } else {
                    CATEGORY_MANAGER_TREE_HINTS.to_vec()
                }
            }
            Mode::ViewPicker { .. } => VIEW_PICKER_HINTS.to_vec(),
            Mode::ViewDeleteConfirm { .. } => CONFIRM_HINTS.to_vec(),
            Mode::ViewEdit => {
                if let Some(state) = &self.view_edit_state {
                    if state.discard_confirm {
                        DISCARD_CONFIRM_HINTS.to_vec()
                    } else if state.section_delete_confirm.is_some() {
                        CONFIRM_HINTS.to_vec()
                    } else if state.inline_input.is_some() {
                        vec![("Enter", "confirm"), ("Esc", "cancel")]
                    } else if state.overlay.is_some() {
                        let is_criteria = matches!(
                            &state.overlay,
                            Some(ViewEditOverlay::CategoryPicker {
                                target: CategoryEditTarget::ViewCriteria
                                    | CategoryEditTarget::SectionCriteria
                            })
                        );
                        if is_criteria {
                            vec![
                                ("Sp", "cycle"),
                                ("+/1", "require"),
                                ("-/2", "exclude"),
                                ("3", "or"),
                                ("0", "clear"),
                                ("Esc", "done"),
                            ]
                        } else {
                            vec![("Space", "toggle"), ("Esc", "done")]
                        }
                    } else if state.pane_focus == ViewEditPaneFocus::Sections {
                        if state.draft.datebook_config.is_some() {
                            vec![
                                ("S", "save"),
                                ("Enter/Sp", "cycle"),
                                ("Tab", "settings"),
                                ("Esc", "close"),
                            ]
                        } else if state.sections_view_row_selected {
                            vec![
                                ("S", "save"),
                                ("Enter", "details"),
                                ("n", "add section"),
                                ("Tab", "details"),
                                ("Esc", "close"),
                            ]
                        } else {
                            vec![
                                ("S", "save"),
                                ("e", "title"),
                                ("n", "add"),
                                ("x", "del"),
                                ("J/K", "move"),
                                ("Tab", "details"),
                                ("Esc", "close"),
                            ]
                        }
                    } else if state.pane_focus == ViewEditPaneFocus::Preview {
                        vec![
                            ("S", "save"),
                            ("p", "hide"),
                            ("Tab", "sections"),
                            ("Esc", "close"),
                        ]
                    } else {
                        // Details pane
                        let mut hints = if state.sections_view_row_selected {
                            vec![
                                ("S", "save"),
                                ("Enter", "edit"),
                                ("r", "name"),
                                ("p", "preview"),
                                ("Tab", "sections"),
                                ("Esc", "close"),
                            ]
                        } else {
                            vec![
                                ("S", "save"),
                                ("Enter", "edit"),
                                ("Space", "toggle"),
                                ("p", "preview"),
                                ("Tab", "sections"),
                                ("Esc", "close"),
                            ]
                        };
                        if let Some(field) = Self::view_edit_active_field_label(state) {
                            hints.insert(0, ("field", field));
                        }
                        hints
                    }
                } else {
                    vec![("S", "save"), ("Tab", "pane"), ("Esc", "close")]
                }
            }
            Mode::ItemAssignPicker => match self.item_assign_pane {
                ItemAssignPane::Categories => vec![
                    ("Tab/S-Tab", "pane"),
                    ("Space", "toggle"),
                    ("n", "new"),
                    ("Enter", "resolve+close"),
                    ("Esc", "close"),
                ],
                ItemAssignPane::ViewSection => vec![
                    ("Tab/S-Tab", "pane"),
                    ("Space", "assign"),
                    ("Enter", "apply+close"),
                    ("r", "remove"),
                    ("Esc", "close"),
                ],
            },
            Mode::ItemAssignInput => ITEM_ASSIGN_INPUT_HINTS.to_vec(),
            Mode::LinkWizard => LINK_WIZARD_HINTS.to_vec(),
            Mode::CategoryDirectEdit => CATEGORY_DIRECT_EDIT_HINTS.to_vec(),
            Mode::CategoryColumnPicker => CATEGORY_COLUMN_PICKER_HINTS.to_vec(),
            Mode::BoardAddColumnPicker => BOARD_ADD_COLUMN_HINTS.to_vec(),
            Mode::DoneBlocksConfirm(_) => DONE_BLOCKER_HINTS.to_vec(),
            Mode::ConfirmDelete(_) | Mode::BoardColumnDeleteConfirm { .. } => {
                CONFIRM_HINTS.to_vec()
            }
            Mode::SearchBarFocused => {
                if self.global_search_active() {
                    vec![
                        ("Enter", "jump/create"),
                        ("\u{2193}/Tab", "browse"),
                        ("Esc", "return"),
                    ]
                } else {
                    let mut hints = vec![
                        ("Enter", "jump/create"),
                        ("\u{2193}/Tab", "browse"),
                        ("Esc", "clear"),
                    ];
                    if self.section_search_has_no_matches() {
                        hints.push(("g/", "search all sections"));
                    }
                    hints
                }
            }
            Mode::InspectUnassign => INSPECT_UNASSIGN_HINTS.to_vec(),
            Mode::InputPanel => {
                // Discard-confirm prompt takes priority
                if self.input_panel.as_ref().is_some_and(|p| p.discard_confirm) {
                    DISCARD_CONFIRM_HINTS.to_vec()
                } else if self
                    .input_panel
                    .as_ref()
                    .map(|p| {
                        p.kind == input_panel::InputPanelKind::NumericValue
                            || p.kind == input_panel::InputPanelKind::WhenDate
                    })
                    .unwrap_or(false)
                {
                    vec![("Enter", "save"), ("Esc", "cancel")]
                } else if self.input_panel.as_ref().is_some_and(|p| {
                    p.focus == input_panel::InputPanelFocus::Categories && p.category_filter_editing
                }) {
                    vec![
                        ("Type", "filter"),
                        ("Enter", "keep"),
                        ("Esc", "done"),
                        ("Tab", "next"),
                    ]
                } else if self
                    .input_panel
                    .as_ref()
                    .is_some_and(|p| p.focus == input_panel::InputPanelFocus::Categories)
                {
                    vec![
                        ("Tab", "next"),
                        ("/", "filter"),
                        ("Space", "toggle"),
                        ("S", "save"),
                        ("Esc", "cancel"),
                    ]
                } else if self.input_panel.as_ref().is_some_and(|p| {
                    matches!(
                        p.focus,
                        input_panel::InputPanelFocus::Text
                            | input_panel::InputPanelFocus::Note
                            | input_panel::InputPanelFocus::When
                    )
                }) {
                    vec![("Tab", "next"), ("Ctrl-G", "$EDITOR"), ("Esc", "cancel")]
                } else {
                    vec![
                        ("Tab", "next"),
                        ("S", "save"),
                        ("Ctrl-G", "$EDITOR"),
                        ("Esc", "cancel"),
                    ]
                }
            }
            Mode::Normal => self.normal_footer_hints(),
        }
    }

    fn view_edit_active_field_label(state: &ViewEditState) -> Option<&'static str> {
        if state.pane_focus != ViewEditPaneFocus::Details {
            return None;
        }

        if let Some(inline) = &state.inline_input {
            return match inline {
                ViewEditInlineInput::ViewName => Some("Name"),
                ViewEditInlineInput::SectionTitle { .. } => Some("Title"),
                ViewEditInlineInput::UnmatchedLabel => Some("Unmatched label"),
                ViewEditInlineInput::CategoryAlias { .. } => Some("Alias"),
                ViewEditInlineInput::SectionsFilter => None,
            };
        }

        if state.sections_view_row_selected || state.region != ViewEditRegion::Sections {
            return match state.region {
                ViewEditRegion::Criteria => {
                    if state.name_focused {
                        Some("Name")
                    } else if state.view_type_focused {
                        Some("View type")
                    } else {
                        Some("Filter criteria")
                    }
                }
                ViewEditRegion::Datebook => match state.datebook_field_index {
                    0 => Some("Period"),
                    1 => Some("Interval"),
                    2 => Some("Anchor"),
                    3 => Some("Date source"),
                    _ => None,
                },
                ViewEditRegion::Unmatched => match state.unmatched_field_index {
                    0 => Some("Date range include"),
                    1 => Some("Date range exclude"),
                    2 => Some("Display mode"),
                    3 => Some("Section flow"),
                    4 => Some("Empty sections"),
                    5 => Some("Show unmatched"),
                    6 => Some("Hide dependent"),
                    7 => Some("Unmatched label"),
                    8 => Some("Aliases"),
                    _ => None,
                },
                ViewEditRegion::Sections => None,
            };
        }

        match state.section_details_field_index {
            0 => Some("Title"),
            1 => Some("Filter"),
            2 => Some("Columns"),
            3 => Some("Display mode"),
            4 => Some("Auto-assign"),
            5 => Some("Auto-unassign"),
            6 => Some("Section layout"),
            _ => None,
        }
    }
}
