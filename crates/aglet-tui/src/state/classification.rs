use super::super::*;

#[derive(Clone, Debug, Default)]
pub(crate) struct ClassificationReviewItem {
    pub(crate) item_id: ItemId,
    pub(crate) item_text: String,
    pub(crate) note_excerpt: Option<String>,
    pub(crate) current_assignments: Vec<String>,
    pub(crate) suggestions: Vec<ClassificationSuggestion>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ClassificationUiState {
    pub(crate) pending_count: usize,
    pub(crate) config: ClassificationConfig,
    pub(crate) review_items: Vec<ClassificationReviewItem>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SuggestionReviewFocus {
    Items,
    Suggestions,
}

#[derive(Clone, Debug)]
pub(crate) struct SuggestionReviewItem {
    pub(crate) item_text: String,
    pub(crate) note_excerpt: Option<String>,
    pub(crate) current_assignments: Vec<String>,
    pub(crate) suggestions: Vec<ReviewSuggestion>,
}

#[derive(Clone, Debug)]
pub(crate) struct SuggestionReviewState {
    pub(crate) items: Vec<SuggestionReviewItem>,
    pub(crate) item_index: usize,
    pub(crate) suggestion_cursor: usize,
    pub(crate) focus: SuggestionReviewFocus,
    pub(crate) resolved_count: usize,
    pub(crate) resolved_items: usize,
}

impl SuggestionReviewState {
    /// Pane switching, movement, accept toggles, and skip. Returns the status
    /// to show, if the key sets one.
    pub(crate) fn handle_key(&mut self, code: KeyCode) -> Option<&'static str> {
        match code {
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = match self.focus {
                    SuggestionReviewFocus::Items => SuggestionReviewFocus::Suggestions,
                    SuggestionReviewFocus::Suggestions => SuggestionReviewFocus::Items,
                };
            }
            KeyCode::Down | KeyCode::Char('j') => self.move_cursor(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_cursor(-1),
            KeyCode::Char(' ') if self.focus == SuggestionReviewFocus::Suggestions => {
                let item = self.items.get_mut(self.item_index);
                if let Some(s) =
                    item.and_then(|item| item.suggestions.get_mut(self.suggestion_cursor))
                {
                    s.accepted = !s.accepted;
                }
            }
            KeyCode::Char('A') => {
                let item = self.items.get_mut(self.item_index)?;
                for s in &mut item.suggestions {
                    s.accepted = true;
                }
                return Some("All suggestions marked as accepted");
            }
            // Skip: advance to next item without confirming
            KeyCode::Char('s') if self.items.len() > 1 => {
                self.item_index = (self.item_index + 1) % self.items.len();
                self.suggestion_cursor = 0;
                self.focus = SuggestionReviewFocus::Suggestions;
                return Some("Skipped to next item");
            }
            KeyCode::Char('s') => return Some("No other items to skip to"),
            _ => {}
        }
        None
    }

    /// Moves the focused pane's cursor with wraparound; changing items resets
    /// the suggestion cursor.
    fn move_cursor(&mut self, delta: i32) {
        match self.focus {
            SuggestionReviewFocus::Items => {
                if !self.items.is_empty() {
                    self.item_index = next_index(self.item_index, self.items.len(), delta);
                    self.suggestion_cursor = 0;
                }
            }
            SuggestionReviewFocus::Suggestions => {
                let item = self.items.get(self.item_index);
                let len = item.map_or(0, |item| item.suggestions.len());
                if len > 0 {
                    self.suggestion_cursor = next_index(self.suggestion_cursor, len, delta);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ReviewSuggestion {
    pub(crate) suggestion: ClassificationSuggestion,
    pub(crate) accepted: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SuggestionDecision {
    Pending,
    Accept,
    Reject,
}

impl SuggestionDecision {
    pub(crate) fn next(self) -> Self {
        match self {
            Self::Pending => Self::Accept,
            Self::Accept => Self::Reject,
            Self::Reject => Self::Pending,
        }
    }

    pub(crate) fn marker(self) -> &'static str {
        match self {
            Self::Pending => "[?]",
            Self::Accept => "[x]",
            Self::Reject => "[ ]",
        }
    }
}
