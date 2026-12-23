//! Pasting and the shell-style editing keys.

use super::item_edit::{fixture, Fixture};
use super::*;
use crate::harness::Harness;
use crate::{clipboard, Mode};

fn paste(h: &mut Harness, text: &str) {
    let classifier = SubstringClassifier;
    let aglet = Aglet::new(&h.store, &classifier);
    h.app.handle_paste(text, &aglet).expect("paste");
}

fn note(h: &Harness, id: ItemId) -> Option<String> {
    h.store.get_item(id).expect("item").note
}

#[test]
fn a_paste_never_runs_as_commands() {
    let mut f = fixture();
    paste(&mut f.h, "dxn\nq");
    assert_eq!(f.h.app.mode, Mode::Normal);
    assert!(!f.item().is_done);
    assert!(f.h.app.status.starts_with("Nothing to paste into"));

    f.h.keys("<Enter>");
    paste(&mut f.h, "dd\nx");
    assert!(!f.item().is_done);
}

#[test]
fn a_multi_line_paste_is_one_title_or_a_whole_note() {
    let mut f = fixture();
    f.h.keys("e");
    paste(&mut f.h, " today\r\n  not tomorrow\r\n");
    assert_eq!(f.h.app.mode, Mode::ItemPane, "still editing");
    f.h.keys("<Enter>");
    assert_eq!(f.item().text, "Fix gutter today not tomorrow");

    f.h.keys("o");
    paste(&mut f.h, "one\r\n\ttwo\u{1b}\rthree");
    // The whole paste is one undo step.
    f.h.keys("<C-z>");
    paste(&mut f.h, "one\r\n\ttwo\u{1b}\rthree");
    f.h.keys("<Esc>");
    let text = note(&f.h, f.item().id);
    assert_eq!(text.as_deref(), Some("one\n\ttwo\nthree"));
}

#[test]
fn a_paste_replaces_the_date_and_narrows_the_filters() {
    let mut f = fixture();
    f.h.keys("w");
    paste(&mut f.h, "2027-01-15\n");
    f.h.keys("<Enter>");
    assert_eq!(f.when().as_deref(), Some("2027-01-15"));

    f.h.keys("/");
    paste(&mut f.h, "gutter\n");
    assert_eq!(f.h.app.mode, Mode::SearchBarFocused);
    assert_eq!(f.h.app.search_buffer.text(), "gutter");
    f.h.keys("<Esc> <Esc> n <Tab> <Tab> <Tab> /");
    paste(&mut f.h, "norm");
    assert!(f.h.screen().contains("[ ] Normal"), "{}", f.h.screen());
}

#[test]
fn shell_keys_clear_to_the_start_and_move_by_word() {
    let mut f = fixture();
    f.h.keys("e <A-Left>").type_text("old ").keys("<Enter>");
    assert_eq!(f.item().text, "Fix old gutter");
    f.h.keys("e <A-Left> <C-u>")
        .type_text("Clean ")
        .keys("<Enter>");
    assert_eq!(f.item().text, "Clean gutter");
}

#[test]
fn copy_and_paste_use_the_system_clipboard() {
    let mut f = fixture();
    clipboard::copy("from elsewhere\nsecond line");
    f.h.keys("e <C-u> <C-v> <Enter>");
    assert_eq!(f.item().text, "from elsewhere second line");

    f.h.keys("e");
    for _ in 0..4 {
        f.h.press(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
    }
    f.h.keys("<C-x>");
    assert_eq!(clipboard::paste().as_deref(), Some("line"));
}

#[test]
fn control_letters_do_not_run_commands_on_the_board() {
    let mut f = fixture();
    f.h.keys("<C-d> <C-x> <C-n>");
    assert_eq!(f.h.app.mode, Mode::Normal);
    assert!(!f.item().is_done);
}

#[test]
fn the_add_form_refuses_a_number_it_cannot_read() {
    let mut f = fixture();
    f.h.keys("n P a i n t <Tab> <Tab> <Tab> / C o s t <Enter> <Space> 4 x <C-s>");
    assert_eq!(f.h.app.mode, Mode::InputPanel);
    assert_eq!(f.h.app.status, "Cost: \"4x\" is not a number");
    f.h.keys("<Backspace> <C-s>");
    assert_eq!(f.h.app.mode, Mode::Normal);
}

#[test]
fn linking_takes_a_few_letters_and_enter() {
    let mut f = fixture();
    let other = Item::new("Rent a jackhammer".to_string());
    f.h.store.create_item(&other).expect("create item");
    f.h.refresh();
    f.h.app.set_item_selection_by_id(f.item().id);
    f.h.keys("b r e n t").type_text(" a j").keys("<Enter>");
    assert_eq!(f.h.app.mode, Mode::Normal, "{}", f.h.app.status);
    let blockers = f.h.store.list_dependency_ids_for_item(f.item().id);
    assert_eq!(blockers.expect("links"), [other.id]);
}

#[test]
fn an_unnamed_section_is_typed_over_or_named_by_its_filter() {
    let mut f = fixture();
    let titles = |f: &Fixture| {
        let state = f.h.app.view_edit_state.as_ref().expect("view editor");
        let sections = &state.draft.sections;
        sections.iter().map(|s| s.title.clone()).collect::<Vec<_>>()
    };
    // The first category offered, below the reserved ones, is Priority.
    f.h.keys("v n").type_text("Board").keys("<Enter> <Tab>");
    f.h.keys("<Enter> <Down> <Enter> <Space> <Enter>");
    assert_eq!(titles(&f), ["Priority"]);

    f.h.keys("<Up> <Enter> <C-u>").type_text("First");
    f.h.keys("<Enter> <BackTab> n").type_text("Second");
    f.h.keys("<Enter>");
    assert_eq!(titles(&f), ["First", "Second"]);
}

#[test]
fn a_new_view_shows_its_own_sections_at_once() {
    let mut f = fixture();
    f.h.keys("v n").type_text("Board").keys("<Enter> <Tab> n");
    f.h.type_text("Second").keys("<Enter> S");
    assert_eq!(f.h.app.mode, Mode::Normal, "{}", f.h.app.status);
    assert_eq!(f.h.app.slots[1].title, "Second");
}

#[test]
fn a_short_terminal_shows_every_category_flag() {
    let mut f = fixture();
    f.h.keys("c");
    f.h.type_text("/High");
    f.h.keys("<Enter>");
    let screen = f.h.screen();
    for flag in ["Exclusive", "Auto-match", "Semantic Match", "Actionable"] {
        assert!(screen.contains(flag), "{flag} is missing:\n{screen}");
    }
}
