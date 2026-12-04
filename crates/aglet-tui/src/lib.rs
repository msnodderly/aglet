use std::cell::{Cell as ScrollCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use aglet_core::aglet::{Aglet, SaveOptions};
use aglet_core::classification::{
    CandidateAssignment, ClassificationConfig, ClassificationSuggestion, LiteralClassificationMode,
    SemanticClassificationMode,
};
use aglet_core::matcher::{unknown_hashtag_tokens, SubstringClassifier};
use aglet_core::model::is_reserved_category_name;
use aglet_core::model::{
    Action, Assignment, AssignmentExplanation, BoardDisplayMode, Category, CategoryId,
    CategoryValueKind, Column, ColumnKind, Condition, CriterionMode, DateCompareOp, DateSource,
    DatebookConfig, EmptySections, Item, ItemId, ItemLinksForItem, NumericFormat, Query, Section,
    SectionFlow, SummaryFn, View, WhenBucket,
};
use aglet_core::query::{
    category_name_map, compare_items_by_sort_keys, evaluate_query, generate_datebook_sections,
    resolve_view, SortDirection, SortField, SortKey,
};
use aglet_core::store::Store;
use aglet_core::workflow::WorkflowConfig;
use crossterm::cursor::SetCursorStyle;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use jiff::civil::{Date, DateTime};
use jiff::Timestamp;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Clear, List, ListItem, ListState, Padding, Paragraph, Row,
    Scrollbar, ScrollbarOrientation, ScrollbarState, Table, TableState, Wrap,
};
use ratatui::Terminal;
use uuid::Uuid;

mod app;
mod async_classify;
mod error;
mod fuzzy;
mod input;
use input::is_ctrl_s;
mod input_panel;
mod keymap;
mod modes;
mod projection;
mod render;
mod state;
mod text_buffer;
mod ui_support;
mod undo;

pub use error::{TuiError, TuiResult};

use keymap::*;
use modes::view_edit::{
    BucketEditTarget, CategoryEditTarget, ViewEditInlineInput, ViewEditOverlay, ViewEditPaneFocus,
    ViewEditRegion, ViewEditState,
};
use state::assign::{
    AssignmentPreview, InspectAssignmentRow, ItemAssignPane, ItemAssignReturnTarget, ViewAssignRow,
};
use state::board::{
    AddColumnDirection, BoardAddColumnAnchor, BoardAddColumnState, DoneBlocksConfirmScope,
    DoneBlocksConfirmState, DoneToggleOrigin, GlobalSearchSession, LinkWizardAction,
    LinkWizardFocus, LinkWizardState, NameInputContext, NormalFocus, NormalModePrefix,
    NumericEditTarget, PreviewMode, Slot, SlotContext, SlotSortColumn, SlotSortKey, WhenEditTarget,
};
use state::category::{
    ActionEditKind, ActionEditState, CategoryColumnPickerFocus, CategoryColumnPickerState,
    CategoryDirectEditAnchor, CategoryDirectEditColumnMeta, CategoryDirectEditFocus,
    CategoryDirectEditRow, CategoryDirectEditState, CategoryInlineAction, CategoryListRow,
    CategoryManagerDetailsFocus, CategoryManagerDetailsInlineField,
    CategoryManagerDetailsInlineInput, CategoryManagerFocus, CategoryManagerState,
    CategorySuggestState, ConditionEditState, ConditionEditorKind, DateConditionDraft,
    DateConditionDraftKind, DateConditionField, GlobalSettingsRow, GlobalSettingsState,
    OllamaModelPickerState, WorkflowRolePickerOrigin, WorkflowRolePickerState,
};
use state::classification::{
    ClassificationReviewItem, ClassificationUiState, ReviewSuggestion, SuggestionDecision,
    SuggestionReviewFocus, SuggestionReviewItem, SuggestionReviewState,
};
use ui_support::*;
use undo::{UndoEntry, UndoState};

type TuiTerminal = Terminal<CrosstermBackend<io::Stdout>>;

struct TerminalSession {
    terminal: TuiTerminal,
    active: bool,
}

