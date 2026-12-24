use super::*;
use crate::harness::Harness;
use aglet_core::classification::{CandidateAssignment, SuggestionStatus};
use aglet_core::model::CategoryValue;

const CLEAR_DATE: &str = "<Backspace> <Backspace> <Backspace> <Backspace> <Backspace> \
     <Backspace> <Backspace> <Backspace> <Backspace> <Backspace>";

pub(super) struct Fixture {
    pub(super) h: Harness,
    item_id: ItemId,
    pub(super) high: CategoryId,
    pub(super) normal: CategoryId,
    pub(super) cost: CategoryId,
}

/// One item dated 2026-12-25, High under the exclusive Priority, Cost = 250.
pub(super) fn fixture() -> Fixture {
    let store = Store::open_memory().expect("memory store");
    let mut priority = Category::new("Priority".to_string());
    priority.is_exclusive = true;
    let mut high = Category::new("High".to_string());
    high.parent = Some(priority.id);
    let mut normal = Category::new("Normal".to_string());
    normal.parent = Some(priority.id);
    let mut cost = Category::new("Cost".to_string());
    cost.value_kind = CategoryValueKind::Numeric;
    for category in [&priority, &high, &normal, &cost] {
        store.create_category(category).expect("create category");
    }
    let item = Item::new("Fix gutter".to_string());
    {
        let classifier = SubstringClassifier;
        let aglet = Aglet::new(&store, &classifier);
        aglet.create_item(&item).expect("create item");
        let date = "2026-12-25T00:00".parse().expect("date");
        aglet
            .set_item_when_date(item.id, Some(date), None)
            .expect("set when");
        aglet
            .assign_item_manual(item.id, high.id, None)
            .expect("assign High");
        aglet
            .assign_item_numeric_manual(item.id, cost.id, 250.into(), None)
            .expect("assign Cost");
    }
    Fixture {
        h: Harness::with_store(store),
        item_id: item.id,
        high: high.id,
        normal: normal.id,
        cost: cost.id,
    }
}

impl Fixture {
    pub(super) fn item(&self) -> Item {
        self.h.store.get_item(self.item_id).expect("load item")
    }

    pub(super) fn when(&self) -> Option<String> {
        self.item().when_date.map(|date| date.date().to_string())
    }
}

#[test]
fn a_recurrence_landing_on_the_same_date_is_saved() {
    let mut f = fixture();
    let daily = App::parse_when_datetime_input("daily").expect("parse daily");
    let (today, _) = daily.expect("daily has a date");
    {
        let classifier = SubstringClassifier;
        Aglet::new(&f.h.store, &classifier)
            .set_item_when_date(f.item_id, Some(today), None)
            .expect("set when");
    }
    f.h.refresh().keys("w daily <Enter>");
    assert!(f.item().recurrence_rule.is_some());
}

#[test]
fn undo_keeps_changes_made_elsewhere_since_the_edit() {
    let mut f = fixture();
    let claimed = Category::new("Claimed".to_string());
    f.h.store.create_category(&claimed).expect("create Claimed");
    f.h.refresh().keys("e X <Enter>");
    {
        let classifier = SubstringClassifier;
        Aglet::new(&f.h.store, &classifier)
            .assign_item_manual(f.item_id, claimed.id, None)
            .expect("claim from another process");
    }
    f.h.keys("<C-z>");
    let item = f.item();
    assert_eq!(item.text, "Fix gutter");
    assert!(item.assignments.contains_key(&claimed.id));
}

#[test]
fn undo_returns_a_rejected_suggestion_to_review() {
    let mut f = fixture();
    let suggestion = ClassificationSuggestion {
        id: uuid::Uuid::new_v4(),
        item_id: f.item_id,
        assignment: CandidateAssignment::Category(f.normal),
        provider_id: "test".to_string(),
        model: None,
        confidence: None,
        rationale: None,
        status: SuggestionStatus::Pending,
        context_hash: "ctx".to_string(),
        item_revision_hash: "rev".to_string(),
        created_at: Timestamp::now(),
        decided_at: None,
    };
    f.h.store
        .upsert_suggestion(&suggestion)
        .expect("queue suggestion");
    let status = |f: &Fixture| {
        f.h.store
            .get_classification_suggestion(suggestion.id)
            .expect("load suggestion")
            .expect("suggestion exists")
            .status
    };

    f.h.refresh().keys("C <Space> <Enter>");
    assert_eq!(status(&f), SuggestionStatus::Rejected, "{}", f.h.app.status);
    let vetoes = |f: &Fixture| f.h.store.get_vetoes_for_item(f.item_id).expect("vetoes");
    assert!(vetoes(&f).contains(&f.normal));

    f.h.keys("<C-z>");
    assert_eq!(status(&f), SuggestionStatus::Pending);
    assert!(vetoes(&f).is_empty());
}

