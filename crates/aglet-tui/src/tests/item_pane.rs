use super::item_edit::{fixture, Fixture};
use super::*;
use crate::harness::Harness;
use crate::Mode;
use aglet_core::model::DatebookConfig;
use aglet_core::model::{CategoryValue, DateSource, DatebookInterval, DatebookPeriod};

/// `fixture` with the side pane shown.
fn with_pane() -> Fixture {
    let mut f = fixture();
    f.h.keys("p");
    f
}

/// A view of every item with `count` date columns named C1, C2, ...
fn view_with_columns(f: &mut Fixture, count: usize) {
    let mut view = View::new("Wide".to_string());
    let mut section = Section {
        title: "Open".to_string(),
        ..Section::default()
    };
    for index in 1..=count {
        let category = Category::new(format!("C{index}"));
        f.h.store.create_category(&category).expect("category");
        section.columns.push(Column {
            kind: ColumnKind::Standard,
            heading: category.id,
            width: 12,
            summary_fn: None,
        });
    }
    view.sections.push(section);
    f.h.store.create_view(&view).expect("view");
    f.h.refresh().view("Wide");
}

#[test]
fn the_side_pane_follows_the_list_and_survives_a_restart() {
    let mut f = fixture();
    assert!(!f.h.screen().contains("Priority"));
    f.h.keys("p");
    assert_eq!(f.h.app.mode, Mode::Normal, "the cursor stays in the list");
    assert!(f.h.screen().contains("Priority  High"), "{}", f.h.screen());

    let mut restarted = App::default();
    restarted.load_display_settings(&f.h.store).expect("load");
    assert!(restarted.show_pane);
}

#[test]
fn editing_from_the_list_borrows_the_pane() {
    let mut f = fixture();
    f.h.keys("e");
    assert!(f.h.screen().contains("Priority  High"), "{}", f.h.screen());
    f.h.keys("<Esc>");
    assert!(!f.h.screen().contains("Priority"), "{}", f.h.screen());
}

#[test]
fn info_shows_why_and_removing_an_automatic_category_vetoes_it() {
    let mut f = fixture();
    let mut gutter = Category::new("Gutter".to_string());
    gutter.enable_implicit_string = true;
    {
        let classifier = SubstringClassifier;
        let aglet = Aglet::new(&f.h.store, &classifier);
        aglet.create_category(&gutter).expect("category");
    }
    f.h.refresh().keys("i");
    let screen = f.h.screen();
    assert!(screen.contains(&f.item().id.to_string()), "{screen}");
    assert!(
        screen.contains("Matched category name \"Gutter\""),
        "{screen}"
    );

    f.h.keys("a g u t t e r <Enter>");
    assert!(!f.item().assignments.contains_key(&gutter.id));
    let screen = f.h.screen();
    assert!(
        screen.contains("Never assigned automatically: Gutter"),
        "{screen}"
    );
}

#[test]
fn the_pane_lists_linked_items_and_keeps_note_indents() {
    let mut f = fixture();
    let mut ladder = Item::new("Buy a ladder".to_string());
    ladder.note = Some(
        "list:
    alpha beta gamma delta epsilon zeta eta theta iota"
            .into(),
    );
    {
        let classifier = SubstringClassifier;
        let aglet = Aglet::new(&f.h.store, &classifier);
        aglet.create_item(&ladder).expect("create");
        aglet
            .link_items_depends_on(f.item().id, ladder.id)
            .expect("link");
    }
    f.h.refresh().keys("p");
    f.h.app.set_item_selection_by_id(f.item().id);
    let screen = f.h.screen();
    assert!(
        screen.contains("Blocked by  open | Buy a ladder"),
        "{screen}"
    );
    f.h.app.set_item_selection_by_id(ladder.id);
    let screen = f.h.screen();
    assert!(screen.contains("│     alpha beta"), "{screen}");
    assert!(screen.contains("│     iota"), "{screen}");
}

#[test]
fn a_category_changes_in_five_keys_from_the_side_pane() {
    let mut f = with_pane();
    assert!(f.h.screen().contains("?:help"));
    f.h.keys("a n o r");
    let screen = f.h.screen();
    assert!(screen.contains("Priority, replaces High"), "{screen}");
    assert!(!screen.contains("?:help"), "? types here:\n{screen}");
    f.h.keys("<Enter>");
    assert_eq!(f.h.app.mode, Mode::Normal);
    assert!(f.item().assignments.contains_key(&f.normal));
    assert!(!f.item().assignments.contains_key(&f.high));
    assert!(
        f.h.app
            .status
            .starts_with("Saved. Priority High to Normal.  "),
        "{}",
        f.h.app.status
    );

    f.h.keys("<C-z>");
    assert!(f.item().assignments.contains_key(&f.high));
    assert!(!f.item().assignments.contains_key(&f.normal));
}

