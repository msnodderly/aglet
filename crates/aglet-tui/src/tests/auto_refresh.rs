//! Auto-refresh reloads only when the database or the date has changed.

use std::rc::Rc;

use super::*;
use crate::harness::Harness;
use crate::Tick;
use aglet_core::model::{DateCompareOp, DateMatcher, DateSource, DateValueExpr};

/// A board on a file database, so that a second connection can write to it.
struct FileBoard {
    h: Harness,
    path: std::path::PathBuf,
}

impl FileBoard {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("aglet-refresh-{}.ag", Uuid::new_v4()));
        let store = Store::open(&path).expect("open temp db");
        Self {
            h: Harness::with_store(store),
            path,
        }
    }

    /// Runs one auto-refresh that is due. Returns whether it reloaded.
    fn tick(&mut self) -> bool {
        self.h.app.auto_refresh_interval = AutoRefreshInterval::OneSecond;
        self.h.app.auto_refresh_last_tick = Tick(Instant::now() - Duration::from_secs(2));
        let aglet = Aglet::new(&self.h.store, &SubstringClassifier);
        self.h.app.maybe_run_auto_refresh(&aglet).expect("tick")
    }
}

impl Drop for FileBoard {
    fn drop(&mut self) {
        remove_test_db(&self.path);
    }
}

#[test]
fn reloads_once_for_each_outside_change() {
    let mut board = FileBoard::new();
    assert!(!board.tick(), "nothing has changed since the first load");

    let other = Store::open(&board.path).expect("second connection");
    for text in ["Buy milk", "Call the vet"] {
        other
            .create_item(&Item::new(text.to_string()))
            .expect("add");
        assert!(board.tick(), "the other connection added {text}");
        assert!(board.h.slot_items().contains(&text.to_string()));
        assert!(!board.tick(), "{text} is already shown");
    }
}

#[test]
fn a_new_day_reloads() {
    let mut board = FileBoard::new();
    let (_, loaded_on) = board.h.app.loaded_from.as_mut().expect("loaded");
    *loaded_on = loaded_on.yesterday().expect("yesterday");
    assert!(board.tick());
    assert!(!board.tick());
}

#[test]
fn date_conditions_are_checked_when_the_file_has_not_changed() {
    let mut board = FileBoard::new();
    let mut late = Category::new("Late".to_string());
    late.conditions.push(Condition::Date {
        source: DateSource::When,
        matcher: DateMatcher::Compare {
            op: DateCompareOp::Before,
            value: DateValueExpr::Today,
        },
    });
    board.h.store.create_category(&late).expect("create Late");
    // Straight to the store, so no rule has seen the item yet.
    let mut item = Item::new("Renew passport".to_string());
    item.when_date = Some(jiff::civil::date(2020, 1, 1).at(0, 0, 0, 0));
    board.h.store.create_item(&item).expect("create item");
    board.h.refresh();

    assert!(board.tick(), "the condition now holds, so the item changed");
    assert!(board.h.app.all_items[0].assignments.contains_key(&late.id));
}

#[test]
fn an_edit_reloads_only_the_edited_item_unless_another_connection_wrote() {
    let mut board = FileBoard::new();
    for text in ["Buy milk", "Call the vet"] {
        let item = Item::new(text.to_string());
        board.h.store.create_item(&item).expect("add");
    }
    board.h.refresh();
    let loaded = board.h.app.all_items.clone();
    let still_loaded = |board: &FileBoard| {
        let now = board.h.app.all_items.iter();
        now.filter(|item| loaded.iter().any(|before| Rc::ptr_eq(before, item)))
            .count()
    };

    // The newest item is first, so this edits "Call the vet".
    board.h.keys("e <End>").type_text(" again").keys("<Enter>");
    assert_eq!(board.h.slot_items(), ["Call the vet again", "Buy milk"]);
    assert_eq!(still_loaded(&board), 1);

    let other = Store::open(&board.path).expect("second connection");
    let mut milk = other.get_item(loaded[1].id).expect("milk");
    milk.text = "Buy oat milk".to_string();
    other.update_item(&milk).expect("edit");
    board.h.keys("e <End>").type_text(" today").keys("<Enter>");
    assert_eq!(
        board.h.slot_items(),
        ["Call the vet again today", "Buy oat milk"]
    );
}