/// Ctrl-Z must reverse the board edit itself, not whatever came before it.
#[test]
fn edits_on_the_board_are_undoable() {
    let mut f = fixture();
    let mut view = View::new("Board".to_string());
    let priority = f.h.app.category_by_id(f.high).unwrap().parent.unwrap();
    let when = f.h.app.categories.iter().find(|c| c.name == "When");
    let columns = [
        (ColumnKind::When, when.unwrap().id),
        (ColumnKind::Standard, priority),
    ]
    .map(|(kind, heading)| Column {
        kind,
        heading,
        width: 12,
        summary_fn: None,
    });
    let section = |title: &str, id| Section {
        title: title.to_string(),
        columns: columns.to_vec(),
        criteria: {
            let mut query = Query::default();
            query.set_criterion(CriterionMode::And, id);
            query
        },
        on_insert_assign: HashSet::from([id]),
        on_remove_unassign: HashSet::from([id]),
        ..Section::default()
    };
    view.sections = vec![section("Urgent", f.high), section("Later", f.normal)];
    f.h.store.create_view(&view).expect("view");
    f.h.refresh().view("Board");

    f.h.keys("l <Enter>")
        .keys(CLEAR_DATE)
        .keys("2027-01-15 <Enter>");
    assert_eq!(f.when().as_deref(), Some("2027-01-15"));
    f.h.keys("<C-z>");
    assert_eq!(f.when().as_deref(), Some("2026-12-25"));

    let has = |f: &Fixture, id| f.item().assignments.contains_key(&id);
    f.h.keys("l <Enter>").type_text("Normal").keys("<Enter>");
    assert!(has(&f, f.normal) && !has(&f, f.high), "{}", f.h.app.status);
    f.h.keys("<C-z>");
    assert!(has(&f, f.high) && !has(&f, f.normal));

    f.h.keys("]");
    assert!(has(&f, f.normal) && !has(&f, f.high), "{}", f.h.app.status);
    f.h.keys("<C-z>");
    assert!(has(&f, f.high) && !has(&f, f.normal));
}

/// A harness over items with these titles, the first one under the cursor.
fn harness_with(titles: &[&str]) -> Harness {
    let mut h = Harness::new();
    for title in titles {
        h.keys("n").type_text(title).keys("<Enter>");
    }
    h.keys("g g");
    h
}

fn items(h: &Harness) -> Vec<Item> {
    h.store.list_items().expect("list items")
}

#[test]
fn undoing_done_takes_back_the_next_occurrence() {
    let mut h = harness_with(&["Water plants every monday"]);
    h.keys("d");
    assert_eq!(items(&h).len(), 2);
    h.keys("<C-z>");
    assert_eq!(items(&h).len(), 1);
    assert!(!items(&h)[0].is_done);

    h.keys("<C-y>");
    assert!(h.screen().contains("Redid mark done"), "{}", h.screen());
    assert_eq!(items(&h).len(), 2);
    h.keys("<C-z>");
    assert_eq!(items(&h).len(), 1);
}

#[test]
fn undoing_done_keeps_a_next_occurrence_that_was_changed_since() {
    let mut h = harness_with(&["Water plants every monday"]);
    h.keys("d");
    let mut next = items(&h).into_iter().find(|item| !item.is_done).unwrap();
    next.note = Some("Use the new can".to_string());
    h.store.update_item(&next).expect("edit it elsewhere");

    h.refresh().keys("<C-z>");
    assert_eq!(items(&h).len(), 2);
    h.keys("<C-y>");
    assert_eq!(items(&h).len(), 2);
}

