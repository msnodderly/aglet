//! Single source of truth for TUI key documentation.
//!
//! The help panel, the Normal-mode footer hint row, and the README keybinding
//! cheat sheet all render from `NORMAL_KEYMAP`; modal footer hint rows render
//! from the per-mode tables below. Adding or changing a binding's
//! documentation should happen here, in one place (UX audit P2-2).

use crate::App;
use KeyContext::*;

/// Footer-visibility gate for a binding. `Always` entries are stable hints;
/// the rest appear only while their state is active, so conditional hints
/// never evict unrelated ones.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum KeyContext {
    Always,
    DatebookView,
    UndoAvailable,
    RedoAvailable,
    SectionFilterActive,
    NumericColumnFocused,
}

pub(crate) struct KeyBinding {
    /// Key label as shown in the help panel and README (may combine
    /// variants: `e / Enter`).
    pub(crate) keys: &'static str,
    /// Help panel / README description. Empty for footer-only rows.
    pub(crate) desc: &'static str,
    /// Footer hint as `(key, short description)`. `None` keeps the binding
    /// out of the footer (documented in help/README only).
    pub(crate) hint: Option<(&'static str, &'static str)>,
    /// Footer visibility gate. Does not affect help panel / README rows.
    pub(crate) context: KeyContext,
}

const fn doc(keys: &'static str, desc: &'static str) -> KeyBinding {
    KeyBinding {
        keys,
        desc,
        hint: None,
        context: KeyContext::Always,
    }
}

const fn doc_hint(
    keys: &'static str,
    desc: &'static str,
    hint: (&'static str, &'static str),
) -> KeyBinding {
    doc_hint_when(keys, desc, hint, KeyContext::Always)
}

const fn doc_hint_when(
    keys: &'static str,
    desc: &'static str,
    hint: (&'static str, &'static str),
    context: KeyContext,
) -> KeyBinding {
    KeyBinding {
        keys,
        desc,
        hint: Some(hint),
        context,
    }
}

/// Footer-only row: contributes a contextual hint but no help/README line
/// (used where one help row documents several footer hints).
const fn hint_only(hint: (&'static str, &'static str), context: KeyContext) -> KeyBinding {
    doc_hint_when("", "", hint, context)
}

/// Normal-mode (board) keymap by help section, as `(help panel header,
/// README "Area" label, bindings)`. Powers the help panel, the Normal-mode
/// footer hint row (entries with hints, ≤10 stable + contextual), and the
/// README cheat sheet. Table order is footer order.
static NORMAL_KEYMAP: [(&str, &str, &[KeyBinding]); 8] = [
    ("CURRENT ITEM", "Items", CURRENT_ITEM),
    ("SELECTION", "Selection", SELECTION),
    ("NAVIGATION", "Navigation", NAVIGATION),
    ("SEARCH", "Search", SEARCH),
    ("COLUMNS", "Columns", COLUMNS),
    ("VIEWS", "Views", VIEWS),
    ("DATEBOOK VIEWS", "Datebook", DATEBOOK),
    ("GLOBAL", "Global", GLOBAL),
];

const CURRENT_ITEM: &[KeyBinding] = &[
    doc_hint("n", "Add a new item to the focused section", ("n", "new")),
    doc_hint(
        "Enter",
        "Open the item full screen; add one when empty",
        ("Enter", "open"),
    ),
    doc_hint("e", "Edit the title", ("e/w/a/o", "edit")),
    doc("w", "Set the date"),
    doc("a", "Set categories (assign picker for a selection)"),
    doc("o", "Write in the note"),
    doc_hint("d / D", "Toggle done on selected item(s)", ("d", "done")),
    doc_hint(
        "r / x",
        "Remove current item from view / delete selected item(s)",
        ("x", "delete"),
    ),
    doc("b / B", "Link: blocked by / blocks another item"),
    doc("=", "Classify selected item(s) now"),
    doc_hint(
        "p / i",
        "Toggle the side pane / switch it to info",
        ("p", "pane"),
    ),
    doc("PgUp/PgDn", "Scroll the side pane"),
];

