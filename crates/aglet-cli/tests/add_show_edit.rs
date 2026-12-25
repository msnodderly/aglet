//! End-to-end coverage for `aglet add`, `aglet show`, and `aglet edit`.
//!
//! Backed by the `common` harness which spawns the real `aglet` binary
//! against a temp `.ag` database per test.
//!
//! Tracks the checklist on bugtracker item `b36b6305`.

mod common;

use common::fixtures::{
    assign_category, create_category, create_child_category, create_exclusive_category, create_item,
};
use common::{snapshot_filters, AgletEnv};

#[test]
fn add_rejects_empty_text() {
    let env = AgletEnv::new();
    let run = env.run(["add", ""]);
    run.assert_failure();
    assert!(
        run.stderr.contains("text cannot be empty"),
        "stderr should explain the rejection, got: {}",
        run.stderr
    );
}

#[test]
fn add_rejects_whitespace_text() {
    let env = AgletEnv::new();
    let run = env.run(["add", "   \t  "]);
    run.assert_failure();
    assert!(
        run.stderr.contains("text cannot be empty"),
        "stderr should explain the rejection, got: {}",
        run.stderr
    );
}

#[test]
fn add_basic_prints_created_uuid() {
    let env = AgletEnv::new();
    let run = env.run(["add", "Buy milk"]);
    run.assert_success();

    insta::with_settings!({ filters => snapshot_filters() }, {
        insta::assert_snapshot!(run.stdout, @"created [uuid]
    ");
    });
}

#[test]
fn add_with_note_when_and_category_persists() {
    let env = AgletEnv::new();
    create_category(&env, "Urgent");

    let add_run = env.run([
        "add",
        "Buy milk",
        "--note",
        "Two percent, organic",
        "--when",
        "2026-06-01",
        "--category",
        "Urgent",
    ]);
    add_run.assert_success();

    insta::with_settings!({ filters => snapshot_filters() }, {
        insta::assert_snapshot!("add_with_note_when_and_category_persists__add_stdout", add_run.stdout);
    });

    let item_id = common::extract_created_id(&add_run.stdout);
    let show_run = env.run(["show", &item_id]);
    show_run.assert_success();

    insta::with_settings!({ filters => snapshot_filters() }, {
        insta::assert_snapshot!("add_with_note_when_and_category_persists__show_stdout", show_run.stdout);
    });
}

#[test]
fn add_natural_language_when_parses() {
    let env = AgletEnv::new();
    let run = env.run(["add", "Tomorrow's task", "--when", "tomorrow"]);
    run.assert_success();
    assert!(
        run.stdout.contains("parsed_when="),
        "expected parsed_when feedback, got: {}",
        run.stdout
    );
}

#[test]
fn add_with_numeric_value_persists() {
    let env = AgletEnv::new();
    env.run(["category", "create", "Hours", "--type", "numeric"])
        .assert_success();

    let add_run = env.run(["add", "Work session", "--value", "Hours=2.5"]);
    add_run.assert_success();

    let item_id = common::extract_created_id(&add_run.stdout);
    let show_run = env.run(["show", &item_id]);
    show_run.assert_success();

    insta::with_settings!({ filters => snapshot_filters() }, {
        insta::assert_snapshot!(show_run.stdout);
    });
}

#[test]
fn add_unknown_hashtag_feedback_appears_only_when_relevant() {
    let env = AgletEnv::new();
    let with_unknown = env.run(["add", "Has #unknownhashtag in body"]);
    with_unknown.assert_success();
    assert!(
        with_unknown.stdout.contains("unknown_hashtags="),
        "expected unknown_hashtags warning, got: {}",
        with_unknown.stdout
    );

    let without_hashtag = env.run(["add", "No hashtag here"]);
    without_hashtag.assert_success();
    assert!(
        !without_hashtag.stdout.contains("unknown_hashtags="),
        "did not expect unknown_hashtags warning, got: {}",
        without_hashtag.stdout
    );
}

#[test]
fn show_renders_provenance_for_subsumed_categories() {
    let env = AgletEnv::new();
    create_exclusive_category(&env, "Priority");
    create_child_category(&env, "Priority", "High");

    let item_id = create_item(&env, "Important task");
    assign_category(&env, &item_id, "High");

    let show_run = env.run(["show", &item_id]);
    show_run.assert_success();

    insta::with_settings!({ filters => snapshot_filters() }, {
        insta::assert_snapshot!(show_run.stdout);
    });
}

#[test]
fn edit_text_via_positional_argument() {
    let env = AgletEnv::new();
    let item_id = create_item(&env, "Original text");

    env.run(["edit", &item_id, "Replaced text"])
        .assert_success();

    let show_run = env.run(["show", &item_id]);
    show_run.assert_success();
    assert!(
        show_run.stdout.contains("text:       Replaced text"),
        "expected new text in show output, got:\n{}",
        show_run.stdout
    );
    assert!(
        !show_run.stdout.contains("text:       Original text"),
        "old text should be gone, got:\n{}",
        show_run.stdout
    );
}

#[test]
fn edit_note_replace_overwrites_full_note() {
    let env = AgletEnv::new();
    let item_id = create_item(&env, "Task");
    env.run(["edit", &item_id, "--note", "First note"])
        .assert_success();
    env.run(["edit", &item_id, "--note", "Replacement note"])
        .assert_success();

    let show_run = env.run(["show", &item_id]);
    show_run.assert_success();
    assert!(
        show_run.stdout.contains("note:       Replacement note"),
        "note should be replaced, got:\n{}",
        show_run.stdout
    );
    assert!(
        !show_run.stdout.contains("First note"),
        "old note text should be gone, got:\n{}",
        show_run.stdout
    );
}

#[test]
fn edit_append_note_concatenates_with_newline() {
    let env = AgletEnv::new();
    let item_id = create_item(&env, "Task");
    env.run(["edit", &item_id, "--note", "Line one"])
        .assert_success();
    env.run(["edit", &item_id, "--append-note", "Line two"])
        .assert_success();

    let show_run = env.run(["show", &item_id]);
    show_run.assert_success();
    assert!(
        show_run.stdout.contains("Line one"),
        "first line should remain: {}",
        show_run.stdout
    );
    assert!(
        show_run.stdout.contains("Line two"),
        "appended line should be present: {}",
        show_run.stdout
    );
}

#[test]
fn edit_note_stdin_replaces_note_from_stdin() {
    let env = AgletEnv::new();
    let item_id = create_item(&env, "Task");

    let assert = env
        .cmd()
        .args(["edit", &item_id, "--note-stdin"])
        .write_stdin("first\nsecond\n")
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains("updated"), "got: {}", stdout);

    let show_run = env.run(["show", &item_id]);
    show_run.assert_success();
    assert!(
        show_run.stdout.contains("first") && show_run.stdout.contains("second"),
        "stdin lines should be in note, got:\n{}",
        show_run.stdout
    );
}

