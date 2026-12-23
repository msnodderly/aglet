use super::*;
use crate::modes::item_pane::PaneField;

const WORKFLOW_ROLE_PICKER_HINTS: &[(&str, &str)] = &[
    ("j/k", "pick"),
    ("Enter", "assign"),
    ("x", "clear"),
    ("Esc", "back"),
];

impl App {
    /// Terminal cursor for text typed in the footer. No mode hosts its input
    /// there anymore: the search bar, assign popup, and input panels place
    /// their own cursors. Kept for the tests that assert it stays hidden.
    #[allow(dead_code)]
    pub(crate) fn input_cursor_position(&self, _footer_area: Rect) -> Option<(u16, u16)> {
        None
    }

    pub(crate) fn render_footer(&self, width: u16) -> Paragraph<'_> {
        let status = self.footer_status_text();
        let hint_pairs = self.footer_hint_pairs();
        // Build width-aware hint line with styled key:desc spans
        let available = width.saturating_sub(4) as usize; // borders + padding
        let show_help = self.question_mark_opens_help();
        // Room for "  ?:help" at the end.
        let reserve = if show_help { "  ?:help".len() } else { 0 };
        let mut spans: Vec<Span<'_>> = Vec::new();
        let mut used = 0usize;
        for (key, desc) in &hint_pairs {
            let separator = if spans.is_empty() { 0 } else { 2 }; // "  "
            let entry_len = key.len() + 1 + desc.len() + separator;
            if used + entry_len + reserve > available && !spans.is_empty() {
                break;
            }
            if !spans.is_empty() {
                spans.push(Span::raw("  "));
                used += 2;
            }
            spans.push(Span::styled(format!("{key}:"), fg(Color::LightCyan)));
            spans.push(Span::styled(desc.to_string(), MUTED));
            used += entry_len;
        }
        if show_help {
            if !spans.is_empty() {
                spans.push(Span::raw("  "));
            }
            spans.push(Span::styled("?:", fg(Color::LightCyan)));
            spans.push(Span::styled("help", MUTED));
        }
        Paragraph::new(vec![Line::from(status), Line::from(spans)]).block(Block::bordered())
    }

    /// Elsewhere `?` does nothing or types a character.
    fn question_mark_opens_help(&self) -> bool {
        match self.mode {
            Mode::Normal | Mode::SuggestionReview => true,
            Mode::ItemPane => self.pane_edit().is_none(),
            _ => false,
        }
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
                    "[{section_name}] {match_count} match{} ({})",
                    modes::confirm_delete::plural_es(match_count),
                    self.search_mode.label()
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
            Mode::LinkWizard => match self.link_wizard_state() {
                Some(state) => {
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
                }
                None => "Link wizard".to_string(),
            },
            Mode::BoardAddColumnPicker => {
                format!(
                    "Add column> {}",
                    self.board_add_column_input_text().unwrap_or("")
                )
            }
            Mode::InputPanel => match &self.input_panel {
                // Show the confirm prompt as status text
                Some(panel) if panel.discard_confirm => {
                    "Save changes? y:save  n:discard  Esc:keep editing".to_string()
                }
                Some(panel) => {
                    use input_panel::{InputPanelFocus, InputPanelKind};
                    let kind = match panel.kind {
                        InputPanelKind::AddItem => "Add item",
                        InputPanelKind::NameInput => "Name input",
                        InputPanelKind::WhenDate => "When editor",
                        InputPanelKind::NumericValue => "Set value",
                        InputPanelKind::CategoryCreate => "Create category",
                    };
                    let focus = match panel.focus {
                        InputPanelFocus::Text => "Text",
                        InputPanelFocus::When => "When",
                        InputPanelFocus::Note => "Note",
                        InputPanelFocus::Categories => "Categories",
                        InputPanelFocus::TypePicker => "Type",
                    };
                    format!("{kind} (focus: {focus})")
                }
                None => self.status.clone(),
            },
            Mode::Normal | Mode::ItemPane => self
                .active_transient_status_text()
                .map(str::to_string)
                .unwrap_or_else(|| {
                    let mut parts = vec![self.status.clone()];
                    let in_flight = self.classification.in_flight_classifications.len();
                    if in_flight > 0 {
                        parts.push(format!("[classifying {in_flight}…]"));
                    }
                    if let Some(suffix) = self.classification_pending_suffix() {
                        if !self.status.contains("pending suggestion") {
                            parts.push(suffix);
                        }
                    }
                    parts.join(" | ")
                }),
            // Query text renders inside the assign popup; the footer keeps
            // only the mode status/hints (UX audit P2-3).
            Mode::ItemAssignInput
            | Mode::SuggestionReview
            | Mode::GlobalSettings
            | Mode::HelpPanel { .. }
            | Mode::ViewPicker { .. }
            | Mode::ViewEdit
            | Mode::CategoryManager
            | Mode::CategoryDirectEdit
            | Mode::CategoryColumnPicker => self.status.clone(),
        }
    }

    fn footer_hint_pairs(&self) -> Vec<(&'static str, &'static str)> {
        let hints: &[(&str, &str)] = match self.mode {
            Mode::HelpPanel { .. } => HELP_PANEL_HINTS,
            Mode::SuggestionReview => SUGGESTION_REVIEW_HINTS,
            Mode::GlobalSettings => {
                if self.settings.workflow_role_picker.is_some() {
                    WORKFLOW_ROLE_PICKER_HINTS
                } else {
                    &[
                        ("j/k", "move"),
                        ("←/→", "cycle"),
                        ("Space", "cycle"),
                        ("Enter", "pick"),
                        ("Esc", "close"),
                    ]
                }
            }
            Mode::CategoryManager => {
                if self.cm().is_some_and(|state| state.discard_confirm) {
                    DISCARD_CONFIRM_HINTS
                } else if self.settings.workflow_role_picker.is_some() {
                    WORKFLOW_ROLE_PICKER_HINTS
                } else if self.category_manager_details_note_editing() {
                    &[("Tab", "next section"), ("Esc", "save")]
                } else if self.category_manager_details_also_match_editing() {
                    &[
                        ("Type", "edit"),
                        ("Enter", "newline"),
                        ("Tab", "next section"),
                        ("Esc", "save"),
                    ]
                } else if let Some(action) = self.cm().and_then(|s| s.inline_action.as_ref()) {
                    match action {
                        CategoryInlineAction::Rename { .. } => {
                            &[("Enter", "apply"), ("Esc", "cancel")]
                        }
                        CategoryInlineAction::DeleteConfirm { .. } => CONFIRM_HINTS,
                    }
                } else if self.cm().is_some_and(|state| state.filter_editing)
                    || self.category_manager_focus() == Some(CategoryManagerFocus::Filter)
                {
                    &[
                        ("Type", "filter"),
                        ("Esc", "clear"),
                        ("Tab", "tree"),
                        ("Enter", "details"),
                    ]
                } else if self.category_manager_focus() == Some(CategoryManagerFocus::Details) {
                    &[
                        ("j/k", "field"),
                        ("Enter", "apply+back"),
                        ("Space", "toggle"),
                        ("Tab", "section"),
                        ("Esc", "back"),
                    ]
                } else {
                    CATEGORY_MANAGER_TREE_HINTS
                }
            }
            Mode::ViewPicker { .. } => VIEW_PICKER_HINTS,
            Mode::ViewDeleteConfirm { .. } => CONFIRM_HINTS,
            Mode::ViewEdit => return self.view_edit_footer_hints(),
            Mode::ItemAssignPicker => match self.item_assign_pane {
                ItemAssignPane::Categories => &[
                    ("Tab/S-Tab", "pane"),
                    ("Space", "toggle"),
                    ("n", "new"),
                    ("Enter", "resolve+close"),
                    ("Esc", "close"),
                ],
                ItemAssignPane::ViewSection => &[
                    ("Tab/S-Tab", "pane"),
                    ("Space", "assign"),
                    ("Enter", "apply+close"),
                    ("r", "remove"),
                    ("Esc", "close"),
                ],
            },
            Mode::ItemAssignInput => ITEM_ASSIGN_INPUT_HINTS,
            Mode::LinkWizard => LINK_WIZARD_HINTS,
            Mode::CategoryDirectEdit => CATEGORY_DIRECT_EDIT_HINTS,
            Mode::CategoryColumnPicker => CATEGORY_COLUMN_PICKER_HINTS,
            Mode::BoardAddColumnPicker => BOARD_ADD_COLUMN_HINTS,
            Mode::DoneBlocksConfirm(_) => DONE_BLOCKER_HINTS,
            Mode::ConfirmDelete(_) | Mode::BoardColumnDeleteConfirm { .. } => CONFIRM_HINTS,
            Mode::SearchBarFocused => {
                let global = self.global_search_active();
                let mut hints = vec![
                    ("Enter", "jump/create"),
                    ("\u{2193}/Tab", "browse"),
                    ("Esc", if global { "return" } else { "clear" }),
                ];
                if !global && self.section_search_has_no_matches() {
                    hints.push(("g/", "search all sections"));
                }
                return hints;
            }
            Mode::InputPanel => {
                use input_panel::{InputPanelFocus, InputPanelKind};
                match &self.input_panel {
                    // Discard-confirm prompt takes priority
                    Some(p) if p.discard_confirm => DISCARD_CONFIRM_HINTS,
                    Some(p)
                        if matches!(
                            p.kind,
                            InputPanelKind::NumericValue | InputPanelKind::WhenDate
                        ) =>
                    {
                        &[("Enter", "save"), ("Esc", "cancel")]
                    }
                    Some(p) if p.focus == InputPanelFocus::Categories => {
                        if p.category_filter_editing {
                            &[
                                ("Type", "filter"),
                                ("Enter", "keep"),
                                ("Esc", "done"),
                                ("Tab", "next"),
                            ]
                        } else {
                            &[
                                ("Tab", "next"),
                                ("/", "filter"),
                                ("Space", "toggle"),
                                ("S", "save"),
                                ("Esc", "cancel"),
                            ]
                        }
                    }
                    Some(p)
                        if matches!(
                            p.focus,
                            InputPanelFocus::Text | InputPanelFocus::Note | InputPanelFocus::When
                        ) =>
                    {
                        &[("Tab", "next"), ("Ctrl-G", "$EDITOR"), ("Esc", "cancel")]
                    }
                    _ => &[
                        ("Tab", "next"),
                        ("S", "save"),
                        ("Ctrl-G", "$EDITOR"),
                        ("Esc", "cancel"),
                    ],
                }
            }
            Mode::ItemPane => match self.pane_edit().map(|edit| edit.field) {
                None => ITEM_PANE_HINTS,
                Some(PaneField::Title) => ITEM_PANE_TITLE_HINTS,
                Some(PaneField::When) => ITEM_PANE_WHEN_HINTS,
                Some(PaneField::Categories) => ITEM_PANE_CATEGORY_HINTS,
                Some(PaneField::Note) => ITEM_PANE_NOTE_HINTS,
            },
            Mode::Normal => return self.normal_footer_hints(),
        };
        hints.to_vec()
    }

    fn view_edit_footer_hints(&self) -> Vec<(&'static str, &'static str)> {
        let Some(state) = &self.view_edit_state else {
            return vec![("S", "save"), ("Tab", "pane"), ("Esc", "close")];
        };
        if state.discard_confirm {
            DISCARD_CONFIRM_HINTS.to_vec()
        } else if state.section_delete_confirm.is_some() {
            CONFIRM_HINTS.to_vec()
        } else if state.inline_input.is_some() {
            vec![("Enter", "confirm"), ("Esc", "cancel")]
        } else if let Some(overlay) = &state.overlay {
            let is_criteria = matches!(
                overlay,
                ViewEditOverlay::CategoryPicker {
                    target: CategoryEditTarget::ViewCriteria | CategoryEditTarget::SectionCriteria
                }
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
                ("Tab", "settings"),
                ("Esc", "close"),
            ]
        } else {
            // Details pane, of the view or of a section
            let next_pane = if Self::view_edit_showing_view_details(state) {
                "sections"
            } else {
                "settings"
            };
            let field_toggle = if state.sections_view_row_selected {
                ("r", "name")
            } else {
                ("Space", "toggle")
            };
            let mut hints = vec![
                ("S", "save"),
                ("Enter", "edit"),
                field_toggle,
                ("p", "preview"),
                ("Tab", next_pane),
                ("Esc", "close"),
            ];
            if let Some(field) = Self::view_edit_active_field_label(state) {
                hints.insert(0, ("field", field));
            }
            hints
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

        // Field labels in each region's row order.
        let (labels, index): (&[&'static str], usize) = if state.sections_view_row_selected
            || state.region != ViewEditRegion::Sections
        {
            match state.region {
                ViewEditRegion::Criteria if state.name_focused => return Some("Name"),
                ViewEditRegion::Criteria if state.view_type_focused => return Some("View type"),
                ViewEditRegion::Criteria => return Some("Filter criteria"),
                ViewEditRegion::Datebook => (
                    &["Period", "Interval", "Anchor", "Date source"],
                    state.datebook_field_index,
                ),
                ViewEditRegion::Unmatched => (
                    &[
                        "Date range include",
                        "Date range exclude",
                        "Display mode",
                        "Section flow",
                        "Empty sections",
                        "Show unmatched",
                        "Hide dependent",
                        "Unmatched label",
                        "Aliases",
                    ],
                    state.unmatched_field_index,
                ),
                ViewEditRegion::Sections => return None,
            }
        } else {
            (
                &[
                    "Title",
                    "Filter",
                    "Columns",
                    "Display mode",
                    "Auto-assign",
                    "Auto-unassign",
                    "Section layout",
                ],
                state.section_details_field_index,
            )
        };
        labels.get(index).copied()
    }
}
