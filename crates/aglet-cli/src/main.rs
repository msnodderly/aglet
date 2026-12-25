use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use aglet_core::aglet::{Aglet, SaveOptions};
use aglet_core::date_rules::{
    parse_date_value_expr, render_date_condition, render_date_value_expr,
};
use aglet_core::dates::BasicDateParser;
use aglet_core::error::AgletError;
use aglet_core::matcher::{unknown_hashtag_tokens, SubstringClassifier};
use aglet_core::model::{
    Action, Category, CategoryId, CategoryValue, CategoryValueKind, Column, ColumnKind, Condition,
    ConditionMatchMode, Criterion, CriterionMode, DateCompareOp, DateMatcher, DateSource,
    DatebookAnchor, DatebookConfig, DatebookInterval, DatebookPeriod, EmptySections, Item, ItemId,
    Query, RecurrenceRule, Section, SummaryFn, View,
};
use aglet_core::numeric_format::NumericAggregate;
use aglet_core::query::{
    category_name_map, compare_items_by_sort_keys, display_category_ids, evaluate_query,
    resolve_view, section_column_cell, section_column_header, SortDirection, SortField, SortKey,
    ViewResult,
};
use aglet_core::store::{Store, DEFAULT_VIEW_NAME};
use aglet_core::workflow::{
    blocked_item_ids, build_ready_queue_view, claimable_item_ids, resolve_workflow_config,
    retain_items_by_dependency_state, workflow_setup_error_message, READY_QUEUE_VIEW_NAME,
};
use clap::{Args, Parser, Subcommand, ValueEnum};
use jiff::civil::DateTime;
use rust_decimal::Decimal;
use serde::Serialize;
use uuid::Uuid;

/// Replaces the standard macros in this crate; see `output::print_out`.
macro_rules! print {
    ($($arg:tt)*) => { $crate::output::print_out(format_args!($($arg)*)) };
}
macro_rules! println {
    () => { print!("\n") };
    ($($arg:tt)*) => { print!("{}\n", format_args!($($arg)*)) };
}

mod args;
mod category;
mod import;
mod item;
mod link;
mod output;
mod pdf;
mod resolve;
mod view;

use args::*;
use category::*;
use import::*;
use item::*;
use link::*;
use output::*;
use pdf::cmd_view_pdf;
use resolve::*;
use view::*;