#[test]
fn full_screen_returns_to_the_item_then_to_the_list() {
    let mut f = fixture();
    f.h.keys("<Enter> a n o r <Enter>");
    assert_eq!(f.h.app.mode, Mode::ItemPane);
    let screen = f.h.screen();
    assert!(screen.contains("Priority Normal"), "{screen}");
    assert!(screen.contains("Created"), "{screen}");
    f.h.keys("<C-z>");
    assert!(f.h.screen().contains("Priority High"));
    f.h.keys("<Esc>");
    assert_eq!(f.h.app.mode, Mode::Normal);
}

#[test]
fn typing_a_date_replaces_the_old_one() {
    let mut f = with_pane();
    f.h.keys("w 2027-01-15");
    assert!(f.h.screen().contains("Friday 2027-01-15"));
    f.h.keys("<Enter>");
    assert_eq!(f.when().as_deref(), Some("2027-01-15"));

    // Untouched, it stays; emptied, it clears.
    f.h.keys("w <Enter>");
    assert_eq!(f.when().as_deref(), Some("2027-01-15"));
    f.h.keys("w <Backspace> <Enter>");
    assert_eq!(f.when(), None);
}

#[test]
fn a_date_that_cannot_be_read_stays_open_and_saves_nothing() {
    let mut f = with_pane();
    f.h.keys("w soonish <Enter>");
    assert_eq!(f.h.app.mode, Mode::ItemPane);
    assert!(f.h.screen().contains("not a date yet"));
    assert_eq!(f.when().as_deref(), Some("2026-12-25"));
    f.h.keys("<Esc>");
    assert_eq!(f.h.app.mode, Mode::Normal);
}

#[test]
fn esc_saves_every_field_but_the_category_search() {
    let mut f = with_pane();
    f.h.keys("o").type_text("Call first").keys("<Esc>");
    assert_eq!(f.item().note.as_deref(), Some("Call first"));
    // Opening a note adds a line to write on; leaving it unused saves nothing.
    f.h.keys("o <Esc>");
    assert_eq!(f.h.app.status, "Not changed");
    f.h.keys("o").type_text("Then ladder").keys("<Esc>");
    assert_eq!(
        f.item().note.as_deref(),
        Some(
            "Call first
Then ladder"
        )
    );

    f.h.keys("e").type_text(" today").keys("<Esc>");
    assert_eq!(f.item().text, "Fix gutter today");
    f.h.keys("<C-z>");
    assert_eq!(f.item().text, "Fix gutter");
    f.h.keys("w 2027-01-15 <Esc>");
    assert_eq!(f.when().as_deref(), Some("2027-01-15"));

    f.h.keys("a n o r <Esc>");
    assert!(f.item().assignments.contains_key(&f.high));
}

#[test]
fn esc_leaves_a_title_or_date_that_cannot_be_saved() {
    let mut f = with_pane();
    f.h.keys("e <C-u> <Enter>");
    assert_eq!(f.h.app.mode, Mode::ItemPane, "Enter keeps it open");
    f.h.keys("<Esc>");
    assert_eq!(f.h.app.mode, Mode::Normal);
    assert_eq!(f.item().text, "Fix gutter");
    assert!(f.h.app.status.starts_with("Not changed. "));

    f.h.keys("w soonish <Esc>");
    assert_eq!(f.h.app.mode, Mode::Normal);
    assert_eq!(f.when().as_deref(), Some("2026-12-25"));
}

#[test]
fn a_long_title_wraps_while_it_is_edited() {
    let mut f = with_pane();
    let words = " and the downpipe on the north side before the first frost";
    f.h.keys("e").type_text(words);
    let screen = f.h.screen();
    let pane = |line: &str| line.chars().skip(66).collect::<String>();
    let text: Vec<String> = screen.lines().map(pane).collect();
    assert!(text.iter().any(|line| line.contains("Fix gutter and")));
    assert!(
        text.iter().any(|line| line.contains("first frost")),
        "{screen}"
    );
}

#[test]
fn the_category_field_lists_assigned_then_the_rest() {
    let mut f = with_pane();
    f.h.keys("a");
    let names: Vec<String> =
        f.h.app
            .pane_category_matches()
            .iter()
            .map(|m| m.name.clone())
            .collect();
    assert_eq!(names, ["High", "Cost", "Normal"]);
    f.h.keys("<Down> <Down> <Down> <Enter>");
    assert!(f.item().assignments.contains_key(&f.normal));
}