#[test]
fn edit_clear_note_removes_note_entirely() {
    let env = AgletEnv::new();
    let item_id = create_item(&env, "Task");
    env.run(["edit", &item_id, "--note", "Will be cleared"])
        .assert_success();
    env.run(["edit", &item_id, "--clear-note"]).assert_success();

    let show_run = env.run(["show", &item_id]);
    show_run.assert_success();
    assert!(
        !show_run.stdout.contains("Will be cleared"),
        "old note text should be gone, got:\n{}",
        show_run.stdout
    );
}

#[test]
fn edit_done_toggles_status() {
    let env = AgletEnv::new();
    create_category(&env, "Inbox");
    let item_id = create_item(&env, "Task to complete");
    assign_category(&env, &item_id, "Inbox");

    let mark_done = env.run(["edit", &item_id, "--done", "true"]);
    mark_done.assert_success();
    assert!(
        mark_done.stdout.contains("marked done"),
        "stdout should report done, got: {}",
        mark_done.stdout
    );

    let show_after_done = env.run(["show", &item_id]);
    show_after_done.assert_success();
    assert!(
        show_after_done.stdout.contains("status:     done"),
        "show should report done status, got:\n{}",
        show_after_done.stdout
    );

    let mark_undone = env.run(["edit", &item_id, "--done", "false"]);
    mark_undone.assert_success();
    assert!(
        mark_undone.stdout.contains("marked not-done"),
        "stdout should report not-done, got: {}",
        mark_undone.stdout
    );

    let show_after_undone = env.run(["show", &item_id]);
    show_after_undone.assert_success();
    assert!(
        show_after_undone.stdout.contains("status:     open"),
        "show should report open status, got:\n{}",
        show_after_undone.stdout
    );
}

