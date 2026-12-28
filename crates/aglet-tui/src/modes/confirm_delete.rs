//! Confirmation dialogs over the board: deleting items (`x`) and marking done
//! an item that other items depend on. Each dialog's state lives in its mode:
//! `Mode::ConfirmDelete(DeleteTarget)` and `Mode::DoneBlocksConfirm(..)`.

use ratatui::Frame;

use crate::render::MUTED_TEXT_COLOR;
use crate::*;

/// What the delete confirmation deletes, fixed when the dialog opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DeleteTarget {
    /// The highlighted item.
    Item(ItemId),
    /// The selected items, in view order.
    Items(Vec<ItemId>),
}

/// `""` for one, `"s"` otherwise.
pub(crate) fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

/// "match" / "matches".
pub(crate) fn plural_es(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "es"
    }
}

/// Status after a change to several items: what changed, then how many were
/// already that way, and why any failed.
pub(crate) fn batch_status(
    what: String,
    unchanged: usize,
    failed: usize,
    first_error: Option<String>,
) -> String {
    let mut status = what;
    if unchanged > 0 {
        status.push_str(&format!(". {unchanged} unchanged"));
    }
    if failed > 0 {
        let error = first_error.unwrap_or_else(|| "unknown error".to_string());
        status.push_str(&format!(". {failed} failed: {error}"));
    }
    status
}

impl App {
    pub(crate) fn handle_confirm_delete_key(
        &mut self,
        target: DeleteTarget,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        match (key.code, target) {
            (KeyCode::Char('y'), DeleteTarget::Item(item_id)) => {
                self.mode = Mode::Normal;
                let deleted = Self::delete_item_undoably(aglet, item_id)?;
                self.push_undo(deleted);
                self.refresh(aglet.store())?;
                self.status = "Item deleted".to_string();
            }
            (KeyCode::Char('y'), DeleteTarget::Items(item_ids)) => {
                let mut deletions = Vec::new();
                let mut errors = Vec::new();
                aglet.transaction(|| -> TuiResult<()> {
                    for item_id in &item_ids {
                        match Self::delete_item_undoably(aglet, *item_id) {
                            Ok(deleted) => deletions.push(deleted),
                            Err(err) => errors.push(err.to_string()),
                        }
                    }
                    Ok(())
                })?;
                // Reverse order so undoing pops them back in original order.
                for deleted in deletions.into_iter().rev() {
                    self.push_undo(deleted);
                }
                self.clear_selected_items();
                self.refresh(aglet.store())?;
                self.mode = Mode::Normal;
                let deleted = item_ids.len() - errors.len();
                self.status = batch_status(
                    format!("Deleted {deleted} item{}", plural(deleted)),
                    0,
                    errors.len(),
                    errors.into_iter().next(),
                );
            }
            (KeyCode::Esc | KeyCode::Char('n'), target) => {
                self.mode = Mode::Normal;
                self.status = match target {
                    DeleteTarget::Item(_) => "Delete canceled",
                    DeleteTarget::Items(_) => "Batch delete canceled",
                }
                .to_string();
            }
            _ => {}
        }
        Ok(false)
    }

    /// Deletes the item and returns the entry that puts it back.
    fn delete_item_undoably(aglet: &Aglet<'_>, item_id: ItemId) -> TuiResult<UndoEntry> {
        let text = aglet.store().get_item(item_id)?.text;
        let log_entry_id = aglet.delete_item(item_id, "user:tui")?;
        Ok(UndoEntry::ItemDeleted { log_entry_id, text })
    }

    /// `y` removes the blocking links and marks done, `n` marks done and
    /// keeps the links, Esc returns to where the done toggle came from.
    pub(crate) fn handle_done_blocks_confirm_key(
        &mut self,
        confirm: DoneBlocksConfirmState,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        let remove_links = match key.code {
            KeyCode::Char('y') => true,
            KeyCode::Char('n') => false,
            KeyCode::Esc => {
                self.mode = Self::done_toggle_return_mode(confirm.origin);
                self.status = "Done update canceled".to_string();
                return Ok(false);
            }
            _ => return Ok(false),
        };
        match confirm.scope {
            DoneBlocksConfirmScope::Single {
                item_id,
                blocked_item_ids,
            } => {
                let links: &[ItemId] = if remove_links { &blocked_item_ids } else { &[] };
                self.apply_done_toggle_action(aglet, item_id, false, confirm.origin, links)?;
            }
            DoneBlocksConfirmScope::Batch { item_ids, .. } => {
                self.apply_batch_done_action(aglet, &item_ids, remove_links, confirm.origin)?;
            }
        }
        Ok(false)
    }

