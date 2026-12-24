use super::item_edit::{fixture, Fixture};
use super::*;
use crate::harness::Harness;

#[test]
fn item_assign_input_renders_inside_popup_not_footer() {
    let store = Store::open_memory().expect("memory store");
    store
        .create_category(&Category::new("Alpha".to_string()))
        .expect("create category");
    store
        .create_item(&Item::new("Ride".to_string()))
        .expect("create item");
    let mut h = Harness::with_store(store);
    h.size(110, 30).keys("<Space> a / moto");
    assert_eq!(
        h.app.mode,
        Mode::ItemAssignInput,
        "status: {}",
        h.app.status
    );

    let screen = h.screen();
    let lines: Vec<&str> = screen.lines().collect();
    let (popup_lines, footer_lines) = lines.split_at(lines.len() - 4);
    assert!(
        popup_lines.iter().any(|line| line.contains("moto")),
        "typed query should render inside the assign popup: {screen}"
    );
    assert!(
        popup_lines.iter().any(|line| line.contains("> Category")),
        "popup should show a focused category input block: {screen}"
    );
    assert!(
        !footer_lines.iter().any(|line| line.contains("moto")),
        "footer should keep hints, not the typed query: {footer_lines:?}"
    );

    let popup_area = crate::centered_rect(88, 72, Rect::new(0, 0, 110, 30));
    let cursor = h
        .app
        .item_assign_input_cursor_position(popup_area)
        .expect("cursor should be positioned in the popup input");
    assert!(
        cursor.0 > popup_area.x
            && cursor.0 < popup_area.x + popup_area.width
            && cursor.1 > popup_area.y
            && cursor.1 < popup_area.y + popup_area.height,
        "cursor {cursor:?} should sit inside the popup {popup_area:?}"
    );
}

/// The picker for several items: typing a name finds it, without a key first.
#[test]
fn typing_in_the_batch_picker_finds_a_category() {
    let mut f = super::item_edit::fixture();
    let other = Item::new("Rent a ladder".to_string());
    f.h.store.create_item(&other).expect("create item");
    f.h.refresh();
    f.h.keys("<Space> j <Space> a")
        .type_text("Normal")
        .keys("<Enter> <Enter>");
    assert_eq!(f.h.app.mode, Mode::Normal, "{}", f.h.app.status);
    for id in [f.item().id, other.id] {
        let item = f.h.store.get_item(id).expect("item");
        assert!(item.assignments.contains_key(&f.normal), "{}", item.text);
    }
}

#[test]
fn a_batch_category_change_is_one_undo_step() {
    let mut f = fixture();
    f.h.keys("n").type_text("Paint fence").keys("<Enter>");
    let fence = f.h.app.selected_item_id().expect("selected");
    let gutter = f.item().id;
    f.h.app.selected_item_ids = HashSet::from([gutter, fence]);
    let has = |f: &Fixture, item_id, category| {
        let item = f.h.store.get_item(item_id).expect("load");
        item.assignments.contains_key(&category)
    };
    f.h.keys("a n o r m a l <Enter>");
    assert!(has(&f, gutter, f.normal) && has(&f, fence, f.normal));
    assert!(!has(&f, gutter, f.high), "Normal replaces High");

    f.h.keys("<Esc> <C-z>");
    assert!(!has(&f, gutter, f.normal) && !has(&f, fence, f.normal));
    assert!(has(&f, gutter, f.high), "undo brings High back");
    f.h.press(KeyEvent::new(KeyCode::Char('Z'), KeyModifiers::CONTROL));
    assert!(has(&f, gutter, f.normal) && has(&f, fence, f.normal));
}