#[test]
fn edit_when_then_clear_when() {
    let env = AgletEnv::new();
    let item_id = create_item(&env, "Task with date");

    env.run(["edit", &item_id, "--when", "2026-07-15"])
        .assert_success();
    let show_with = env.run(["show", &item_id]);
    show_with.assert_success();
    assert!(
        show_with.stdout.contains("when:       2026-07-15T00:00:00"),
        "show should display set when, got:\n{}",
        show_with.stdout
    );

    env.run(["edit", &item_id, "--clear-when"]).assert_success();
    let show_cleared = env.run(["show", &item_id]);
    show_cleared.assert_success();
    assert!(
        show_cleared.stdout.contains("when:       -"),
        "show should display cleared when, got:\n{}",
        show_cleared.stdout
    );

    // A repeat has nothing to count from without a date, so it goes too.
    env.run(["edit", &item_id, "--recurrence", "every friday"])
        .assert_success();
    let cleared = env.run(["edit", &item_id, "--clear-when"]);
    assert!(cleared.stdout.contains("cleared recurrence"));
    let shown = env.run(["show", &item_id]).stdout;
    assert!(!shown.to_lowercase().contains("friday"), "{shown}");
}

#[test]
fn edit_recurrence_then_clear_recurrence() {
    let env = AgletEnv::new();
    let item_id = create_item(&env, "Daily task");
    env.run(["edit", &item_id, "--when", "2026-07-15"])
        .assert_success();

    env.run(["edit", &item_id, "--recurrence", "daily"])
        .assert_success();
    let show_with = env.run(["show", &item_id]);
    show_with.assert_success();
    assert!(
        show_with.stdout.to_lowercase().contains("daily")
            || show_with.stdout.contains("recurrence"),
        "show should display recurrence, got:\n{}",
        show_with.stdout
    );

    env.run(["edit", &item_id, "--clear-recurrence"])
        .assert_success();
    let show_cleared = env.run(["show", &item_id]);
    show_cleared.assert_success();
    assert!(
        !show_cleared
            .stdout
            .to_lowercase()
            .contains("recurrence: daily"),
        "recurrence should be cleared, got:\n{}",
        show_cleared.stdout
    );
}

#[test]
fn short_uuid_prefix_works_for_show_and_edit() {
    let env = AgletEnv::new();
    let item_id = create_item(&env, "Prefix lookup test");
    let prefix: String = item_id.chars().take(8).collect();

    let show_run = env.run(["show", &prefix]);
    show_run.assert_success();
    assert!(
        show_run.stdout.contains(&item_id),
        "show by prefix should resolve to the full UUID, got:\n{}",
        show_run.stdout
    );

    env.run(["edit", &prefix, "Updated via prefix"])
        .assert_success();
    let after = env.run(["show", &item_id]);
    after.assert_success();
    assert!(
        after.stdout.contains("text:       Updated via prefix"),
        "edit by prefix should update text, got:\n{}",
        after.stdout
    );
}