#[test]
fn done_acts_on_the_one_selected_item_not_the_one_under_the_cursor() {
    let mut h = harness_with(&["Paint the porch", "Fix the gutter"]);
    let selected = h.app.selected_item_id().expect("an item");
    h.keys("<Space> j");
    assert_ne!(h.app.selected_item_id(), Some(selected));
    h.keys("d");
    for item in items(&h) {
        assert_eq!(item.is_done, item.id == selected, "{}", item.text);
    }
}

/// A board with one undated item and the columns named, in order.
fn date_board(columns: &[&str]) -> (Harness, ItemId) {
    let store = Store::open_memory().expect("memory store");
    let mut due = Category::new("Due".to_string());
    due.value_kind = CategoryValueKind::Date;
    store.create_category(&due).expect("create Due");
    let categories = store.get_hierarchy().expect("categories");
    let mut view = View::new("Board".to_string());
    view.sections.push(Section {
        title: "All".to_string(),
        columns: columns
            .iter()
            .map(|name| Column {
                kind: ColumnKind::for_heading(name),
                heading: categories.iter().find(|c| c.name == *name).unwrap().id,
                width: Column::DEFAULT_WIDTH,
                summary_fn: None,
            })
            .collect(),
        ..Section::default()
    });
    store.create_view(&view).expect("create view");
    let item = Item::new("Write the report".to_string());
    Aglet::new(&store, &SubstringClassifier)
        .create_item(&item)
        .expect("create item");
    let mut h = Harness::with_store(store);
    h.view("Board");
    (h, item.id)
}

/// The item's date under Due.
fn due(h: &Harness, item_id: ItemId) -> Option<String> {
    let item = h.store.get_item(item_id).expect("load item");
    let date = item.assignments.values().find_map(|a| a.date_value)?;
    Some(date.date().to_string())
}

#[test]
fn a_date_column_sets_changes_and_clears_a_date_and_undoes_each() {
    let (mut h, id) = date_board(&["Due"]);
    h.keys("<Right> <Enter>");
    assert!(h.screen().contains("Edit Due"), "{}", h.screen());
    h.type_text("every friday").keys("<Enter>");
    assert!(
        h.screen().contains("Only When can repeat"),
        "{}",
        h.screen()
    );
    h.keys("<C-u>").type_text("2027-01-08").keys("<Enter>");
    assert_eq!(due(&h, id).as_deref(), Some("2027-01-08"));
    assert!(h.screen().contains("2027-01-08"), "{}", h.screen());

    h.keys("<Enter> <C-u>")
        .type_text("2027-01-15")
        .keys("<Enter>");
    assert_eq!(due(&h, id).as_deref(), Some("2027-01-15"));
    h.keys("<Enter> <C-u> <Enter>");
    assert_eq!(due(&h, id), None);

    for expected in [Some("2027-01-15"), Some("2027-01-08"), None] {
        h.keys("<C-z>");
        assert_eq!(due(&h, id).as_deref(), expected);
    }
    for expected in [Some("2027-01-08"), Some("2027-01-15"), None] {
        h.keys("<C-y>");
        assert_eq!(due(&h, id).as_deref(), expected);
    }
}

#[test]
fn the_item_view_sets_a_date_by_category_name() {
    let (mut h, id) = date_board(&[]);
    // Enter on the bare name asks for the date.
    h.keys("a").type_text("due").keys("<Enter>");
    assert!(h.screen().contains("Type a date for Due"), "{}", h.screen());
    h.type_text("jan 8, 2027").keys("<Enter>");
    assert_eq!(due(&h, id).as_deref(), Some("2027-01-08"));
    assert!(
        h.screen().contains("Due set to 2027-01-08"),
        "{}",
        h.screen()
    );
}

#[test]
fn a_condition_on_a_date_category_follows_the_date() {
    let (mut h, id) = date_board(&["Due"]);
    let late = Category::new("Late".to_string());
    h.store.create_category(&late).expect("create Late");
    h.app.refresh(&h.store).expect("refresh");

    // Conditions, add a date condition, then Source: When, Entry, Done, Due.
    h.keys("c / ").type_text("Late").keys("<Enter>");
    h.keys("<Tab> <Tab> <Enter> d l l l");
    assert!(
        h.screen().contains("Due before today -> Late"),
        "{}",
        h.screen()
    );
    h.keys("<Enter>");
    assert!(
        h.screen().contains("[Date] Due before today"),
        "{}",
        h.screen()
    );
    h.keys("<Esc> <Esc> <Esc> <Esc>");

    let is_late = |h: &Harness| {
        let item = h.store.get_item(id).expect("load item");
        item.assignments.contains_key(&late.id)
    };
    h.keys("<Right> <Enter>")
        .type_text("2020-01-08")
        .keys("<Enter>");
    assert!(is_late(&h), "{}", h.screen());
    h.keys("<C-z>");
    assert!(!is_late(&h));
}

