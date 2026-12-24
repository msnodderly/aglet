use super::confirm_delete::plural;
use crate::*;

impl App {
    /// Opens the suggestion review overlay (Shift-C bulk triage).
    /// Builds the full queue of items with pending suggestions.
    pub(crate) fn open_suggestion_review(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        self.refresh(aglet.store())?;

        let items: Vec<SuggestionReviewItem> = self
            .classification
            .ui
            .review_items
            .iter()
            .filter(|item| !item.suggestions.is_empty())
            .map(|item| SuggestionReviewItem {
                // Bulk triage defaults every suggestion to accept.
                accepted: vec![true; item.suggestions.len()],
                review: item.clone(),
            })
            .collect();

        if items.is_empty() {
            self.status = "No pending classification suggestions".to_string();
            return Ok(());
        }

        self.classification.suggestion_review = Some(SuggestionReviewState {
            items,
            item_index: 0,
            suggestion_cursor: 0,
            focus: SuggestionReviewFocus::Suggestions,
            resolved_count: 0,
            resolved_items: 0,
        });
        self.mode = Mode::SuggestionReview;
        self.status =
            "Review suggestions: Tab switch pane, Space toggle, Enter confirm item, s skip, Esc close"
                .to_string();
        Ok(())
    }

    pub(crate) fn handle_suggestion_review_key(
        &mut self,
        key: KeyEvent,
        aglet: &Aglet<'_>,
    ) -> TuiResult<bool> {
        match key.code {
            KeyCode::Esc => {
                self.classification.suggestion_review = None;
                self.mode = Mode::Normal;
                self.status = "Suggestion review closed".to_string();
            }
            KeyCode::Char('?') => self.mode = Mode::HelpPanel { scroll: 0 },
            KeyCode::Enter => self.confirm_suggestion_review_item(aglet)?,
            code => {
                if let Some(state) = &mut self.classification.suggestion_review {
                    if let Some(status) = state.handle_key(code) {
                        self.status = status.to_string();
                    }
                }
            }
        }
        Ok(false)
    }

    fn confirm_suggestion_review_item(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(state) = &mut self.classification.suggestion_review else {
            return Ok(());
        };
        let Some(item) = state.items.get(state.item_index) else {
            return Ok(());
        };
        let item_id = item.review.item_id;
        let decisions: Vec<(Uuid, bool)> = item
            .review
            .suggestions
            .iter()
            .map(|suggestion| suggestion.id)
            .zip(item.accepted.iter().copied())
            .collect();
        let ids: Vec<Uuid> = decisions.iter().map(|(id, _)| *id).collect();
        self.edit_item_undoably(aglet, item_id, &ids, || {
            for (id, accept) in &decisions {
                if *accept {
                    aglet.accept_classification_suggestion(*id)?;
                } else {
                    aglet.reject_classification_suggestion(*id)?;
                }
            }
            Ok(())
        })?;
        let accepted = decisions.iter().filter(|(_, accept)| *accept).count();
        let rejected = decisions.len() - accepted;

        let Some(state) = &mut self.classification.suggestion_review else {
            return Ok(());
        };
        state.resolved_count += accepted + rejected;
        state.resolved_items += 1;
        state.items.remove(state.item_index);
        let remaining = state.items.len();
        let (resolved_count, resolved_items) = (state.resolved_count, state.resolved_items);
        if remaining > 0 {
            state.item_index = state.item_index.min(remaining - 1);
            state.suggestion_cursor = 0;
            state.focus = SuggestionReviewFocus::Suggestions;
        }

        self.refresh(aglet.store())?;
        if remaining == 0 {
            self.classification.suggestion_review = None;
            self.mode = Mode::Normal;
            self.status = format!(
                "Review complete: {resolved_count} suggestion{} resolved across {resolved_items} item{}",
                plural(resolved_count),
                plural(resolved_items),
            );
        } else {
            self.status = format!(
                "Confirmed ({accepted} accepted, {rejected} rejected). {remaining} item{} remaining.",
                plural(remaining),
            );
        }
        Ok(())
    }
}