const SELECTION: &[KeyBinding] = &[
    doc("Space", "Toggle selection on current item"),
    doc("a/d/x/=", "Batch assign, done, delete, or classify"),
    doc("b / B", "Link selected items with a dependency"),
    doc("Esc", "Clear selection"),
];

const NAVIGATION: &[KeyBinding] = &[
    doc("\u{2191}/k \u{2193}/j", "Move between items"),
    doc("\u{2190}/h \u{2192}/l", "Move between sections or columns"),
    doc("Tab/S-Tab", "Next / previous section; J/K jump section"),
    doc(
        "[/] or S-\u{2191}/S-\u{2193}",
        "Move item to previous / next section",
    ),
    doc("m / z", "Cycle lane layout / card size"),
];

const SEARCH: &[KeyBinding] = &[
    doc_hint(
        "/ / g/",
        "Search focused section / all sections",
        ("/", "search"),
    ),
    doc_hint_when(
        "Esc",
        "Clear active section filter",
        ("Esc", "clear search"),
        SectionFilterActive,
    ),
];

const COLUMNS: &[KeyBinding] = &[
    doc("Enter", "Edit column value (on a column cell)"),
    doc("+/-", "Add / remove board column"),
    doc("H/L", "Move board column left / right"),
    doc_hint_when(
        "f",
        "Cycle numeric column format",
        ("f", "col fmt"),
        NumericColumnFocused,
    ),
    doc_hint_when(
        "F",
        "Cycle numeric column summary (Sum/Avg/Min/Max/Count)",
        ("F", "col summary"),
        NumericColumnFocused,
    ),
    doc("W", "Set column width"),
    doc("s/S or </>", "Sort section by column (asc / desc)"),
];

const VIEWS: &[KeyBinding] = &[doc_hint(
    "v/V/F8 ,/. ga",
    "Views, previous/next view, All Items",
    ("v", "views"),
)];

const DATEBOOK: &[KeyBinding] = &[
    doc(
        "{/} (/) 0",
        "Step previous / next bucket; (/) step window; 0 today",
    ),
    hint_only(("{/}", "bucket"), DatebookView),
    hint_only(("(/)", "window"), DatebookView),
    hint_only(("0", "today"), DatebookView),
];

const GLOBAL: &[KeyBinding] = &[
    doc_hint(
        "C",
        "Review pending classification suggestions",
        ("C", "review"),
    ),
    doc("g s / F10", "Open Global Settings"),
    doc("c / F9", "Open the category manager"),
    doc("u", "Toggle hide-dependent-items filter"),
    doc("Ctrl-G", "Edit the note or title in $EDITOR"),
    doc("Ctrl-L", "Reload data from disk"),
    doc_hint_when("Ctrl-Z", "Undo", ("Ctrl-Z", "undo"), UndoAvailable),
    doc_hint_when("Ctrl-Y", "Redo", ("Ctrl-Y", "redo"), RedoAvailable),
    doc("?", "Toggle this help panel"),
    doc_hint("q", "Quit", ("q", "quit")),
];

/// Normal-mode footer hints while a multi-selection is active (replaces the
/// base hint row; batch verbs first).
pub(crate) static NORMAL_SELECTION_HINTS: &[(&str, &str)] = &[
    ("Space", "toggle"),
    ("a", "assign"),
    ("d", "done"),
    ("b/B", "link"),
    ("x", "delete"),
    ("Esc", "clear sel"),
    ("/", "search"),
    ("J/K", "jump"),
    ("[/]", "move"),
    ("=", "classify"),
    ("C", "review"),
    ("g/", "global"),
    ("v", "views"),
    ("p", "pane"),
    ("q", "quit"),
];

// ── Per-mode footer hint tables (static modal modes) ──────────────────────
//
// Sub-state-dependent modes (CategoryManager, ViewEdit, InputPanel, …) keep
// their dispatch in `footer_hint_pairs` but select from these tables so the
// copy lives here.

pub(crate) static HELP_PANEL_HINTS: &[(&str, &str)] = &[
    ("j/k", "scroll"),
    ("PgUp/PgDn", "page"),
    ("Esc", "close"),
    ("?", "close"),
];