#[test]
fn entry_and_done_columns_show_their_day_and_cannot_be_edited() {
    let (mut h, id) = date_board(&["Entry", "Done"]);
    let today = jiff::Zoned::now().date().to_string();
    assert_eq!(h.screen().matches(&today).count(), 1, "{}", h.screen());
    h.keys("<Right> <Enter>");
    assert!(h.screen().contains("It cannot change"), "{}", h.screen());
    h.keys("s");
    assert!(h.screen().contains("Entry asc"), "{}", h.screen());

    Aglet::new(&h.store, &SubstringClassifier)
        .mark_item_done(id)
        .expect("mark done");
    let store = &h.store;
    h.app.refresh(store).expect("refresh");
    assert_eq!(h.screen().matches(&today).count(), 2, "{}", h.screen());
}

#[test]
fn undoing_a_delete_keeps_the_date_under_a_category() {
    let store = Store::open_memory().expect("memory store");
    let mut due = Category::new("Due".to_string());
    due.value_kind = CategoryValueKind::Date;
    store.create_category(&due).expect("create Due");
    let mut view = View::new("Board".to_string());
    view.sections.push(Section {
        title: "All".to_string(),
        columns: vec![Column {
            kind: ColumnKind::Standard,
            heading: due.id,
            width: Column::DEFAULT_WIDTH,
            summary_fn: None,
        }],
        ..Section::default()
    });
    store.create_view(&view).expect("create view");
    let item = Item::new("Write the report".to_string());
    store.create_item(&item).expect("create item");
    let friday = "2027-01-08T00:00".parse().expect("date");
    Aglet::new(&store, &SubstringClassifier)
        .assign_item_value_manual(item.id, due.id, CategoryValue::Date(friday), None)
        .expect("set Due");

    let mut h = Harness::with_store(store);
    h.view("Board");
    assert!(h.screen().contains("2027-01-08"), "{}", h.screen());
    h.keys("x y");
    assert!(!h.screen().contains("Write the report"), "{}", h.screen());
    h.keys("<C-z>");
    assert!(h.screen().contains("2027-01-08"), "{}", h.screen());
}

#[test]
fn undoing_done_puts_back_the_claim_and_the_links_it_removed() {
    let mut h = harness_with(&["Buy paint", "Paint the wall"]);
    let id = |h: &Harness, text: &str| items(h).iter().find(|i| i.text == text).unwrap().id;
    let (paint, wall) = (id(&h, "Buy paint"), id(&h, "Paint the wall"));
    let ready = Category::new("Ready".to_string());
    let doing = Category::new("Doing".to_string());
    h.store.create_category(&ready).expect("create Ready");
    h.store.create_category(&doing).expect("create Doing");
    h.store
        .set_workflow_config(&aglet_core::workflow::WorkflowConfig {
            ready_category_id: Some(ready.id),
            claim_category_id: Some(doing.id),
        })
        .expect("workflow");
    {
        let aglet = Aglet::new(&h.store, &SubstringClassifier);
        aglet.assign_item_manual(paint, ready.id, None).unwrap();
        aglet.claim_item_workflow(paint).unwrap();
        aglet.link_items_depends_on(wall, paint).unwrap();
    }
    let state = |h: &Harness| {
        let item = h.store.get_item(paint).unwrap();
        let links = h.store.list_item_links_for_item(paint).unwrap();
        (item.is_done, item.assignments, links)
    };
    h.refresh();
    h.app.set_item_selection_by_id(paint);
    let before = state(&h);
    h.keys("d y");
    let after = state(&h);
    assert!(after.0 && after.2.is_empty() && !after.1.contains_key(&doing.id));

    h.keys("<C-z>");
    assert_eq!(state(&h), before);
    h.keys("<C-y>");
    assert_eq!(state(&h), after);
    h.keys("<C-z>");
    assert_eq!(state(&h), before);
}
