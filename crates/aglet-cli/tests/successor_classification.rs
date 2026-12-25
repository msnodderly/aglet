//! `aglet done` on a repeating item with LLM suggestions on, against a local
//! fake server.

mod common;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

use aglet_core::classification::{ClassificationConfig, SemanticClassificationMode};
use aglet_core::store::Store;
use common::fixtures::{create_category, create_item};
use common::AgletEnv;

/// Points the database's LLM settings at `port` on this machine.
fn use_llm_at(env: &AgletEnv, port: u16) {
    let store = Store::open(env.db_path()).expect("open store");
    let mut config = ClassificationConfig {
        semantic_mode: SemanticClassificationMode::SuggestReview,
        ..ClassificationConfig::default()
    };
    config.ollama.enabled = true;
    config.ollama.base_url = format!("http://127.0.0.1:{port}/v1");
    config.ollama.model = "fake".to_string();
    store.set_classification_config(&config).expect("config");
}

/// Reads one HTTP request, headers and body.
fn read_request(stream: &mut TcpStream) {
    let mut request = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        let read = stream.read(&mut chunk).expect("read request");
        assert!(read > 0, "the client hung up early");
        request.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&request).to_ascii_lowercase();
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            continue;
        };
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .map_or(0, |length| length.parse().expect("content length"));
        if body.len() >= length {
            return;
        }
    }
}

fn suggestion_count(env: &AgletEnv, text: &str) -> usize {
    let store = Store::open(env.db_path()).expect("open store");
    let items = store.list_items().expect("items");
    let next = items
        .iter()
        .find(|item| item.text == text && !item.is_done)
        .expect("a next occurrence");
    store
        .list_pending_suggestions_for_item(next.id)
        .expect("suggestions")
        .len()
}

#[test]
fn done_saves_before_it_waits_for_the_llm_and_still_gets_the_suggestion() {
    let env = AgletEnv::new();
    create_category(&env, "Garden");
    let title = "Water plants every friday";
    let item = create_item(&env, title);
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    use_llm_at(&env, listener.local_addr().expect("address").port());

    let done = thread::scope(|scope| {
        let done = scope.spawn(|| env.run(["done", &item]));
        let (mut stream, _) = listener.accept().expect("a request from done");
        read_request(&mut stream);
        // `done` is waiting for this answer. Another process can write, and
        // sees the item done.
        env.run(["category", "create", "Other"]).assert_success();
        let shown = env.run(["show", &item]);
        assert!(
            shown.stdout.contains("status:     done"),
            "{}",
            shown.stdout
        );

        let content = r#"{\"suggestions\":[{\"category\":\"Garden\",\"confidence\":0.9,\"rationale\":\"plants\"}]}"#;
        let body = format!(r#"{{"choices":[{{"message":{{"content":"{content}"}}}}]}}"#);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .expect("answer");
        done.join().expect("done")
    });
    done.assert_success();
    assert_eq!(suggestion_count(&env, title), 1);
}

#[test]
fn every_command_that_marks_an_item_done_asks_about_the_next_one() {
    let env = AgletEnv::new();
    create_category(&env, "Garden");
    let commands: [&[&str]; 3] = [
        &["done"],
        &["edit", "--done=true"],
        &["category", "assign", "Done"],
    ];
    let items: Vec<String> = commands
        .iter()
        .map(|_| create_item(&env, "Water plants every friday"))
        .collect();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    use_llm_at(&env, listener.local_addr().expect("address").port());

    for (command, item) in commands.iter().zip(&items) {
        let mut args = command.to_vec();
        let at = if command[0] == "category" { 2 } else { 1 };
        args.insert(at, item);
        thread::scope(|scope| {
            let run = scope.spawn(|| env.run(&args));
            let (mut stream, _) = listener.accept().expect("a request");
            read_request(&mut stream);
            drop(stream);
            // The server hung up, and the command succeeds all the same.
            run.join().expect("run").assert_success();
        });
    }
}
