use super::*;
use crate::harness::Harness;
use aglet_core::model::{DatebookAnchor, DatebookPeriod};

#[test]
fn view_picker_delete_uses_x_and_removes_selected_view() {
    let store = Store::open_memory().expect("memory store");
    store
        .create_view(&View::new("Keep Me".to_string()))
        .expect("create keep view");
    store
        .create_view(&View::new("Remove Me".to_string()))
        .expect("create remove view");
    let mut h = Harness::with_store(store);
    let position = |h: &Harness, name: &str| {
        h.app
            .views
            .iter()
            .position(|view| view.name == name)
            .expect("view exists")
    };

    h.keys("v");
    assert!(matches!(h.app.mode, Mode::ViewPicker { .. }));
    let steps = position(&h, "Remove Me") - position(&h, "All Items");
    h.keys(&"j ".repeat(steps)).keys("x");
    assert!(matches!(h.app.mode, Mode::ViewDeleteConfirm { .. }));
    h.keys("y");
    assert!(matches!(h.app.mode, Mode::ViewPicker { .. }));
    let names: Vec<String> = h
        .store
        .list_views()
        .expect("list views")
        .into_iter()
        .map(|view| view.name)
        .collect();
    assert!(!names.contains(&"Remove Me".to_string()), "{names:?}");
    assert!(names.contains(&"Keep Me".to_string()), "{names:?}");

    // 'd' is no longer a separate datebook-creation shortcut.
    h.keys("d");
    assert!(matches!(h.app.mode, Mode::ViewPicker { .. }));
    assert!(h
        .app
        .status
        .contains("Use n:new, then set View type to Datebook"));
    assert_eq!(h.store.list_views().expect("list views").len(), names.len());
}

#[test]
fn view_picker_reopens_on_the_same_row_after_rename_or_edit_is_canceled() {
    let store = Store::open_memory().expect("memory store");
    for name in ["Alpha", "Bravo", "Charlie"] {
        store
            .create_view(&View::new(name.to_string()))
            .expect("create view");
    }
    let mut h = Harness::with_store(store);
    let rows = h.app.views.len();
    h.keys("v").press_until("j", rows, |app| match app.mode {
        Mode::ViewPicker { index } => app.views[index].name == "Bravo",
        _ => false,
    });
    let on_bravo = h.app.mode.clone();

    h.keys("r");
    assert_eq!(h.app.mode, Mode::InputPanel, "status: {}", h.app.status);
    h.keys("<Esc>");
    assert_eq!(h.app.mode, on_bravo, "status: {}", h.app.status);

    h.keys("e");
    assert_eq!(h.app.mode, Mode::ViewEdit, "status: {}", h.app.status);
    h.keys("<Esc>");
    assert_eq!(h.app.mode, on_bravo, "status: {}", h.app.status);

    h.keys("x <Esc>");
    assert_eq!(h.app.mode, on_bravo, "status: {}", h.app.status);
}

#[test]
fn all_items_can_be_cloned() {
    let mut h = Harness::with_store(Store::open_memory().expect("memory store"));
    h.keys("v c").type_text("Everything").keys("<Enter>");
    let views = h.store.list_views().expect("list views");
    assert!(views.iter().any(|view| view.name == "Everything"));
}

#[test]
fn slash_finds_a_category_in_the_view_editor_picker() {
    let store = Store::open_memory().expect("memory store");
    for name in ["Alpha", "Beta", "Goals"] {
        store
            .create_category(&Category::new(name.to_string()))
            .expect("create category");
    }
    let mut h = Harness::with_store(store);
    h.keys("v n").type_text("Plan").keys("<Enter> <Tab> f /");
    // j and k are text here.
    h.type_text("goa");
    let screen = h.screen();
    assert!(
        screen.contains("Goals") && !screen.contains("Beta"),
        "{screen}"
    );
    h.keys("<Enter> <Space> <Enter> S");
    let goals = h.app.category_rows.iter().find(|r| r.name == "Goals");
    let section = &h.app.current_view().expect("view").sections[0];
    assert_eq!(section.title, "Goals");
    assert_eq!(
        section.criteria.and_category_ids().collect::<Vec<_>>(),
        vec![goals.expect("Goals").id]
    );
}

#[test]
fn an_unchanged_datebook_anchor_follows_the_period() {
    let mut h = Harness::new();
    // Week, Month, Quarter, Year, Day.
    h.keys("v n")
        .type_text("Day log")
        .keys("<Tab> <Space> <Tab>");
    h.keys("<Enter> <Enter> <Enter> <Enter> S");
    let view = h.app.current_view().expect("view");
    let config = view.datebook_config.clone().expect("datebook");
    assert_eq!(config.period, DatebookPeriod::Day);
    assert_eq!(config.anchor, DatebookAnchor::Today);
}
