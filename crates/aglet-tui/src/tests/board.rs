use super::*;
use crate::harness::Harness;
use aglet_core::model::{DatebookConfig, DatebookInterval, DatebookPeriod};

/// A store with a "Board" view: one section with one column headed by
/// `heading`.
fn board_store(heading: &Category) -> Store {
    let store = Store::open_memory().expect("memory store");
    store.create_category(heading).expect("create heading");
    let mut view = View::new("Board".to_string());
    view.sections.push(Section {
        title: "Main".to_string(),
        criteria: Query::default(),
        columns: vec![Column {
            kind: ColumnKind::Standard,
            heading: heading.id,
            width: 12,
            summary_fn: None,
        }],
        item_column_index: 0,
        on_insert_assign: std::collections::HashSet::new(),
        on_remove_unassign: std::collections::HashSet::new(),
        show_children: false,
        board_display_mode_override: None,
        sort: Vec::new(),
    });
    store.create_view(&view).expect("create board view");
    store
}

#[test]
fn board_sorting_childless_category_column_puts_assigned_items_first() {
    let urgent = Category::new("Urgent".to_string());
    let store = board_store(&urgent);
    let alpha = Item::new("Alpha".to_string());
    store.create_item(&alpha).expect("create alpha");
    store
        .create_item(&Item::new("Bravo".to_string()))
        .expect("create bravo");
    let classifier = SubstringClassifier;
    Aglet::new(&store, &classifier)
        .assign_item_manual(alpha.id, urgent.id, Some("test:assign".to_string()))
        .expect("assign alpha urgent");

    let mut h = Harness::with_store(store);
    h.view("Board");
    assert_eq!(h.slot_items(), ["Bravo", "Alpha"]);

    h.keys("l s");
    assert_eq!(h.slot_items(), ["Alpha", "Bravo"]);
}

/// A category under `parent`.
fn create_child(store: &Store, parent: &Category, name: &str) -> Category {
    let mut child = Category::new(name.to_string());
    child.parent = Some(parent.id);
    store.create_category(&child).expect("create child");
    child
}

fn numeric_category(name: &str) -> Category {
    let mut category = Category::new(name.to_string());
    category.value_kind = CategoryValueKind::Numeric;
    category
}

#[test]
fn a_sort_is_saved_with_its_section_and_follows_the_order_of_an_exclusive_category() {
    let mut priority = Category::new("Priority".to_string());
    priority.is_exclusive = true;
    let store = board_store(&priority);
    let classifier = SubstringClassifier;
    let aglet = Aglet::new(&store, &classifier);
    let names = ["Vital", "Important", "Some value"];
    let children = names.map(|name| create_child(&store, &priority, name));
    for child in children.iter().rev() {
        let item = Item::new(format!("{} item", child.name));
        store.create_item(&item).expect("create item");
        aglet
            .assign_item_manual(item.id, child.id, None)
            .expect("assign");
    }
    let sorted = ["Vital item", "Important item", "Some value item"];

    let mut h = Harness::with_store(store);
    h.view("Board").keys("l s");
    assert_eq!(h.slot_items(), sorted);
    h.keys("g a , .").view("Board");
    assert_eq!(h.slot_items(), sorted);

    // A sort by a column goes away with the column.
    h.keys("l").keys("- y");
    assert!(h.app.current_view().expect("view").sections[0]
        .sort
        .is_empty());
}

#[test]
fn a_datebook_has_the_same_columns_totals_and_sort_in_every_interval() {
    let cost = numeric_category("Cost");
    let store = Store::open_memory().expect("memory store");
    store.create_category(&cost).expect("create cost");
    let classifier = SubstringClassifier;
    let aglet = Aglet::new(&store, &classifier);
    let mut view = View::new("Budget".to_string());
    view.datebook_config = Some(DatebookConfig {
        period: DatebookPeriod::Week,
        interval: DatebookInterval::Daily,
        ..DatebookConfig::default()
    });
    store.create_view(&view).expect("create view");
    let today = jiff::Zoned::now().date();
    let start = aglet_core::query::resolve_view(&view, &[], &[], today);
    assert_eq!(start.sections.len(), 7);
    let days = aglet_core::query::generate_datebook_sections(
        view.datebook_config.as_ref().expect("config"),
        today,
    );
    for (text, day, value) in [
        ("Paper", 0, 20),
        ("Ink", 0, 5),
        ("Desk", 3, 300),
        ("Lamp", 3, 40),
    ] {
        let mut item = Item::new(text.to_string());
        item.when_date = Some(days[day].range_start);
        store.create_item(&item).expect("create item");
        aglet
            .assign_item_numeric_manual(item.id, cost.id, rust_decimal::Decimal::from(value), None)
            .expect("set cost");
    }

    let mut h = Harness::with_store(store);
    h.view("Budget");
    h.app.slot_index = 0;
    h.keys("+").type_text("Cost").keys("<Enter> F s");
    assert_eq!(h.slot_items(), ["Ink", "Paper"]);
    let screen = h.screen();
    assert!(
        screen.contains("sum=25") && screen.contains("sum=340"),
        "{screen}"
    );
    h.app.slot_index = 3;
    assert_eq!(h.slot_items(), ["Lamp", "Desk"]);

    // Editing a value works in any interval.
    h.keys("<Enter> <C-u>").type_text("60").keys("<Enter>");
    let screen = h.screen();
    assert!(screen.contains("sum=360"), "{screen}");
}

#[test]
fn an_empty_category_can_be_a_column_and_gets_its_first_child_from_a_cell() {
    let store = board_store(&numeric_category("Cost"));
    store
        .create_category(&Category::new("Contacts".to_string()))
        .expect("create contacts");
    store
        .create_item(&Item::new("Call about the lease".to_string()))
        .expect("create item");

    let mut h = Harness::with_store(store);
    h.view("Board").keys("+").type_text("contacts");
    h.keys("<Enter> <Enter>").type_text("Fred").keys("<Enter>");

    let screen = h.screen();
    assert!(
        screen.contains("Contacts") && screen.contains("Fred"),
        "{screen}"
    );
    let categories = h.store.get_hierarchy().expect("categories");
    let find = |name: &str| {
        categories
            .iter()
            .find(|c| c.name == name)
            .expect("category")
    };
    assert_eq!(find("Fred").parent, Some(find("Contacts").id));
}

#[test]
fn a_column_keeps_the_width_typed_for_it() {
    let store = board_store(&numeric_category("Cost"));
    store
        .create_item(&Item::new("Desk".to_string()))
        .expect("create item");
    let mut h = Harness::with_store(store);
    h.view("Board").keys("l W").type_text("3").keys("<Enter>");
    assert!(h.app.status.contains("Invalid width"), "{}", h.app.status);
    h.keys("<C-u>").type_text("20").keys("<Enter>");
    let width = |h: &Harness| h.app.current_view().expect("view").sections[0].columns[0].width;
    assert_eq!(width(&h), 20);

    let drawn = |h: &Harness| {
        let columns = &h.app.current_view().expect("view").sections[0].columns;
        compute_board_layout(columns, &h.app.categories, &HashMap::new(), 120).columns[0].width
    };
    assert_eq!(drawn(&h), 20);
    // Nothing typed goes back to sharing the free space.
    h.keys("W <C-u> <Enter>");
    assert_eq!(width(&h), Column::DEFAULT_WIDTH);
    assert!(drawn(&h) > 20);
}