impl TerminalSession {
    fn try_apply_preferred_cursor_style<W: io::Write>(writer: &mut W) {
        // Prefer a tall blinking bar; fall back to steady bar when blink is unsupported.
        if execute!(writer, SetCursorStyle::BlinkingBar).is_err() {
            let _ = execute!(writer, SetCursorStyle::SteadyBar);
        }
    }

    fn enter() -> TuiResult<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen).inspect_err(|_| {
            let _ = disable_raw_mode();
        })?;
        Self::try_apply_preferred_cursor_style(&mut stdout);
        let terminal = Terminal::new(CrosstermBackend::new(stdout)).inspect_err(|_| {
            let _ = execute!(io::stdout(), LeaveAlternateScreen);
            let _ = disable_raw_mode();
        })?;
        Ok(Self {
            terminal,
            active: true,
        })
    }

    /// Restores the terminal once; every step runs even if an earlier one
    /// fails, and the first failure is returned.
    fn exit(&mut self) -> TuiResult<()> {
        if !std::mem::replace(&mut self.active, false) {
            return Ok(());
        }
        let backend = self.terminal.backend_mut();
        let _ = execute!(backend, SetCursorStyle::DefaultUserShape);
        let raw = disable_raw_mode();
        let leave = execute!(backend, LeaveAlternateScreen);
        let cursor = self.terminal.show_cursor();
        raw?;
        leave?;
        Ok(cursor?)
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = self.exit();
    }
}

pub fn run(db_path: &Path) -> TuiResult<()> {
    run_with_options(db_path, false)
}

pub fn run_with_options(db_path: &Path, debug: bool) -> TuiResult<()> {
    let store = Store::open(db_path)?;
    let classifier = SubstringClassifier;
    let aglet = Aglet::with_debug(&store, &classifier, debug);
    let mut session = TerminalSession::enter()?;
    let result = App::default().run(&mut session.terminal, &aglet);
    session.exit()?;
    result
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Mode {
    Normal,
    GlobalSettings,
    HelpPanel { scroll: usize },
    SuggestionReview,
    InputPanel, // unified add/edit/name-input (replaces AddInput + ItemEdit)
    LinkWizard,
    ItemAssignPicker,
    ItemAssignInput,
    InspectUnassign,
    SearchBarFocused,
    ViewPicker { index: usize },
    ViewEdit,
    ViewDeleteConfirm { index: usize },
    ConfirmDelete(modes::confirm_delete::DeleteTarget),
    DoneBlocksConfirm(DoneBlocksConfirmState),
    BoardColumnDeleteConfirm { label: String },
    CategoryManager,
    CategoryDirectEdit,
    CategoryColumnPicker,
    BoardAddColumnPicker,
}

/// A cycling settings enum. `label` is both the display text and the value
/// persisted in `app_settings`; `from_label` parses it back.
macro_rules! setting_enum {
    ($name:ident { $($variant:ident => $label:literal,)+ }) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        enum $name {
            $($variant,)+
        }

        impl $name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            fn step(self, delta: usize) -> Self {
                let index = Self::ALL.iter().position(|v| *v == self).unwrap_or(0);
                Self::ALL[(index + delta) % Self::ALL.len()]
            }

            fn next(self) -> Self {
                self.step(1)
            }

            fn prev(self) -> Self {
                self.step(Self::ALL.len() - 1)
            }

            fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label,)+
                }
            }

            fn from_label(value: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.label() == value)
            }
        }
    };
}

setting_enum!(AutoRefreshInterval {
    Off => "off",
    OneSecond => "1s",
    FiveSeconds => "5s",
});

setting_enum!(SearchMode {
    Substring => "substring",
    Fuzzy => "fuzzy",
});

setting_enum!(SectionBorderMode {
    Full => "full",
    Compact => "compact",
});

impl AutoRefreshInterval {
    fn as_duration(self) -> Option<Duration> {
        match self {
            Self::Off => None,
            Self::OneSecond => Some(Duration::from_secs(1)),
            Self::FiveSeconds => Some(Duration::from_secs(5)),
        }
    }
}