#[test]
fn edit_unknown_item_fails_with_nonzero_exit() {
    let env = AgletEnv::new();
    let run = env.run(["edit", "deadbeef", "--note", "x"]);
    run.assert_failure();
    let lower = run.stderr.to_lowercase();
    assert!(
        lower.contains("invalid item id")
            || lower.contains("no item found")
            || lower.contains("not found"),
        "stderr should explain missing item, got: {}",
        run.stderr
    );
}

/// `aglet add ... | awk '/^created /{print $2; exit}'` closes the pipe early.
#[test]
fn a_reader_that_stops_early_does_not_cause_a_panic() {
    let env = AgletEnv::new();
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("aglet"))
        .args(["--db".as_ref(), env.db_path().as_os_str()])
        .args(["add", "Paint the porch"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn aglet");
    drop(child.stdout.take());
    let output = child.wait_with_output().expect("wait");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(stderr, "");
    assert!(env.run(["list"]).stdout.contains("Paint the porch"));
}

#[test]
fn done_takes_several_ids_and_changes_nothing_if_one_is_refused() {
    let env = AgletEnv::new();
    create_category(&env, "Reference");
    env.run(["category", "update", "Reference", "--actionable", "false"])
        .assert_success();
    let rent = create_item(&env, "Pay rent every month on the 1st");
    let milk = create_item(&env, "Buy milk");
    let policy = create_item(&env, "Travel policy");
    assign_category(&env, &policy, "Reference");

    let refused = env.run(["done", &rent, &policy]);
    refused.assert_failure();
    assert!(
        refused.stderr.contains("Travel policy"),
        "{}",
        refused.stderr
    );
    assert!(!env.run(["show", &rent]).stdout.contains("status:     done"));

    let run = env.run(["done", &rent, &milk[..8], &milk]);
    run.assert_success();
    let lines: Vec<&str> = run.stdout.lines().collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with(&format!("marked done {rent}; successor created: ")));
    assert_eq!(lines[1], format!("marked done {milk}"));
    let again = env.run(["done", &milk]);
    again.assert_success();
    assert_eq!(again.stdout, format!("already done {milk}\n"));
}

#[test]
fn edit_adds_categories_and_suggests_the_name_after_a_typo() {
    let env = AgletEnv::new();
    create_category(&env, "Urgent");
    env.run(["category", "create", "Cost", "--type", "numeric"])
        .assert_success();
    let item = create_item(&env, "Fix the gutter");

    let typo = env.run(["edit", &item, "New title", "--category", "Urgnet"]);
    typo.assert_failure();
    let expected = "category not found: Urgnet. Did you mean \"Urgent\"?";
    assert!(typo.stderr.contains(expected), "{}", typo.stderr);
    let unlike = env.run(["edit", &item, "--category", "xyz"]);
    assert!(!unlike.stderr.contains("Did you mean"), "{}", unlike.stderr);

    env.run(["edit", &item, "--category", "Urgent", "--value", "Cost=300"])
        .assert_success();
    let shown = env.run(["show", &item]).stdout;
    assert!(shown.contains("Fix the gutter"), "{shown}");
    assert!(
        shown.contains("Urgent") && shown.contains("Cost = 300"),
        "{shown}"
    );
}