/// Command error. Any error type converts with `?`; `main` prints its message.
type CliError = Box<dyn std::error::Error>;
type CliResult<T = ()> = Result<T, CliError>;

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn run() -> CliResult {
    let cli = Cli::parse();
    let db_path = resolve_db_path(cli.db)?;
    if let Some(debug) = tui_launch_debug(&cli.command) {
        return Ok(aglet_tui::run_with_options(&db_path, debug)?);
    }
    let command = cli.command.expect("non-TUI command should be present");

    let store = Store::open(&db_path)?;
    let classifier = SubstringClassifier;
    let aglet = Aglet::new(&store, &classifier);
    temporal_reevaluate_before_command(&aglet)?;

    // `aglet item <verb>` shares the top-level command handlers.
    let outcome = match command {
        Command::Add(args) | Command::Item(ItemCommand::Add(args)) => cmd_add(
            &aglet,
            args.text,
            args.note,
            args.when,
            args.categories,
            args.values,
        ),
        Command::Edit(args) | Command::Item(ItemCommand::Edit(args)) => cmd_edit(
            &aglet,
            args.item_id,
            args.text,
            args.note,
            args.append_note,
            note_from_stdin_flag(args.note_stdin)?,
            args.clear_note,
            args.done,
            args.when,
            args.clear_when,
            args.recurrence,
            args.clear_recurrence,
            args.categories,
            args.values,
        ),
        Command::Done { item_ids } => cmd_done(&aglet, item_ids),
        Command::Show { item_id } | Command::Item(ItemCommand::Show { item_id }) => {
            cmd_show(&store, item_id)
        }
        Command::Claim { item_id } => cmd_claim(&aglet, &store, item_id),
        Command::Ready {
            sort,
            format,
            verbose,
        } => cmd_ready(&store, sort, format, table_style_from_verbose(verbose)),
        Command::Release { item_id } => cmd_release(&aglet, &store, item_id),
        Command::List(args) | Command::Item(ItemCommand::List(args)) => cmd_list(
            &store,
            args.view,
            ListFilters {
                all_categories: args.category,
                any_categories: args.any_category,
                exclude_categories: args.exclude_category,
                dependency_state_filter: dependency_state_filter_from_flags(
                    args.blocked,
                    args.not_blocked,
                ),
                value_eq: args.value_eq,
                value_in: args.value_in,
                value_max: args.value_max,
                include_done: args.include_done,
            },
            args.sort,
            args.format,
            table_style_from_verbose(args.verbose),
        ),
        Command::Search {
            query,
            format,
            blocked,
            not_blocked,
            include_done,
            verbose,
        } => cmd_search(
            &store,
            query,
            format,
            dependency_state_filter_from_flags(blocked, not_blocked),
            include_done,
            table_style_from_verbose(verbose),
        ),
        Command::Export {
            view,
            include_links,
        } => cmd_export(&store, view, include_links),
        Command::Delete { item_id } | Command::Item(ItemCommand::Delete { item_id }) => {
            cmd_delete(&aglet, item_id)
        }
        Command::Deleted => cmd_deleted(&store),
        Command::Restore { log_id } => cmd_restore(&aglet, log_id),
        Command::Category { command } => cmd_category(&aglet, &store, command),
        Command::View { command } => cmd_view(&aglet, &store, command),
        Command::Import { command } => cmd_import(&aglet, &store, command),
        Command::Link { command } => cmd_link(&aglet, command),
        Command::Unlink { command } => cmd_unlink(&aglet, command),
        Command::Tui { .. } => Ok(()),
    };
    // Also after an error, which can follow a change that was saved.
    classify_successors(&aglet);
    outcome
}

/// Asks the LLM about the next occurrences the command created. It runs after
/// the command, so the write lock is not held while waiting. They are saved by
/// now, so a failure is only a warning.
fn classify_successors(aglet: &Aglet<'_>) {
    let classified = aglet.take_unclassified_successors().map(|item_ids| {
        for item_id in item_ids {
            if let Err(err) = aglet.classify_item_semantic_after_save(item_id) {
                eprintln!("warning: classification failed for {item_id}: {err}");
            }
        }
    });
    if let Err(err) = classified {
        eprintln!("warning: next occurrences not classified: {err}");
    }
}

fn tui_launch_debug(command: &Option<Command>) -> Option<bool> {
    match command {
        None => Some(false),
        Some(Command::Tui { debug }) => Some(*debug),
        Some(_) => None,
    }
}

/// Reads the replacement note from stdin when `--note-stdin` is set.
fn note_from_stdin_flag(note_stdin: bool) -> CliResult<Option<String>> {
    note_stdin
        .then(|| read_note_from_stdin(&mut io::stdin().lock()))
        .transpose()
}

/// `--db`/`AGLET_DB`, then the legacy `AGENDA_DB`, then `~/.aglet/default.ag`
/// (or `~/.agenda/default.ag` when only that exists). Creates the parent
/// directory.
fn resolve_db_path(db_opt: Option<PathBuf>) -> CliResult<PathBuf> {
    let legacy_env = env::var("AGENDA_DB").ok().filter(|path| !path.is_empty());
    let path = match db_opt.or(legacy_env.map(PathBuf::from)) {
        Some(path) => path,
        None => {
            let home = PathBuf::from(env::var("HOME").map_err(|_| "HOME is not set")?);
            let new_path = home.join(".aglet").join("default.ag");
            let legacy_path = home.join(".agenda").join("default.ag");
            if !new_path.exists() && legacy_path.exists() {
                eprintln!(
                    "note: using legacy database at {} (set AGLET_DB or --db to override)",
                    legacy_path.display()
                );
                legacy_path
            } else {
                new_path
            }
        }
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok(path)
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
