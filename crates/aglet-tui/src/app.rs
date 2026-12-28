use crate::*;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::time::{Duration, Instant};

use aglet_core::classification::{BackgroundClassificationJob, PROVIDER_ID_IMPLICIT_STRING};
use aglet_core::workflow::{blocked_item_ids, READY_QUEUE_VIEW_NAME};

pub(crate) fn parse_external_editor_command(editor: &str) -> Result<(String, Vec<String>), String> {
    let Some(parts) = shlex::split(editor) else {
        return Err(format!("Could not parse $EDITOR value: {editor}"));
    };
    let Some((command, args)) = parts.split_first() else {
        return Err("External editor command is empty".to_string());
    };
    Ok((command.clone(), args.to_vec()))
}

/// `? N pending suggestion(s)`.
fn pending_suggestions_label(count: usize) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("? {count} pending suggestion{plural}")
}

fn debug_log_classification(aglet: &Aglet<'_>, message: &str) {
    if aglet.debug_enabled() {
        aglet_core::classification::append_classification_debug_log(message);
    }
}

impl App {
    const AUTO_REFRESH_STATUS_TTL: Duration = Duration::from_millis(2_000);
    const AUTO_REFRESH_SETTING_KEY: &'static str = "tui.auto_refresh_interval";
    const SECTION_BORDER_MODE_SETTING_KEY: &'static str = "tui.section_border_mode";
    const SHOW_NOTE_GLYPHS_SETTING_KEY: &'static str = "tui.show_note_glyphs";
    const SHOW_PANE_SETTING_KEY: &'static str = "tui.show_side_pane";
    const SEARCH_MODE_SETTING_KEY: &'static str = "tui.search_mode";
    const LAST_VIEW_NAME_SETTING_KEY: &'static str = "tui.last_view_name";

    pub(crate) fn active_transient_status_text(&self) -> Option<&str> {
        self.transient
            .status
            .as_ref()
            .filter(|transient| Instant::now() < transient.expires_at)
            .map(|transient| transient.message.as_str())
    }

    pub(crate) fn clear_expired_transient_status(&mut self) -> bool {
        let expired = self
            .transient
            .status
            .as_ref()
            .is_some_and(|transient| Instant::now() >= transient.expires_at);
        if expired {
            self.transient.status = None;
        }
        expired
    }

    fn current_minute_key() -> (i16, i8, i8, i8, i8) {
        let now = jiff::Zoned::now().datetime();
        (now.year(), now.month(), now.day(), now.hour(), now.minute())
    }

    fn maybe_run_temporal_reevaluation(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        if !aglet.has_date_conditions()? {
            return Ok(());
        }
        let current_minute = Self::current_minute_key();
        if self.last_temporal_refresh_minute == Some(current_minute) {
            return Ok(());
        }
        let _ = aglet.reevaluate_temporal_conditions()?;
        self.last_temporal_refresh_minute = Some(current_minute);
        Ok(())
    }