#[test]
fn ready_prints_one_line_per_item_unless_verbose() {
    let env = AgletEnv::new();
    create_category(&env, "Ready");
    create_category(&env, "Claimed");
    let store = aglet_core::store::Store::open(env.db_path()).expect("open store");
    let categories = store.get_hierarchy().expect("categories");
    let id = |name: &str| categories.iter().find(|c| c.name == name).map(|c| c.id);
    store
        .set_workflow_config(&aglet_core::workflow::WorkflowConfig {
            ready_category_id: id("Ready"),
            claim_category_id: id("Claimed"),
        })
        .expect("set workflow");
    let item = env.run([
        "add",
        "Fix the gutter",
        "--note",
        "Both ends",
        "--category",
        "Ready",
    ]);
    let id = common::extract_created_id(&item.stdout);

    let compact = env.run(["ready"]).stdout;
    let row = compact.lines().find(|line| line.contains("Fix the gutter"));
    let row = row.expect("the item's row");
    assert!(row.contains(&id[..8]) && row.contains("Ready"), "{compact}");
    assert!(!compact.contains(&id), "{compact}");
    let verbose = env.run(["ready", "--verbose"]).stdout;
    assert!(verbose.contains(&id), "{verbose}");
}

#[test]
fn a_datebook_takes_columns_a_total_and_a_saved_sort_but_no_sections() {
    let env = AgletEnv::new();
    let ok = |args: &[&str]| {
        let run = env.run(args);
        run.assert_success();
        run.stdout
    };
    ok(&["category", "create", "Cost", "--type", "numeric"]);
    ok(&["add", "Paper", "--when", "today", "--value", "Cost=20"]);
    ok(&["add", "Ink", "--when", "today", "--value", "Cost=5"]);
    ok(&["view", "create-datebook", "Budget"]);
    ok(&[
        "view",
        "column",
        "add",
        "Budget",
        "0",
        "Cost",
        "--summary",
        "sum",
    ]);
    ok(&["view", "section", "update", "Budget", "0", "--sort", "Cost"]);

    let shown = ok(&["view", "show", "Budget"]);
    let (ink, paper) = (shown.find("Ink"), shown.find("Paper"));
    assert!(ink.is_some() && ink < paper, "{shown}");
    assert!(shown.contains("25"), "{shown}");

    let refused = env.run(["view", "section", "add", "Budget", "Extra"]);
    refused.assert_failure();
    assert!(
        refused.stderr.contains("is a datebook"),
        "{}",
        refused.stderr
    );
}

#[test]
fn when_sets_the_repeat_that_the_date_names() {
    let env = AgletEnv::new();
    let item = create_item(&env, "Pay the gardener");
    let edited = env.run(["edit", &item, "--when", "every friday"]);
    edited.assert_success();
    assert!(
        edited.stdout.contains("recurrence=every Friday"),
        "{}",
        edited.stdout
    );
    // A plain date moves the item and keeps its repeat.
    env.run(["edit", &item, "--when", "2027-01-05"])
        .assert_success();
    let shown = env.run(["show", &item]).stdout;
    assert!(shown.contains("recurrence: every Friday"), "{shown}");
    assert!(shown.contains("2027-01-05"), "{shown}");

    let added = env.run(["add", "Call the bank", "--when", "monthly on the 15th"]);
    added.assert_success();
    assert!(
        added.stdout.contains("recurrence=monthly on the 15th"),
        "{}",
        added.stdout
    );
}

#[test]
fn export_includes_numeric_values() {
    let env = AgletEnv::new();
    env.run(["category", "create", "Amount", "--type", "numeric"])
        .assert_success();
    env.run(["add", "Rent", "--value", "Amount=-1500.25"])
        .assert_success();
    let exported = env.run(["export"]).stdout;
    assert!(
        exported.contains("- Categories: Amount = -1500.25\n"),
        "{exported}"
    );
}

#[test]
fn set_when_takes_a_number_of_days() {
    let env = AgletEnv::new();
    create_category(&env, "Later");
    for (days, shown) in [
        ("+7", "SetWhen 7 days from today"),
        ("-2", "SetWhen 2 days ago"),
    ] {
        env.run(["category", "add-action", "Later", "--set-when", days])
            .assert_success();
        let category = env.run(["category", "show", "Later"]).stdout;
        assert!(category.contains(shown), "{category}");
    }
}

