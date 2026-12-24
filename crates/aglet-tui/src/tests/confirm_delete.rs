use super::*;
use crate::harness::Harness;

#[test]
fn confirm_delete_popup_names_single_item() {
    let store = Store::open_memory().expect("memory store");
    store
        .create_item(&Item::new("Wash DRZ".to_string()))
        .expect("create item");
    let mut h = Harness::with_store(store);
    h.size(110, 28).keys("x");
    assert!(
        matches!(h.app.mode, Mode::ConfirmDelete(_)),
        "status: {}",
        h.app.status
    );

    let screen = h.screen();
    assert!(
        screen.contains("Delete \"Wash DRZ\"?"),
        "confirm popup should quote the item title: {screen}"
    );
    assert!(
        screen.contains("restorable via 'aglet deleted'"),
        "confirm popup should note recoverability: {screen}"
    );
    assert!(
        screen.contains("y:confirm"),
        "confirm popup should show keys: {screen}"
    );
}

#[test]
fn n_cancels_a_delete_and_undo_brings_back_everything() {
    let mut h = Harness::with_store(Store::open_memory().expect("memory store"));
    for title in ["Buy paint every monday", "Paint the wall"] {
        h.keys("n").type_text(title).keys("<Enter>");
    }
    let state = |h: &Harness| {
        let mut items = h.store.list_items().expect("items");
        items.sort_by_key(|item| item.id);
        let links = h.store.list_item_links_for_item(items[0].id).unwrap();
        let kept = |item: Item| (item.text, item.created_at, item.recurrence_rule);
        (items.into_iter().map(kept).collect::<Vec<_>>(), links)
    };
    let items = h.store.list_items().expect("items");
    Aglet::new(&h.store, &SubstringClassifier)
        .link_items_related(items[0].id, items[1].id)
        .expect("link");
    let before = state(&h);
    h.refresh().keys("x n");
    assert!(matches!(h.app.mode, Mode::Normal));
    assert_eq!(state(&h), before);

    h.keys("x y <C-z>");
    assert_eq!(state(&h), before);
    // Both at once, then back one by one.
    h.keys("g g <Space> j <Space> x y");
    assert!(h.store.list_items().expect("items").is_empty());
    h.keys("<C-z> <C-z>");
    assert_eq!(state(&h), before);
}