pub(crate) static SUGGESTION_REVIEW_HINTS: &[(&str, &str)] = &[
    ("Tab", "pane"),
    ("Space", "toggle"),
    ("Enter", "confirm"),
    ("s", "skip"),
    ("A", "accept all"),
    ("Esc", "close"),
];

pub(crate) static VIEW_PICKER_HINTS: &[(&str, &str)] = &[
    ("Enter", "switch"),
    ("n", "new"),
    ("c", "clone"),
    ("r", "rename"),
    ("e", "edit"),
    ("x", "delete"),
    ("Esc", "cancel"),
];

pub(crate) static CONFIRM_HINTS: &[(&str, &str)] = &[("y", "confirm"), ("Esc", "cancel")];

pub(crate) static DONE_BLOCKER_HINTS: &[(&str, &str)] = &[
    ("y", "remove links + done"),
    ("n", "done only"),
    ("Esc", "cancel"),
];

pub(crate) static DISCARD_CONFIRM_HINTS: &[(&str, &str)] = &[
    ("y", "save & close"),
    ("n", "discard"),
    ("Esc", "keep editing"),
];

pub(crate) static ITEM_ASSIGN_INPUT_HINTS: &[(&str, &str)] = &[
    ("Enter", "assign"),
    ("Tab/\u{2193}", "to list"),
    ("Esc", "cancel"),
];

pub(crate) static LINK_WIZARD_HINTS: &[(&str, &str)] = &[
    ("Type", "find"),
    ("\u{2191}/\u{2193}", "choose"),
    ("Enter", "link"),
    ("Tab", "relationship"),
    ("Esc", "cancel"),
];

pub(crate) static CATEGORY_DIRECT_EDIT_HINTS: &[(&str, &str)] = &[
    ("S", "save"),
    ("Tab", "focus"),
    ("Enter", "resolve"),
    ("x", "remove"),
    ("Esc", "cancel"),
];

pub(crate) static CATEGORY_COLUMN_PICKER_HINTS: &[(&str, &str)] =
    &[("Space", "toggle"), ("Enter", "save"), ("Esc", "cancel")];

pub(crate) static BOARD_ADD_COLUMN_HINTS: &[(&str, &str)] =
    &[("Enter", "insert"), ("Tab", "complete"), ("Esc", "cancel")];

/// An item open full screen, with no field being edited.
pub(crate) static ITEM_PANE_HINTS: &[(&str, &str)] = &[
    ("j/k", "item"),
    ("e", "title"),
    ("w", "when"),
    ("a", "categories"),
    ("o", "note"),
    ("Ctrl-G", "$EDITOR"),
    ("d", "done"),
    ("i", "info"),
    ("Esc", "list"),
];

pub(crate) static ITEM_PANE_CATEGORY_HINTS: &[(&str, &str)] = &[
    ("Type", "find"),
    ("\u{2191}/\u{2193}", "choose"),
    ("Enter", "apply"),
    ("Tab", "next field"),
    ("Esc", "cancel"),
];

/// The title of a new item. Esc on an empty title cancels.
pub(crate) static ITEM_PANE_NEW_HINTS: &[(&str, &str)] = &[
    ("Enter/Esc", "add"),
    ("Tab", "add, then set the date"),
    ("Ctrl-U Esc", "cancel"),
    ("Ctrl-G", "$EDITOR"),
];

pub(crate) static ITEM_PANE_TITLE_HINTS: &[(&str, &str)] = &[
    ("Enter/Esc", "save"),
    ("Tab", "next field"),
    ("Ctrl-Z", "undo typing"),
    ("Ctrl-G", "$EDITOR"),
];

pub(crate) static ITEM_PANE_WHEN_HINTS: &[(&str, &str)] = &[
    ("Enter/Esc", "save"),
    ("Tab", "next field"),
    ("Ctrl-Z", "undo typing"),
];

pub(crate) static ITEM_PANE_NOTE_HINTS: &[(&str, &str)] = &[
    ("Esc", "save"),
    ("Ctrl-Z", "undo typing"),
    ("Ctrl-G", "$EDITOR"),
];