#[test]
fn entry_and_done_columns_show_their_day() {
    let env = AgletEnv::new();
    let item = create_item(&env, "Buy paper");
    env.run(["view", "create", "Log"]).assert_success();
    env.run(["view", "section", "add", "Log", "All"])
        .assert_success();
    for name in ["Entry", "done"] {
        env.run(["view", "column", "add", "Log", "0", name])
            .assert_success();
    }
    let today = jiff::Zoned::now().date().to_string();
    let days = || {
        let view = env.run(["view", "show", "Log", "--sort", "done"]);
        view.assert_success();
        view.stdout.matches(&today).count()
    };
    assert_eq!(days(), 1);
    env.run(["done", &item]).assert_success();
    assert_eq!(days(), 2);
}

#[test]
fn a_condition_reads_a_date_category() {
    let env = AgletEnv::new();
    for args in [
        &["category", "create", "Due", "--type", "date"][..],
        &["category", "create", "Late"],
        &["category", "create", "Topic"],
    ] {
        env.run(args).assert_success();
    }
    // Dated before the condition exists, so adding it has to check old items.
    let report = create_item(&env, "Write the report");
    env.run(["edit", &report, "--value", "Due=2020-01-08"])
        .assert_success();

    let add_condition = |source: &str| {
        let args = ["category", "add-date-condition", "Late"];
        env.run([&args[..], &["--source", source, "--before", "today"]].concat())
    };
    let refused = add_condition("Topic");
    assert!(
        refused.stderr.contains("has no dates"),
        "{}",
        refused.stderr
    );
    let added = add_condition("due");
    added.assert_success();
    assert!(
        added.stdout.contains("Due before today"),
        "{}",
        added.stdout
    );

    let late = || {
        let list = env.run(["list", "--category", "Late"]);
        list.stdout.contains("Write the report")
    };
    assert!(late());
    env.run(["edit", &report, "--value", "Due=2999-01-08"])
        .assert_success();
    assert!(!late());
    env.run(["edit", &report, "--value", "Due=2020-01-08"])
        .assert_success();
    assert!(late());
    env.run(["category", "unassign", &report, "Due"])
        .assert_success();
    assert!(!late());

    // The condition follows a rename, and protects its category.
    env.run(["category", "rename", "Due", "Deadline"])
        .assert_success();
    let shown = env.run(["category", "show", "Late"]).stdout;
    assert!(shown.contains("Deadline before today"), "{shown}");
    let refused = env.run(["category", "delete", "Deadline"]);
    assert!(
        refused.stderr.contains("a condition on Late"),
        "{}",
        refused.stderr
    );
}

#[test]
fn a_date_category_holds_a_date_next_to_when() {
    let env = AgletEnv::new();
    env.run(["category", "create", "Due", "--type", "date"])
        .assert_success();
    let added = env.run([
        "add",
        "Write the report 2027-01-04",
        "--value",
        "Due=2027-01-08 17:00",
    ]);
    added.assert_success();
    let report = common::extract_created_id(&added.stdout);
    let shown = env.run(["show", &report]).stdout;
    assert!(shown.contains("2027-01-04"), "{shown}");
    assert!(shown.contains("Due = 2027-01-08 17:00"), "{shown}");

    let slides = create_item(&env, "Draw the slides");
    env.run(["category", "set-value", &slides, "due", "Jan 6, 2027"])
        .assert_success();
    create_item(&env, "Tidy the desk");

    env.run(["view", "create", "Deadlines"]).assert_success();
    env.run(["view", "section", "add", "Deadlines", "All"])
        .assert_success();
    env.run(["view", "column", "add", "Deadlines", "0", "Due"])
        .assert_success();
    let view = env.run(["view", "show", "Deadlines", "--sort", "Due"]);
    view.assert_success();
    let at = |text: &str| view.stdout.find(text).unwrap_or_else(|| panic!("{text}"));
    assert!(at("Draw the slides") < at("Write the report"));
    assert!(at("Write the report") < at("Tidy the desk"));
    assert!(view.stdout.contains("2027-01-06"), "{}", view.stdout);

    // Deleting and restoring keeps the date.
    env.run(["delete", &slides]).assert_success();
    let log = env.run(["deleted"]).stdout;
    let log_id = log
        .split_whitespace()
        .find(|word| word.len() == 36 && *word != slides)
        .expect("log id");
    env.run(["restore", log_id]).assert_success();
    let exported = env.run(["export"]).stdout;
    assert!(
        exported.contains("- Categories: Due = 2027-01-06\n"),
        "{exported}"
    );

    env.run(["category", "unassign", &slides, "Due"])
        .assert_success();
    assert!(!env.run(["show", &slides]).stdout.contains("Due"));
}