    /// The popup for either dialog; draws nothing in other modes.
    pub(crate) fn render_confirm_popup(&self, frame: &mut Frame<'_>, area: Rect) {
        const TITLE_WIDTH: usize = 52;
        const SHOWN_TITLES: usize = 3;
        let title_of = |id: ItemId, missing: &str| {
            let title = self.item_title_for_id(id);
            truncate_board_cell(title.as_deref().unwrap_or(missing), TITLE_WIDTH)
        };
        let muted =
            |text: String| Line::from(Span::styled(text, Style::new().fg(MUTED_TEXT_COLOR)));
        let mut lines: Vec<Line<'_>> = Vec::new();
        let (popup_title, border_color, keys_hint) = match &self.mode {
            Mode::DoneBlocksConfirm(confirm) => {
                lines.push(Line::from(done_blocks_message(&confirm.scope)));
                (
                    "Mark Done",
                    Color::Yellow,
                    "y:remove links + done   n:done only   Esc:cancel",
                )
            }
            Mode::ConfirmDelete(DeleteTarget::Items(item_ids)) => {
                let count = item_ids.len();
                lines.push(Line::from(format!("Delete {count} item{}?", plural(count))));
                for id in item_ids.iter().take(SHOWN_TITLES) {
                    let title = title_of(*id, "(unknown item)");
                    lines.push(Line::from(format!("  \u{2022} {title}")));
                }
                if count > SHOWN_TITLES {
                    let more = format!("  \u{2026} and {} more", count - SHOWN_TITLES);
                    lines.push(muted(more));
                }
                ("Confirm Delete", Color::Red, "y:confirm   Esc:cancel")
            }
            Mode::ConfirmDelete(DeleteTarget::Item(item_id)) => {
                let title = title_of(*item_id, "item");
                lines.push(Line::from(format!("Delete \"{title}\"?")));
                ("Confirm Delete", Color::Red, "y:confirm   Esc:cancel")
            }
            _ => return,
        };
        if matches!(self.mode, Mode::ConfirmDelete(_)) {
            lines.push(Line::from(""));
            lines.push(muted(
                "Logged \u{2014} restorable via 'aglet deleted' / 'aglet restore'".into(),
            ));
        }
        lines.push(Line::from(""));
        lines.push(muted(keys_hint.into()));

        let width = area.width.saturating_sub(4).clamp(20, 66);
        let height = (lines.len() as u16).saturating_add(2);
        let popup = centered_fixed_rect(area, width, height);
        frame.render_widget(Clear, popup);
        let block = Block::bordered()
            .title(popup_title)
            .title_style(Style::new().fg(Color::White))
            .border_style(Style::new().fg(border_color).add_modifier(Modifier::BOLD));
        frame.render_widget(Paragraph::new(lines).block(block), popup);
    }

    /// Looks up an item's title in the currently loaded slots.
    fn item_title_for_id(&self, item_id: ItemId) -> Option<String> {
        self.slots
            .iter()
            .flat_map(|slot| slot.items.iter())
            .find(|item| item.id == item_id)
            .map(|item| item.text.clone())
    }
}

/// The question the done-blocker dialog asks; shared by popup and footer.
pub(crate) fn done_blocks_message(scope: &DoneBlocksConfirmScope) -> String {
    match scope {
        DoneBlocksConfirmScope::Single {
            blocked_item_ids, ..
        } => {
            let blocked_count = blocked_item_ids.len();
            format!(
                "This item blocks {blocked_count} other item{}. Remove that link and mark done?",
                plural(blocked_count)
            )
        }
        DoneBlocksConfirmScope::Batch {
            blocking_item_count,
            blocked_link_count,
            ..
        } => format!(
            "{blocking_item_count} selected item{} blocks {blocked_link_count} other item{}. Remove those links and mark done?",
            plural(*blocking_item_count),
            plural(*blocked_link_count)
        ),
    }
}
