use crate::*;

use aglet_core::query::matches_text_search;
use aglet_core::store::DEFAULT_VIEW_NAME;
use aglet_core::workflow::{
    build_ready_queue_view, claimable_item_ids, resolve_workflow_config, READY_QUEUE_VIEW_NAME,
};

fn slot(title: String, items: Vec<Item>, context: SlotContext) -> Slot {
    Slot {
        title,
        items,
        context,
    }
}

pub(crate) fn project_slots(app: &mut App, store: &Store, items: &[Item]) -> TuiResult<Vec<Slot>> {
    let mut slots = Vec::new();
    if app.views.is_empty() {
        let title = "All Items (no views configured)".to_string();
        slots.push(slot(title, items.to_vec(), SlotContext::Unmatched));
        if app.mode == Mode::Normal {
            app.status = "No views configured; showing fallback item list".to_string();
        }
        app.set_active_view_index(0);
    } else {
        app.set_active_view_index(app.view_index);
        let view = app
            .current_view()
            .cloned()
            .ok_or("No active view".to_string())?;
        let reference_date = jiff::Zoned::now().date();
        let view_items = if !view.name.eq_ignore_ascii_case(READY_QUEUE_VIEW_NAME) {
            items.to_vec()
        } else if let Some(workflow) = resolve_workflow_config(store)? {
            let claimable_ids = claimable_item_ids(store, items, workflow)?;
            items
                .iter()
                .filter(|item| claimable_ids.contains(&item.id))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let mut result = resolve_view(&view, &view_items, &app.categories, reference_date);
        if app.effective_hide_dependent_items() {
            let unblocked =
                |items: &mut Vec<Item>| items.retain(|item| !app.is_item_blocked(item.id));
            for section in &mut result.sections {
                unblocked(&mut section.items);
                for subsection in &mut section.subsections {
                    unblocked(&mut subsection.items);
                }
            }
            if let Some(unmatched_items) = &mut result.unmatched {
                unblocked(unmatched_items);
            }
        }

        for section in result.sections {
            let section_index = section.section_index;
            if section.subsections.is_empty() {
                let context = SlotContext::Section { section_index };
                slots.push(slot(section.title, section.items, context));
                continue;
            }
            for subsection in section.subsections {
                let title = format!("{} / {}", section.title, subsection.title);
                let context = SlotContext::GeneratedSection {
                    section_index,
                    on_insert_assign: subsection.on_insert_assign,
                    on_remove_unassign: subsection.on_remove_unassign,
                };
                slots.push(slot(title, subsection.items, context));
            }
        }

        if let Some(unmatched_items) = result.unmatched {
            if should_render_unmatched_lane(&unmatched_items) {
                let title = if view.name.eq_ignore_ascii_case(DEFAULT_VIEW_NAME) {
                    DEFAULT_VIEW_NAME.to_string()
                } else {
                    result
                        .unmatched_label
                        .unwrap_or_else(|| "Unassigned".to_string())
                };
                slots.push(slot(title, unmatched_items, SlotContext::Unmatched));
            }
        }

        if slots.is_empty() {
            let title = "No visible sections".to_string();
            slots.push(slot(title, Vec::new(), SlotContext::Unmatched));
        }
    }

    if app.section_filters.len() != slots.len() {
        app.section_filters = vec![None; slots.len()];
        app.search_buffer.clear();
    }
    if app.slot_sort_keys.len() != slots.len() {
        app.slot_sort_keys = vec![Vec::new(); slots.len()];
    }

    let category_names_lower_ascii: HashMap<CategoryId, String> = app
        .categories
        .iter()
        .map(|category| (category.id, category.name.to_ascii_lowercase()))
        .collect();
    let matches = |item: &Item, needle: &str| {
        matches_text_search(item, needle, Some(&category_names_lower_ascii))
    };

    for (slot_index, slot) in slots.iter_mut().enumerate() {
        // Drop sort keys whose column left the section, then apply the rest.
        let sort_keys: Vec<SlotSortKey> = app.slot_sort_keys[slot_index]
            .iter()
            .filter(|key| app.slot_sort_key_is_valid_for_slot(slot, key))
            .cloned()
            .collect();
        app.sort_slot_items(slot, &sort_keys);
        app.slot_sort_keys[slot_index] = sort_keys;

        let Some(needle) = &app.section_filters[slot_index] else {
            continue;
        };
        match app.search_mode {
            SearchMode::Substring => {
                let needle = needle.to_ascii_lowercase();
                slot.items.retain(|item| matches(item, &needle));
            }
            SearchMode::Fuzzy => {
                let ranked_indices = crate::fuzzy::ranked_indices_with_substring_fallback(
                    &slot.items,
                    needle,
                    |item| item.text.clone(),
                    matches,
                );
                slot.items = ranked_indices
                    .into_iter()
                    .filter_map(|index| slot.items.get(index).cloned())
                    .collect();
            }
        }
    }

    Ok(slots)
}

pub(crate) fn load_views_with_ready_queue(store: &Store) -> TuiResult<Vec<View>> {
    let mut views = store.list_views()?;
    if let Some(workflow) = resolve_workflow_config(store)? {
        let ready_queue_view = build_ready_queue_view(store, workflow)?;
        let insert_at = views
            .iter()
            .position(|view| view.name.eq_ignore_ascii_case(DEFAULT_VIEW_NAME))
            .map_or(0, |index| index + 1);
        views.insert(insert_at, ready_queue_view);
    }
    Ok(views)
}