#[test]
fn a_date_category_refuses_what_is_not_one_date() {
    let env = AgletEnv::new();
    env.run(["category", "create", "Due", "--type", "date"])
        .assert_success();
    let item = create_item(&env, "Write the report");
    for (args, expected) in [
        (["edit", &item, "--value", "Due=every friday"], "repeats"),
        (["edit", &item, "--value", "Due=soon"], "could not parse"),
        (
            ["edit", &item, "--category", "Due"],
            "--value \"Due=<date>\"",
        ),
        (["category", "assign", &item, "Due"], "set-value"),
        (["category", "create", "Late", "--parent=Due"], "leaves"),
        (
            ["category", "update", "Due", "--type=tag"],
            "cannot convert",
        ),
    ] {
        let run = env.run(args);
        run.assert_failure();
        assert!(run.stderr.contains(expected), "{args:?}: {}", run.stderr);
    }
    assert!(!env.run(["show", &item]).stdout.contains("Due"));
}

#[test]
fn csv_import_fills_a_date_category() {
    let env = AgletEnv::new();
    env.run(["category", "create", "Due", "--type", "date"])
        .assert_success();
    let csv = env.db_path().with_extension("csv");
    std::fs::write(&csv, "Title,Deadline\nPay rent,2027-02-01\nRest,\n").expect("write csv");
    let path = csv.to_str().expect("utf-8 path");
    env.run([
        "import",
        "csv",
        path,
        "--title-col",
        "Title",
        "--value-col",
        "Deadline=Due",
    ])
    .assert_success();
    let exported = env.run(["export"]).stdout;
    assert_eq!(
        exported.matches("Due = 2027-02-01").count(),
        1,
        "{exported}"
    );
}