#[test]
fn numbers_are_set_by_name_and_value() {
    let mut f = with_pane();
    let cost = |f: &Fixture| f.item().assignments[&f.cost].numeric_value;
    f.h.keys("a").type_text("cost 300").keys("<Enter>");
    assert_eq!(cost(&f), Some(300.into()));
    // Enter without a number asks for one instead of removing the value.
    f.h.keys("a c o s t <Enter>");
    assert_eq!(f.h.app.status, "Type a number for Cost");
    f.h.keys("40 <Enter>");
    assert_eq!(cost(&f), Some(40.into()));
}

#[test]
fn a_new_category_needs_an_explicit_choice() {
    let mut f = with_pane();
    f.h.keys("a z e b r a <Enter>");
    assert_eq!(f.h.app.mode, Mode::ItemPane);
    let exists = |f: &Fixture| {
        let categories = f.h.store.get_hierarchy().expect("categories");
        categories.iter().any(|category| category.name == "zebra")
    };
    assert!(!exists(&f));
    f.h.keys("<Down> <Enter>");
    assert!(exists(&f));
    assert!(f.h.screen().contains("zebra"));
}

#[test]
fn a_multi_selection_still_opens_the_assign_picker() {
    let mut f = with_pane();
    f.h.keys("<Space> a");
    assert_eq!(f.h.app.mode, Mode::ItemAssignPicker);
}

#[test]
fn the_side_pane_hides_columns_from_the_right_but_never_the_cursors() {
    let mut f = with_pane();
    view_with_columns(&mut f, 5);
    let board = |f: &mut Fixture| {
        let screen = f.h.screen();
        let row = screen.lines().find(|line| line.contains("Open (1)"));
        row.expect("section row").to_string()
    };
    // 120 wide: 54 for the pane leaves room for two 12-wide columns.
    let row = board(&mut f);
    assert!(row.contains("C1") && row.contains("C2"), "{row}");
    assert!(!row.contains("C3") && row.contains("+3 columns"), "{row}");

    f.h.keys("l l l l l");
    let row = board(&mut f);
    assert!(row.contains("C1") && row.contains("C5"), "{row}");
    assert!(!row.contains("C2"), "{row}");

    // Hiding the pane brings every column back.
    f.h.keys("p");
    let row = board(&mut f);
    assert!(row.contains("C2") && row.contains("C5"), "{row}");
    assert!(!row.contains("columns"), "{row}");
}

#[test]
fn the_pane_goes_under_the_list_on_a_narrow_terminal() {
    let mut f = with_pane();
    let when_column = |f: &mut Fixture| {
        let screen = f.h.screen();
        let line = screen.lines().find(|line| line.contains("Fri 2026-12-25"));
        let line = line.unwrap_or_else(|| panic!("no pane:\n{screen}"));
        line.find("When").expect("label")
    };
    assert!(when_column(&mut f) > 60);
    f.h.size(80, 24);
    assert!(when_column(&mut f) < 5);
}

#[test]
fn both_layouts_draw_at_any_size() {
    for open in ["p", "<Enter>"] {
        for (width, height) in [(20, 8), (80, 24), (99, 30), (100, 12), (220, 60)] {
            let mut f = fixture();
            f.h.size(width, height).keys(open);
            for keys in [
                "a n", "<Esc>", "w", "<Esc>", "e", "<Esc>", "o x", "<Esc>", "i",
            ] {
                f.h.keys(keys).screen();
            }
        }
    }
}

/// A view with one section, Todo, for High items.
fn view_with_sections(f: &mut Fixture) {
    let mut view = View::new("Work".to_string());
    let mut todo = Section {
        title: "Todo".to_string(),
        criteria: Query::default(),
        columns: Vec::new(),
        item_column_index: 0,
        on_insert_assign: HashSet::new(),
        on_remove_unassign: HashSet::new(),
        show_children: false,
        board_display_mode_override: None,
        sort: Vec::new(),
    };
    todo.criteria.set_criterion(CriterionMode::And, f.high);
    view.sections = vec![todo];
    f.h.store.create_view(&view).expect("create view");
    f.h.refresh();
    f.h.app.set_view_selection_by_name("Work");
    f.h.refresh();
}

