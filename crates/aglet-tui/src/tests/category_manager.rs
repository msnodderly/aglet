use super::*;
use crate::harness::Harness;
use aglet_core::model::{Condition, CriterionMode};

#[test]
fn category_manager_condition_edit_add_and_save() {
    let store = Store::open_memory().expect("memory store");
    let urgent = Category::new("Urgent".to_string());
    let escalated = Category::new("Escalated".to_string());
    for category in [
        &urgent,
        &Category::new("Project Alpha".to_string()),
        &escalated,
    ] {
        store.create_category(category).expect("create category");
    }
    let mut h = Harness::with_store(store);

    h.keys("c");
    let rows = h.app.category_rows.len();
    h.press_until("<Down>", rows, |app| {
        app.selected_category_row()
            .is_some_and(|row| row.name == "Escalated")
    });
    // Details, then also-match, then conditions; Enter opens the list.
    h.keys("<Tab> <Tab> <Tab> <Enter>");
    let edit = h
        .app
        .category_manager_condition_edit()
        .expect("condition list open");
    assert!(!edit.picker_open);

    h.keys("a");
    assert!(h.app.category_manager_condition_edit().unwrap().picker_open);
    h.press_until("j", rows, |app| {
        app.category_manager_condition_edit()
            .and_then(|edit| app.category_rows.get(edit.picker_index))
            .is_some_and(|row| row.name == "Urgent")
    });
    h.keys("<Space>");
    let edit = h.app.category_manager_condition_edit().unwrap();
    assert_eq!(
        edit.draft_query.mode_for(urgent.id),
        Some(CriterionMode::And)
    );

    h.keys("<Enter>");
    let saved = h.store.get_category(escalated.id).expect("load");
    match saved.conditions.as_slice() {
        [Condition::Profile { criteria }] => {
            assert_eq!(criteria.and_category_ids().collect::<Vec<_>>(), [urgent.id]);
        }
        other => panic!("expected one Profile condition, got {other:?}"),
    }
    assert!(!h.app.category_manager_condition_edit().unwrap().picker_open);

    h.keys("<Esc>");
    assert!(h.app.category_manager_condition_edit().is_none());
}

#[test]
fn a_date_category_shows_only_the_settings_it_has() {
    let store = Store::open_memory().expect("memory store");
    let mut due = Category::new("Due".to_string());
    due.value_kind = CategoryValueKind::Date;
    store.create_category(&due).expect("create Due");
    let mut h = Harness::with_store(store);
    h.keys("c");
    let rows = h.app.category_rows.len();
    h.press_until("<Down>", rows, |app| {
        app.selected_category_row()
            .is_some_and(|row| row.name == "Due")
    });
    let screen = h.screen();
    assert!(screen.contains("[x] Actionable"), "{screen}");
    assert!(screen.contains("Actions"), "{screen}");
    for absent in ["Auto-match", "Semantic Match", "Exclusive", "Conditions ["] {
        assert!(!screen.contains(absent), "{absent}: {screen}");
    }
    h.keys("i");
    assert!(h.screen().contains("not applicable to date categories"));
    h.keys("<Tab> <Space>");
    assert!(!h.store.get_category(due.id).expect("Due").is_actionable);
    h.keys("<Tab> <Enter>");
    assert!(h.app.category_manager_action_edit().is_some());
}

#[test]
fn a_new_category_the_filter_would_hide_clears_the_filter() {
    let store = Store::open_memory().expect("memory store");
    for name in ["Visit", "Report"] {
        store
            .create_category(&Category::new(name.to_string()))
            .expect("create category");
    }
    let mut h = Harness::with_store(store);
    h.keys("c /").type_text("Vis").keys("<Enter> <Esc> n");
    h.type_text("Goal").keys("<Enter>");
    let row = h.app.selected_category_row().expect("selected row");
    assert_eq!(row.name, "Goal");
    let screen = h.screen();
    assert!(screen.contains("> Goal"), "{screen}");
    assert!(screen.contains("  Report"), "{screen}");
}

#[test]
fn the_filter_selects_the_category_with_that_exact_name() {
    let store = Store::open_memory().expect("memory store");
    for name in ["Report", "Routine Tasks", "Routine"] {
        store
            .create_category(&Category::new(name.to_string()))
            .expect("create category");
    }
    let mut h = Harness::with_store(store);
    h.keys("c /").type_text("routine").keys("<Enter>");
    assert_eq!(h.app.selected_category_row().unwrap().name, "Routine");
}
