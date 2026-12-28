---
title: TUI Implementation Notes
updated: 2026-12-25
---

# TUI Implementation Notes

These notes preserve narrow implementation gotchas that should not live in the
always-loaded `AGENTS.md`. Treat code and tests as the source of truth, then use
this file as a routing checklist when changing the named area.

## ViewEdit

- The view editor is rooted at `crates/aglet-tui/src/modes/view_edit/`.
- Organize new code by responsibility: picker (`modes/view_picker.rs`),
  editor, inline, overlay, sections, details, and state.
- Keep criteria row order stable unless render/input handling carries explicit
  source indices. `state.criteria_index` edits the draft vector by index, so
  sorting only the displayed rows can make highlight and edit target diverge.
- Board/table columns are stored on `View.sections[*].columns` inside
  `views.sections_json`. `views.columns_json` is legacy and ignored by
  `Store::row_to_view`.
- Find the section behind a lane with `View::layout_section`, not
  `sections.get`: every interval of a datebook uses the first one.
- `Column::DEFAULT_WIDTH` (12) means automatic: the column shares spare space.
  Any other width is drawn as it is.
- View creation via `ViewPicker -> n` opens a name input, then a new unsaved
  ViewEdit draft. Persist only from ViewEdit save; cancel paths must not create
  partial views.
- Tests that edit a view should select a named mutable view. `All Items` is an
  immutable system view and may appear first in `list_views()` or `app.views`.

## Input Panels And Inline Editors

- `Esc` means cancel across editing surfaces, except the item pane (below).
  Dirty complex editors use the `y/n/Esc` discard-confirm pattern.
- The blocking "Working" popup for synchronous classification should be queued
  only after local validation passes and only when semantic/Ollama
  classification is enabled.
- Category create no longer has a parent picker. `n` creates at selected level;
  `N` creates a child when allowed. Move hierarchy later with Category Manager.
- Item assign search `Enter` resolves in this order: exact existing name,
  exactly one visible row, otherwise create new category.
- In `ItemAssignPicker`, `Space` applies the toggle immediately. If the session
  is dirty, `Enter` should close without replaying the toggle.
- `NameInput` saves directly on `Enter` from the text field.
- Inline `When` validation feedback belongs inside the popup pane, not only in
  footer status. Invalid input must keep the panel open and show the attempted
  text.
- Board inline `When` editor context should use the full item text, not
  `truncate_board_cell(...)` output.

## Item Pane

- `modes/item_pane.rs` handles one item, in the side pane (`p`, remembered as
  `tui.show_side_pane`) or full screen (`Enter`), and `render/item_pane.rs`
  draws both.
- `n` puts an unsaved item in `ItemPane::draft` and edits its title. Saving the
  title stores it (`commit_new_item`); Tab then goes on to the other fields.
- Esc saves a field, except the category search. A title or date that is not
  valid is dropped, so Esc always leaves.
- Every field goes through `save_pane_change`: one transaction, one
  `UndoEntry::ItemsEdited`. Only title and note changes queue background
  classification.
- `Mode::ItemPane` holds its own item id, because a save can move the item out
  of the current view.
- `split_main_area` decides where the pane goes. `draw()` uses the same split
  to scroll the board, so change both through it.

- Changes to several items at once go through `edit_items_undoably`, which
  records one undo step.

## Text Fields And Paste

- `TextBuffer::handle_key_event` holds the editing keys for every text field.
- `input/paste.rs` routes bracketed paste. A new mode with a text field must be
  added to `key_driven_text_field`, or a paste there is refused.
- `clipboard.rs` runs the platform's clipboard command. Tests use an in-memory
  one.

## Category Manager

- In the rewritten category manager (`c` / `F9`), Details pane `j/k` navigate
  fields. When Note is focused, printable keys including `j` and `k` type into
  the note; use `Up/Down` to move away.
- `H/J/K/L` structural move/reorder keys and `<<` / `>>` level shifts are
  disabled while Details is focused.
- `<<` and `>>` arm on the first key and apply on the second matching key; any
  other key clears the prefix.
- Action/filter inline text-entry states do not use footer/input-panel cursor
  logic; render must explicitly position the terminal cursor.
- Condition/action badges should use readable labels such as `[2 conditions]`
  and `[1 action]`, not `[C2]` or `[A1]`.

## Board And Normal Mode

- Board table `column_spacing` consumes width budget. If spacing is non-zero,
  subtract spacing from layout calculations, including any synthetic
  "All Categories" column.
- Marking an item done while it blocks others uses `Mode::DoneBlocksConfirm`
  with a `DoneBlocksConfirmState`; confirm UI copy and footer hints must cover
  both delete and done-blocker flows.
- `Enter` in Normal mode opens the selected item full screen, but opens Add
  Item when the current slot has no selected item.
- Global search `g/` temporarily switches to `All Items`, preserves the return
  view context, and uses `Esc` to return.
- `p:pane` should remain discoverable in normal footer variants.
- Ctrl with a letter that is not bound does nothing, so a text-editing habit
  (`Ctrl-D`, `Ctrl-X`) does not run the plain key's command.

## Reloading And Drawing Speed

A key should cost the same in a file of 100 items and one of 10,000.

- `App::refresh` is cheap to call: it reads the store only if something was
  written since the last load, and then only the items this connection wrote
  (`Store::take_touched_items`). A write by another process reads everything.
  In test builds each partial reload is compared with a full one.
- `all_items` and `Slot::items` share `Rc<Item>` handles, so arranging a view
  copies no items. Don't edit loaded data in place: `refresh` will not undo it.
- To place some items in a view, resolve the view for those items only
  (`App::items_by_ids`). Where an item lands doesn't depend on the others.
- Build only the rows that can be on screen: find the scroll offset first, then
  `skip` and `take`. Looking up each row with `item_by_id` scans every item.
- Put a loop of writes in one `Aglet::transaction`. Each commit waits for the
  disk, about 10 ms. An item that fails is undone alone, in a nested one.

## Link Wizard And Sections

- Link wizard target matches must render with `render_stateful_widget` and
  `ListState` so selected rows stay visible while scrolling.
- Generated-section inserts must preserve backing section criteria so
  `insert_item_in_section` can apply criteria assignments.
- If `show_children=true` but the parent currently has no children, Aglet uses
  the base `SlotContext::Section`, not `GeneratedSection`.

## Runtime And Help

- TUI auto-refresh interval is DB-backed in `app_settings` under
  `tui.auto_refresh_interval`. Load on startup, persist on `Ctrl-R`, and
  tolerate unknown/missing values by falling back to off.
- An auto-refresh tick reloads only if `Store::revision()` or the local date
  differs from `App::loaded_from`. A view that depends on anything else that
  changes by itself, such as the time of day, must add it to `load_source`.
- The TUI run loop should redraw only after state changes, not on every idle
  poll wakeup.
- Clap help coverage depends on per-argument doc comments in parser enums; keep
  the regression test that checks user-facing args have help text.
- Key documentation is single-sourced in `crates/aglet-tui/src/keymap.rs`.
  Update keymap tables instead of duplicating footer/help copy.