#[test]
fn json_rows_carry_numbers_and_dates() {
    let env = AgletEnv::new();
    for (name, kind) in [("Cost", "numeric"), ("Due", "date")] {
        env.run(["category", "create", name, "--type", kind])
            .assert_success();
    }
    env.run([
        "add",
        "Paper",
        "--value",
        "Cost=12.50",
        "--value",
        "Due=2027-02-01",
    ])
    .assert_success();
    env.run(["add", "Rest"]).assert_success();
    let listed = env.run(["list", "--format", "json"]);
    let output: serde_json::Value = serde_json::from_str(&listed.stdout).expect("json");
    let rows = format!("{output}");
    assert!(
        rows.contains(r#""values":{"Cost":"12.50","Due":"2027-02-01T00:00:00"}"#),
        "{rows}"
    );
    assert_eq!(rows.matches("\"values\"").count(), 1, "{rows}");
}

#[test]
fn a_datebook_browses_backward_with_a_negative_offset() {
    let env = AgletEnv::new();
    env.run(["view", "create-datebook", "Days"])
        .assert_success();
    env.run(["view", "datebook-browse", "Days", "--offset", "-1"])
        .assert_success();
}

#[test]
fn restore_brings_back_links_and_says_which_it_cannot() {
    let env = AgletEnv::new();
    let paint = create_item(&env, "Buy paint");
    let wall = create_item(&env, "Paint the wall");
    env.run(["link", "depends-on", &wall, &paint])
        .assert_success();
    env.run(["delete", &paint]).assert_success();
    env.run(["delete", &wall]).assert_success();
    let deleted = env.run(["deleted"]).stdout;
    let restore = |text: &str| {
        let line = deleted.lines().find(|line| line.ends_with(text)).unwrap();
        let run = env.run(["restore", line.split(' ').next().unwrap()]);
        run.assert_success();
        run.stdout
    };
    assert!(restore("Buy paint").contains("links not restored: 1"));
    assert!(!restore("Paint the wall").contains("not restored"));
    let shown = env.run(["show", &wall]).stdout;
    assert!(shown.contains("Buy paint"), "{shown}");
}

#[test]
fn a_datebook_places_items_by_a_date_category() {
    let env = AgletEnv::new();
    for (name, kind) in [("Due", "date"), ("Work", "tag")] {
        env.run(["category", "create", name, "--type", kind])
            .assert_success();
    }
    let datebook = |name: &'static str, source: &'static str| {
        env.run([
            "view",
            "create-datebook",
            name,
            "--anchor",
            "today",
            "--date-source",
            source,
        ])
    };
    datebook("Deadlines", "due").assert_success();
    let refused = datebook("Broken", "Work");
    refused.assert_failure();
    assert!(
        refused.stderr.contains("has no dates"),
        "{}",
        refused.stderr
    );

    env.run(["add", "Pay rent", "--value", "Due=tomorrow"])
        .assert_success();
    env.run(["add", "Call Sam", "--when", "tomorrow"])
        .assert_success();
    let shown = env.run(["view", "show", "Deadlines"]).stdout;
    let (rent, sam) = (shown.find("Pay rent"), shown.find("Call Sam"));
    let undated = shown.find("## Other");
    assert!(rent.is_some() && rent < undated, "{shown}");
    assert!(undated.is_some() && undated < sam, "{shown}");

    // With an end, an item is in every section from its start to its end.
    let schedule = |name: &'static str, end: &'static str| {
        env.run([
            "view",
            "create-datebook",
            name,
            "--anchor",
            "today",
            "--end-source",
            end,
        ])
    };
    schedule("Schedule", "Due").assert_success();
    schedule("Broken", "when").assert_failure();
    env.run(["add", "Paint", "--when", "today", "--value", "Due=tomorrow"])
        .assert_success();
    env.run(["view", "clone", "Schedule", "Copy"])
        .assert_success();
    let shown = env.run(["view", "show", "Copy"]).stdout;
    assert_eq!(shown.matches("Paint").count(), 2, "{shown}");

    let refused = env.run(["category", "delete", "Due"]);
    refused.assert_failure();
    assert!(refused.stderr.contains("the datebook Deadlines"));
}

#[test]
fn view_pdf_writes_a_file_and_does_not_replace_one() {
    let env = AgletEnv::new();
    env.run(["add", "Pay rent"]).assert_success();
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("plan.pdf");
    let pdf = |more: &[&str]| {
        let mut args = vec![
            "view",
            "pdf",
            "all items",
            "-o",
            file.to_str().expect("path"),
        ];
        args.extend(more);
        env.run(args)
    };
    let wrote = pdf(&[]);
    wrote.assert_success();
    assert!(wrote.stdout.contains("(1 page)"), "{}", wrote.stdout);
    let letter = std::fs::read(&file).expect("the PDF");
    assert!(letter.starts_with(b"%PDF-"));

    let refused = pdf(&["--paper", "a4"]);
    refused.assert_failure();
    assert!(refused.stderr.contains("--force"), "{}", refused.stderr);
    assert_eq!(std::fs::read(&file).expect("the PDF"), letter);
    pdf(&["--paper", "a4", "--landscape", "--notes", "--force"]).assert_success();
    assert_ne!(std::fs::read(&file).expect("the PDF"), letter);
}