#[derive(Clone, Debug)]
struct TransientStatus {
    message: String,
    expires_at: Instant,
}

/// Which InputPanel buffer to open in the external editor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExternalEditorTarget {
    Text,
    Note,
}

fn truncate_str(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}...", &s[..max_len.saturating_sub(3)])
    }
}

#[derive(Default)]
struct SettingsUiState {
    workflow_role_picker: Option<WorkflowRolePickerState>,
    ollama_model_picker: Option<OllamaModelPickerState>,
    /// Never set; still read by the footer.
    classification_mode_picker_open: bool,
    global_settings: Option<GlobalSettingsState>,
}

#[derive(Default)]
struct ClassificationAppState {
    ui: ClassificationUiState,
    suggestion_review: Option<SuggestionReviewState>,
    worker: async_classify::ClassificationWorker,
    in_flight_classifications: HashSet<ItemId>,
    /// Missing-API-key warnings already shown this session. The first save
    /// reports the failure; later saves drop the parenthetical (the durable
    /// signal lives in Global Settings next to the provider row).
    reported_missing_key_warnings: HashSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BackgroundClassificationSubmitResult {
    Submitted,
    AlreadyInFlight,
    NoProvidersEnabled,
}

#[derive(Default)]
struct TransientUiState {
    status: Option<TransientStatus>,
    pending_external_edit: Option<ExternalEditorTarget>,
}

struct App {
    mode: Mode,
    status: String,
    input: text_buffer::TextBuffer,
    section_filters: Vec<Option<String>>,
    slot_sort_keys: Vec<Vec<SlotSortKey>>,
    search_buffer: text_buffer::TextBuffer,
    show_preview: bool,
    preview_mode: PreviewMode,
    normal_focus: NormalFocus,
    all_items: Vec<Item>,
    item_links_by_item_id: HashMap<ItemId, ItemLinksForItem>,
    blocked_item_ids: HashSet<ItemId>,

    views: Vec<View>,
    view_index: usize,
    active_view_name: Option<String>,
    session_hide_dependent_items_override: Option<bool>,
    view_edit_state: Option<ViewEditState>,
    numeric_edit_target: Option<NumericEditTarget>,
    when_edit_target: Option<WhenEditTarget>,