#[test]
fn a_new_item_shows_what_it_will_get_then_gets_it() {
    let mut f = fixture();
    view_with_sections(&mut f);
    f.h.keys("n").type_text("Water plants every monday");
    let screen = f.h.screen();
    assert!(screen.contains("New item in Todo"), "{screen}");
    assert!(screen.contains("every Monday"), "{screen}");
    let priority = screen.lines().find(|line| line.contains("Priority"));
    assert!(
        priority.is_some_and(|line| line.contains("High")),
        "{screen}"
    );

    f.h.keys("<Enter>");
    assert_eq!(f.h.app.mode, Mode::Normal);
    let item = f.h.app.selected_item().expect("selected").clone();
    assert_eq!(item.text, "Water plants every monday");
    assert!(item.recurrence_rule.is_some() && item.when_date.is_some());
    assert!(item.assignments.contains_key(&f.high));
    f.h.keys("<C-z>");
    assert!(f.h.store.get_item(item.id).is_err());
}

#[test]
fn tab_saves_each_field_and_goes_to_the_next() {
    let mut f = fixture();
    f.h.keys("n").type_text("Call Sam").keys("<Tab>");
    f.h.type_text("2027-01-15").keys("<Tab>");
    f.h.type_text("norm").keys("<Tab>");
    f.h.type_text("Ask about the fence").keys("<Esc>");
    assert_eq!(f.h.app.mode, Mode::Normal, "{}", f.h.app.status);
    let item = f.h.app.selected_item().expect("selected").clone();
    assert_eq!(item.text, "Call Sam");
    let date = item.when_date.map(|date| date.date().to_string());
    assert_eq!(date.as_deref(), Some("2027-01-15"));
    assert!(item.assignments.contains_key(&f.normal));
    assert_eq!(item.note.as_deref(), Some("Ask about the fence"));

    // A field that cannot be saved stays open.
    f.h.keys("w").type_text("blorp").keys("<Tab>");
    assert!(f.h.screen().contains("not a date yet"));
}

#[test]
fn an_empty_new_item_is_canceled() {
    let mut f = fixture();
    let count = f.h.store.list_items().expect("items").len();
    for keys in ["n <Esc>", "n <Enter>", "n <Tab>", "n x <C-u> <Esc>"] {
        f.h.keys(keys);
        assert_eq!(f.h.app.mode, Mode::Normal, "{keys}");
        assert_eq!(f.h.app.status, "Canceled", "{keys}");
    }
    assert_eq!(f.h.store.list_items().expect("items").len(), count);
}

#[test]
fn enter_on_an_empty_list_starts_a_new_item() {
    let mut h = Harness::with_store(Store::open_memory().expect("memory store"));
    h.keys("<Enter>").type_text("First").keys("<Enter>");
    assert_eq!(h.app.selected_item().expect("selected").text, "First");
    // Nothing says what is actionable yet, so it can be done.
    h.keys("d");
    let items = h.store.list_items().expect("items");
    assert!(items[0].is_done, "{}", h.app.status);
}

#[test]
fn a_datebook_section_dates_a_new_item_unless_its_title_does() {
    let mut h = Harness::with_store(Store::open_memory().expect("memory store"));
    let mut view = View::new("Days".to_string());
    view.datebook_config = Some(DatebookConfig::default());
    h.store.create_view(&view).expect("create view");
    h.refresh();
    h.app.set_view_selection_by_name("Days");
    h.refresh();
    let (_, slot) = h.app.datebook_slot_date().expect("a dated section");
    for (title, date) in [
        ("Call Sam", slot),
        (
            "Pay rent 2031-02-03",
            "2031-02-03T00:00".parse().expect("date"),
        ),
    ] {
        h.keys("n").type_text(title).keys("<Enter>");
        let items = h.store.list_items().expect("items");
        let item = items.iter().find(|item| item.text == title);
        assert_eq!(item.expect("added").when_date, Some(date), "{title}");
    }
}

#[test]
fn a_new_item_lands_in_the_hour_it_was_added_in() {
    let mut h = Harness::with_store(Store::open_memory().expect("memory store"));
    let mut view = View::new("Hours".to_string());
    view.datebook_config = Some(DatebookConfig {
        period: DatebookPeriod::Day,
        interval: DatebookInterval::Hourly,
        ..DatebookConfig::default()
    });
    h.store.create_view(&view).expect("create view");
    let mut finished = View::new("Finished".to_string());
    finished.datebook_config = Some(DatebookConfig {
        date_source: DateSource::Done,
        ..DatebookConfig::default()
    });
    h.store.create_view(&finished).expect("create view");
    h.refresh().view("Hours");
    h.app.slot_index = 9;
    h.keys("n").type_text("Call Sam").keys("<Enter>");
    h.app.slot_index = 9;
    assert_eq!(h.slot_items(), ["Call Sam"]);

    // `When` does not decide where a finished item goes.
    h.view("Finished")
        .keys("n")
        .type_text("Rest")
        .keys("<Enter>");
    let items = h.store.list_items().expect("items");
    let rest = items.iter().find(|item| item.text == "Rest");
    assert_eq!(rest.expect("added").when_date, None);
}

