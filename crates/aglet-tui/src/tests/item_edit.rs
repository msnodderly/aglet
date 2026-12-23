use super::*;
use crate::harness::Harness;
use aglet_core::classification::{CandidateAssignment, SuggestionStatus};

const CLEAR_DATE: &str = "<Backspace> <Backspace> <Backspace> <Backspace> <Backspace> \
     <Backspace> <Backspace> <Backspace> <Backspace> <Backspace>";

struct Fixture {
    h: Harness,
    item_id: ItemId,
    high: CategoryId,
    normal: CategoryId,
    cost: CategoryId,
}

/// One item dated 2026-12-25, High under the exclusive Priority, Cost = 250.
fn fixture() -> Fixture {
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
    fn item(&self) -> Item {
        self.h.store.get_item(self.item_id).expect("load item")
    }

    fn when(&self) -> Option<String> {
        self.item().when_date.map(|date| date.date().to_string())
    }
}

#[test]
fn esc_asks_before_dropping_a_date_change() {
    let mut f = fixture();
    f.h.keys("e <Tab>")
        .keys(CLEAR_DATE)
        .keys("2027-01-15 <Esc>");
    assert_eq!(f.h.app.mode, Mode::InputPanel);
    assert!(f.h.screen().contains("Save changes?"), "{}", f.h.screen());

    f.h.keys("y");
    assert_eq!(f.h.app.mode, Mode::Normal);
    assert_eq!(f.when().as_deref(), Some("2027-01-15"));
}

#[test]
fn esc_closes_at_once_after_tabbing_through_an_unchanged_date() {
    let mut f = fixture();
    f.h.keys("e <Tab> <Tab> <Esc>");
    assert_eq!(f.h.app.mode, Mode::Normal, "status: {}", f.h.app.status);
}

#[test]
fn a_recurrence_landing_on_the_same_date_is_saved() {
    let mut f = fixture();
    let rule = || App::parse_when_datetime_input("daily").expect("parse daily");
    let (today, _) = rule().expect("daily has a date");
    {
        let classifier = SubstringClassifier;
        Aglet::new(&f.h.store, &classifier)
            .set_item_when_date(f.item_id, Some(today), None)
            .expect("set when");
    }
    f.h.refresh()
        .keys("e <Tab>")
        .keys(CLEAR_DATE)
        .keys("daily <C-s>");
    assert!(f.item().recurrence_rule.is_some());
}

#[test]
fn undo_and_redo_cover_every_field_of_an_item_edit() {
    let mut f = fixture();
    let before = f.item();
    f.h.keys("e X <Tab>")
        .keys(CLEAR_DATE)
        .keys("2027-01-15 <Tab> note <Tab>");
    f.h.keys("/ Normal <Enter> <Space>");
    f.h.keys("/ <Backspace> <Backspace> <Backspace> <Backspace> <Backspace> <Backspace>");
    f.h.keys("Cost <Enter> 5 <C-s>");
    let after = f.item();
    assert_eq!(after.text, "Fix gutterX");
    assert_eq!(after.note.as_deref(), Some("note"));
    assert_eq!(f.when().as_deref(), Some("2027-01-15"));
    assert!(after.assignments.contains_key(&f.normal));
    assert!(!after.assignments.contains_key(&f.high));
    assert_eq!(after.assignments[&f.cost].numeric_value, Some(2505.into()));

    f.h.keys("<C-z>");
    let undone = f.item();
    assert_eq!(undone.text, before.text);
    assert_eq!(undone.note, before.note);
    assert_eq!(undone.when_date, before.when_date);
    assert_eq!(undone.assignments, before.assignments);

    f.h.press(KeyEvent::new(
        KeyCode::Char('Z'),
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
    ));
    let redone = f.item();
    assert_eq!(redone.text, after.text);
    assert_eq!(redone.when_date, after.when_date);
    assert_eq!(redone.assignments, after.assignments);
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

    f.h.refresh().keys("e <BackTab> <Space> <Space> <C-s>");
    assert_eq!(status(&f), SuggestionStatus::Rejected);
    let vetoes = |f: &Fixture| f.h.store.get_vetoes_for_item(f.item_id).expect("vetoes");
    assert!(vetoes(&f).contains(&f.normal));

    f.h.keys("<C-z>");
    assert_eq!(status(&f), SuggestionStatus::Pending);
    assert!(vetoes(&f).is_empty());
}

#[test]
fn slash_filters_categories_while_editing_an_item() {
    let mut f = fixture();
    f.h.keys("e <BackTab> / norm");
    let screen = f.h.screen();
    assert!(screen.contains("[ ] Normal"), "{screen}");
    assert!(!screen.contains("[x]   High"), "{screen}");
}