    categories: Vec<Category>,
    category_rows: Vec<CategoryListRow>,
    category_index: usize,
    workflow_config: WorkflowConfig,
    /// Never set; still read by the footer.
    workflow_setup_open: bool,
    settings: SettingsUiState,
    category_manager: Option<CategoryManagerState>,
    category_suggest: Option<CategorySuggestState>,
    category_direct_edit: Option<CategoryDirectEditState>,
    category_column_picker: Option<CategoryColumnPickerState>,
    board_add_column: Option<BoardAddColumnState>,
    item_assign_category_index: usize,
    item_assign_dirty: bool,
    /// Armed one-shot confirm for creating a category from the assign input
    /// (holds the pending name; second Enter creates).
    item_assign_create_confirm: Option<String>,
    item_assign_anchor_item_id: Option<ItemId>,
    item_assign_target_item_ids: Vec<ItemId>,
    item_assign_pane: ItemAssignPane,
    item_assign_view_row_index: usize,
    view_assign_rows: Vec<ViewAssignRow>,
    item_assign_preview: AssignmentPreview,
    /// Vetoed categories for the item under the assign picker / inspector —
    /// rendered as `[-]` rows (Agenda's negative assignment marker).
    item_assign_vetoes: std::collections::HashSet<aglet_core::model::CategoryId>,
    /// All vetoes by item, refreshed with the board — powers the Preview
    /// Info provenance panel's veto line.
    vetoes_by_item: std::collections::HashMap<
        aglet_core::model::ItemId,
        std::collections::HashSet<aglet_core::model::CategoryId>,
    >,
    item_assign_return_target: Option<ItemAssignReturnTarget>,
    input_panel: Option<input_panel::InputPanel>,
    link_wizard: Option<LinkWizardState>,
    name_input_context: Option<NameInputContext>,
    preview_provenance_scroll: usize,
    preview_summary_scroll: usize,
    inspect_assignment_index: usize,
    slots: Vec<Slot>,
    selected_item_ids: HashSet<ItemId>,
    horizontal_slot_item_indices: Vec<usize>,
    horizontal_slot_scroll_offsets: RefCell<Vec<usize>>,
    slot_index: usize,
    item_index: usize,
    /// Vertical scroll offset for the board: index of the first visible slot.
    board_scroll_offset: usize,
    column_index: usize,
    normal_mode_prefix: Option<NormalModePrefix>,
    global_search_session: Option<GlobalSearchSession>,
    auto_refresh_interval: AutoRefreshInterval,
    section_border_mode: SectionBorderMode,
    show_note_glyphs: bool,
    search_mode: SearchMode,
    auto_refresh_last_tick: Instant,
    last_temporal_refresh_minute: Option<(i16, i8, i8, i8, i8)>,
    transient: TransientUiState,
    category_assignment_counts: HashMap<CategoryId, usize>,
    classification: ClassificationAppState,
    undo: UndoState,
}

impl Default for App {
    fn default() -> Self {
        Self {
            mode: Mode::Normal,
            status:
                "Press n to add, v for view palette, c for category manager, p for preview, q to quit"
                    .to_string(),
            input: text_buffer::TextBuffer::empty(),
            section_filters: Vec::new(),
            slot_sort_keys: Vec::new(),
            search_buffer: text_buffer::TextBuffer::empty(),
            show_preview: false,
            preview_mode: PreviewMode::Summary,
            normal_focus: NormalFocus::Board,
            all_items: Vec::new(),
            item_links_by_item_id: HashMap::new(),
            blocked_item_ids: HashSet::new(),
            views: Vec::new(),
            view_index: 0,
            active_view_name: None,
            session_hide_dependent_items_override: None,
            view_edit_state: None,
            numeric_edit_target: None,
            when_edit_target: None,
            categories: Vec::new(),
            category_rows: Vec::new(),
            category_index: 0,
            workflow_config: WorkflowConfig::default(),
            workflow_setup_open: false,
            settings: SettingsUiState::default(),
            category_manager: None,
            category_suggest: None,
            category_direct_edit: None,
            category_column_picker: None,
            board_add_column: None,
            item_assign_category_index: 0,
            item_assign_dirty: false,
            item_assign_create_confirm: None,
            item_assign_anchor_item_id: None,
            item_assign_target_item_ids: Vec::new(),
            item_assign_pane: ItemAssignPane::Categories,
            item_assign_view_row_index: 0,
            view_assign_rows: Vec::new(),
            item_assign_preview: AssignmentPreview::default(),
            item_assign_vetoes: std::collections::HashSet::new(),
            vetoes_by_item: std::collections::HashMap::new(),
            item_assign_return_target: None,
            input_panel: None,
            link_wizard: None,
            name_input_context: None,
            preview_provenance_scroll: 0,
            preview_summary_scroll: 0,
            inspect_assignment_index: 0,
            slots: Vec::new(),
            selected_item_ids: HashSet::new(),
            horizontal_slot_item_indices: Vec::new(),
            horizontal_slot_scroll_offsets: RefCell::new(Vec::new()),
            slot_index: 0,
            item_index: 0,
            board_scroll_offset: 0,
            column_index: 0,
            normal_mode_prefix: None,
            global_search_session: None,
            auto_refresh_interval: AutoRefreshInterval::Off,
            section_border_mode: SectionBorderMode::Full,
            show_note_glyphs: false,
            search_mode: SearchMode::Substring,
            auto_refresh_last_tick: Instant::now(),
            last_temporal_refresh_minute: None,
            transient: TransientUiState::default(),
            category_assignment_counts: HashMap::new(),
            classification: ClassificationAppState::default(),
            undo: UndoState::default(),
        }
    }
}

#[cfg(test)]
mod harness;
#[cfg(test)]
mod tests;