#[test]
fn a_datebook_of_a_date_category_sets_that_date_on_a_new_item() {
    let store = Store::open_memory().expect("memory store");
    let mut due = Category::new("Due".to_string());
    due.value_kind = CategoryValueKind::Date;
    store.create_category(&due).expect("create Due");
    let mut h = Harness::with_store(store);
    // Make it in the view editor: Datebook, then Date source to Due.
    h.keys("v n")
        .type_text("Deadlines")
        .keys("<Enter> t <Tab> j j j");
    h.press_until("<Space>", 4, |app| {
        let config = &app.view_edit_state.as_ref().unwrap().draft.datebook_config;
        config
            .as_ref()
            .is_some_and(|config| config.date_source == DateSource::Category(due.id))
    });
    let screen = h.screen();
    assert!(screen.contains("Due"), "{screen}");
    h.keys("S").view("Deadlines");

    h.app.slot_index = 3;
    let (_, day) = h.app.datebook_slot_date().expect("a dated section");
    h.keys("n").type_text("Send the report 2031-02-03");
    let label = aglet_core::dates::format_human_datetime(day);
    let screen = h.screen();
    let shown = |line: &str| line.contains("Due") && line.contains(&label);
    assert!(screen.lines().any(shown), "{screen}");
    h.keys("<Enter>");
    assert!(h.app.status.contains(&format!("Due {label}")));
    let item = h.store.list_items().expect("items").remove(0);
    assert_eq!(item.assignments[&due.id].date_value, Some(day));
    // The title still sets When, which does not move it.
    let when = item.when_date.map(|date| date.date().to_string());
    assert_eq!(when.as_deref(), Some("2031-02-03"));
    h.app.slot_index = 3;
    assert_eq!(h.slot_items(), ["Send the report 2031-02-03"]);
    h.keys("<C-z>");
    assert!(h.store.list_items().expect("items").is_empty());
}

#[test]
fn a_datebook_with_an_end_keeps_the_cursor_on_the_day_it_is_on() {
    let store = Store::open_memory().expect("memory store");
    let mut finish = Category::new("Finish".to_string());
    finish.value_kind = CategoryValueKind::Date;
    store.create_category(&finish).expect("create Finish");
    let mut h = Harness::with_store(store);
    // Date source is When; the row under it is the End date.
    h.keys("v n").type_text("Schedule");
    h.keys("<Enter> t <Tab> j j j j");
    h.press_until("<Space>", 4, |app| {
        let config = &app.view_edit_state.as_ref().unwrap().draft.datebook_config;
        config.as_ref().unwrap().end_source == Some(DateSource::Category(finish.id))
    });
    let screen = h.screen();
    let shown = |line: &str| line.contains("End date") && line.contains("Finish");
    assert!(screen.lines().any(shown), "{screen}");
    h.keys("S").view("Schedule");

    h.app.slot_index = 1;
    let (_, start) = h.app.datebook_slot_date().expect("a dated section");
    h.keys("n").type_text("Paint").keys("<Enter>");
    let id = h.app.selected_item_id().expect("added");
    let end = CategoryValue::Date(start + jiff::Span::new().days(3));
    let classifier = SubstringClassifier;
    Aglet::new(&h.store, &classifier)
        .assign_item_value_manual(id, finish.id, end, None)
        .expect("set Finish");
    h.refresh();
    let held = |h: &Harness| -> Vec<usize> {
        let slots = h.app.slots.iter().enumerate();
        let held = slots.filter(|(_, slot)| slot.items.iter().any(|item| item.id == id));
        held.map(|(index, _)| index).collect()
    };
    assert_eq!(held(&h), [1, 2, 3, 4]);

    // Editing it on its third day, or marking it done, leaves the cursor there.
    h.app.slot_index = 3;
    h.keys("<Enter> e")
        .type_text(" the wall")
        .keys("<Enter> <Esc>");
    assert_eq!(h.app.slot_index, 3);
    assert_eq!(
        h.app.selected_item().expect("selected").text,
        "Paint the wall"
    );
    h.keys("d");
    assert!(h.app.selected_item().expect("selected").is_done);
    assert_eq!(h.app.slot_index, 3);

    // An item that leaves the day is followed to where it went.
    Aglet::new(&h.store, &classifier)
        .set_item_when_date(id, Some(start + jiff::Span::new().days(3)), None)
        .expect("move it");
    h.refresh();
    h.app.set_item_selection_by_id(id);
    assert_eq!((h.app.slot_index, held(&h)), (4, vec![4]));
}