/// Category manager tree-focus hints. `J/K` reorder among siblings and
/// `H/L` change nesting level — keys must match `handle_category_manager_key`
/// (the old footer advertised `S-↑/↓`, which never moved anything).
pub(crate) static CATEGORY_MANAGER_TREE_HINTS: &[(&str, &str)] = &[
    ("n", "new sibling"),
    ("N", "new child"),
    ("r", "rename"),
    ("x", "delete"),
    ("J/K", "move"),
    ("H/L", "level"),
    ("/", "filter"),
    ("Tab", "details"),
    ("Esc", "close"),
];

/// Every Normal-mode binding, in table (footer) order.
pub(crate) fn normal_bindings() -> impl Iterator<Item = &'static KeyBinding> {
    NORMAL_KEYMAP.iter().flat_map(|&(_, _, bindings)| bindings)
}

/// Help sections in order as `(help header, README label, documented
/// bindings)`, keeping only bindings with a non-empty `desc`; sections with
/// none are skipped. Feeds the help panel and README.
pub(crate) fn help_sections() -> impl Iterator<Item = HelpSection> {
    NORMAL_KEYMAP
        .iter()
        .filter_map(|&(header, area, bindings)| {
            let entries: Vec<_> = bindings.iter().filter(|b| !b.desc.is_empty()).collect();
            (!entries.is_empty()).then_some((header, area, entries))
        })
}

/// A help section: help panel header, README "Area" label, and bindings.
pub(crate) type HelpSection = (&'static str, &'static str, Vec<&'static KeyBinding>);

/// Number of content lines the help panel renders in single-column layout
/// (section headers + entries + blank separators) — the upper bound for
/// scroll clamping in `handle_help_panel_key`.
pub(crate) fn help_panel_content_line_count() -> usize {
    let blocks: Vec<usize> = help_sections().map(|(_, _, e)| e.len() + 1).collect();
    blocks.iter().sum::<usize>() + blocks.len().saturating_sub(1)
}

/// Renders a hint table as `key:desc  key:desc …` for status-line copy, so
/// status rows and the footer hint row can never disagree about keys.
pub(crate) fn hint_summary(hints: &[(&str, &str)]) -> String {
    hints
        .iter()
        .map(|(key, desc)| format!("{key}:{desc}"))
        .collect::<Vec<_>>()
        .join("  ")
}

impl App {
    pub(crate) fn key_context_active(&self, context: KeyContext) -> bool {
        match context {
            KeyContext::Always => true,
            KeyContext::DatebookView => self
                .current_view()
                .is_some_and(|view| view.datebook_config.is_some()),
            KeyContext::UndoAvailable => self.undo.has_undo(),
            KeyContext::RedoAvailable => self.undo.has_redo(),
            KeyContext::SectionFilterActive => self.section_filters.iter().any(|f| f.is_some()),
            KeyContext::NumericColumnFocused => self.focused_numeric_board_column(),
        }
    }

    /// Normal-mode footer hint row, derived from `NORMAL_KEYMAP`.
    pub(crate) fn normal_footer_hints(&self) -> Vec<(&'static str, &'static str)> {
        if self.selected_count() > 0 {
            return NORMAL_SELECTION_HINTS.to_vec();
        }
        normal_bindings()
            .filter(|binding| self.key_context_active(binding.context))
            .filter_map(|binding| binding.hint)
            .collect()
    }
}

/// README cheat-sheet table generated from `NORMAL_KEYMAP`. The README test
/// fails when the committed table drifts from this output.
#[cfg(test)]
pub(crate) fn readme_cheatsheet_markdown() -> String {
    let mut out = String::from("| Area | Keys | Action |\n| --- | --- | --- |\n");
    for (_, area, entries) in help_sections() {
        for binding in entries {
            let (keys, desc) = (binding.keys, binding.desc);
            out.push_str(&format!("| {area} | `{keys}` | {desc} |\n"));
        }
    }
    out
}

#[cfg(test)]
pub(crate) const README_KEYMAP_BEGIN: &str =
    "<!-- BEGIN GENERATED KEYMAP (regenerate: UPDATE_README=1 cargo test --workspace --lib readme_keymap) -->";
#[cfg(test)]
pub(crate) const README_KEYMAP_END: &str = "<!-- END GENERATED KEYMAP -->";
