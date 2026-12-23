use super::item_edit::{fixture, Fixture};
use super::*;
use crate::Mode;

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