    pub(crate) fn auto_refresh_mode_label(&self) -> &'static str {
        self.auto_refresh_interval.label()
    }

    pub(crate) fn set_auto_refresh_interval(&mut self, interval: AutoRefreshInterval) {
        self.auto_refresh_interval = interval;
        self.auto_refresh_last_tick = Tick(Instant::now());
        self.transient.status = Some(TransientStatus {
            message: format!("Auto-refresh interval: {}", self.auto_refresh_mode_label()),
            expires_at: Instant::now() + Self::AUTO_REFRESH_STATUS_TTL,
        });
    }

    pub(crate) fn section_border_mode_label(&self) -> &'static str {
        self.section_border_mode.label()
    }

    pub(crate) fn show_note_glyphs_label(&self) -> &'static str {
        if self.show_note_glyphs {
            "on"
        } else {
            "off"
        }
    }

    pub(crate) fn cycle_search_mode(&mut self, store: &Store, forward: bool) -> TuiResult<()> {
        self.search_mode = if forward {
            self.search_mode.next()
        } else {
            self.search_mode.prev()
        };
        store.set_app_setting(Self::SEARCH_MODE_SETTING_KEY, self.search_mode.label())?;
        self.refresh(store)?;
        self.status = format!("Search mode: {}", self.search_mode.label());
        Ok(())
    }

    pub(crate) fn load_auto_refresh_interval(&mut self, store: &Store) -> TuiResult<()> {
        self.auto_refresh_interval = store
            .get_app_setting(Self::AUTO_REFRESH_SETTING_KEY)?
            .and_then(|value| AutoRefreshInterval::from_label(&value))
            .unwrap_or(AutoRefreshInterval::Off);
        self.auto_refresh_last_tick = Tick(Instant::now());
        Ok(())
    }

    pub(crate) fn load_section_border_mode(&mut self, store: &Store) -> TuiResult<()> {
        self.section_border_mode = store
            .get_app_setting(Self::SECTION_BORDER_MODE_SETTING_KEY)?
            .and_then(|value| SectionBorderMode::from_label(&value))
            .unwrap_or(SectionBorderMode::Full);
        Ok(())
    }

    pub(crate) fn load_search_mode(&mut self, store: &Store) -> TuiResult<()> {
        self.search_mode = store
            .get_app_setting(Self::SEARCH_MODE_SETTING_KEY)?
            .and_then(|value| SearchMode::from_label(&value))
            .unwrap_or(SearchMode::Substring);
        Ok(())
    }

    /// Loads every persisted display setting: auto-refresh, borders, glyphs,
    /// side pane, search.
    pub(crate) fn load_display_settings(&mut self, store: &Store) -> TuiResult<()> {
        self.load_auto_refresh_interval(store)?;
        self.load_section_border_mode(store)?;
        let glyphs = store.get_app_setting(Self::SHOW_NOTE_GLYPHS_SETTING_KEY)?;
        self.show_note_glyphs = glyphs.as_deref() == Some("on");
        let pane = store.get_app_setting(Self::SHOW_PANE_SETTING_KEY)?;
        self.show_pane = pane.as_deref() == Some("on");
        self.load_search_mode(store)
    }

    pub(crate) fn persist_auto_refresh_interval(&self, store: &Store) -> TuiResult<()> {
        let value = self.auto_refresh_interval.label();
        Ok(store.set_app_setting(Self::AUTO_REFRESH_SETTING_KEY, value)?)
    }

    pub(crate) fn persist_section_border_mode(&self, store: &Store) -> TuiResult<()> {
        let value = self.section_border_mode.label();
        Ok(store.set_app_setting(Self::SECTION_BORDER_MODE_SETTING_KEY, value)?)
    }

    pub(crate) fn persist_show_pane(&self, store: &Store) -> TuiResult<()> {
        let value = if self.show_pane { "on" } else { "off" };
        Ok(store.set_app_setting(Self::SHOW_PANE_SETTING_KEY, value)?)
    }

    pub(crate) fn persist_show_note_glyphs(&self, store: &Store) -> TuiResult<()> {
        let value = self.show_note_glyphs_label();
        Ok(store.set_app_setting(Self::SHOW_NOTE_GLYPHS_SETTING_KEY, value)?)
    }

    pub(crate) fn load_last_view_name(&mut self, store: &Store) -> TuiResult<()> {
        let persisted = store.get_app_setting(Self::LAST_VIEW_NAME_SETTING_KEY)?;
        if let Some(index) = persisted.and_then(|name| self.view_index_by_name(&name)) {
            self.set_active_view_index(index);
        }
        Ok(())
    }

    pub(crate) fn persist_last_view_name(&self, store: &Store) -> TuiResult<()> {
        if let Some(view_name) = &self.active_view_name {
            store.set_app_setting(Self::LAST_VIEW_NAME_SETTING_KEY, view_name)?;
        }
        Ok(())
    }

    /// Index of the view named `name`, compared case-insensitively.
    fn view_index_by_name(&self, name: &str) -> Option<usize> {
        self.views
            .iter()
            .position(|view| view.name.eq_ignore_ascii_case(name))
    }

    pub(crate) fn open_global_settings(&mut self, store: &Store) -> TuiResult<()> {
        self.refresh(store)?;
        self.load_display_settings(store)?;
        self.settings.global_settings = Some(GlobalSettingsState::default());
        self.mode = Mode::GlobalSettings;
        self.status =
            "Global settings: j/k move, Space or ←/→ cycle, Enter pick, Esc close".to_string();
        Ok(())
    }

    /// Reloads when auto-refresh is due and there is something new to show.
    /// Returns whether it reloaded.
    pub(crate) fn maybe_run_auto_refresh(&mut self, aglet: &Aglet<'_>) -> TuiResult<bool> {
        let due = self
            .auto_refresh_interval
            .as_duration()
            .is_some_and(|interval| {
                self.mode == Mode::Normal && self.auto_refresh_last_tick.0.elapsed() >= interval
            });
        if !due {
            return Ok(false);
        }
        self.maybe_run_temporal_reevaluation(aglet)?;
        let changed = self.loaded_from != Some(Self::load_source(aglet.store())?);
        if changed {
            self.refresh(aglet.store())?;
        }
        self.auto_refresh_last_tick = Tick(Instant::now());
        Ok(changed)
    }

    /// What a reload depends on besides the state of `App`. The date moves
    /// datebook windows.
    fn load_source(store: &Store) -> TuiResult<LoadSource> {
        Ok((store.revision()?, jiff::Zoned::now().date()))
    }

    pub(crate) fn is_horizontal_section_flow(&self) -> bool {
        self.current_view()
            .is_some_and(|view| view.section_flow == SectionFlow::Horizontal)
    }

    /// Clamps each per-slot index to its slot's last item.
    fn clamp_to_slot_items(indices: &mut [usize], slots: &[Slot]) {
        for (stored, slot) in indices.iter_mut().zip(slots) {
            *stored = (*stored).min(slot.items.len().saturating_sub(1));
        }
    }

    /// Index of the current slot's last item (0 when it is empty or missing).
    fn current_slot_last_item_index(&self) -> usize {
        self.current_slot()
            .map_or(0, |slot| slot.items.len().saturating_sub(1))
    }

    /// The item index remembered for the current slot, clamped to its items.
    fn remembered_item_index(&self) -> usize {
        let stored = self.horizontal_slot_item_indices.get(self.slot_index);
        stored
            .copied()
            .unwrap_or(0)
            .min(self.current_slot_last_item_index())
    }

    /// Records `item_index` as the current slot's remembered selection.
    fn remember_item_index(&mut self) {
        if let Some(stored) = self.horizontal_slot_item_indices.get_mut(self.slot_index) {
            *stored = self.item_index;
        }
    }

    pub(crate) fn run(&mut self, terminal: &mut TuiTerminal, aglet: &Aglet<'_>) -> TuiResult<()> {
        self.maybe_run_temporal_reevaluation(aglet)?;
        self.refresh(aglet.store())?;
        self.load_last_view_name(aglet.store())?;
        self.refresh(aglet.store())?; // re-resolve slots for the restored view
        self.load_display_settings(aglet.store())?;
        self.auto_refresh_last_tick = Tick(Instant::now());
        self.last_temporal_refresh_minute = Some(Self::current_minute_key());
        let mut needs_redraw = true;

        loop {
            needs_redraw |= self.clear_expired_transient_status();
            needs_redraw |= self.process_classification_results(aglet)?;
            // Catch up on keys already typed before drawing the result.
            if needs_redraw && !event::poll(Duration::ZERO)? {
                terminal.draw(|frame| self.draw(frame))?;
                needs_redraw = false;
            }

            if !event::poll(std::time::Duration::from_millis(200))? {
                needs_redraw |= self.maybe_run_auto_refresh(aglet)?;
                continue;
            }

            match event::read()? {
                Event::Resize(_, _) => {
                    needs_redraw = true;
                    continue;
                }
                Event::Key(key) => {
                    if key.kind != KeyEventKind::Press {
                        continue;
                    }

                    let should_quit = match self.handle_key_event(key, aglet) {
                        Ok(value) => value,
                        Err(err) => {
                            self.mode = Mode::Normal;
                            self.clear_input();
                            self.status = format!("Error: {err}");
                            false
                        }
                    };
                    needs_redraw = true;
                    if should_quit {
                        let _ = self.persist_last_view_name(aglet.store());
                        break;
                    }

                    if let Some(target) = self.transient.pending_external_edit.take() {
                        let edited = self.run_external_editor(terminal, target)?;
                        if edited && target == ExternalEditorTarget::Pane {
                            self.commit_pane_field(aglet)?;
                        }
                        needs_redraw = true;
                    }

                    needs_redraw |= self.maybe_run_auto_refresh(aglet)?;
                }
                Event::Paste(text) => {
                    if let Err(err) = self.handle_paste(&text, aglet) {
                        self.status = format!("Error: {err}");
                    }
                    needs_redraw = true;
                }
                _ => continue,
            };
        }

        Ok(())
    }

    /// Bring the board up to date with the store and with `App`'s own state
    /// (view, filters, sort). Reads the data again only if something was
    /// written since it was loaded, and then only the items that were, unless
    /// another process wrote.
    pub(crate) fn refresh(&mut self, store: &Store) -> TuiResult<()> {
        if self.loaded_from != Some(Self::load_source(store)?) {
            let previous = self.loaded_from.take();
            let touched = store.take_touched_items()?;
            // Read before the data, so a commit during the load counts as new,
            // and after taking the touched items, which counts as a write.
            let source = Self::load_source(store)?;
            let ((others, _), _) = source;
            let only_we_wrote = previous.is_some_and(|((before, _), _)| before == others);
            self.load(store, touched.filter(|_| only_we_wrote))?;
            self.loaded_from = Some(source);
        }
        self.project(store)
    }

    /// Replaces the touched items with what the store has for them now, in
    /// the order `Store::list_items` gives. `None` reads every item, and so
    /// does a change to many, where that is quicker.
    fn load_items(&mut self, store: &Store, touched: Option<Vec<ItemId>>) -> TuiResult<()> {
        let most = (self.all_items.len() / 8).max(50);
        let Some(touched) = touched.filter(|ids| ids.len() <= most) else {
            self.all_items = store.list_items()?.into_iter().map(Rc::new).collect();
            return Ok(());
        };
        for id in touched {
            let current = match store.get_item(id) {
                Ok(item) => Some(Rc::new(item)),
                Err(aglet_core::error::AgletError::NotFound { .. }) => None,
                Err(err) => return Err(err.into()),
            };
            let position = self.all_items.iter().position(|item| item.id == id);
            if let (Some(position), Some(item)) = (position, &current) {
                if self.all_items[position].created_at == item.created_at {
                    self.all_items[position] = item.clone();
                    continue;
                }
            }
            if let Some(position) = position {
                self.all_items.remove(position);
            }
            if let Some(item) = current {
                // Newest first, compared as the text the store sorts by.
                let created = item.created_at.to_string();
                let newer = |other: &Rc<Item>| other.created_at.to_string() >= created;
                let at = self.all_items.partition_point(newer);
                self.all_items.insert(at, item);
            }
        }
        #[cfg(test)]
        assert!(
            self.all_items
                .iter()
                .map(Rc::as_ref)
                .eq(&store.list_items()?),
            "a partial reload must match a full one"
        );
        Ok(())
    }

    /// Reads what the board shows from the store; for items, see `load_items`.
    fn load(&mut self, store: &Store, touched: Option<Vec<ItemId>>) -> TuiResult<()> {
        self.views = projection::load_views_with_ready_queue(store)?;
        self.workflow_config = store.get_workflow_config()?;
        self.vetoes_by_item = store.list_assignment_vetoes()?;
        self.categories = store.get_hierarchy()?;
        self.category_rows = build_category_rows(&self.categories);
        self.load_items(store, touched)?;
        let items = &self.all_items;
        self.blocked_item_ids = blocked_item_ids(store, items)?;
        self.category_assignment_counts.clear();
        for cat_id in items.iter().flat_map(|item| item.assignments.keys()) {
            *self.category_assignment_counts.entry(*cat_id).or_insert(0) += 1;
        }
        // Every item gets an entry, linked or not, as readers expect.
        let mut links_by_item = store.list_item_links_by_item()?;
        self.item_links_by_item_id = items
            .iter()
            .map(|item| (item.id, links_by_item.remove(&item.id).unwrap_or_default()))
            .collect();
        self.rebuild_classification_ui(store)
    }

    /// Rebuilds the slots from the loaded data and keeps every cursor on them.
    fn project(&mut self, store: &Store) -> TuiResult<()> {
        let active_view = self.active_view_name.as_deref();
        if let Some(index) = active_view.and_then(|name| self.view_index_by_name(name)) {
            self.view_index = index;
        }
        let manager_selection = self.category_manager.as_ref();
        if let Some(index) = manager_selection
            .and_then(|state| state.selected_category_id)
            .and_then(|id| self.category_rows.iter().position(|row| row.id == id))
        {
            self.category_index = index;
        }
        self.category_index = self
            .category_index
            .min(self.category_rows.len().saturating_sub(1));
        // Keep visible-row projection in sync with rebuilt category_rows.
        self.rebuild_category_manager_visible_rows();
        self.sync_category_manager_state_from_selection();
        let items = self.all_items.clone();
        self.slots = projection::project_slots(self, store, &items)?;

        self.prune_selected_items_to_visible_slots();
        if self.horizontal_slot_item_indices.len() != self.slots.len() {
            self.horizontal_slot_item_indices = vec![0; self.slots.len()];
        }
        Self::clamp_to_slot_items(&mut self.horizontal_slot_item_indices, &self.slots);
        let offsets = self.horizontal_slot_scroll_offsets.get_mut();
        offsets.resize(self.slots.len(), 0);
        Self::clamp_to_slot_items(offsets, &self.slots);
        let last_slot = self.slots.len().saturating_sub(1);
        self.slot_index = self.slot_index.min(last_slot);
        self.board_scroll_offset = self.board_scroll_offset.min(last_slot);
        // If Hide mode landed us on an empty slot, advance to the nearest non-empty.
        if self.effective_empty_sections() == EmptySections::Hide {
            self.skip_hidden_slots(1);
        }
        if self.is_horizontal_section_flow() {
            self.item_index = self.remembered_item_index();
            self.column_index = self.current_slot_item_column_index();
        } else {
            self.item_index = self.item_index.min(self.current_slot_last_item_index());
            self.remember_item_index();
            self.column_index = self.column_index.min(self.current_slot_column_count());
        }
        Ok(())
    }

    fn rebuild_classification_ui(&mut self, store: &Store) -> TuiResult<()> {
        let config = store.get_classification_config()?;
        let category_names = category_name_map(&self.categories);
        let mut grouped: HashMap<ItemId, Vec<ClassificationSuggestion>> = HashMap::new();
        for suggestion in store.list_pending_suggestions()? {
            grouped
                .entry(suggestion.item_id)
                .or_default()
                .push(suggestion);
        }

        let mut review_items: Vec<ClassificationReviewItem> = grouped
            .into_iter()
            .map(|(item_id, mut suggestions)| {
                suggestions.sort_by_key(|suggestion| suggestion.created_at);
                let item = self.all_items.iter().find(|item| item.id == item_id);
                ClassificationReviewItem {
                    item_id,
                    item_text: item.map_or_else(
                        || format!("Missing item {item_id}"),
                        |item| item.text.clone(),
                    ),
                    note_excerpt: item
                        .and_then(|item| item.note.as_deref())
                        .map(str::trim)
                        .filter(|note| !note.is_empty())
                        .map(|note| note.lines().next().unwrap_or(note).to_string()),
                    current_assignments: item
                        .map(|item| item_assignment_labels(item, &category_names))
                        .unwrap_or_default(),
                    suggestions,
                }
            })
            .collect();
        let first_created =
            |item: &ClassificationReviewItem| item.suggestions.first().map(|s| s.created_at);
        review_items.sort_by(|left, right| {
            first_created(right)
                .cmp(&first_created(left))
                .then_with(|| {
                    left.item_text
                        .to_ascii_lowercase()
                        .cmp(&right.item_text.to_ascii_lowercase())
                })
        });

        self.classification.ui.pending_count =
            review_items.iter().map(|item| item.suggestions.len()).sum();
        self.classification.ui.config = config;
        self.classification.ui.review_items = review_items;
        Ok(())
    }

    /// Queue next occurrences created since the last call, then drain
    /// completed background classification results and apply them.
    pub(crate) fn process_classification_results(&mut self, aglet: &Aglet<'_>) -> TuiResult<bool> {
        let mut any_applied = false;
        let mut state_changed = match self.submit_successor_classification(aglet) {
            Ok(submitted) => submitted,
            Err(err) => {
                self.status = format!("Classification error: {err}");
                true
            }
        };
        while let Some(result) = self.classification.worker.try_recv() {
            state_changed = true;
            self.classification
                .in_flight_classifications
                .remove(&result.item_id);
            debug_log_classification(
                aglet,
                &format!(
                    "background_classification: finished item_id={} candidates={} debug_summaries={:?} error={:?}",
                    result.item_id,
                    result.candidates.len(),
                    result.debug_summaries,
                    result.error
                ),
            );

            if let Some(error) = result.error {
                self.status = format!("Classification error: {error}");
                continue;
            }

            // Staleness check: compare revision hash against current item state.
            let Ok(current_item) = aglet.store().get_item(result.item_id) else {
                continue; // item was deleted
            };
            let current_hash = aglet_core::classification::item_revision_hash(&current_item);
            if current_hash != result.item_revision_hash {
                self.status = format!(
                    "Classification skipped for '{}' (item was modified)",
                    truncate_str(&current_item.text, 40)
                );
                continue;
            }

            let applied = aglet.apply_classification_results(
                result.item_id,
                &result.item_revision_hash,
                &result.candidates,
            );
            let queued = match applied {
                Ok(queued) => queued,
                // Usually another process is writing. An error returned from
                // here would close the TUI.
                Err(err) => {
                    self.status = format!(
                        "Suggestions for '{}' not saved: {err}. Press = on it to ask again",
                        truncate_str(&current_item.text, 30)
                    );
                    continue;
                }
            };

            any_applied = true;
            let noun = if queued == 1 {
                "suggestion"
            } else {
                "suggestions"
            };
            let remaining = self.classification.in_flight_classifications.len();
            self.status = if remaining > 0 {
                let sug_part = if queued > 0 {
                    format!("{queued} new {noun} — ")
                } else {
                    String::new()
                };
                format!(
                    "Classified '{}': {sug_part}{remaining} still pending…",
                    truncate_str(&current_item.text, 30)
                )
            } else if queued > 0 {
                format!("Classification complete: {queued} new {noun} (Shift+C to review)")
            } else {
                let summaries = self.suppress_reported_key_warnings(result.debug_summaries);
                if summaries.is_empty() {
                    "Classification complete: no new suggestions".to_string()
                } else {
                    format!(
                        "Classification complete: no new suggestions ({})",
                        summaries.join("; ")
                    )
                }
            };
        }

        if any_applied {
            self.refresh(aglet.store())?;
        }
        Ok(state_changed)
    }

    /// Queue the LLM request for each next occurrence that marking a
    /// repeating item done created. Returns whether there were any.
    fn submit_successor_classification(&mut self, aglet: &Aglet<'_>) -> TuiResult<bool> {
        let mut submitted = false;
        for item_id in aglet.take_unclassified_successors()? {
            if let Some(job) = aglet.prepare_background_semantic(item_id)? {
                self.submit_classification_job(aglet, job)?;
                submitted = true;
            }
        }
        Ok(submitted)
    }

    /// Submit background classification for a single item.
    pub(crate) fn submit_background_classification(
        &mut self,
        aglet: &Aglet<'_>,
        item_id: ItemId,
    ) -> TuiResult<BackgroundClassificationSubmitResult> {
        let log = |event: &str| {
            debug_log_classification(aglet, &format!("background_classification: {event}"))
        };
        if self
            .classification
            .in_flight_classifications
            .contains(&item_id)
        {
            log(&format!("skip item_id={item_id} reason=already_in_flight"));
            return Ok(BackgroundClassificationSubmitResult::AlreadyInFlight);
        }
        let reference_date = jiff::Zoned::now().date();
        let Some(job) = aglet.prepare_background_classification(item_id, reference_date)? else {
            log(&format!("skip item_id={item_id} reason=no_providers"));
            return Ok(BackgroundClassificationSubmitResult::NoProvidersEnabled);
        };
        self.submit_classification_job(aglet, job)?;
        Ok(BackgroundClassificationSubmitResult::Submitted)
    }

    fn submit_classification_job(
        &mut self,
        aglet: &Aglet<'_>,
        job: BackgroundClassificationJob,
    ) -> TuiResult<()> {
        let log = |event: &str| {
            debug_log_classification(aglet, &format!("background_classification: {event}"))
        };
        let item_id = job.item_id;
        log(&format!(
            "submit item_id={item_id} semantic_provider={:?}",
            job.config.semantic_provider
        ));
        if self.classification.worker.submit(job) {
            self.classification
                .in_flight_classifications
                .insert(item_id);
            return Ok(());
        }
        log(&format!(
            "submit_failed item_id={item_id} reason=worker_disconnected"
        ));
        Err(std::io::Error::other("background classification worker unavailable").into())
    }

    pub(crate) fn move_slot_cursor(&mut self, delta: i32) {
        if self.slots.is_empty() {
            return;
        }
        self.remember_item_index();
        self.slot_index = next_index_clamped(self.slot_index, self.slots.len(), delta);
        if self.effective_empty_sections() == EmptySections::Hide {
            self.skip_hidden_slots(delta);
        }
        self.item_index = self.remembered_item_index();
        self.column_index = self.current_slot_item_column_index();
    }

    /// When EmptySections::Hide is active, move slot_index to the nearest
    /// non-empty slot (the current one included) in the direction of `delta`,
    /// or else in the other direction: a hidden slot must not keep the cursor.
    /// If every slot is empty, stay put.
    fn skip_hidden_slots(&mut self, delta: i32) {
        if self.slot_index >= self.slots.len() {
            return;
        }
        let non_empty = |index: &usize| !self.slots[*index].items.is_empty();
        let after = (self.slot_index..self.slots.len()).find(non_empty);
        let before = (0..=self.slot_index).rev().find(non_empty);
        let found = if delta > 0 {
            after.or(before)
        } else {
            before.or(after)
        };
        if let Some(index) = found {
            self.slot_index = index;
        }
    }

    pub(crate) fn move_item_cursor(&mut self, delta: i32) {
        let Some(slot) = self.current_slot() else {
            return;
        };
        self.item_index = next_index_clamped(self.item_index, slot.items.len(), delta);
        self.remember_item_index();
    }

    pub(crate) fn move_category_cursor(&mut self, delta: i32) {
        if let Some(state) = &self.category_manager {
            if !state.visible_row_indices.is_empty() {
                let next_visible =
                    next_index_clamped(state.tree_index, state.visible_row_indices.len(), delta);
                self.set_category_manager_visible_selection(next_visible);
                return;
            }
        }
        self.category_index =
            next_index_clamped(self.category_index, self.category_rows.len(), delta);
        self.sync_category_manager_state_from_selection();
    }

    pub(crate) fn move_selected_item_between_slots(
        &mut self,
        delta: i32,
        aglet: &Aglet<'_>,
    ) -> TuiResult<()> {
        // Datebook sections are time-based; moving items between them would
        // require changing the when_date, not category assignments.
        if self
            .current_view()
            .is_some_and(|v| v.datebook_config.is_some())
        {
            self.status = "Cannot move items between datebook sections".to_string();
            return Ok(());
        }
        if self.slots.len() < 2 {
            return Ok(());
        }
        // A selected item means the current slot exists.
        let Some(item_id) = self.selected_item_id() else {
            return Ok(());
        };
        let to_index = next_index_clamped(self.slot_index, self.slots.len(), delta);
        if self.slot_index == to_index {
            let edge = if delta < 0 { "first" } else { "last" };
            self.status = format!("Already in the {edge} section");
            return Ok(());
        }
        let to_title = self.slots[to_index].title.clone();
        let view = self.current_view().cloned().ok_or("No active view")?;
        let from_section = Self::section_for_context(&view, &self.slots[self.slot_index].context)?;
        let to_section = Self::section_for_context(&view, &self.slots[to_index].context)?;
        let preview =
            Aglet::preview_section_move(&view, from_section.as_ref(), to_section.as_ref());

        self.edit_item_undoably(aglet, item_id, &[], || {
            match (from_section, to_section) {
                (Some(from), Some(to)) => {
                    aglet.move_item_between_sections(item_id, &view, &from, &to)?;
                }
                (Some(from), None) => {
                    aglet.remove_item_from_section(item_id, &view, &from)?;
                }
                (None, Some(to)) => {
                    aglet.insert_item_in_section(item_id, &view, &to)?;
                }
                (None, None) => {}
            }
            Ok(())
        })?;

        self.slot_index = to_index;
        self.refresh(aglet.store())?;
        self.item_index = self
            .slots
            .get(to_index)
            .and_then(|slot| slot.items.iter().position(|i| i.id == item_id))
            .unwrap_or(0);
        self.status = self.section_move_status(&to_title, &preview);
        Ok(())
    }

    fn section_move_status(
        &self,
        target_title: &str,
        preview: &aglet_core::aglet::SectionMovePreview,
    ) -> String {
        let removed = self.category_names_for_status(&preview.to_unassign);
        let added = self.category_names_for_status(&preview.to_assign);
        if removed.is_empty() && added.is_empty() {
            return format!("Moved to {target_title}");
        }
        let changes: Vec<String> = (removed.iter().map(|name| format!("-{name}")))
            .chain(added.iter().map(|name| format!("+{name}")))
            .collect();
        format!("Moved to {target_title} ({})", changes.join(" "))
    }

    fn category_names_for_status(&self, category_ids: &HashSet<CategoryId>) -> Vec<String> {
        let mut names: Vec<String> = category_ids
            .iter()
            .map(|id| {
                self.category_by_id(*id)
                    .map_or("(deleted)", |category| category.name.as_str())
                    .to_string()
            })
            .collect();
        names.sort_by_key(|name| name.to_ascii_lowercase());
        names
    }

    /// The category with `id`, if it still exists.
    pub(crate) fn category_by_id(&self, id: CategoryId) -> Option<&Category> {
        self.categories.iter().find(|category| category.id == id)
    }

    /// Name of the category with `id`, if it still exists.
    pub(crate) fn category_name(&self, id: CategoryId) -> Option<&str> {
        self.category_by_id(id)
            .map(|category| category.name.as_str())
    }

    pub(crate) fn insert_into_context(
        &self,
        aglet: &Aglet<'_>,
        item_id: ItemId,
        view: &View,
        context: &SlotContext,
    ) -> TuiResult<()> {
        match Self::section_for_context(view, context)? {
            Some(section) => aglet.insert_item_in_section(item_id, view, &section)?,
            None => aglet.insert_item_in_unmatched(item_id, view)?,
        };
        Ok(())
    }

    pub(crate) fn section_for_context(
        view: &View,
        context: &SlotContext,
    ) -> TuiResult<Option<Section>> {
        let Some(section_index) = context.section_index() else {
            return Ok(None);
        };
        let mut section = view
            .layout_section(section_index)
            .cloned()
            .ok_or("Section not found")?;
        if let SlotContext::GeneratedSection {
            on_insert_assign,
            on_remove_unassign,
            ..
        } = context
        {
            section.on_insert_assign = on_insert_assign.clone();
            section.on_remove_unassign = on_remove_unassign.clone();
        }
        Ok(Some(section))
    }

    pub(crate) fn current_slot(&self) -> Option<&Slot> {
        self.slots.get(self.slot_index)
    }

    /// For datebook views, returns the slot index whose date range contains today.
    pub(crate) fn datebook_today_slot_index(&self) -> Option<usize> {
        let view = self.current_view()?;
        let config = view.datebook_config.as_ref()?;
        let today = jiff::Zoned::now().date();
        let today_dt = today.at(0, 0, 0, 0);
        let sections = generate_datebook_sections(config, today);
        sections
            .iter()
            .position(|s| today_dt >= s.range_start && today_dt < s.range_end)
    }

    /// Puts the cursor on today's section of a datebook, or the first section;
    /// when that one is hidden, on the nearest shown.
    pub(crate) fn select_first_or_today_slot(&mut self) {
        self.slot_index = self.datebook_today_slot_index().unwrap_or(0);
        if self.effective_empty_sections() == EmptySections::Hide {
            self.skip_hidden_slots(1);
        }
        self.item_index = 0;
    }

    /// The date that puts a new item in the current datebook section, and
    /// where it goes: `When` or a date category. None in other views, and in a
    /// datebook of Entry or Done, which are not set by hand.
    pub(crate) fn datebook_slot_date(&self) -> Option<(DateSource, DateTime)> {
        let view = self.current_view()?;
        let config = view.datebook_config.as_ref()?;
        if matches!(config.date_source, DateSource::Entry | DateSource::Done) {
            return None;
        }
        let slot = self.current_slot()?;
        // Only Section slots map 1:1 with datebook sections (not Unmatched)
        let section_index = match &slot.context {
            SlotContext::Section { section_index } => *section_index,
            _ => return None,
        };
        let today = jiff::Zoned::now().date();
        let sections = generate_datebook_sections(config, today);
        Some((config.date_source, sections.get(section_index)?.range_start))
    }

    /// What sorting by the column under the cursor sorts by.
    pub(crate) fn current_slot_sort_field(&self) -> Option<SortField> {
        let slot = self.current_slot()?;
        if self.column_index == self.slot_item_column_index(slot) {
            return Some(SortField::ItemText);
        }
        let section = self.slot_section(slot)?;
        let index = Self::board_column_to_section_column_index(section, self.column_index)?;
        section.columns.get(index).map(Column::sort_field)
    }

    /// The current view's section backing `slot` (none for the unmatched slot).
    pub(crate) fn slot_section(&self, slot: &Slot) -> Option<&Section> {
        self.current_view()?
            .layout_section(slot.context.section_index()?)
    }

    /// The sort of `slot`: its section's, or this session's for unmatched items.
    pub(crate) fn slot_sort<'a>(&'a self, slot: &Slot) -> &'a [SortKey] {
        match slot.context.section_index() {
            Some(_) => self.slot_section(slot).map_or(&[], |section| &section.sort),
            None => &self.unmatched_sort,
        }
    }

    pub(crate) fn section_item_column_index(section: &Section) -> usize {
        section.item_column_index.min(section.columns.len())
    }

    pub(crate) fn slot_item_column_index(&self, slot: &Slot) -> usize {
        self.slot_section(slot)
            .map_or(0, Self::section_item_column_index)
    }

    pub(crate) fn current_slot_item_column_index(&self) -> usize {
        self.current_slot()
            .map_or(0, |slot| self.slot_item_column_index(slot))
    }

    pub(crate) fn board_column_to_section_column_index(
        section: &Section,
        board_column_index: usize,
    ) -> Option<usize> {
        let item_column_index = Self::section_item_column_index(section);
        if board_column_index > section.columns.len() || board_column_index == item_column_index {
            return None;
        }
        Some(if board_column_index < item_column_index {
            board_column_index
        } else {
            board_column_index - 1
        })
    }

    pub(crate) fn section_column_to_board_column_index(
        section: &Section,
        section_column_index: usize,
    ) -> usize {
        let item_column_index = Self::section_item_column_index(section);
        if section_column_index < item_column_index {
            section_column_index
        } else {
            section_column_index + 1
        }
    }

    pub(crate) fn current_slot_column_count(&self) -> usize {
        self.current_slot()
            .and_then(|slot| self.slot_section(slot))
            .map_or(0, |section| section.columns.len())
    }

    pub(crate) fn selected_item(&self) -> Option<&Item> {
        self.current_slot()
            .and_then(|slot| slot.items.get(self.item_index).map(Rc::as_ref))
    }

    #[cfg(test)]
    pub(crate) fn classification_pending_count(&self) -> usize {
        self.classification.ui.pending_count
    }

    pub(crate) fn pending_suggestion_count_for_item(&self, item_id: ItemId) -> usize {
        self.classification
            .ui
            .review_items
            .iter()
            .find(|item| item.item_id == item_id)
            .map(|item| item.suggestions.len())
            .unwrap_or(0)
    }

    pub(crate) fn classification_pending_suffix(&self) -> Option<String> {
        let count = self.classification.ui.pending_count;
        (count > 0).then(|| pending_suggestions_label(count))
    }

    /// Status summary for assignment events. Implicit/derived additions lead
    /// with an `Auto-assigned:` toast so they no longer land silently (UX
    /// audit P1-3); `item` enables the `(matched "x" in note)` location note
    /// when available.
    pub(crate) fn assignment_event_status_summary_for_item(
        &self,
        result: &aglet_core::engine::ProcessItemResult,
        item: Option<&Item>,
    ) -> Option<String> {
        use aglet_core::model::{AssignmentEvent, AssignmentEventKind};

        let is_auto_added = |event: &AssignmentEvent| {
            event.kind == AssignmentEventKind::Assigned && event.summary != "Assigned manually"
        };
        // Dates have their own message.
        let is_date = |event: &&AssignmentEvent| event.category_name == "When";
        let (auto_added, others): (Vec<&AssignmentEvent>, Vec<&AssignmentEvent>) = result
            .assignment_events
            .iter()
            .filter(|event| !is_date(event))
            .partition(|event| is_auto_added(event));

        let mut parts: Vec<String> = Vec::new();
        if let Some(first) = auto_added.first() {
            let mut toast = format!(
                "Auto-assigned: {} ({})",
                first.category_name,
                Self::normalize_auto_assign_reason(&first.summary, item)
            );
            if let Some(second) = auto_added.get(1) {
                toast.push_str(&format!(", {}", second.category_name));
            }
            if auto_added.len() > 2 {
                toast.push_str(&format!(" (+{} more)", auto_added.len() - 2));
            }
            parts.push(toast);
        }

        let mut other = Vec::new();
        for summary in others.iter().map(|event| event.concise_summary()) {
            if !other.contains(&summary) {
                other.push(summary);
            }
        }
        let extra = other.len().saturating_sub(2);
        parts.extend(other.into_iter().take(2));
        if extra > 0 {
            parts.push(format!("+{extra} more"));
        }
        parts.extend(result.warnings.iter().map(|w| format!("Warning: {w}")));
        (!parts.is_empty()).then(|| parts.join("; "))
    }

    /// Normalizes the implicit-match explanation summaries (`Matched category
    /// name "x"` / `Matched alias "x"`) to one UX string, appending "in note"
    /// when the term only occurs in the note body.
    fn normalize_auto_assign_reason(summary: &str, item: Option<&Item>) -> String {
        let term = summary
            .strip_prefix("Matched category name \"")
            .or_else(|| summary.strip_prefix("Matched alias \""))
            .and_then(|rest| rest.strip_suffix('"'));
        let Some(term) = term else {
            return summary.to_string();
        };
        let needle = term.to_lowercase();
        let only_in_note = item.is_some_and(|item| {
            !item.text.to_lowercase().contains(&needle)
                && item
                    .note
                    .as_deref()
                    .is_some_and(|note| note.to_lowercase().contains(&needle))
        });
        let location = if only_in_note { " in note" } else { "" };
        format!("matched \"{term}\"{location}")
    }

    /// Filters provider missing-API-key warnings that were already reported
    /// this session, recording new ones as reported. Other messages pass
    /// through untouched.
    pub(crate) fn suppress_reported_key_warnings(&mut self, messages: Vec<String>) -> Vec<String> {
        let reported = &mut self.classification.reported_missing_key_warnings;
        messages
            .into_iter()
            .filter(|msg| !msg.contains("API_KEY not set") || reported.insert(msg.clone()))
            .collect()
    }

    pub(crate) fn classification_feedback_for_saved_item(
        &mut self,
        item_id: ItemId,
        result: &aglet_core::engine::ProcessItemResult,
    ) -> Option<(String, bool)> {
        let mut unique = Vec::new();
        for msg in &result.semantic_debug_messages {
            if !unique.contains(msg) {
                unique.push(msg.clone());
            }
        }
        let unique = self.suppress_reported_key_warnings(unique);
        let semantic_debug = (!unique.is_empty()).then(|| unique.join("; "));
        let with_debug = |message: String| match &semantic_debug {
            Some(debug) => format!("{message} | {debug}"),
            None => message,
        };

        let pending_for_item = self.pending_suggestion_count_for_item(item_id);
        if pending_for_item > 0 {
            let message = format!(
                "{} for this item",
                pending_suggestions_label(pending_for_item)
            );
            return Some((with_debug(message), true));
        }

        let saved_item = self.item_by_id(item_id);
        if let Some(message) = self.assignment_event_status_summary_for_item(result, saved_item) {
            return Some((message, false));
        }

        if result.semantic_candidates_seen > 0 {
            let skipped_assigned = result.semantic_candidates_skipped_already_assigned;
            let skipped_unavailable = result.semantic_candidates_skipped_unavailable;
            let message = "semantic ran; no new review suggestions";
            if skipped_assigned + skipped_unavailable == result.semantic_candidates_seen {
                let reason = match (skipped_assigned > 0, skipped_unavailable > 0) {
                    (true, true) => "all already assigned or unavailable",
                    (true, false) => "all already assigned",
                    (false, true) => "all unavailable under current rules",
                    (false, false) => "no reviewable candidates",
                };
                return Some((with_debug(format!("{message} ({reason})")), false));
            }
            if result.semantic_candidates_queued_review == 0 {
                return Some((with_debug(message.to_string()), false));
            }
        }

        semantic_debug.map(|debug| (debug, false))
    }

    /// The item with `id` among all loaded items.
    pub(crate) fn item_by_id(&self, id: ItemId) -> Option<&Item> {
        let mut items = self.all_items.iter();
        items.find(|item| item.id == id).map(Rc::as_ref)
    }

    /// The loaded items with these ids. Where an item lands in a view doesn't
    /// depend on the others, so resolving a view for these is enough to place
    /// them.
    pub(crate) fn items_by_ids(&self, ids: &[ItemId]) -> Vec<Rc<Item>> {
        let ids: HashSet<ItemId> = ids.iter().copied().collect();
        let items = self.all_items.iter();
        items
            .filter(|item| ids.contains(&item.id))
            .cloned()
            .collect()
    }

    pub(crate) fn selected_item_has_assignment(&self, category_id: CategoryId) -> bool {
        self.selected_item_assignment(category_id).is_some()
    }

    pub(crate) fn selected_item_assignment(&self, category_id: CategoryId) -> Option<&Assignment> {
        self.item_assign_anchor_id()
            .and_then(|item_id| self.item_by_id(item_id))
            .or_else(|| self.selected_item())
            .and_then(|item| item.assignments.get(&category_id))
    }

    /// Short "(via …)" source label for a derived (non-manual) assignment on
    /// the selected item, e.g. `via Sheffield Financial` for subsumption or
    /// `via "maybe"` for an implicit text match (UX audit P2-4).
    pub(crate) fn selected_item_assignment_via(&self, category_id: CategoryId) -> Option<String> {
        use AssignmentExplanation as E;
        let assignment = self.selected_item_assignment(category_id)?;
        Some(match &assignment.explanation {
            E::Subsumption {
                via_child_category_name: name,
                ..
            }
            | E::Action {
                trigger_category_name: name,
                ..
            } => format!("via {name}"),
            E::ImplicitMatch { matched_term, .. } => format!("via \"{matched_term}\""),
            E::ProfileCondition {
                owner_category_name: name,
                ..
            }
            | E::DateCondition {
                owner_category_name: name,
                ..
            }
            | E::NumericCondition {
                owner_category_name: name,
                ..
            }
            | E::ConditionGroup {
                owner_category_name: name,
                ..
            } => format!("via {name} rule"),
            // Normalized with ImplicitMatch to one UX string (AGENTS.md).
            E::AutoClassified { provider_id, .. } if provider_id == PROVIDER_ID_IMPLICIT_STRING => {
                "via text match".to_string()
            }
            E::AutoClassified { provider_id, .. } => format!("via {provider_id}"),
            E::SuggestionAccepted { .. } => "via suggestion".to_string(),
            E::Manual { .. } | E::Legacy { .. } => return None,
        })
    }

    pub(crate) fn inspect_assignment_rows_for_item(
        &self,
        item: &Item,
    ) -> Vec<InspectAssignmentRow> {
        let category_names = category_name_map(&self.categories);
        let mut rows: Vec<InspectAssignmentRow> = item
            .assignments
            .iter()
            .map(|(category_id, assignment)| InspectAssignmentRow {
                category_name: category_label(&category_names, category_id),
                source_label: format!("{:?}", assignment.source()),
                origin_label: assignment.origin.clone().unwrap_or_else(|| "-".to_string()),
                explanation_label: assignment
                    .recorded_explanation()
                    .map(|explanation| explanation.summary()),
            })
            .collect();
        rows.sort_by_key(|row| row.category_name.to_ascii_lowercase());
        rows
    }

    pub(crate) fn selected_item_id(&self) -> Option<ItemId> {
        self.selected_item().map(|item| item.id)
    }

    pub(crate) fn has_selected_items(&self) -> bool {
        !self.selected_item_ids.is_empty()
    }

    pub(crate) fn selected_count(&self) -> usize {
        self.selected_item_ids.len()
    }

    pub(crate) fn is_item_selected(&self, item_id: ItemId) -> bool {
        self.selected_item_ids.contains(&item_id)
    }

    /// Toggles `item_id` in the selection; returns whether it is now selected.
    pub(crate) fn toggle_selected_item(&mut self, item_id: ItemId) -> bool {
        let added = self.selected_item_ids.insert(item_id);
        if !added {
            self.selected_item_ids.remove(&item_id);
        }
        added
    }

    pub(crate) fn clear_selected_items(&mut self) -> usize {
        let count = self.selected_item_ids.len();
        self.selected_item_ids.clear();
        count
    }

    pub(crate) fn selected_item_ids_in_view_order(&self) -> Vec<ItemId> {
        let mut seen = HashSet::new();
        self.slots
            .iter()
            .flat_map(|slot| slot.items.iter().map(|item| item.id))
            .filter(|id| self.selected_item_ids.contains(id) && seen.insert(*id))
            .collect()
    }

    fn in_item_assign_mode(&self) -> bool {
        matches!(self.mode, Mode::ItemAssignPicker | Mode::ItemAssignInput)
    }

    pub(crate) fn item_assign_anchor_id(&self) -> Option<ItemId> {
        self.item_assign_anchor_item_id
            .filter(|_| self.in_item_assign_mode())
    }

    pub(crate) fn start_item_assign_session(&mut self) {
        self.item_assign_anchor_item_id = self.selected_item_id();
        self.item_assign_target_item_ids = self.selected_item_ids_in_view_order();
        if self.item_assign_target_item_ids.is_empty() {
            self.item_assign_target_item_ids
                .extend(self.item_assign_anchor_item_id);
        }
    }

    pub(crate) fn clear_item_assign_session(&mut self) {
        self.item_assign_dirty = false;
        self.item_assign_anchor_item_id = None;
        self.item_assign_target_item_ids.clear();
        self.item_assign_preview = AssignmentPreview::default();
        self.item_assign_create_confirm = None;
        self.clear_input();
    }

    pub(crate) fn close_item_assign_session(&mut self, status: impl Into<String>) {
        let clear_selection = self.item_assign_dirty && self.has_selected_items();
        self.clear_item_assign_session();
        if clear_selection {
            self.clear_selected_items();
        }
        self.mode = Mode::Normal;
        self.status = status.into();
    }

    pub(crate) fn effective_action_item_ids(&self) -> Vec<ItemId> {
        if self.in_item_assign_mode() && !self.item_assign_target_item_ids.is_empty() {
            return self.item_assign_target_item_ids.clone();
        }
        let selected = self.selected_item_ids_in_view_order();
        if selected.is_empty() {
            self.selected_item_id().into_iter().collect()
        } else {
            selected
        }
    }

    pub(crate) fn effective_action_assignment_counts(
        &self,
        category_id: CategoryId,
    ) -> (usize, usize) {
        let action_item_ids = self.effective_action_item_ids();
        let assigned = action_item_ids
            .iter()
            .filter_map(|item_id| self.item_by_id(*item_id))
            .filter(|item| item.assignments.contains_key(&category_id))
            .count();
        (assigned, action_item_ids.len())
    }

    pub(crate) fn item_assign_visible_category_row_indices(&self) -> Vec<usize> {
        let rows: Vec<usize> = (0..self.category_rows.len())
            .filter(|idx| !self.category_rows[*idx].is_reserved)
            .collect();
        self.filter_category_row_indices_by_query(rows, self.input.trimmed())
    }

    /// Keeps the category rows whose names match `query`, in the current search mode.
    pub(crate) fn filter_category_row_indices_by_query(
        &self,
        row_indices: Vec<usize>,
        query: &str,
    ) -> Vec<usize> {
        filter_by_name(row_indices, query, self.search_mode, |row_index| {
            let row = self.category_rows.get(*row_index);
            row.map(|row| row.name.clone()).unwrap_or_default()
        })
    }

    pub(crate) fn item_assign_selected_category_row_index(&self) -> Option<usize> {
        self.item_assign_visible_category_row_indices()
            .iter()
            .position(|row_index| *row_index == self.item_assign_category_index)
    }

    pub(crate) fn item_assign_selected_category_row(&self) -> Option<&CategoryListRow> {
        self.item_assign_selected_category_row_index()?;
        self.category_rows.get(self.item_assign_category_index)
    }

    pub(crate) fn clamp_item_assign_category_index(&mut self) {
        let visible_indices = self.item_assign_visible_category_row_indices();
        if !visible_indices.contains(&self.item_assign_category_index) {
            self.item_assign_category_index = visible_indices.first().copied().unwrap_or(0);
        }
    }

    pub(crate) fn set_item_assign_category_visible_selection(&mut self, visible_index: usize) {
        let visible_indices = self.item_assign_visible_category_row_indices();
        let row_index = visible_indices
            .get(visible_index)
            .or(visible_indices.last());
        self.item_assign_category_index = row_index.copied().unwrap_or(0);
    }

    pub(crate) fn set_item_assign_category_selection_by_id(&mut self, category_id: CategoryId) {
        if let Some(row_index) = self
            .item_assign_visible_category_row_indices()
            .into_iter()
            .find(|row_index| self.category_rows[*row_index].id == category_id)
        {
            self.item_assign_category_index = row_index;
        } else {
            self.clamp_item_assign_category_index();
        }
    }

    pub(crate) fn focused_numeric_board_column(&self) -> bool {
        let Some(SortField::Category(heading)) = self.current_slot_sort_field() else {
            return false;
        };
        self.category_by_id(heading)
            .is_some_and(|category| category.value_kind == CategoryValueKind::Numeric)
    }

    /// Returns `(present_count, total_action_count)` — how many of the current
    /// action items appear in the specified view section (or the unmatched slot
    /// when `section_idx` is `None`).
    pub(crate) fn item_in_section_counts(
        &self,
        view_idx: usize,
        section_idx: Option<usize>,
    ) -> (usize, usize) {
        let action_ids = self.effective_action_item_ids();
        if action_ids.is_empty() {
            return (0, 0);
        }
        let Some(view) = self.views.get(view_idx) else {
            return (0, action_ids.len());
        };
        let reference_date = jiff::Zoned::now().date();
        let items = self.items_by_ids(&action_ids);
        let result = resolve_view(view, &items, &self.categories, reference_date);
        let present_ids: HashSet<ItemId> = match section_idx {
            Some(si) => result
                .sections
                .iter()
                .find(|s| s.section_index == si)
                .map(|s| {
                    let sub_items = s.subsections.iter().flat_map(|sub| &sub.items);
                    s.items.iter().chain(sub_items).map(|i| i.id).collect()
                })
                .unwrap_or_default(),
            None => result.unmatched.iter().flatten().map(|i| i.id).collect(),
        };
        let present = action_ids
            .iter()
            .filter(|id| present_ids.contains(id))
            .count();
        (present, action_ids.len())
    }

    /// Returns the item's placement within a resolved view result.
    ///
    /// `None` means the item is absent from the view entirely.
    /// `Some(None)` means the item is present in the unmatched slot.
    /// `Some(Some(section_idx))` means the item is present in a concrete section.
    pub(crate) fn item_membership_in_view_result(
        item_id: ItemId,
        result: &aglet_core::query::ViewResult<Rc<Item>>,
    ) -> Option<Option<usize>> {
        let has = |items: &[Rc<Item>]| items.iter().any(|item| item.id == item_id);
        if let Some(section) = result.sections.iter().find(|section| {
            has(&section.items) || section.subsections.iter().any(|sub| has(&sub.items))
        }) {
            return Some(Some(section.section_index));
        }
        result.unmatched.as_deref().is_some_and(has).then_some(None)
    }

    /// Recompute `item_assign_preview` based on the current pane focus and
    /// cursor position.  This is a pure read — nothing is mutated except the
    /// preview field itself.
    pub(crate) fn compute_assignment_preview(&mut self, aglet: &Aglet<'_>) {
        self.item_assign_preview = AssignmentPreview::default();
        let mut preview = AssignmentPreview::default();
        let action_ids = self.effective_action_item_ids();
        let action_items = self.items_by_ids(&action_ids);
        let reference_date = jiff::Zoned::now().date();

        match self.item_assign_pane {
            // ── Right pane hovered: show which categories would change ────────
            ItemAssignPane::ViewSection => {
                let Some(&ViewAssignRow::SectionRow {
                    view_idx,
                    section_idx,
                    ..
                }) = self.view_assign_rows.get(self.item_assign_view_row_index)
                else {
                    return; // no row, or a ViewHeader — no preview
                };
                let Some(view) = self.views.get(view_idx) else {
                    return;
                };
                let to_section = section_idx.and_then(|si| view.sections.get(si));
                let result = resolve_view(view, &action_items, &self.categories, reference_date);

                // Union preview across all action items.
                for item_id in &action_ids {
                    let current_placement = Self::item_membership_in_view_result(*item_id, &result);
                    // Skip items already in the target slot — no change.
                    if current_placement == Some(section_idx) {
                        continue;
                    }
                    if current_placement.is_none() && section_idx.is_none() {
                        preview.cat_to_add.extend(view.criteria.and_category_ids());
                        continue;
                    }
                    let from_section = current_placement
                        .flatten()
                        .and_then(|current_section_idx| view.sections.get(current_section_idx));
                    let moved = Aglet::preview_section_move(view, from_section, to_section);
                    preview.cat_to_add.extend(moved.to_assign);
                    preview.cat_to_remove.extend(moved.to_unassign);
                }
            }

            // ── Left pane hovered: show which view slots would change ─────────
            ItemAssignPane::Categories => {
                let Some(row) = self.item_assign_selected_category_row() else {
                    return;
                };
                // One short-wait transaction for every item, so a busy writer
                // costs one bounded wait per picker movement, not one per item.
                let hypotheticals = aglet.preview(|| {
                    Ok(action_ids
                        .iter()
                        .filter_map(|item_id| {
                            aglet
                                .preview_manual_category_toggle(*item_id, row.id)
                                .ok()
                                .map(Rc::new)
                        })
                        .collect::<Vec<_>>())
                });
                let hypotheticals = match hypotheticals {
                    Ok(hypotheticals) => hypotheticals,
                    Err(aglet_core::error::AgletError::Busy) => {
                        self.item_assign_preview.unavailable = true;
                        return;
                    }
                    Err(_) => return,
                };

                // Each view's placement of every action item, before and after.
                let placements: Vec<_> = self
                    .views
                    .iter()
                    .map(|view| {
                        let resolve =
                            |items| resolve_view(view, items, &self.categories, reference_date);
                        (resolve(&action_items), resolve(&hypotheticals))
                    })
                    .collect();
                let hypothetical_by_id: HashMap<ItemId, &Rc<Item>> =
                    hypotheticals.iter().map(|item| (item.id, item)).collect();
                for item in &action_items {
                    let item_id = item.id;
                    let Some(hypothetical) = hypothetical_by_id.get(&item_id) else {
                        continue;
                    };
                    let current_assignments: HashSet<_> =
                        item.assignments.keys().copied().collect();
                    let hypothetical_assignments: HashSet<_> =
                        hypothetical.assignments.keys().copied().collect();
                    preview
                        .cat_to_add
                        .extend(hypothetical_assignments.difference(&current_assignments));
                    preview
                        .cat_to_remove
                        .extend(current_assignments.difference(&hypothetical_assignments));

                    for (view_idx, (cur, hyp)) in placements.iter().enumerate() {
                        let cur_section = Self::item_membership_in_view_result(item_id, cur);
                        let hyp_section = Self::item_membership_in_view_result(item_id, hyp);
                        if cur_section != hyp_section {
                            let at_view = |slot| (view_idx, slot);
                            preview.section_to_lose.extend(cur_section.map(at_view));
                            preview.section_to_gain.extend(hyp_section.map(at_view));
                        }
                    }
                }
            }
        }
        self.item_assign_preview = preview;
    }

    pub(crate) fn prune_selected_items_to_visible_slots(&mut self) {
        if self.selected_item_ids.is_empty() {
            return;
        }

        let visible_ids: HashSet<ItemId> = self
            .slots
            .iter()
            .flat_map(|slot| slot.items.iter().map(|item| item.id))
            .collect();
        self.selected_item_ids
            .retain(|item_id| visible_ids.contains(item_id));
    }

    pub(crate) fn is_item_blocked(&self, item_id: ItemId) -> bool {
        self.blocked_item_ids.contains(&item_id)
    }

    pub(crate) fn current_view(&self) -> Option<&View> {
        self.views.get(self.view_index)
    }

    /// Resolve the effective empty-sections display mode for the current view.
    pub(crate) fn effective_empty_sections(&self) -> EmptySections {
        self.current_view()
            .map_or(EmptySections::Show, |view| view.empty_sections)
    }

    pub(crate) fn selected_category_is_ready_queue_role(&self) -> bool {
        self.selected_category_row()
            .is_some_and(|row| self.workflow_config.ready_category_id == Some(row.id))
    }

    pub(crate) fn selected_category_is_claim_target_role(&self) -> bool {
        self.selected_category_row()
            .is_some_and(|row| self.workflow_config.claim_category_id == Some(row.id))
    }

    pub(crate) fn ready_queue_header_hint(&self) -> Option<String> {
        let view_name = &self.current_view()?.name;
        if !view_name.eq_ignore_ascii_case(READY_QUEUE_VIEW_NAME) {
            return None;
        }
        let role_name = |id: Option<CategoryId>| Some(&self.category_by_id(id?)?.name);
        let ready_name = role_name(self.workflow_config.ready_category_id)?;
        let claim_name = role_name(self.workflow_config.claim_category_id)?;
        Some(format!("  workflow:{ready_name}->{claim_name}"))
    }

    pub(crate) fn effective_hide_dependent_items(&self) -> bool {
        self.session_hide_dependent_items_override
            .unwrap_or_else(|| {
                self.current_view()
                    .is_some_and(|view| view.hide_dependent_items)
            })
    }

    pub(crate) fn set_active_view_index(&mut self, index: usize) {
        if self.views.is_empty() {
            self.view_index = 0;
            self.active_view_name = None;
            self.session_hide_dependent_items_override = None;
            self.selected_item_ids.clear();
            return;
        }

        let next_index = index.min(self.views.len().saturating_sub(1));
        let next_view_name = self.views.get(next_index).map(|view| view.name.clone());
        if self.active_view_name != next_view_name {
            self.session_hide_dependent_items_override = None;
            self.selected_item_ids.clear();
            self.board_scroll_offset = 0;
        }
        self.view_index = next_index;
        self.active_view_name = next_view_name;
    }

    pub(crate) fn selected_category_row(&self) -> Option<&CategoryListRow> {
        self.category_rows.get(self.category_index)
    }

    pub(crate) fn selected_category_id(&self) -> Option<CategoryId> {
        self.selected_category_row().map(|row| row.id)
    }

    pub(crate) fn set_category_selection_by_id(&mut self, category_id: CategoryId) {
        if let Some(index) = self
            .category_rows
            .iter()
            .position(|row| row.id == category_id)
        {
            self.category_index = index;
        }
        self.sync_category_manager_state_from_selection();
    }

    /// Clears the category manager's filter if it hides the selected category.
    pub(crate) fn show_selected_category_past_filter(&mut self) {
        let hidden = self
            .category_manager_visible_row_indices()
            .is_some_and(|rows| !rows.contains(&self.category_index));
        if hidden {
            if let Some(filter) = self.category_manager_filter_mut() {
                filter.clear();
            }
            self.rebuild_category_manager_visible_rows();
            self.sync_category_manager_state_from_selection();
        }
    }

    pub(crate) fn open_category_manager_session(&mut self) {
        let selected_category_id = self.selected_category_id();
        let (note, also_match, details_focus) = self.category_details_draft();
        self.category_manager = Some(CategoryManagerState {
            details_focus,
            details_note: DetailsTextDraft::loaded(selected_category_id, note),
            details_also_match: DetailsTextDraft::loaded(selected_category_id, also_match),
            tree_index: self.category_index,
            selected_category_id,
            ..CategoryManagerState::default()
        });
        self.rebuild_category_manager_visible_rows();
    }

    /// Saved note, also-match text, and initial details focus of the selected category.
    fn category_details_draft(&self) -> (String, String, CategoryManagerDetailsFocus) {
        let category = self.selected_category();
        let note = category.and_then(|c| c.note.clone()).unwrap_or_default();
        let also_match = category.map(|c| c.also_match.join("\n"));
        let kind = category.map_or(CategoryValueKind::Tag, |c| c.value_kind);
        let focus = CategoryManagerDetailsFocus::sections(kind)[0][0];
        (note, also_match.unwrap_or_default(), focus)
    }

    pub(crate) fn ensure_category_manager_session(&mut self) {
        if self.category_manager.is_none() {
            self.open_category_manager_session();
        } else {
            self.sync_category_manager_state_from_selection();
        }
    }

    /// Points the manager's tree cursor at the selected category and, when the
    /// selection moved, reloads the details drafts (dropping unsaved edits).
    pub(crate) fn sync_category_manager_state_from_selection(&mut self) {
        let selected = self.selected_category_id();
        let (note, also_match, details_focus) = self.category_details_draft();
        let rows = &self.category_rows;
        let Some(state) = &mut self.category_manager else {
            return;
        };
        state.selected_category_id = selected;
        let visible = &state.visible_row_indices;
        state.tree_index = visible
            .iter()
            .position(|row_index| rows.get(*row_index).map(|r| r.id) == selected)
            .unwrap_or(state.tree_index.min(visible.len().saturating_sub(1)));
        if state.details_note.category_id == selected
            && state.details_also_match.category_id == selected
        {
            return;
        }
        let dropped_dirty = state.details_note.dirty || state.details_also_match.dirty;
        state.details_note = DetailsTextDraft::loaded(selected, note);
        state.details_also_match = DetailsTextDraft::loaded(selected, also_match);
        state.details_inline_input = None;
        state.details_focus = details_focus;
        if dropped_dirty {
            self.status =
                "Discarded unsaved category detail draft after selection changed".to_string();
        }
    }

    /// The open category manager session, if any.
    pub(crate) fn cm(&self) -> Option<&CategoryManagerState> {
        self.category_manager.as_ref()
    }

    /// Applies `update` to the open category manager session, if any.
    pub(crate) fn update_cm(&mut self, update: impl FnOnce(&mut CategoryManagerState)) {
        if let Some(state) = &mut self.category_manager {
            update(state);
        }
    }

    pub(crate) fn category_manager_visible_row_indices(&self) -> Option<&[usize]> {
        Some(&self.cm()?.visible_row_indices)
    }

    pub(crate) fn set_category_manager_inline_action(
        &mut self,
        action: Option<CategoryInlineAction>,
    ) {
        self.update_cm(|state| state.inline_action = action);
    }

    pub(crate) fn category_manager_filter_mut(&mut self) -> Option<&mut text_buffer::TextBuffer> {
        Some(&mut self.category_manager.as_mut()?.filter)
    }

    pub(crate) fn set_category_manager_filter_editing(&mut self, editing: bool) {
        self.update_cm(|state| state.filter_editing = editing);
    }

    pub(crate) fn category_manager_focus(&self) -> Option<CategoryManagerFocus> {
        Some(self.cm()?.focus)
    }

    pub(crate) fn set_category_manager_focus(&mut self, focus: CategoryManagerFocus) {
        self.update_cm(|state| {
            state.focus = focus;
            if focus != CategoryManagerFocus::Filter {
                state.filter_editing = false;
            }
            if focus != CategoryManagerFocus::Details {
                state.details_note.editing = false;
                state.details_also_match.editing = false;
            }
        });
    }

    pub(crate) fn category_manager_details_focus(&self) -> Option<CategoryManagerDetailsFocus> {
        Some(self.cm()?.details_focus)
    }

    pub(crate) fn cycle_category_manager_details_focus(&mut self, delta: i32) {
        let kind = self.selected_category_kind();
        let integer_mode = self
            .selected_category_numeric_format()
            .is_some_and(|format| format.decimal_places == 0);
        self.update_cm(|state| {
            state.details_focus = match delta.signum() {
                1 => state.details_focus.next(kind, integer_mode),
                -1 => state.details_focus.prev(kind, integer_mode),
                _ => state.details_focus,
            };
            state.details_note.editing = false;
            state.details_also_match.editing = false;
            state.details_inline_input = None;
        });
        self.normalize_category_manager_details_focus();
    }

    pub(crate) fn set_category_manager_details_focus(
        &mut self,
        focus: CategoryManagerDetailsFocus,
    ) {
        self.update_cm(|state| {
            state.details_focus = focus;
            if focus != CategoryManagerDetailsFocus::Note {
                state.details_note.editing = false;
            }
            if focus != CategoryManagerDetailsFocus::AlsoMatch {
                state.details_also_match.editing = false;
            }
            // The inline input only ever edits Decimal places or Currency symbol.
            let keep_inline = state
                .details_inline_input
                .as_ref()
                .is_some_and(|input| input.field == focus);
            if !keep_inline {
                state.details_inline_input = None;
            }
        });
        self.normalize_category_manager_details_focus();
    }

    pub(crate) fn category_manager_details_note_editing(&self) -> bool {
        self.cm().is_some_and(|state| state.details_note.editing)
    }

    pub(crate) fn category_manager_details_also_match_editing(&self) -> bool {
        self.cm()
            .is_some_and(|state| state.details_also_match.editing)
    }

    /// The open session's draft of a details text field.
    pub(crate) fn details_draft(&self, text: DetailsText) -> Option<&DetailsTextDraft> {
        Some(self.cm()?.draft(text))
    }

    /// Starts or stops editing a details text field. Starting focuses it and
    /// ends any other details edit.
    pub(crate) fn set_details_text_editing(&mut self, text: DetailsText, editing: bool) {
        self.update_cm(|state| {
            if editing {
                state.details_focus = text.focus();
                state.details_note.editing = false;
                state.details_also_match.editing = false;
                state.details_inline_input = None;
            }
            state.draft_mut(text).editing = editing;
        });
    }

    pub(crate) fn category_manager_details_inline_input_mut(
        &mut self,
    ) -> Option<&mut CategoryManagerDetailsInlineInput> {
        self.category_manager
            .as_mut()?
            .details_inline_input
            .as_mut()
    }

    pub(crate) fn category_manager_condition_edit(&self) -> Option<&ConditionEditState> {
        self.cm()?.condition_edit.as_ref()
    }

    pub(crate) fn category_manager_condition_edit_mut(
        &mut self,
    ) -> Option<&mut ConditionEditState> {
        self.category_manager.as_mut()?.condition_edit.as_mut()
    }

    pub(crate) fn category_manager_action_edit(&self) -> Option<&ActionEditState> {
        self.cm()?.action_edit.as_ref()
    }

    pub(crate) fn category_manager_action_edit_mut(&mut self) -> Option<&mut ActionEditState> {
        self.category_manager.as_mut()?.action_edit.as_mut()
    }

    pub(crate) fn selected_category_numeric_format(&self) -> Option<NumericFormat> {
        self.selected_category()
            .map(|category| category.numeric_format.clone().unwrap_or_default())
    }

    pub(crate) fn normalize_category_manager_details_focus(&mut self) {
        let integer_mode = self
            .selected_category_numeric_format()
            .is_some_and(|format| format.decimal_places == 0);
        if self.selected_category_is_numeric()
            && integer_mode
            && self.category_manager_details_focus()
                == Some(CategoryManagerDetailsFocus::DecimalPlaces)
        {
            self.set_category_manager_details_focus(CategoryManagerDetailsFocus::Integer);
        }
    }

    /// Used by tests; product code reads drafts through `details_draft`.
    #[allow(dead_code)]
    pub(crate) fn category_manager_details_note_text(&self) -> Option<&str> {
        Some(self.cm()?.details_note.buffer.text())
    }

    pub(crate) fn category_manager_details_note_dirty(&self) -> bool {
        self.cm().is_some_and(|state| state.details_note.dirty)
    }

    pub(crate) fn category_manager_details_also_match_dirty(&self) -> bool {
        self.cm()
            .is_some_and(|state| state.details_also_match.dirty)
    }

    /// Reloads a details text draft from the selected category, dropping edits.
    pub(crate) fn reload_details_text(&mut self, text: DetailsText) {
        let selected_id = self.selected_category_id();
        let (note, also_match, _) = self.category_details_draft();
        let saved = match text {
            DetailsText::Note => note,
            DetailsText::AlsoMatch => also_match,
        };
        self.update_cm(|state| {
            *state.draft_mut(text) = DetailsTextDraft::loaded(selected_id, saved)
        });
    }

    /// Re-filters the manager's visible rows and keeps the selection on a visible row.
    pub(crate) fn rebuild_category_manager_visible_rows(&mut self) {
        let Some(query) = self.cm().map(|state| state.filter.trimmed().to_string()) else {
            return;
        };
        let visible = (0..self.category_rows.len()).collect();
        let visible = self.filter_category_row_indices_by_query(visible, &query);
        let rows = &self.category_rows;
        let Some(state) = &mut self.category_manager else {
            return;
        };
        state.visible_row_indices = visible;
        if state.visible_row_indices.is_empty() {
            state.tree_index = 0;
            return;
        }
        let selected_pos = state.selected_category_id.and_then(|id| {
            let visible = &state.visible_row_indices;
            visible
                .iter()
                .position(|i| rows.get(*i).is_some_and(|row| row.id == id))
        });
        let last = state.visible_row_indices.len() - 1;
        state.tree_index = selected_pos.unwrap_or(state.tree_index.min(last));
        self.category_index = state.visible_row_indices[state.tree_index];
        state.selected_category_id = rows.get(self.category_index).map(|row| row.id);
    }

    /// Moves the cursor to the category whose whole name is the filter text, if any.
    pub(crate) fn select_exact_category_filter_match(&mut self) {
        let exact = self.cm().and_then(|state| {
            let filter = state.filter.trimmed();
            state.visible_row_indices.iter().position(|&i| {
                self.category_rows
                    .get(i)
                    .is_some_and(|row| row.name.eq_ignore_ascii_case(filter))
            })
        });
        if let Some(index) = exact {
            self.set_category_manager_visible_selection(index);
        }
    }

    pub(crate) fn set_category_manager_visible_selection(&mut self, visible_index: usize) {
        let rows = &self.category_rows;
        let Some(state) = &mut self.category_manager else {
            return;
        };
        let Some(last) = state.visible_row_indices.len().checked_sub(1) else {
            state.tree_index = 0;
            return;
        };
        state.tree_index = visible_index.min(last);
        self.category_index = state.visible_row_indices[state.tree_index];
        state.selected_category_id = rows.get(self.category_index).map(|row| row.id);
        self.sync_category_manager_state_from_selection();
    }

    /// Selects an item, in the section the cursor is in when the item is there.
    /// An item can be in several sections.
    pub(crate) fn set_item_selection_by_id(&mut self, item_id: ItemId) {
        let slots = self.slots.iter().enumerate();
        let current = slots.clone().skip(self.slot_index).take(1);
        for (slot_index, slot) in current.chain(slots) {
            if let Some(item_index) = slot.items.iter().position(|item| item.id == item_id) {
                self.slot_index = slot_index;
                self.item_index = item_index;
                self.remember_item_index();
                return;
            }
        }
    }

    pub(crate) fn reset_section_filters(&mut self) {
        self.section_filters = vec![None; self.slots.len()];
        self.search_buffer.clear();
    }

    pub(crate) fn set_view_selection_by_name(&mut self, view_name: &str) {
        if let Some(index) = self.view_index_by_name(view_name) {
            self.set_active_view_index(index);
        }
    }

    /// Activates view `index` at its first slot and item, with filters and the
    /// unsaved sort reset.
    fn switch_to_view(&mut self, index: usize, aglet: &Aglet<'_>) -> TuiResult<()> {
        self.set_active_view_index(index);
        self.slot_index = 0;
        self.item_index = 0;
        self.unmatched_sort.clear();
        self.refresh(aglet.store())?;
        self.select_first_or_today_slot();
        self.reset_section_filters();
        Ok(())
    }

    pub(crate) fn cycle_view(&mut self, delta: i32, aglet: &Aglet<'_>) -> TuiResult<()> {
        if self.views.is_empty() {
            self.status = "No views available".to_string();
            return Ok(());
        }
        self.switch_to_view(next_index(self.view_index, self.views.len(), delta), aglet)?;
        let view_name = self
            .current_view()
            .map_or("(none)", |view| view.name.as_str());
        self.status = format!("Switched to view: {view_name} (press v then e to edit view)");
        Ok(())
    }

    pub(crate) fn jump_to_all_items_view(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(index) = self.view_index_by_name("All Items") else {
            self.status = "All Items view not found".to_string();
            return Ok(());
        };
        self.switch_to_view(index, aglet)?;
        self.status = "Jumped to view: All Items".to_string();
        Ok(())
    }

    pub(crate) fn global_search_active(&self) -> bool {
        self.global_search_session.is_some()
    }

    pub(crate) fn begin_global_search_session(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(index) = self.view_index_by_name("All Items") else {
            self.status = "All Items view not found".to_string();
            return Ok(());
        };

        if self.global_search_session.is_none() {
            self.global_search_session = Some(GlobalSearchSession {
                return_view_name: self.current_view().map(|view| view.name.clone()),
                return_slot_index: self.slot_index,
                return_item_index: self.item_index,
                return_column_index: self.column_index,
                return_section_filters: self.section_filters.clone(),
                return_unmatched_sort: self.unmatched_sort.clone(),
                return_search_text: self.search_buffer.text().to_string(),
            });
        }

        self.column_index = 0;
        self.switch_to_view(index, aglet)?;
        self.mode = Mode::SearchBarFocused;
        let return_view_name = self
            .global_search_session
            .as_ref()
            .and_then(|session| session.return_view_name.as_deref())
            .unwrap_or("previous view");
        self.status = format!("Global search from {return_view_name}: All Items (Esc returns)");
        Ok(())
    }

    pub(crate) fn restore_global_search_session(&mut self, aglet: &Aglet<'_>) -> TuiResult<()> {
        let Some(session) = self.global_search_session.take() else {
            return Ok(());
        };
        let restored_index = session
            .return_view_name
            .as_deref()
            .and_then(|name| self.view_index_by_name(name));
        if let Some(index) = restored_index {
            self.set_active_view_index(index);
        }

        self.slot_index = session.return_slot_index;
        self.item_index = session.return_item_index;
        self.column_index = session.return_column_index;
        self.refresh(aglet.store())?;

        // Restore the sort, and the filters fitted to the refreshed slot count.
        self.unmatched_sort = session.return_unmatched_sort;
        let mut filters = session.return_section_filters;
        filters.resize(self.slots.len(), None);
        self.section_filters = filters;
        self.search_buffer.set(session.return_search_text);
        self.refresh(aglet.store())?;

        self.slot_index = session
            .return_slot_index
            .min(self.slots.len().saturating_sub(1));
        self.item_index = session
            .return_item_index
            .min(self.current_slot_last_item_index());
        self.column_index = session
            .return_column_index
            .min(self.current_slot_column_count());
        self.mode = Mode::Normal;
        self.status = if restored_index.is_some() {
            "Returned to previous view".to_string()
        } else {
            "Previous view not found; staying on current view".to_string()
        };
        Ok(())
    }

    pub(crate) fn sort_slot_items(&self, slot: &mut Slot) {
        let keys = self.slot_sort(slot);
        if !keys.is_empty() {
            slot.items.sort_by(|left, right| {
                compare_items_by_sort_keys(left, right, keys, &self.categories)
            });
        }
    }

    /// Suspend the TUI, open an external editor for the given buffer, and
    /// resume the TUI with the edited content. False if nothing was read back.
    fn run_external_editor(
        &mut self,
        terminal: &mut TuiTerminal,
        target: ExternalEditorTarget,
    ) -> TuiResult<bool> {
        let panel = self.input_panel.as_mut();
        let pane_edit = self.item_pane.as_mut().and_then(|pane| pane.edit.as_mut());
        let (buffer, suffix, field) = match target {
            ExternalEditorTarget::Text => (panel.map(|p| &mut p.text), ".txt", "text"),
            ExternalEditorTarget::Pane => {
                let field = match &pane_edit {
                    Some(edit) if edit.field == modes::item_pane::PaneField::Title => "title",
                    _ => "note",
                };
                (pane_edit.map(|e| &mut e.buffer), ".md", field)
            }
        };
        let Some(buffer) = buffer else {
            return Ok(false);
        };

        let editor = std::env::var("VISUAL")
            .or_else(|_| std::env::var("EDITOR"))
            .unwrap_or_else(|_| "vi".to_string());
        let (command, args) = match parse_external_editor_command(&editor) {
            Ok(parts) => parts,
            Err(err) => {
                self.status = err;
                return Ok(false);
            }
        };

        // Write content to a temporary file.
        let mut tmp = tempfile::Builder::new()
            .prefix("aglet-")
            .suffix(suffix)
            .tempfile()
            .map_err(|e| format!("Failed to create temp file: {e}"))?;
        tmp.write_all(buffer.text().as_bytes())
            .map_err(|e| format!("Failed to write temp file: {e}"))?;
        tmp.flush()
            .map_err(|e| format!("Failed to flush temp file: {e}"))?;
        let tmp_path = tmp.path().to_path_buf();

        // Suspend the TUI.
        let _ = execute!(terminal.backend_mut(), DisableBracketedPaste);
        disable_raw_mode()?;
        execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
        terminal.show_cursor()?;

        // Spawn the editor using shell-style parsing so quoted paths/args work.
        let status = std::process::Command::new(&command)
            .args(&args)
            .arg(&tmp_path)
            .status();

        // Resume the TUI regardless of editor outcome.
        enable_raw_mode()?;
        execute!(terminal.backend_mut(), EnterAlternateScreen)?;
        let _ = execute!(terminal.backend_mut(), EnableBracketedPaste);
        TerminalSession::try_apply_preferred_cursor_style(terminal.backend_mut());
        terminal.clear()?;

        let edited = matches!(&status, Ok(exit_status) if exit_status.success());
        self.status = match status {
            Ok(_) if edited => {
                let new_content = std::fs::read_to_string(&tmp_path)
                    .map_err(|e| format!("Failed to read back temp file: {e}"))?;
                // Strip a single trailing newline that editors typically add.
                let new_content = new_content.strip_suffix('\n').unwrap_or(&new_content);
                buffer.set(new_content.to_string());
                format!("Updated {field} from $EDITOR")
            }
            Ok(_) => format!("Editor ({editor}) exited with error; content unchanged"),
            Err(e) => format!("Failed to launch editor '{editor}': {e}"),
        };
        Ok(edited)
    }
}
