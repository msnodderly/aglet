//! LLM suggestions for the next occurrence of a repeating item marked done.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use super::*;
use aglet_core::classification::{ChatCompletion, ChatEndpoint, ChatTransport};
use aglet_core::dates::{BasicDateParser, DateParseResult};

/// Suggests Garden, but only once the test sends a go-ahead per request.
struct HeldTransport(Mutex<Receiver<()>>);

impl ChatTransport for HeldTransport {
    fn complete(
        &self,
        _endpoint: &ChatEndpoint,
        _api_key: Option<&str>,
        _system_prompt: &str,
        _user_prompt: &str,
    ) -> aglet_core::error::Result<Option<ChatCompletion>> {
        let go_ahead = self.0.lock().expect("lock");
        go_ahead
            .recv_timeout(Duration::from_secs(20))
            .expect("a request the test did not expect, or one on the UI thread");
        let content =
            r#"{"suggestions":[{"category":"Garden","confidence":0.9,"rationale":"plants"}]}"#;
        Ok(Some(ChatCompletion {
            content: content.to_string(),
            usage: None,
        }))
    }
}

/// Turns LLM suggestions on, and adds `titles` as items that repeat every
/// Friday.
fn repeating_store(store: Store, titles: &[&str]) -> Store {
    let mut config = ClassificationConfig {
        semantic_mode: SemanticClassificationMode::SuggestReview,
        ..ClassificationConfig::default()
    };
    config.ollama.enabled = true;
    store.set_classification_config(&config).expect("config");
    let garden = Category::new("Garden".to_string());
    store.create_category(&garden).expect("category");
    let friday = Date::new(2026, 4, 10).expect("date");
    let Some(DateParseResult::Recurring { rule, .. }) =
        BasicDateParser::default().parse_with_recurrence("every friday", friday)
    else {
        panic!("a repeat");
    };
    for title in titles {
        let mut item = Item::new(title.to_string());
        item.when_date = Some(friday.at(9, 0, 0, 0));
        item.recurrence_rule = Some(rule.clone());
        store.create_item(&item).expect("item");
    }
    store
}

fn held_transport() -> (Sender<()>, Arc<HeldTransport>) {
    let (go_ahead, held) = channel();
    (go_ahead, Arc::new(HeldTransport(Mutex::new(held))))
}

fn press(app: &mut App, aglet: &Aglet<'_>, code: KeyCode, modifiers: KeyModifiers) {
    app.handle_key_event(KeyEvent::new(code, modifiers), aglet)
        .expect("key");
}

/// Runs the event loop's classification step until no request is waiting.
fn finish_requests(app: &mut App, aglet: &Aglet<'_>) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        app.process_classification_results(aglet).expect("results");
        if app.classification.in_flight_classifications.is_empty() {
            return;
        }
        assert!(Instant::now() < deadline, "no result: {}", app.status);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn done_does_not_wait_for_the_llm_and_undo_still_removes_the_next_one() {
    let store = repeating_store(
        Store::open_memory().expect("memory store"),
        &["Water plants every friday"],
    );
    let (go_ahead, transport) = held_transport();
    let aglet = Aglet::with_chat_transport(&store, &SubstringClassifier, transport);
    let mut app = App::default();
    app.refresh(&store).expect("refresh");

    press(&mut app, &aglet, KeyCode::Char('d'), KeyModifiers::NONE);
    let items = store.list_items().expect("items");
    assert_eq!(items.len(), 2, "status: {}", app.status);
    let next = items.iter().find(|item| !item.is_done).expect("next");
    app.process_classification_results(&aglet).expect("submit");
    assert_eq!(app.classification.in_flight_classifications.len(), 1);

    go_ahead.send(()).expect("worker is waiting");
    finish_requests(&mut app, &aglet);
    let suggestions = store.list_pending_suggestions_for_item(next.id).unwrap();
    assert_eq!(suggestions.len(), 1, "status: {}", app.status);
    let after = store.get_item(next.id).expect("next");
    assert_eq!(after.when_date, next.when_date);

    press(&mut app, &aglet, KeyCode::Char('z'), KeyModifiers::CONTROL);
    let items = store.list_items().expect("items");
    assert_eq!(items.len(), 1);
    assert!(!items[0].is_done);
}

#[test]
fn a_batch_asks_for_each_next_one_and_ignores_answers_for_undone_ones() {
    let store = repeating_store(
        Store::open_memory().expect("memory store"),
        &["Water plants", "Mow lawn"],
    );
    let (go_ahead, transport) = held_transport();
    let aglet = Aglet::with_chat_transport(&store, &SubstringClassifier, transport);
    let mut app = App::default();
    app.refresh(&store).expect("refresh");
    let ids: Vec<ItemId> = store.list_items().unwrap().iter().map(|i| i.id).collect();
    app.selected_item_ids.extend(ids);

    press(&mut app, &aglet, KeyCode::Char('d'), KeyModifiers::NONE);
    app.process_classification_results(&aglet).expect("submit");
    assert_eq!(app.classification.in_flight_classifications.len(), 2);

    press(&mut app, &aglet, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert_eq!(store.list_items().unwrap().len(), 2, "{}", app.status);
    for _ in 0..2 {
        go_ahead.send(()).expect("worker is waiting");
    }
    finish_requests(&mut app, &aglet);
    assert!(store.list_pending_suggestions().unwrap().is_empty());
}

#[test]
fn a_busy_database_does_not_close_the_app_when_an_answer_arrives() {
    let db_path = std::env::temp_dir().join(format!("aglet-tui-answer-{}.ag", Uuid::new_v4()));
    let store = Store::open(&db_path).expect("open temp db");
    let store = repeating_store(store, &["Water plants"]);
    let (go_ahead, transport) = held_transport();
    let aglet = Aglet::with_chat_transport(&store, &SubstringClassifier, transport);
    let mut app = App::default();
    app.refresh(&store).expect("refresh");
    press(&mut app, &aglet, KeyCode::Char('d'), KeyModifiers::NONE);
    app.process_classification_results(&aglet).expect("submit");

    let writer = Store::open(&db_path).expect("second connection");
    writer
        .with_immediate_transaction(|_| -> Result<(), aglet_core::error::AgletError> {
            go_ahead.send(()).expect("worker is waiting");
            finish_requests(&mut app, &aglet);
            Ok(())
        })
        .expect("hold write lock");
    assert!(app.status.contains("not saved"), "{}", app.status);

    drop(writer);
    drop(store);
    remove_test_db(&db_path);
}
