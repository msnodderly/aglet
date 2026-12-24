use super::super::*;

#[derive(Clone)]
pub(crate) struct CategoryListRow {
    pub(crate) id: CategoryId,
    pub(crate) name: String,
    pub(crate) depth: usize,
    pub(crate) is_reserved: bool,
    pub(crate) has_note: bool,
    pub(crate) is_exclusive: bool,
    pub(crate) is_actionable: bool,
    pub(crate) enable_implicit_string: bool,
    pub(crate) enable_semantic_classification: bool,
    pub(crate) match_category_name: bool,
    pub(crate) value_kind: CategoryValueKind,
    pub(crate) condition_count: usize,
    pub(crate) action_count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum CategoryManagerFocus {
    #[default]
    Tree,
    Filter,
    Details,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum CategoryManagerDetailsFocus {
    #[default]
    Exclusive,
    AutoMatch,
    SemanticMatch,
    MatchCategoryName,
    Actionable,
    AlsoMatch,
    Conditions,
    Actions,
    Integer,
    DecimalPlaces,
    CurrencySymbol,
    ThousandsSeparator,
    Note,
}

impl CategoryManagerDetailsFocus {
    /// Details fields of a tag category in display order, grouped into the
    /// sections that Tab/Shift-Tab jump between.
    const TAG_SECTIONS: &'static [&'static [Self]] = &[
        &[
            Self::Exclusive,
            Self::AutoMatch,
            Self::SemanticMatch,
            Self::MatchCategoryName,
            Self::Actionable,
        ],
        &[Self::AlsoMatch],
        &[Self::Conditions],
        &[Self::Actions],
        &[Self::Note],
    ];
    /// Same for a date category: text and rules never assign one, and it has
    /// no children.
    const DATE_SECTIONS: &'static [&'static [Self]] =
        &[&[Self::Actionable], &[Self::Actions], &[Self::Note]];
    /// Same for a numeric category.
    const NUMERIC_SECTIONS: &'static [&'static [Self]] = &[
        &[
            Self::Integer,
            Self::DecimalPlaces,
            Self::CurrencySymbol,
            Self::ThousandsSeparator,
        ],
        &[Self::Note],
    ];

    pub(crate) fn sections(kind: CategoryValueKind) -> &'static [&'static [Self]] {
        match kind {
            CategoryValueKind::Tag => Self::TAG_SECTIONS,
            CategoryValueKind::Numeric => Self::NUMERIC_SECTIONS,
            CategoryValueKind::Date => Self::DATE_SECTIONS,
        }
    }

    /// Whether a category of this kind has the field.
    pub(crate) fn applies_to(self, kind: CategoryValueKind) -> bool {
        Self::sections(kind)
            .iter()
            .any(|section| section.contains(&self))
    }

    pub(crate) fn next(self, kind: CategoryValueKind, integer_mode: bool) -> Self {
        self.step(true, kind, integer_mode)
    }

    pub(crate) fn prev(self, kind: CategoryValueKind, integer_mode: bool) -> Self {
        self.step(false, kind, integer_mode)
    }

    /// Field-by-field movement (j/k), wrapping. DecimalPlaces is skipped in
    /// integer mode.
    fn step(self, forward: bool, kind: CategoryValueKind, integer_mode: bool) -> Self {
        let order: Vec<Self> = Self::sections(kind).concat();
        let Some(mut pos) = order.iter().position(|field| *field == self) else {
            return match (forward, kind) {
                (false, CategoryValueKind::Tag) => Self::Actionable,
                _ => order[0],
            };
        };
        loop {
            pos = if forward {
                (pos + 1) % order.len()
            } else {
                (pos + order.len() - 1) % order.len()
            };
            if !(integer_mode && order[pos] == Self::DecimalPlaces) {
                return order[pos];
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct CategoryManagerDetailsInlineInput {
    /// The field edited inline: Decimal places or Currency symbol.
    pub(crate) field: CategoryManagerDetailsFocus,
    pub(crate) buffer: text_buffer::TextBuffer,
}

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum CategoryInlineAction {
    Rename {
        category_id: CategoryId,
        original_name: String,
        buf: text_buffer::TextBuffer,
    },
    DeleteConfirm {
        category_id: CategoryId,
        category_name: String,
    },
}

#[derive(Clone, Default)]
pub(crate) enum ConditionEditorKind {
    #[default]
    ProfilePicker,
    DateEditor,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DateConditionField {
    Source,
    Match,
    Value,
    From,
    Through,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DateConditionDraftKind {
    Compare(DateCompareOp),
    Range,
    TodayAfter,
    TodayBefore,
    ThisAfternoon,
}

#[derive(Clone)]
pub(crate) struct DateConditionDraft {
    pub(crate) source: DateSource,
    pub(crate) kind: DateConditionDraftKind,
    pub(crate) value_input: text_buffer::TextBuffer,
    pub(crate) from_input: text_buffer::TextBuffer,
    pub(crate) through_input: text_buffer::TextBuffer,
    pub(crate) field_focus: DateConditionField,
}

impl Default for DateConditionDraft {
    fn default() -> Self {
        Self {
            source: DateSource::When,
            kind: DateConditionDraftKind::Compare(DateCompareOp::Before),
            value_input: text_buffer::TextBuffer::new("today".to_string()),
            from_input: text_buffer::TextBuffer::new("today".to_string()),
            through_input: text_buffer::TextBuffer::new("tomorrow".to_string()),
            field_focus: DateConditionField::Source,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct ConditionEditState {
    pub(crate) condition_index: Option<usize>,
    pub(crate) draft_query: Query,
    pub(crate) list_index: usize,
    pub(crate) picker_open: bool,
    pub(crate) picker_index: usize,
    pub(crate) editor_kind: ConditionEditorKind,
    pub(crate) draft_date: DateConditionDraft,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ActionEditKind {
    #[default]
    Assign,
    Remove,
    MarkDone,
    Delete,
}

impl ActionEditKind {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Assign => "Assign",
            Self::Remove => "Remove",
            Self::MarkDone => "MarkDone",
            Self::Delete => "Delete",
        }
    }

    /// MarkDone and Delete act on the item itself; only Assign/Remove take
    /// category targets.
    pub(crate) fn takes_targets(self) -> bool {
        matches!(self, Self::Assign | Self::Remove)
    }
}

#[derive(Clone, Default)]
pub(crate) struct ActionEditState {
    pub(crate) action_index: Option<usize>,
    pub(crate) draft_kind: ActionEditKind,
    pub(crate) draft_targets: HashSet<CategoryId>,
    pub(crate) list_index: usize,
    pub(crate) picker_open: bool,
    pub(crate) picker_index: usize,
}

/// The two multi-line text fields of the category manager's details pane.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum DetailsText {
    Note,
    AlsoMatch,
}

impl DetailsText {
    pub(crate) fn focus(self) -> CategoryManagerDetailsFocus {
        match self {
            Self::Note => CategoryManagerDetailsFocus::Note,
            Self::AlsoMatch => CategoryManagerDetailsFocus::AlsoMatch,
        }
    }
}

/// Unsaved draft of one details text field, loaded from `category_id`.
#[derive(Clone, Default)]
pub(crate) struct DetailsTextDraft {
    pub(crate) category_id: Option<CategoryId>,
    pub(crate) buffer: text_buffer::TextBuffer,
    pub(crate) dirty: bool,
    pub(crate) editing: bool,
}

impl DetailsTextDraft {
    pub(crate) fn loaded(category_id: Option<CategoryId>, text: String) -> Self {
        Self {
            category_id,
            buffer: text_buffer::TextBuffer::new(text),
            ..Self::default()
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct CategoryManagerState {
    pub(crate) focus: CategoryManagerFocus,
    pub(crate) filter: text_buffer::TextBuffer,
    pub(crate) filter_editing: bool,
    pub(crate) structure_move_prefix: Option<char>,
    pub(crate) discard_confirm: bool,
    pub(crate) details_focus: CategoryManagerDetailsFocus,
    pub(crate) details_note: DetailsTextDraft,
    pub(crate) details_also_match: DetailsTextDraft,
    pub(crate) details_inline_input: Option<CategoryManagerDetailsInlineInput>,
    pub(crate) tree_index: usize,
    pub(crate) visible_row_indices: Vec<usize>,
    pub(crate) selected_category_id: Option<CategoryId>,
    pub(crate) inline_action: Option<CategoryInlineAction>,
    pub(crate) condition_edit: Option<ConditionEditState>,
    pub(crate) action_edit: Option<ActionEditState>,
}

impl CategoryManagerState {
    pub(crate) fn draft(&self, text: DetailsText) -> &DetailsTextDraft {
        match text {
            DetailsText::Note => &self.details_note,
            DetailsText::AlsoMatch => &self.details_also_match,
        }
    }

    pub(crate) fn draft_mut(&mut self, text: DetailsText) -> &mut DetailsTextDraft {
        match text {
            DetailsText::Note => &mut self.details_note,
            DetailsText::AlsoMatch => &mut self.details_also_match,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct WorkflowRolePickerState {
    pub(crate) role_index: usize,
    pub(crate) row_index: usize,
    /// Only global settings opens the picker; tests assert the origin.
    #[allow(dead_code)]
    pub(crate) origin: WorkflowRolePickerOrigin,
    pub(crate) scroll_offset: ScrollCell<usize>,
}

#[derive(Clone, Debug)]
pub(crate) struct OllamaModelPickerState {
    pub(crate) models: Vec<String>,
    pub(crate) selected_index: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WorkflowRolePickerOrigin {
    GlobalSettings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum GlobalSettingsRow {
    AutoRefresh,
    SearchMode,
    SectionBorders,
    NoteGlyphs,
    LiteralClassificationMode,
    SemanticClassificationMode,
    SemanticProvider,
    OllamaBaseUrl,
    OllamaModel,
    OllamaTimeout,
    OpenRouterModel,
    OpenRouterTimeout,
    OpenAiModel,
    OpenAiTimeout,
    WorkflowReady,
    WorkflowClaim,
}

impl GlobalSettingsRow {
    pub(crate) fn visible_rows(
        provider: aglet_core::classification::SemanticProviderKind,
    ) -> Vec<Self> {
        use aglet_core::classification::SemanticProviderKind;
        let mut rows = vec![
            Self::AutoRefresh,
            Self::SearchMode,
            Self::SectionBorders,
            Self::NoteGlyphs,
            Self::LiteralClassificationMode,
            Self::SemanticClassificationMode,
            Self::SemanticProvider,
        ];
        match provider {
            SemanticProviderKind::Ollama => {
                rows.extend_from_slice(&[
                    Self::OllamaBaseUrl,
                    Self::OllamaModel,
                    Self::OllamaTimeout,
                ]);
            }
            SemanticProviderKind::OpenRouter => {
                rows.extend_from_slice(&[Self::OpenRouterModel, Self::OpenRouterTimeout]);
            }
            SemanticProviderKind::OpenAi => {
                rows.extend_from_slice(&[Self::OpenAiModel, Self::OpenAiTimeout]);
            }
        }
        rows.extend_from_slice(&[Self::WorkflowReady, Self::WorkflowClaim]);
        rows
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct GlobalSettingsState {
    pub(crate) selected_row: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CategoryDirectEditFocus {
    Entries,
    Input,
    Suggestions,
}

impl CategoryDirectEditFocus {
    pub(crate) fn next(self) -> Self {
        match self {
            Self::Entries => Self::Input,
            Self::Input => Self::Suggestions,
            Self::Suggestions => Self::Entries,
        }
    }

    pub(crate) fn prev(self) -> Self {
        match self {
            Self::Entries => Self::Suggestions,
            Self::Input => Self::Entries,
            Self::Suggestions => Self::Input,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct CategoryDirectEditAnchor {
    pub(crate) slot_index: usize,
    pub(crate) section_index: usize,
    pub(crate) section_column_index: usize,
    pub(crate) board_column_index: usize,
    pub(crate) is_generated_section: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct CategoryDirectEditColumnMeta {
    pub(crate) parent_id: CategoryId,
    pub(crate) parent_name: String,
    pub(crate) column_kind: ColumnKind,
    pub(crate) anchor: CategoryDirectEditAnchor,
    pub(crate) item_id: ItemId,
    pub(crate) item_label: String,
}

#[derive(Clone)]
pub(crate) struct CategoryDirectEditRow {
    pub(crate) input: text_buffer::TextBuffer,
    pub(crate) category_id: Option<CategoryId>,
}

#[derive(Clone)]
pub(crate) struct CategoryDirectEditState {
    #[allow(dead_code)]
    pub(crate) anchor: CategoryDirectEditAnchor,
    pub(crate) parent_id: CategoryId,
    pub(crate) parent_name: String,
    pub(crate) item_id: ItemId,
    pub(crate) item_label: String,
    pub(crate) rows: Vec<CategoryDirectEditRow>,
    pub(crate) active_row: usize,
    pub(crate) focus: CategoryDirectEditFocus,
    pub(crate) suggest_index: usize,
    pub(crate) create_confirm_name: Option<String>,
    pub(crate) original_category_ids: Vec<Option<CategoryId>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CategoryColumnPickerFocus {
    FilterInput,
    List,
}

#[derive(Clone)]
pub(crate) struct CategoryColumnPickerState {
    pub(crate) parent_id: CategoryId,
    pub(crate) parent_name: String,
    pub(crate) item_id: ItemId,
    pub(crate) item_label: String,
    pub(crate) item_preview_scroll: u16,
    pub(crate) is_exclusive: bool,
    pub(crate) filter: text_buffer::TextBuffer,
    pub(crate) focus: CategoryColumnPickerFocus,
    pub(crate) list_index: usize,
    pub(crate) selected_ids: HashSet<CategoryId>,
}

impl CategoryDirectEditRow {
    pub(crate) fn blank() -> Self {
        Self {
            input: text_buffer::TextBuffer::empty(),
            category_id: None,
        }
    }

    pub(crate) fn resolved(category_id: CategoryId, name: String) -> Self {
        Self {
            input: text_buffer::TextBuffer::new(name),
            category_id: Some(category_id),
        }
    }
}

impl CategoryDirectEditState {
    pub(crate) fn active_row(&self) -> Option<&CategoryDirectEditRow> {
        self.rows.get(self.active_row)
    }

    pub(crate) fn active_row_mut(&mut self) -> Option<&mut CategoryDirectEditRow> {
        self.rows.get_mut(self.active_row)
    }

    pub(crate) fn clamp_active_row(&mut self) {
        if self.rows.is_empty() {
            self.active_row = 0;
            return;
        }
        self.active_row = self.active_row.min(self.rows.len() - 1);
    }

    pub(crate) fn add_blank_row(&mut self) -> usize {
        self.rows.push(CategoryDirectEditRow::blank());
        self.active_row = self.rows.len().saturating_sub(1);
        self.active_row
    }

    pub(crate) fn remove_row(&mut self, index: usize) -> Option<CategoryDirectEditRow> {
        if index >= self.rows.len() {
            return None;
        }
        let removed = self.rows.remove(index);
        if index < self.active_row {
            self.active_row = self.active_row.saturating_sub(1);
        }
        self.ensure_one_row();
        self.clamp_active_row();
        Some(removed)
    }

    pub(crate) fn ensure_one_row(&mut self) {
        if self.rows.is_empty() {
            self.rows.push(CategoryDirectEditRow::blank());
            self.active_row = 0;
        } else {
            self.clamp_active_row();
        }
    }

    pub(crate) fn row_would_duplicate_category_id(
        &self,
        row_index: usize,
        category_id: CategoryId,
    ) -> bool {
        self.rows
            .iter()
            .enumerate()
            .any(|(idx, row)| idx != row_index && row.category_id == Some(category_id))
    }

    pub(crate) fn has_duplicate_resolved_category_ids(&self) -> bool {
        let mut seen = HashSet::new();
        self.rows
            .iter()
            .filter_map(|row| row.category_id)
            .any(|category_id| !seen.insert(category_id))
    }
}
