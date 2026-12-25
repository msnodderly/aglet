use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use jiff::civil::DateTime;
use jiff::Timestamp;
use rusqlite::types::{Type, Value};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Params, Row, RowIndex};
use rust_decimal::Decimal;
use serde::de::DeserializeOwned;
use serde::Serialize;
use uuid::Uuid;

use crate::classification::{
    CandidateAssignment, ClassificationConfig, ClassificationSuggestion, SuggestionStatus,
    CLASSIFICATION_CONFIG_KEY,
};
use crate::error::{AgletError, Result};
use crate::model::{
    is_reserved_category_name, Assignment, AssignmentExplanation, AssignmentSource, Category,
    CategoryId, CategoryValueKind, Condition, ConditionMatchMode, DateSource, DeletionLogEntry,
    Item, ItemId, ItemLink, ItemLinkKind, ItemLinksForItem, View, RESERVED_CATEGORY_NAMES,
};
use crate::workflow::{WorkflowConfig, READY_QUEUE_VIEW_NAME, WORKFLOW_CONFIG_KEY};

const SCHEMA_VERSION: i32 = 23;
/// App setting that marks a file whose done times are all in local time.
const DONE_DATES_LOCAL_KEY: &str = "done_dates_local";
/// App setting naming what the last run of the rules over every item was for
/// (`Aglet::rule_run_inputs`). A category change deletes it.
const RULES_CHECKED_KEY: &str = "rules.checked_for";
/// App settings with this prefix and an item id name the items written since
/// the rules last ran on them.
const RULES_RECHECK_PREFIX: &str = "rules.recheck.";
pub const DEFAULT_VIEW_NAME: &str = "All Items";
/// How long a write waits for another connection's write to finish.
const LOCK_WAIT: Duration = Duration::from_secs(2);
/// How long a preview waits. Previews run on every picker movement, so a
/// busy writer must not stall the UI for the full `LOCK_WAIT`.
pub const PREVIEW_LOCK_WAIT: Duration = Duration::from_millis(100);

pub fn canonical_system_view_name(name: &str) -> Option<&'static str> {
    [DEFAULT_VIEW_NAME, READY_QUEUE_VIEW_NAME]
        .into_iter()
        .find(|system| system.eq_ignore_ascii_case(name))
}

pub fn is_system_view_name(name: &str) -> bool {
    canonical_system_view_name(name).is_some()
}

const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS items (
    id                        TEXT PRIMARY KEY,
    text                      TEXT NOT NULL,
    note                      TEXT,
    created_at                TEXT NOT NULL,
    modified_at               TEXT NOT NULL,
    entry_date                TEXT NOT NULL,
    when_date                 TEXT,
    done_date                 TEXT,
    is_done                   INTEGER NOT NULL DEFAULT 0,
    recurrence_rule_json      TEXT,
    recurrence_series_id      TEXT,
    recurrence_parent_item_id TEXT
);

CREATE TABLE IF NOT EXISTS categories (
    id                     TEXT PRIMARY KEY,
    name                   TEXT NOT NULL UNIQUE COLLATE NOCASE,
    parent_id              TEXT REFERENCES categories(id),
    is_exclusive           INTEGER NOT NULL DEFAULT 0,
    is_actionable          INTEGER NOT NULL DEFAULT 1,
    enable_implicit_string INTEGER NOT NULL DEFAULT 1,
    enable_semantic_classification INTEGER NOT NULL DEFAULT 1,
    match_category_name    INTEGER NOT NULL DEFAULT 1,
    also_match_json        TEXT NOT NULL DEFAULT '[]',
    note                   TEXT,
    created_at             TEXT NOT NULL,
    modified_at            TEXT NOT NULL,
    condition_match_mode   TEXT NOT NULL DEFAULT 'Any',
    sort_order             INTEGER NOT NULL DEFAULT 0,
    conditions_json        TEXT NOT NULL DEFAULT '[]',
    actions_json           TEXT NOT NULL DEFAULT '[]',
    value_kind             TEXT NOT NULL DEFAULT 'Tag',
    numeric_format_json    TEXT NOT NULL DEFAULT 'null',
    allow_delete_action    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS assignments (
    item_id     TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    category_id TEXT NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
    assigned_at TEXT NOT NULL,
    sticky      INTEGER NOT NULL DEFAULT 1,
    origin      TEXT,
    explanation_json TEXT NOT NULL,
    numeric_value TEXT,
    date_value  TEXT,
    PRIMARY KEY (item_id, category_id)
);

CREATE TABLE IF NOT EXISTS views (
    id                          TEXT PRIMARY KEY,
    name                        TEXT NOT NULL UNIQUE,
    criteria_json               TEXT NOT NULL DEFAULT '{}',
    sections_json               TEXT NOT NULL DEFAULT '[]',
    columns_json                TEXT NOT NULL DEFAULT '[]',
    show_unmatched              INTEGER NOT NULL DEFAULT 1,
    unmatched_label             TEXT NOT NULL DEFAULT 'Unassigned',
    remove_from_view_unassign_json TEXT NOT NULL DEFAULT '[]',
    category_aliases_json       TEXT NOT NULL DEFAULT '{}',
    item_column_label           TEXT,
    board_display_mode          TEXT NOT NULL DEFAULT 'SingleLine',
    section_flow                TEXT NOT NULL DEFAULT 'Vertical',
    empty_sections              TEXT NOT NULL DEFAULT 'Show',
    hide_dependent_items        INTEGER NOT NULL DEFAULT 0,
    datebook_config_json        TEXT
);

CREATE TABLE IF NOT EXISTS deletion_log (
    id               TEXT PRIMARY KEY,
    item_id          TEXT NOT NULL,
    text             TEXT NOT NULL,
    note             TEXT,
    entry_date       TEXT NOT NULL,
    when_date        TEXT,
    done_date        TEXT,
    is_done          INTEGER NOT NULL DEFAULT 0,
    assignments_json TEXT NOT NULL DEFAULT '{}',
    deleted_at       TEXT NOT NULL,
    deleted_by       TEXT NOT NULL,
    created_at                TEXT,
    recurrence_rule_json      TEXT,
    recurrence_series_id      TEXT,
    recurrence_parent_item_id TEXT,
    links_json                TEXT NOT NULL DEFAULT '[]',
    vetoes_json               TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE IF NOT EXISTS item_links (
    item_id       TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    other_item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    kind          TEXT NOT NULL,
    created_at    TEXT NOT NULL,
    origin        TEXT,
    metadata_json TEXT NOT NULL DEFAULT '{}',
    PRIMARY KEY (item_id, other_item_id, kind),
    CHECK (item_id <> other_item_id),
    CHECK (kind IN ('depends-on', 'related')),
    CHECK (kind <> 'related' OR item_id < other_item_id)
);

CREATE TABLE IF NOT EXISTS assignment_vetoes (
    item_id     TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    category_id TEXT NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
    created_at  TEXT NOT NULL,
    origin      TEXT,
    PRIMARY KEY (item_id, category_id)
);

CREATE INDEX IF NOT EXISTS idx_assignments_item ON assignments(item_id);
CREATE INDEX IF NOT EXISTS idx_assignment_vetoes_item ON assignment_vetoes(item_id);
CREATE INDEX IF NOT EXISTS idx_assignments_category ON assignments(category_id);
CREATE INDEX IF NOT EXISTS idx_categories_parent ON categories(parent_id);
CREATE INDEX IF NOT EXISTS idx_items_when_date ON items(when_date);
CREATE INDEX IF NOT EXISTS idx_items_is_done ON items(is_done);
CREATE INDEX IF NOT EXISTS idx_deletion_log_item ON deletion_log(item_id);
CREATE INDEX IF NOT EXISTS idx_item_links_item_kind ON item_links(item_id, kind);
CREATE INDEX IF NOT EXISTS idx_item_links_other_kind ON item_links(other_item_id, kind);
CREATE INDEX IF NOT EXISTS idx_item_links_kind ON item_links(kind);

CREATE TABLE IF NOT EXISTS app_settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS classification_suggestions (
    id                 TEXT PRIMARY KEY,
    item_id            TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    kind               TEXT NOT NULL,
    category_id        TEXT,
    when_value         TEXT,
    provider_id        TEXT NOT NULL,
    model              TEXT,
    confidence         REAL,
    rationale          TEXT,
    status             TEXT NOT NULL,
    context_hash       TEXT NOT NULL,
    item_revision_hash TEXT NOT NULL,
    created_at         TEXT NOT NULL,
    decided_at         TEXT
);

CREATE INDEX IF NOT EXISTS idx_classification_suggestions_item_id
    ON classification_suggestions (item_id);
CREATE INDEX IF NOT EXISTS idx_classification_suggestions_status
    ON classification_suggestions (status);
";

// Column lists for each row decoder. Decoders read columns by name, so a
// query must select every column its decoder reads.
const ITEM_COLUMNS: &str = "id, text, note, created_at, modified_at, when_date, done_date, is_done,
    recurrence_rule_json, recurrence_series_id, recurrence_parent_item_id";
const DELETION_LOG_COLUMNS: &str =
    "id, item_id, text, note, entry_date, when_date, done_date, is_done, assignments_json, deleted_at,
    deleted_by, created_at, recurrence_rule_json, recurrence_series_id, recurrence_parent_item_id,
    links_json, vetoes_json";
/// `explanation_json` must stay at index 5: decode errors report that index.
const ASSIGNMENT_COLUMNS: &str =
    "item_id, category_id, assigned_at, sticky, origin, explanation_json, numeric_value,
    date_value";
const CATEGORY_COLUMNS: &str = "id, name, parent_id, is_exclusive, is_actionable,
    enable_implicit_string, enable_semantic_classification, match_category_name, also_match_json,
    note, created_at, modified_at, condition_match_mode, conditions_json, actions_json, sort_order,
    value_kind, numeric_format_json, allow_delete_action";
const VIEW_COLUMNS: &str = "id, name, criteria_json, sections_json, show_unmatched,
    unmatched_label, remove_from_view_unassign_json, category_aliases_json, item_column_label,
    board_display_mode, section_flow, empty_sections, hide_dependent_items, datebook_config_json";
const SUGGESTION_COLUMNS: &str = "id, item_id, kind, category_id, when_value, provider_id, model,
    confidence, rationale, status, context_hash, item_revision_hash, created_at, decided_at";

/// Column name and value pairs for one row write (`insert_row`, `update_row`).
type Columns = Vec<(&'static str, Value)>;

// Lenient column decoders. A NULL in a required column is still an error, but
// text that does not parse falls back to the default (or `None`), so one
// corrupt or legacy value does not fail a whole read.

fn text_or_default<T: FromStr + Default>(
    row: &Row<'_>,
    column: impl RowIndex,
) -> rusqlite::Result<T> {
    Ok(row.get::<_, String>(column)?.parse().unwrap_or_default())
}

fn opt_text<T: FromStr>(row: &Row<'_>, column: impl RowIndex) -> rusqlite::Result<Option<T>> {
    Ok(row
        .get::<_, Option<String>>(column)?
        .and_then(|text| text.parse().ok()))
}

fn json_or_default<T: DeserializeOwned + Default>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    Ok(serde_json::from_str(&row.get::<_, String>(column)?).unwrap_or_default())
}

fn opt_json<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<T>> {
    Ok(row
        .get::<_, Option<String>>(column)?
        .and_then(|json| serde_json::from_str(&json).ok()))
}

/// A TEXT column value.
fn text(value: impl ToString) -> Value {
    Value::Text(value.to_string())
}

/// A TEXT column holding `value` as JSON.
fn json(value: &impl Serialize) -> Result<Value> {
    Ok(Value::Text(serde_json::to_string(value)?))
}

/// `NotFound` for `entity`/`id` when a write changed no row.
fn expect_row(rows_changed: usize, entity: &'static str, id: Uuid) -> Result<()> {
    if rows_changed == 0 {
        return Err(AgletError::NotFound { entity, id });
    }
    Ok(())
}

/// Maps "no such row" to `NotFound` for `entity`/`id`.
fn not_found(entity: &'static str, id: Uuid) -> impl FnOnce(rusqlite::Error) -> AgletError {
    move |err| match err {
        rusqlite::Error::QueryReturnedNoRows => AgletError::NotFound { entity, id },
        other => AgletError::from(other),
    }
}

/// Backs `Store::take_touched_items`.
const TRACK_TOUCHED_ITEMS_SQL: &str = "
CREATE TEMP TABLE touched_items (item_id TEXT NOT NULL);
CREATE TEMP TRIGGER touch_item_insert AFTER INSERT ON main.items
    BEGIN INSERT INTO touched_items VALUES (NEW.id); END;
CREATE TEMP TRIGGER touch_item_update AFTER UPDATE ON main.items
    BEGIN INSERT INTO touched_items VALUES (NEW.id); END;
CREATE TEMP TRIGGER touch_item_delete AFTER DELETE ON main.items
    BEGIN INSERT INTO touched_items VALUES (OLD.id); END;
CREATE TEMP TRIGGER touch_assignment_insert AFTER INSERT ON main.assignments
    BEGIN INSERT INTO touched_items VALUES (NEW.item_id); END;
CREATE TEMP TRIGGER touch_assignment_update AFTER UPDATE ON main.assignments
    BEGIN INSERT INTO touched_items VALUES (NEW.item_id); END;
CREATE TEMP TRIGGER touch_assignment_delete AFTER DELETE ON main.assignments
    BEGIN INSERT INTO touched_items VALUES (OLD.item_id); END;
";

pub struct Store {
    conn: Connection,
}

impl Store {
    /// Open (or create) a database at the given path. Enables WAL mode and
    /// creates the schema if needed.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let store = Self {
            conn: Connection::open(path)?,
        };
        store.init()?;
        Ok(store)
    }

    /// Open an in-memory database (for tests).
    pub fn open_memory() -> Result<Self> {
        let store = Self {
            conn: Connection::open_in_memory()?,
        };
        store.init()?;
        Ok(store)
    }

    /// Access the underlying connection.
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// A value that differs from an earlier one if anything was written since,
    /// by another connection (SQLite's `data_version`, which leaves out our
    /// own writes) or by this one (its count of changed rows).
    pub fn revision(&self) -> Result<(i64, u64)> {
        let others = self
            .conn
            .pragma_query_value(None, "data_version", |row| row.get(0))?;
        Ok((others, self.conn.total_changes()))
    }

    /// The items this connection created, changed, or deleted since the last
    /// call, in the order it first did; `None` the first time, when nothing
    /// was keeping track. The caller can then read just those again. Triggers
    /// that exist only on this connection record them, so every way of writing
    /// an item or assignment counts, cascades and rollbacks included. Other
    /// connections' writes are left out: see `revision`.
    pub fn take_touched_items(&self) -> Result<Option<Vec<ItemId>>> {
        let tracking: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM temp.sqlite_master WHERE name = 'touched_items')",
            [],
            |row| row.get(0),
        )?;
        if !tracking {
            self.conn.execute_batch(TRACK_TOUCHED_ITEMS_SQL)?;
            return Ok(None);
        }
        let ids = self.query_rows(
            "SELECT item_id FROM temp.touched_items GROUP BY item_id ORDER BY min(rowid)",
            [],
            |row| row.get::<_, String>(0),
        )?;
        if !ids.is_empty() {
            self.conn.execute("DELETE FROM temp.touched_items", [])?;
        }
        let parse = |id: &String| parse_db_uuid(id, "touched_items.item_id");
        Ok(Some(ids.iter().map(parse).collect::<Result<_>>()?))
    }

    /// `INSERT INTO {table} (columns) VALUES (?1, ..){suffix}`.
    fn insert_row(&self, table: &str, columns: Columns, suffix: &str) -> rusqlite::Result<usize> {
        let names: Vec<&str> = columns.iter().map(|(name, _)| *name).collect();
        let slots: Vec<String> = (1..=columns.len()).map(|i| format!("?{i}")).collect();
        let sql = format!(
            "INSERT INTO {table} ({}) VALUES ({}){suffix}",
            names.join(", "),
            slots.join(", ")
        );
        self.conn
            .execute(&sql, params_from_iter(columns.into_iter().map(|(_, v)| v)))
    }

    /// `UPDATE {table} SET column = ?, .. WHERE id = ?`. Returns rows changed.
    fn update_row(&self, table: &str, id: Uuid, columns: Columns) -> rusqlite::Result<usize> {
        let sets: Vec<String> = columns
            .iter()
            .enumerate()
            .map(|(i, (name, _))| format!("{name} = ?{}", i + 1))
            .collect();
        let sql = format!(
            "UPDATE {table} SET {} WHERE id = ?{}",
            sets.join(", "),
            columns.len() + 1
        );
        let values = columns.into_iter().map(|(_, v)| v);
        self.conn
            .execute(&sql, params_from_iter(values.chain([text(id)])))
    }

    /// Run `sql` and decode every row with `map`.
    fn query_rows<T>(
        &self,
        sql: &str,
        params: impl Params,
        map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt
            .query_map(params, map)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Run a query whose first column is a stored item id, failing on any
    /// malformed id.
    fn query_item_ids<C: FromIterator<ItemId>>(
        &self,
        sql: &str,
        params: impl Params,
        field: &'static str,
    ) -> Result<C> {
        let raw = self.query_rows(sql, params, |row| row.get::<_, String>(0))?;
        raw.iter().map(|raw| parse_db_uuid(raw, field)).collect()
    }

    /// Store an application-level key/value setting.
    pub fn set_app_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO app_settings (key, value)
             VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Retrieve an application-level key/value setting.
    pub fn get_app_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_workflow_config(&self, config: &WorkflowConfig) -> Result<()> {
        self.set_app_setting(WORKFLOW_CONFIG_KEY, &serde_json::to_string(config)?)
    }

    /// A missing or unreadable setting is the default config.
    pub fn get_workflow_config(&self) -> Result<WorkflowConfig> {
        Ok(self
            .get_app_setting(WORKFLOW_CONFIG_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default())
    }

    pub fn set_classification_config(&self, config: &ClassificationConfig) -> Result<()> {
        self.set_app_setting(CLASSIFICATION_CONFIG_KEY, &serde_json::to_string(config)?)
    }

    /// A missing or unreadable setting is the default config.
    pub fn get_classification_config(&self) -> Result<ClassificationConfig> {
        Ok(self
            .get_app_setting(CLASSIFICATION_CONFIG_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default())
    }

    /// What the last run of the rules over every item was for, or `None` if
    /// there was none or a category has changed since.
    pub(crate) fn rules_checked_for(&self) -> Result<Option<String>> {
        self.get_app_setting(RULES_CHECKED_KEY)
    }

    pub(crate) fn set_rules_checked_for(&self, inputs: &str) -> Result<()> {
        self.set_app_setting(RULES_CHECKED_KEY, inputs)
    }

    pub(crate) fn has_items_to_recheck(&self) -> Result<bool> {
        Ok(self.conn.query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM app_settings WHERE key GLOB '{RULES_RECHECK_PREFIX}*')"
            ),
            [],
            |row| row.get(0),
        )?)
    }

    /// The items written since the rules last ran on them, clearing the list.
    /// Call it in the transaction that runs the rules on them.
    pub(crate) fn take_items_to_recheck(&self) -> Result<Vec<ItemId>> {
        let keys = format!("FROM app_settings WHERE key GLOB '{RULES_RECHECK_PREFIX}*'");
        let id_start = RULES_RECHECK_PREFIX.len() + 1;
        let items = self.query_item_ids(
            // Leaves out items deleted since.
            &format!("SELECT id FROM items WHERE id IN (SELECT substr(key, {id_start}) {keys})"),
            [],
            "items.id",
        )?;
        self.conn.execute(&format!("DELETE {keys}"), [])?;
        Ok(items)
    }

    /// Make every write through this connection record what it means for the
    /// rules: a write to an item, its assignments, or its vetoes lists that
    /// item for a recheck, and a write to a category calls for a run over
    /// every item. The triggers are temporary, so they are not in the file.
    fn track_rule_inputs(&self) -> Result<()> {
        let mut sql = String::new();
        for (table, event, item_id) in [
            ("items", "INSERT", "NEW.id"),
            ("items", "UPDATE", "NEW.id"),
            ("assignments", "INSERT", "NEW.item_id"),
            ("assignments", "UPDATE", "NEW.item_id"),
            ("assignments", "DELETE", "OLD.item_id"),
            ("assignment_vetoes", "INSERT", "NEW.item_id"),
            ("assignment_vetoes", "DELETE", "OLD.item_id"),
        ] {
            sql += &format!(
                "CREATE TEMP TRIGGER IF NOT EXISTS recheck_{table}_{event}
                 AFTER {event} ON main.{table}
                 WHEN EXISTS (SELECT 1 FROM app_settings WHERE key = '{RULES_CHECKED_KEY}')
                 BEGIN
                     INSERT OR IGNORE INTO app_settings (key, value)
                     VALUES ('{RULES_RECHECK_PREFIX}' || {item_id}, '');
                 END;"
            );
        }
        // BEFORE, so that deleting a category does not list each of its items.
        for event in ["INSERT", "UPDATE", "DELETE"] {
            sql += &format!(
                "CREATE TEMP TRIGGER IF NOT EXISTS recheck_all_{event}
                 BEFORE {event} ON main.categories
                 BEGIN
                     DELETE FROM app_settings WHERE key = '{RULES_CHECKED_KEY}';
                 END;"
            );
        }
        self.conn.execute_batch(&sql)?;
        Ok(())
    }

    pub fn get_classification_suggestion(
        &self,
        suggestion_id: Uuid,
    ) -> Result<Option<ClassificationSuggestion>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {SUGGESTION_COLUMNS} FROM classification_suggestions WHERE id = ?1"
                ),
                params![suggestion_id.to_string()],
                Self::row_to_classification_suggestion,
            )
            .optional()?)
    }

    pub fn list_pending_suggestions(&self) -> Result<Vec<ClassificationSuggestion>> {
        self.query_rows(
            &format!(
                "SELECT {SUGGESTION_COLUMNS} FROM classification_suggestions
                 WHERE status = 'pending' ORDER BY created_at ASC, id ASC"
            ),
            [],
            Self::row_to_classification_suggestion,
        )
    }

    pub fn list_pending_suggestions_for_item(
        &self,
        item_id: ItemId,
    ) -> Result<Vec<ClassificationSuggestion>> {
        self.query_rows(
            &format!(
                "SELECT {SUGGESTION_COLUMNS} FROM classification_suggestions
                 WHERE item_id = ?1 AND status = 'pending' ORDER BY created_at ASC, id ASC"
            ),
            params![item_id.to_string()],
            Self::row_to_classification_suggestion,
        )
    }

    pub fn upsert_suggestion(&self, suggestion: &ClassificationSuggestion) -> Result<()> {
        let s = suggestion;
        let columns: Columns = vec![
            ("id", text(s.id)),
            ("item_id", text(s.item_id)),
            ("kind", text(s.assignment.kind())),
            ("category_id", s.assignment.category_id().map(text).into()),
            ("when_value", s.assignment.when_value().map(text).into()),
            ("provider_id", text(&s.provider_id)),
            ("model", s.model.clone().into()),
            ("confidence", s.confidence.into()),
            ("rationale", s.rationale.clone().into()),
            ("status", text(suggestion_status_label(s.status))),
            ("context_hash", text(&s.context_hash)),
            ("item_revision_hash", text(&s.item_revision_hash)),
            ("created_at", text(s.created_at)),
            ("decided_at", s.decided_at.map(text).into()),
        ];
        let updates: Vec<String> = columns[1..]
            .iter()
            .map(|(name, _)| format!("{name} = excluded.{name}"))
            .collect();
        let suffix = format!(" ON CONFLICT(id) DO UPDATE SET {}", updates.join(", "));
        self.insert_row("classification_suggestions", columns, &suffix)?;
        Ok(())
    }

    pub fn set_suggestion_status(
        &self,
        suggestion_id: Uuid,
        status: SuggestionStatus,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE classification_suggestions
             SET status = ?2,
                 decided_at = CASE
                     WHEN ?2 IN ('accepted', 'rejected', 'superseded') THEN ?3
                     ELSE decided_at
                 END
             WHERE id = ?1",
            params![
                suggestion_id.to_string(),
                suggestion_status_label(status),
                Timestamp::now().to_string(),
            ],
        )?;
        Ok(())
    }

    pub fn supersede_suggestions_for_item_revision(
        &self,
        item_id: ItemId,
        new_revision_hash: &str,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE classification_suggestions
             SET status = 'superseded',
                 decided_at = ?3
             WHERE item_id = ?1
               AND status = 'pending'
               AND item_revision_hash <> ?2",
            params![
                item_id.to_string(),
                new_revision_hash,
                Timestamp::now().to_string()
            ],
        )?;
        Ok(())
    }

    // ── Item CRUD ──────────────────────────────────────────────

    /// The `items` columns both `create_item` and `update_item` write.
    fn item_columns(i: &Item) -> Result<Columns> {
        Ok(vec![
            ("text", text(&i.text)),
            ("note", i.note.clone().into()),
            ("modified_at", text(i.modified_at)),
            ("when_date", i.when_date.map(text).into()),
            ("done_date", i.done_date.map(text).into()),
            ("is_done", i.is_done.into()),
            (
                "recurrence_rule_json",
                i.recurrence_rule.as_ref().map(json).transpose()?.into(),
            ),
            (
                "recurrence_series_id",
                i.recurrence_series_id.map(text).into(),
            ),
            (
                "recurrence_parent_item_id",
                i.recurrence_parent_item_id.map(text).into(),
            ),
        ])
    }

    /// The UTC calendar date an item was created, stored as `entry_date`.
    fn entry_date(item: &Item) -> Value {
        text(item.created_at.to_zoned(jiff::tz::TimeZone::UTC).date())
    }

    pub fn create_item(&self, item: &Item) -> Result<()> {
        let mut columns: Columns = vec![
            ("id", text(item.id)),
            ("created_at", text(item.created_at)),
            ("entry_date", Self::entry_date(item)),
        ];
        columns.extend(Self::item_columns(item)?);
        self.insert_row("items", columns, "")?;
        Ok(())
    }

    /// Resolve a short UUID prefix to a full ItemId.
    ///
    /// The prefix is matched case-insensitively against the start of stored item
    /// UUIDs (hyphen-normalized). Returns an error if zero or multiple items match.
    pub fn resolve_item_prefix(&self, prefix: &str) -> Result<ItemId> {
        let invalid = |message: String| Err(AgletError::InvalidOperation { message });
        let normalized = prefix.to_lowercase().replace('-', "");
        if normalized.is_empty() {
            return invalid("empty item id prefix".to_string());
        }
        // Only allow valid hex characters
        if !normalized.chars().all(|c| c.is_ascii_hexdigit()) {
            return invalid(format!("invalid item id prefix: {prefix}"));
        }
        let mut matches: Vec<String> = self.query_rows(
            "SELECT id FROM items WHERE REPLACE(LOWER(id), '-', '') LIKE ?1",
            params![format!("{normalized}%")],
            |row| row.get(0),
        )?;
        match matches.len() {
            0 => invalid(format!("no item found matching prefix: {prefix}")),
            1 => Uuid::parse_str(&matches.remove(0)).map_err(|e| AgletError::StorageError {
                source: Box::new(e),
            }),
            _ => Err(AgletError::AmbiguousId {
                prefix: prefix.to_string(),
                matches,
            }),
        }
    }

    pub fn get_item(&self, id: ItemId) -> Result<Item> {
        let mut item = self
            .conn
            .query_row(
                &format!("SELECT {ITEM_COLUMNS} FROM items WHERE id = ?1"),
                params![id.to_string()],
                Self::row_to_item,
            )
            .map_err(not_found("Item", id))?;
        item.assignments = self.get_assignments_for_item(item.id)?;
        Ok(item)
    }

    pub fn update_item(&self, item: &Item) -> Result<()> {
        let rows = self.update_row("items", item.id, Self::item_columns(item)?)?;
        expect_row(rows, "Item", item.id)
    }

    /// Delete an item, first writing everything `restore_deleted_item` needs
    /// to the deletion log. Returns the log entry's id.
    pub fn delete_item(&self, id: ItemId, deleted_by: &str) -> Result<Uuid> {
        let item = self.get_item(id)?;
        let log_id = Uuid::new_v4();
        let recurrence_rule = item.recurrence_rule.as_ref().map(json).transpose()?;
        let columns: Columns = vec![
            ("id", text(log_id)),
            ("item_id", text(item.id)),
            ("text", text(&item.text)),
            ("note", item.note.clone().into()),
            ("entry_date", Self::entry_date(&item)),
            ("when_date", item.when_date.map(text).into()),
            ("done_date", item.done_date.map(text).into()),
            ("is_done", item.is_done.into()),
            ("assignments_json", json(&item.assignments)?),
            ("deleted_at", text(Timestamp::now())),
            ("deleted_by", text(deleted_by)),
            ("created_at", text(item.created_at)),
            ("recurrence_rule_json", recurrence_rule.into()),
            (
                "recurrence_series_id",
                item.recurrence_series_id.map(text).into(),
            ),
            (
                "recurrence_parent_item_id",
                item.recurrence_parent_item_id.map(text).into(),
            ),
            ("links_json", json(&self.list_item_links_for_item(id)?)?),
            ("vetoes_json", json(&self.get_vetoes_for_item(id)?)?),
        ];
        self.insert_row("deletion_log", columns, "")?;

        // CASCADE deletes its assignments, links, and vetoes.
        self.conn
            .execute("DELETE FROM items WHERE id = ?1", params![id.to_string()])?;
        Ok(log_id)
    }

    /// Check if a successor item already exists for the given parent item.
    pub fn has_recurrence_successor(&self, parent_item_id: ItemId) -> Result<bool> {
        let count: i32 = self.conn.query_row(
            "SELECT COUNT(*) FROM items WHERE recurrence_parent_item_id = ?1",
            params![parent_item_id.to_string()],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    pub fn list_items(&self) -> Result<Vec<Item>> {
        let mut items = self.query_rows(
            &format!("SELECT {ITEM_COLUMNS} FROM items ORDER BY created_at DESC"),
            [],
            Self::row_to_item,
        )?;
        // One query for every assignment, grouped in memory. Loading per
        // item would cost one statement per row of `items`.
        let mut assignments_by_item = self.load_all_assignments()?;
        for item in &mut items {
            item.assignments = assignments_by_item.remove(&item.id).unwrap_or_default();
        }
        Ok(items)
    }

    pub fn list_deleted_items(&self) -> Result<Vec<DeletionLogEntry>> {
        self.query_rows(
            &format!("SELECT {DELETION_LOG_COLUMNS} FROM deletion_log ORDER BY deleted_at DESC"),
            [],
            Self::row_to_deleted_item,
        )
    }

    pub fn get_deleted_item(&self, log_entry_id: Uuid) -> Result<DeletionLogEntry> {
        self.conn
            .query_row(
                &format!("SELECT {DELETION_LOG_COLUMNS} FROM deletion_log WHERE id = ?1"),
                params![log_entry_id.to_string()],
                Self::row_to_deleted_item,
            )
            .map_err(not_found("DeletionLogEntry", log_entry_id))
    }

    /// Put a deleted item back as it was, apart from its links: those are for
    /// `Aglet::restore_deleted_item`, which knows which are still valid.
    pub(crate) fn restore_deleted_item(&self, log_entry_id: Uuid) -> Result<ItemId> {
        let entry = self.get_deleted_item(log_entry_id)?;

        if self.get_item(entry.item_id).is_ok() {
            return Err(AgletError::InvalidOperation {
                message: format!("item {} already exists", entry.item_id),
            });
        }

        let item = Item {
            id: entry.item_id,
            note: entry.note,
            created_at: entry.created_at,
            when_date: entry.when_date,
            done_date: entry.done_date,
            is_done: entry.is_done,
            recurrence_rule: entry.recurrence_rule,
            recurrence_series_id: entry.recurrence_series_id,
            recurrence_parent_item_id: entry.recurrence_parent_item_id,
            ..Item::new(entry.text)
        };
        self.create_item(&item)?;

        // Corrupt or legacy deletion-log row: restore item without assignments.
        let assignments: HashMap<CategoryId, Assignment> =
            serde_json::from_str(&entry.assignments_json).unwrap_or_default();
        for (category_id, assignment) in assignments {
            if self.get_category(category_id).is_ok() {
                self.assign_item(item.id, category_id, &assignment)?;
            }
        }
        for category_id in entry.vetoes {
            if self.get_category(category_id).is_ok() {
                self.add_assignment_veto(item.id, category_id, Some("restore"))?;
            }
        }

        Ok(item.id)
    }

    /// Add `link` to the latest log entry of a deleted item, so that restoring
    /// it brings the link back. Does nothing if there is no such entry.
    pub(crate) fn add_link_to_deleted_item(&self, item_id: ItemId, link: &ItemLink) -> Result<()> {
        let Some(entry) = self
            .list_deleted_items()?
            .into_iter()
            .find(|entry| entry.item_id == item_id)
        else {
            return Ok(());
        };
        let mut links = entry.links;
        if !links.contains(link) {
            links.push(link.clone());
            self.conn.execute(
                "UPDATE deletion_log SET links_json = ?1 WHERE id = ?2",
                params![serde_json::to_string(&links)?, entry.id.to_string()],
            )?;
        }
        Ok(())
    }

    // ── Category CRUD ───────────────────────────────────────────

    /// The `categories` columns both `create_category` and `update_category`
    /// write.
    fn category_columns(c: &Category, modified_at: Timestamp) -> Result<Columns> {
        Ok(vec![
            ("name", text(&c.name)),
            ("parent_id", c.parent.map(text).into()),
            ("is_exclusive", c.is_exclusive.into()),
            ("is_actionable", c.is_actionable.into()),
            ("enable_implicit_string", c.enable_implicit_string.into()),
            (
                "enable_semantic_classification",
                c.enable_semantic_classification.into(),
            ),
            ("match_category_name", c.match_category_name.into()),
            ("also_match_json", json(&c.also_match)?),
            ("note", c.note.clone().into()),
            ("modified_at", text(modified_at)),
            ("condition_match_mode", text(c.condition_match_mode.label())),
            ("conditions_json", json(&c.conditions)?),
            ("actions_json", json(&c.actions)?),
            ("value_kind", text(c.value_kind.label())),
            ("numeric_format_json", json(&c.numeric_format)?),
            ("allow_delete_action", c.allow_delete_action.into()),
        ])
    }

    /// The parent must exist (callers get a deterministic NotFound) and must
    /// not be numeric.
    fn validate_new_parent(&self, parent_id: Option<CategoryId>) -> Result<()> {
        let Some(parent_id) = parent_id else {
            return Ok(());
        };
        let parent = self.get_category(parent_id)?;
        if parent.value_kind != CategoryValueKind::Tag {
            let kind = parent.value_kind.label().to_ascii_lowercase();
            return Err(AgletError::InvalidOperation {
                message: format!(
                    "cannot add child under {kind} category '{}'; {kind} categories must be leaves",
                    parent.name
                ),
            });
        }
        Ok(())
    }

    pub fn create_category(&self, category: &Category) -> Result<()> {
        if is_reserved_category_name(&category.name) {
            return Err(AgletError::ReservedName {
                name: category.name.clone(),
            });
        }
        Self::validate_category_type_shape(category)?;
        self.validate_new_parent(category.parent)?;

        let mut columns: Columns = vec![
            ("id", text(category.id)),
            ("created_at", text(category.created_at)),
            (
                "sort_order",
                self.next_category_sort_order(category.parent)?.into(),
            ),
        ];
        columns.extend(Self::category_columns(category, category.modified_at)?);
        self.insert_row("categories", columns, "")
            .map_err(|err| map_write_error(err, &category.name, "categories.name"))?;
        Ok(())
    }

    pub fn get_category(&self, id: CategoryId) -> Result<Category> {
        let (mut category, _) = self
            .conn
            .query_row(
                &format!("SELECT {CATEGORY_COLUMNS} FROM categories WHERE id = ?1"),
                params![id.to_string()],
                Self::row_to_category,
            )
            .map_err(not_found("Category", id))?;
        category.children = self.list_category_ids_for_parent(Some(category.id))?;
        Ok(category)
    }

    pub fn update_category(&self, category: &Category) -> Result<()> {
        let existing = self.get_category(category.id)?;

        // A built-in category keeps its place and flags; only its note, rules,
        // and actions can change.
        let fixed = |c: &Category| {
            let matching = (c.enable_implicit_string, c.enable_semantic_classification);
            (
                c.parent,
                c.value_kind,
                c.is_exclusive,
                c.is_actionable,
                matching,
            )
        };
        if is_reserved_category_name(&existing.name) && fixed(&existing) != fixed(category) {
            return Err(AgletError::InvalidOperation {
                message: format!(
                    "{} is built in; its parent, type, and flags cannot change",
                    existing.name
                ),
            });
        }
        // Nor can one be renamed, or impersonated by another category.
        if !existing.name.eq_ignore_ascii_case(&category.name) {
            for name in [&category.name, &existing.name] {
                if is_reserved_category_name(name) {
                    return Err(AgletError::ReservedName { name: name.clone() });
                }
            }
        }
        if category.parent == Some(category.id) {
            return Err(AgletError::InvalidOperation {
                message: "category cannot be its own parent".to_string(),
            });
        }
        Self::validate_category_type_shape(category)?;
        self.validate_category_parent(category.id, category.parent)?;
        self.validate_category_type_transition(&existing, category)?;
        self.validate_new_parent(category.parent)?;

        let columns = Self::category_columns(category, Timestamp::now())?;
        self.update_row("categories", category.id, columns)
            .map_err(|err| map_write_error(err, &category.name, "categories.name"))?;
        Ok(())
    }

    /// Reorder a category among its siblings by `delta` positions.
    /// Out-of-range moves are treated as no-ops.
    pub fn move_category_within_parent(&self, category_id: CategoryId, delta: i32) -> Result<()> {
        if delta == 0 {
            return Ok(());
        }

        let parent_id = self.get_category(category_id)?.parent;
        let mut siblings = self.list_category_ids_for_parent(parent_id)?;
        let Some(from_index) = siblings.iter().position(|id| *id == category_id) else {
            return Err(AgletError::NotFound {
                entity: "Category",
                id: category_id,
            });
        };

        let to_index = (from_index as i64 + delta as i64).clamp(0, siblings.len() as i64 - 1);
        let to_index = to_index as usize;
        if from_index == to_index {
            return Ok(());
        }

        let moved = siblings.remove(from_index);
        siblings.insert(to_index, moved);

        self.with_immediate_transaction(|store| {
            store.rewrite_category_sort_orders_for_parent(parent_id, &siblings)
        })
    }

    /// Reparent a category and optionally place it at a specific index among the
    /// new parent's children. `None` appends to the end.
    pub fn move_category_to_parent(
        &self,
        category_id: CategoryId,
        new_parent_id: Option<CategoryId>,
        insert_index: Option<usize>,
    ) -> Result<()> {
        let category = self.get_category(category_id)?;
        if new_parent_id == Some(category_id) {
            return Err(AgletError::InvalidOperation {
                message: "category cannot be its own parent".to_string(),
            });
        }
        self.validate_new_parent(new_parent_id)?;
        self.validate_category_parent(category_id, new_parent_id)?;

        let old_parent_id = category.parent;
        let mut old_siblings = self.list_category_ids_for_parent(old_parent_id)?;
        let Some(old_index) = old_siblings.iter().position(|id| *id == category_id) else {
            return Err(AgletError::NotFound {
                entity: "Category",
                id: category_id,
            });
        };
        old_siblings.remove(old_index);

        let mut new_siblings = if old_parent_id == new_parent_id {
            old_siblings.clone()
        } else {
            let mut ids = self.list_category_ids_for_parent(new_parent_id)?;
            ids.retain(|id| *id != category_id);
            ids
        };
        let next_index = insert_index
            .unwrap_or(new_siblings.len())
            .min(new_siblings.len());
        new_siblings.insert(next_index, category_id);

        self.with_immediate_transaction(|store| {
            if old_parent_id != new_parent_id {
                store.update_category_parent_only(category_id, new_parent_id)?;
                store.rewrite_category_sort_orders_for_parent(old_parent_id, &old_siblings)?;
            }
            store.rewrite_category_sort_orders_for_parent(new_parent_id, &new_siblings)
        })
    }

    pub fn delete_category(&self, id: CategoryId) -> Result<()> {
        let category = self.get_category(id)?;
        if is_reserved_category_name(&category.name) {
            return Err(AgletError::ReservedName {
                name: category.name,
            });
        }
        if !category.children.is_empty() {
            return Err(AgletError::InvalidOperation {
                message: format!(
                    "cannot delete category {} while it still has children",
                    category.name
                ),
            });
        }
        let users = self.date_source_users(id)?;
        if !users.is_empty() {
            return Err(AgletError::InvalidOperation {
                message: format!(
                    "cannot delete date category {} while it is used by {}",
                    category.name,
                    users.join(", ")
                ),
            });
        }

        let rows = self.conn.execute(
            "DELETE FROM categories WHERE id = ?1",
            params![id.to_string()],
        )?;
        expect_row(rows, "Category", id)
    }

    /// What reads its date from this Date category: `a condition on Late`,
    /// `the datebook Deadlines`.
    fn date_source_users(&self, id: CategoryId) -> Result<Vec<String>> {
        let source = DateSource::Category(id);
        let reads = |condition: &Condition| match condition {
            Condition::Date { source: used, .. } => *used == source,
            _ => false,
        };
        let conditions = self
            .get_hierarchy()?
            .into_iter()
            .filter(|category| category.conditions.iter().any(reads))
            .map(|category| format!("a condition on {}", category.name));
        let datebooks = self
            .list_views()?
            .into_iter()
            .filter(|view| {
                let config = view.datebook_config.as_ref();
                config.is_some_and(|config| {
                    config.date_source == source || config.end_source == Some(source)
                })
            })
            .map(|view| format!("the datebook {}", view.name));
        Ok(conditions.chain(datebooks).collect())
    }

    /// Every category, depth-first from the roots. Siblings are ordered by
    /// `sort_order`, then id. Categories under a missing parent are skipped.
    pub fn get_hierarchy(&self) -> Result<Vec<Category>> {
        let mut rows = self.query_rows(
            &format!("SELECT {CATEGORY_COLUMNS} FROM categories"),
            [],
            Self::row_to_category,
        )?;
        rows.sort_by_key(|(category, sort_order)| (*sort_order, category.id));

        let mut child_ids_by_parent: HashMap<Option<CategoryId>, Vec<CategoryId>> = HashMap::new();
        for (category, _) in &rows {
            child_ids_by_parent
                .entry(category.parent)
                .or_default()
                .push(category.id);
        }

        let mut categories_by_id: HashMap<CategoryId, Category> = rows
            .into_iter()
            .map(|(mut category, _)| {
                let children = child_ids_by_parent.get(&Some(category.id));
                category.children = children.cloned().unwrap_or_default();
                (category.id, category)
            })
            .collect();

        // Depth-first walk; a stack of reversed child lists keeps sibling order.
        let mut ordered = Vec::new();
        let mut stack: Vec<CategoryId> = child_ids_by_parent
            .get(&None)
            .map(|ids| ids.iter().rev().copied().collect())
            .unwrap_or_default();
        while let Some(id) = stack.pop() {
            if let Some(children) = child_ids_by_parent.get(&Some(id)) {
                stack.extend(children.iter().rev());
            }
            ordered.extend(categories_by_id.remove(&id));
        }
        Ok(ordered)
    }

    // ── View CRUD ───────────────────────────────────────────────

    pub fn create_view(&self, view: &View) -> Result<()> {
        if let Some(system_name) = canonical_system_view_name(&view.name) {
            return Err(AgletError::InvalidOperation {
                message: format!("cannot create system view: {system_name}"),
            });
        }

        self.insert_view(view)
    }

    pub fn clone_view(&self, source_id: Uuid, new_name: String) -> Result<View> {
        let mut cloned = self.get_view(source_id)?;
        cloned.id = Uuid::new_v4();
        cloned.name = new_name;
        self.create_view(&cloned)?;
        Ok(cloned)
    }

    /// The `views` columns both `insert_view` and `update_view` write.
    fn view_columns(v: &View) -> Result<Columns> {
        Ok(vec![
            ("name", text(&v.name)),
            ("criteria_json", json(&v.criteria)?),
            ("sections_json", json(&v.sections)?),
            // Legacy column, no longer read.
            ("columns_json", text("[]")),
            ("show_unmatched", v.show_unmatched.into()),
            ("unmatched_label", text(&v.unmatched_label)),
            (
                "remove_from_view_unassign_json",
                json(&v.remove_from_view_unassign)?,
            ),
            ("category_aliases_json", json(&v.category_aliases)?),
            ("item_column_label", v.item_column_label.clone().into()),
            // These three hold JSON strings, quotes included.
            ("board_display_mode", json(&v.board_display_mode)?),
            ("section_flow", json(&v.section_flow)?),
            ("empty_sections", json(&v.empty_sections)?),
            ("hide_dependent_items", v.hide_dependent_items.into()),
            (
                "datebook_config_json",
                v.datebook_config.as_ref().map(json).transpose()?.into(),
            ),
        ])
    }

    fn insert_view(&self, view: &View) -> Result<()> {
        let mut columns: Columns = vec![("id", text(view.id))];
        columns.extend(Self::view_columns(view)?);
        self.insert_row("views", columns, "")
            .map_err(|err| map_write_error(err, &view.name, "views.name"))?;
        Ok(())
    }

    pub fn get_view(&self, id: Uuid) -> Result<View> {
        self.conn
            .query_row(
                &format!("SELECT {VIEW_COLUMNS} FROM views WHERE id = ?1"),
                params![id.to_string()],
                Self::row_to_view,
            )
            .map_err(not_found("View", id))
    }

    pub fn update_view(&self, view: &View) -> Result<()> {
        let existing = self.get_view(view.id)?;
        if is_system_view_name(&existing.name) {
            return Err(AgletError::InvalidOperation {
                message: format!("cannot modify system view: {}", existing.name),
            });
        }
        if let Some(system_name) = canonical_system_view_name(&view.name) {
            return Err(AgletError::InvalidOperation {
                message: format!(
                    "cannot rename view {} to reserved system view name: {system_name}",
                    existing.name,
                ),
            });
        }

        let rows = self
            .update_row("views", view.id, Self::view_columns(view)?)
            .map_err(|err| map_write_error(err, &view.name, "views.name"))?;
        expect_row(rows, "View", view.id)
    }

    pub fn list_views(&self) -> Result<Vec<View>> {
        self.query_rows(
            &format!("SELECT {VIEW_COLUMNS} FROM views ORDER BY name COLLATE NOCASE ASC"),
            [],
            Self::row_to_view,
        )
    }

    pub fn delete_view(&self, id: Uuid) -> Result<()> {
        let existing = self.get_view(id)?;
        if is_system_view_name(&existing.name) {
            return Err(AgletError::InvalidOperation {
                message: format!("cannot modify system view: {}", existing.name),
            });
        }

        let rows = self
            .conn
            .execute("DELETE FROM views WHERE id = ?1", params![id.to_string()])?;
        expect_row(rows, "View", id)
    }

    // ── Row decoders ───────────────────────────────────────────

    fn row_to_item(row: &Row<'_>) -> rusqlite::Result<Item> {
        Ok(Item {
            id: text_or_default(row, "id")?,
            text: row.get("text")?,
            note: row.get("note")?,
            created_at: text_or_default(row, "created_at")?,
            modified_at: text_or_default(row, "modified_at")?,
            when_date: opt_text(row, "when_date")?,
            done_date: opt_text(row, "done_date")?,
            is_done: row.get("is_done")?,
            assignments: HashMap::new(),
            recurrence_rule: opt_json(row, "recurrence_rule_json")?,
            recurrence_series_id: opt_text(row, "recurrence_series_id")?,
            recurrence_parent_item_id: opt_text(row, "recurrence_parent_item_id")?,
        })
    }

    fn row_to_deleted_item(row: &Row<'_>) -> rusqlite::Result<DeletionLogEntry> {
        // Entries from before v23 have only the UTC day. Its noon falls on
        // the same day in most time zones.
        let created_at = match opt_text(row, "created_at")? {
            Some(created_at) => created_at,
            None => opt_text::<jiff::civil::Date>(row, "entry_date")?
                .and_then(|day| day.at(12, 0, 0, 0).to_zoned(jiff::tz::TimeZone::UTC).ok())
                .map(|noon| noon.timestamp())
                .unwrap_or_default(),
        };
        Ok(DeletionLogEntry {
            id: text_or_default(row, "id")?,
            item_id: text_or_default(row, "item_id")?,
            text: row.get("text")?,
            note: row.get("note")?,
            when_date: opt_text(row, "when_date")?,
            done_date: opt_text(row, "done_date")?,
            is_done: row.get("is_done")?,
            assignments_json: row.get("assignments_json")?,
            deleted_at: text_or_default(row, "deleted_at")?,
            deleted_by: row.get("deleted_by")?,
            created_at,
            recurrence_rule: opt_json(row, "recurrence_rule_json")?,
            recurrence_series_id: opt_text(row, "recurrence_series_id")?,
            recurrence_parent_item_id: opt_text(row, "recurrence_parent_item_id")?,
            links: json_or_default(row, "links_json")?,
            vetoes: json_or_default(row, "vetoes_json")?,
        })
    }

    /// Decode one `assignments` row selected with `ASSIGNMENT_COLUMNS`.
    fn row_to_assignment(row: &Row<'_>) -> rusqlite::Result<(ItemId, CategoryId, Assignment)> {
        let explanation_json: String = row.get(5)?;
        let explanation = serde_json::from_str::<AssignmentExplanation>(&explanation_json)
            .map_err(|err| {
                rusqlite::Error::FromSqlConversionFailure(5, Type::Text, Box::new(err))
            })?;
        Ok((
            text_or_default(row, "item_id")?,
            text_or_default(row, "category_id")?,
            Assignment {
                explanation,
                assigned_at: text_or_default(row, "assigned_at")?,
                sticky: row.get("sticky")?,
                origin: row.get("origin")?,
                numeric_value: opt_text::<Decimal>(row, "numeric_value")?,
                date_value: opt_text(row, "date_value")?,
            },
        ))
    }

    fn row_to_classification_suggestion(
        row: &Row<'_>,
    ) -> rusqlite::Result<ClassificationSuggestion> {
        let fallback_when = jiff::civil::date(1970, 1, 1).at(0, 0, 0, 0);
        let assignment = match row.get::<_, String>("kind")?.as_str() {
            "category" => {
                CandidateAssignment::Category(opt_text(row, "category_id")?.unwrap_or_default())
            }
            "when" => {
                CandidateAssignment::When(opt_text(row, "when_value")?.unwrap_or(fallback_when))
            }
            _ => CandidateAssignment::When(fallback_when),
        };

        Ok(ClassificationSuggestion {
            id: text_or_default(row, "id")?,
            item_id: text_or_default(row, "item_id")?,
            assignment,
            provider_id: row.get("provider_id")?,
            model: row.get("model")?,
            confidence: row.get("confidence")?,
            rationale: row.get("rationale")?,
            status: suggestion_status_from_db(&row.get::<_, String>("status")?),
            context_hash: row.get("context_hash")?,
            item_revision_hash: row.get("item_revision_hash")?,
            created_at: text_or_default(row, "created_at")?,
            decided_at: opt_text(row, "decided_at")?,
        })
    }

    /// Corrupt or legacy JSON in a view row falls back to defaults, so the
    /// view still loads rather than failing every view read.
    fn row_to_view(row: &Row<'_>) -> rusqlite::Result<View> {
        Ok(View {
            id: text_or_default(row, "id")?,
            name: row.get("name")?,
            criteria: json_or_default(row, "criteria_json")?,
            sections: json_or_default(row, "sections_json")?,
            show_unmatched: row.get("show_unmatched")?,
            unmatched_label: row.get("unmatched_label")?,
            remove_from_view_unassign: json_or_default(row, "remove_from_view_unassign_json")?,
            category_aliases: opt_json(row, "category_aliases_json")?.unwrap_or_default(),
            item_column_label: row.get("item_column_label")?,
            board_display_mode: opt_json(row, "board_display_mode")?.unwrap_or_default(),
            section_flow: opt_json(row, "section_flow")?.unwrap_or_default(),
            empty_sections: opt_json(row, "empty_sections")?.unwrap_or_default(),
            hide_dependent_items: row
                .get::<_, Option<bool>>("hide_dependent_items")?
                .unwrap_or(false),
            datebook_config: opt_json(row, "datebook_config_json")?,
        })
    }

    /// Corrupt or legacy JSON in a category row falls back to no
    /// conditions/actions, so the category still loads without its rules
    /// rather than failing. Returns the category and its `sort_order`.
    fn row_to_category(row: &Row<'_>) -> rusqlite::Result<(Category, i64)> {
        let mut conditions: Vec<Condition> = json_or_default(row, "conditions_json")?;
        // Legacy no-op marker: implicit text matching is governed by the
        // enable_implicit_string flag, never by a stored condition. Strip on
        // load; nothing writes it anymore, so it ages out of stored rows on
        // the next category save.
        conditions.retain(|condition| !matches!(condition, Condition::ImplicitString));
        let category = Category {
            id: text_or_default(row, "id")?,
            name: row.get("name")?,
            parent: opt_text(row, "parent_id")?,
            children: Vec::new(),
            is_exclusive: row.get("is_exclusive")?,
            is_actionable: row.get("is_actionable")?,
            enable_implicit_string: row.get("enable_implicit_string")?,
            enable_semantic_classification: row.get("enable_semantic_classification")?,
            match_category_name: row.get("match_category_name")?,
            also_match: json_or_default(row, "also_match_json")?,
            note: row.get("note")?,
            created_at: text_or_default(row, "created_at")?,
            modified_at: text_or_default(row, "modified_at")?,
            // Unknown stored text reads as the default (`Any`, `Tag`).
            condition_match_mode: ConditionMatchMode::from_label(
                &row.get::<_, String>("condition_match_mode")?,
            )
            .unwrap_or_default(),
            conditions,
            actions: json_or_default(row, "actions_json")?,
            value_kind: CategoryValueKind::from_label(&row.get::<_, String>("value_kind")?)
                .unwrap_or_default(),
            numeric_format: json_or_default(row, "numeric_format_json")?,
            allow_delete_action: row.get("allow_delete_action")?,
        };
        Ok((category, row.get("sort_order")?))
    }

    // ── Item link persistence ──────────────────────────────────

    pub fn create_item_link(&self, link: &ItemLink) -> Result<()> {
        self.conn.execute(
            "INSERT INTO item_links (item_id, other_item_id, kind, created_at, origin)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                link.item_id.to_string(),
                link.other_item_id.to_string(),
                link.kind.as_str(),
                link.created_at.to_string(),
                link.origin,
            ],
        )?;
        Ok(())
    }

    pub fn delete_item_link(
        &self,
        item_id: ItemId,
        other_item_id: ItemId,
        kind: ItemLinkKind,
    ) -> Result<()> {
        self.conn.execute(
            "DELETE FROM item_links
             WHERE item_id = ?1 AND other_item_id = ?2 AND kind = ?3",
            params![
                item_id.to_string(),
                other_item_id.to_string(),
                kind.as_str(),
            ],
        )?;
        Ok(())
    }

    pub fn item_link_exists(
        &self,
        item_id: ItemId,
        other_item_id: ItemId,
        kind: ItemLinkKind,
    ) -> Result<bool> {
        let exists: Option<i32> = self
            .conn
            .query_row(
                "SELECT 1 FROM item_links
                 WHERE item_id = ?1 AND other_item_id = ?2 AND kind = ?3
                 LIMIT 1",
                params![
                    item_id.to_string(),
                    other_item_id.to_string(),
                    kind.as_str(),
                ],
                |row| row.get(0),
            )
            .optional()?;
        Ok(exists.is_some())
    }

    /// Immediate prerequisites for a dependent item (outbound depends-on edges).
    pub fn list_dependency_ids_for_item(&self, item_id: ItemId) -> Result<Vec<ItemId>> {
        self.query_item_ids(
            "SELECT other_item_id
             FROM item_links
             WHERE item_id = ?1 AND kind = 'depends-on'
             ORDER BY created_at ASC, other_item_id ASC",
            params![item_id.to_string()],
            "item_links.other_item_id",
        )
    }

    /// Immediate dependents of an item (inbound depends-on edges; inverse "blocks" view).
    pub fn list_dependent_ids_for_item(&self, item_id: ItemId) -> Result<Vec<ItemId>> {
        self.query_item_ids(
            "SELECT item_id
             FROM item_links
             WHERE other_item_id = ?1 AND kind = 'depends-on'
             ORDER BY created_at ASC, item_id ASC",
            params![item_id.to_string()],
            "item_links.item_id",
        )
    }

    /// Immediate related items (symmetric query over normalized `related` rows).
    pub fn list_related_ids_for_item(&self, item_id: ItemId) -> Result<Vec<ItemId>> {
        self.query_item_ids(
            "SELECT CASE WHEN item_id = ?1 THEN other_item_id ELSE item_id END AS neighbor_id
             FROM item_links
             WHERE kind = 'related' AND (item_id = ?1 OR other_item_id = ?1)
             ORDER BY created_at ASC, neighbor_id ASC",
            params![item_id.to_string()],
            "item_links.related_neighbor_id",
        )
    }

    /// Every item's immediate links in one query. Items without links have no
    /// entry. Each list is ordered like the per-item `list_*_ids_for_item`
    /// queries: by link creation time, then neighbor id.
    pub fn list_item_links_by_item(&self) -> Result<HashMap<ItemId, ItemLinksForItem>> {
        let rows = self.query_rows(
            "SELECT item_id, other_item_id, kind, created_at FROM item_links",
            [],
            |row| {
                let text = |i: usize| row.get::<_, String>(i);
                Ok((text(0)?, text(1)?, text(2)?, text(3)?))
            },
        )?;

        // (owner, created_at, neighbor) per relationship, sorted so each
        // owner's neighbors come out in creation order.
        let mut depends_on = Vec::new();
        let mut blocks = Vec::new();
        let mut related = Vec::new();
        for (item_raw, other_raw, kind, created_at) in rows {
            let item_id = parse_db_uuid(&item_raw, "item_links.item_id")?;
            let other_id = parse_db_uuid(&other_raw, "item_links.other_item_id")?;
            if kind == "depends-on" {
                depends_on.push((item_id, created_at.clone(), other_id));
                blocks.push((other_id, created_at, item_id));
            } else {
                related.push((item_id, created_at.clone(), other_id));
                related.push((other_id, created_at, item_id));
            }
        }
        depends_on.sort();
        blocks.sort();
        related.sort();

        let mut by_item: HashMap<ItemId, ItemLinksForItem> = HashMap::new();
        for (owner, _, neighbor) in depends_on {
            by_item.entry(owner).or_default().depends_on.push(neighbor);
        }
        for (owner, _, neighbor) in blocks {
            by_item.entry(owner).or_default().blocks.push(neighbor);
        }
        for (owner, _, neighbor) in related {
            by_item.entry(owner).or_default().related.push(neighbor);
        }
        Ok(by_item)
    }

    /// Ids of every item with at least one unresolved `depends-on`
    /// prerequisite (a dependency that is not done), in one query.
    pub fn list_blocked_item_ids(&self) -> Result<HashSet<ItemId>> {
        self.query_item_ids(
            "SELECT DISTINCT l.item_id
             FROM item_links l
             JOIN items dependency ON dependency.id = l.other_item_id
             WHERE l.kind = 'depends-on' AND dependency.is_done = 0",
            [],
            "item_links.item_id",
        )
    }

    /// Optional convenience for `aglet show` / TUI panels.
    pub fn list_item_links_for_item(&self, item_id: ItemId) -> Result<Vec<ItemLink>> {
        let rows = self.query_rows(
            "SELECT item_id, other_item_id, kind, created_at, origin
             FROM item_links
             WHERE item_id = ?1 OR other_item_id = ?1
             ORDER BY created_at ASC, item_id ASC, other_item_id ASC, kind ASC",
            params![item_id.to_string()],
            |row| {
                let text = |i: usize| row.get::<_, String>(i);
                Ok((text(0)?, text(1)?, text(2)?, text(3)?, row.get(4)?))
            },
        )?;

        rows.into_iter()
            .map(|(item_id, other_item_id, kind, created_at, origin)| {
                Ok(ItemLink {
                    item_id: parse_db_uuid(&item_id, "item_links.item_id")?,
                    other_item_id: parse_db_uuid(&other_item_id, "item_links.other_item_id")?,
                    kind: item_link_kind_from_db(&kind)?,
                    created_at: created_at.parse::<Timestamp>().map_err(|e| {
                        storage_data_error(format!(
                            "invalid item_links.created_at '{created_at}': {e}"
                        ))
                    })?,
                    origin,
                })
            })
            .collect()
    }

    // ── Assignment persistence ──────────────────────────────────

    /// Assign an item to a category. If the assignment already exists, it is
    /// replaced (upsert).
    pub fn assign_item(
        &self,
        item_id: ItemId,
        category_id: CategoryId,
        assignment: &Assignment,
    ) -> Result<()> {
        self.conn.execute(
            &format!(
                "INSERT OR REPLACE INTO assignments ({ASSIGNMENT_COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
            ),
            params![
                item_id.to_string(),
                category_id.to_string(),
                assignment.assigned_at.to_string(),
                assignment.sticky as i32,
                assignment.origin,
                serde_json::to_string(&assignment.explanation)?,
                assignment.numeric_value.map(|v| v.to_string()),
                assignment.date_value.map(|v| v.to_string()),
            ],
        )?;
        Ok(())
    }

    /// Remove an assignment. Returns Ok even if the assignment didn't exist.
    pub fn unassign_item(&self, item_id: ItemId, category_id: CategoryId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM assignments WHERE item_id = ?1 AND category_id = ?2",
            params![item_id.to_string(), category_id.to_string()],
        )?;
        Ok(())
    }

    /// Record a negative assignment (Agenda's `-`): the engine must never
    /// auto-assign this item to this category again. Idempotent.
    pub fn add_assignment_veto(
        &self,
        item_id: ItemId,
        category_id: CategoryId,
        origin: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO assignment_vetoes (item_id, category_id, created_at, origin)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                item_id.to_string(),
                category_id.to_string(),
                Timestamp::now().to_string(),
                origin,
            ],
        )?;
        Ok(())
    }

    /// Clear a negative assignment. Returns Ok even if no veto existed.
    pub fn remove_assignment_veto(&self, item_id: ItemId, category_id: CategoryId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM assignment_vetoes WHERE item_id = ?1 AND category_id = ?2",
            params![item_id.to_string(), category_id.to_string()],
        )?;
        Ok(())
    }

    /// All vetoes in the database, grouped by item — one query for UI caches.
    /// Rows with a malformed id are skipped.
    pub fn list_assignment_vetoes(&self) -> Result<HashMap<ItemId, HashSet<CategoryId>>> {
        let rows = self.query_rows(
            "SELECT item_id, category_id FROM assignment_vetoes",
            [],
            |row| Ok((opt_text(row, 0)?, opt_text(row, 1)?)),
        )?;
        let mut vetoes: HashMap<ItemId, HashSet<CategoryId>> = HashMap::new();
        for (item_id, category_id) in rows {
            if let (Some(item_id), Some(category_id)) = (item_id, category_id) {
                vetoes.entry(item_id).or_default().insert(category_id);
            }
        }
        Ok(vetoes)
    }

    /// All categories the user has vetoed for this item. Malformed ids are
    /// skipped.
    pub fn get_vetoes_for_item(&self, item_id: ItemId) -> Result<HashSet<CategoryId>> {
        let ids = self.query_rows(
            "SELECT category_id FROM assignment_vetoes WHERE item_id = ?1",
            params![item_id.to_string()],
            |row| opt_text(row, 0),
        )?;
        Ok(ids.into_iter().flatten().collect())
    }

    /// Get all assignments for an item as a HashMap.
    pub fn get_assignments_for_item(
        &self,
        item_id: ItemId,
    ) -> Result<HashMap<CategoryId, Assignment>> {
        let rows = self.query_rows(
            &format!("SELECT {ASSIGNMENT_COLUMNS} FROM assignments WHERE item_id = ?1"),
            params![item_id.to_string()],
            Self::row_to_assignment,
        )?;
        Ok(rows
            .into_iter()
            .map(|(_, category_id, assignment)| (category_id, assignment))
            .collect())
    }

    fn load_all_assignments(&self) -> Result<HashMap<ItemId, HashMap<CategoryId, Assignment>>> {
        let rows = self.query_rows(
            &format!("SELECT {ASSIGNMENT_COLUMNS} FROM assignments"),
            [],
            Self::row_to_assignment,
        )?;
        let mut by_item: HashMap<ItemId, HashMap<CategoryId, Assignment>> = HashMap::new();
        for (item_id, category_id, assignment) in rows {
            by_item
                .entry(item_id)
                .or_default()
                .insert(category_id, assignment);
        }
        Ok(by_item)
    }

    // ── Category ordering and validation ───────────────────────

    /// Child ids of `parent_id` (`None` = roots) in display order. A
    /// malformed stored id reads as the nil UUID.
    fn list_category_ids_for_parent(
        &self,
        parent_id: Option<CategoryId>,
    ) -> Result<Vec<CategoryId>> {
        self.query_rows(
            "SELECT id
             FROM categories
             WHERE parent_id IS ?1
             ORDER BY sort_order ASC, name COLLATE NOCASE ASC",
            params![parent_id.map(|id| id.to_string())],
            |row| text_or_default(row, 0),
        )
    }

    fn rewrite_category_sort_orders_for_parent(
        &self,
        parent_id: Option<CategoryId>,
        ordered_ids: &[CategoryId],
    ) -> Result<()> {
        for (idx, category_id) in ordered_ids.iter().enumerate() {
            let rows = self.conn.execute(
                "UPDATE categories SET sort_order = ?1 WHERE id = ?2 AND parent_id IS ?3",
                params![
                    idx as i64,
                    category_id.to_string(),
                    parent_id.map(|id| id.to_string())
                ],
            )?;
            expect_row(rows, "Category", *category_id)?;
        }
        Ok(())
    }

    fn update_category_parent_only(
        &self,
        category_id: CategoryId,
        new_parent_id: Option<CategoryId>,
    ) -> Result<()> {
        let rows = self.conn.execute(
            "UPDATE categories
             SET parent_id = ?1, modified_at = ?2
             WHERE id = ?3",
            params![
                new_parent_id.map(|id| id.to_string()),
                Timestamp::now().to_string(),
                category_id.to_string()
            ],
        )?;
        expect_row(rows, "Category", category_id)
    }

    fn next_category_sort_order(&self, parent_id: Option<CategoryId>) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM categories WHERE parent_id IS ?1",
            params![parent_id.map(|id| id.to_string())],
            |row| row.get(0),
        )?)
    }

    fn validate_category_parent(
        &self,
        category_id: CategoryId,
        parent_id: Option<CategoryId>,
    ) -> Result<()> {
        let mut cursor = parent_id;
        while let Some(current_parent_id) = cursor {
            if current_parent_id == category_id {
                return Err(AgletError::InvalidOperation {
                    message: "category reparent would create a cycle".to_string(),
                });
            }
            cursor = self.get_category(current_parent_id)?.parent;
        }
        Ok(())
    }

    fn validate_category_type_shape(category: &Category) -> Result<()> {
        if category.value_kind != CategoryValueKind::Tag && !category.children.is_empty() {
            let kind = category.value_kind.label().to_ascii_lowercase();
            return Err(AgletError::InvalidOperation {
                message: format!("{kind} category '{}' cannot have children", category.name),
            });
        }
        Ok(())
    }

    fn validate_category_type_transition(
        &self,
        existing: &Category,
        updated: &Category,
    ) -> Result<()> {
        let name = &existing.name;
        let (from, to) = (existing.value_kind, updated.value_kind);
        let message = if from == to {
            return Ok(());
        } else if from != CategoryValueKind::Tag {
            let from = from.label().to_ascii_lowercase();
            format!("cannot convert {from} category '{name}' to {}", to.label())
        } else if !existing.children.is_empty() {
            let to = to.label();
            format!("cannot convert category '{name}' to {to} while it has children")
        } else if self.category_assignment_count(existing.id)? > 0 {
            let to = to.label();
            format!("cannot convert category '{name}' to {to} after assignments already exist")
        } else {
            return Ok(());
        };
        Err(AgletError::InvalidOperation { message })
    }

    fn category_assignment_count(&self, category_id: CategoryId) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM assignments WHERE category_id = ?1",
            params![category_id.to_string()],
            |row| row.get(0),
        )?)
    }

    // ── Transactions ───────────────────────────────────────────

    /// Run `f` atomically: every write inside commits together or not at all.
    ///
    /// At top level this is `BEGIN IMMEDIATE` ... `COMMIT`. When a transaction
    /// is already open (an outer call to this method, or an engine savepoint)
    /// it nests as a savepoint, so transactional callers compose.
    pub fn with_immediate_transaction<T, E>(
        &self,
        f: impl FnOnce(&Store) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E>
    where
        E: From<AgletError>,
    {
        let (begin, commit, rollback) = if self.conn.is_autocommit() {
            ("BEGIN IMMEDIATE TRANSACTION", "COMMIT", "ROLLBACK")
        } else {
            (
                "SAVEPOINT aglet_nested_txn",
                "RELEASE SAVEPOINT aglet_nested_txn",
                "ROLLBACK TO SAVEPOINT aglet_nested_txn; RELEASE SAVEPOINT aglet_nested_txn",
            )
        };
        self.conn.execute_batch(begin).map_err(AgletError::from)?;
        let result = f(self).and_then(|value| {
            self.conn.execute_batch(commit).map_err(AgletError::from)?;
            Ok(value)
        });
        if result.is_err() {
            let _ = self.conn.execute_batch(rollback);
        }
        result
    }

    /// Run `f` in a transaction that is always rolled back, and return what
    /// `f` returned. Previews use it to ask "what would this change do"
    /// against the real data without keeping any of the writes.
    pub fn with_rolled_back_transaction<T>(
        &self,
        f: impl FnOnce(&Store) -> Result<T>,
    ) -> Result<T> {
        self.with_rolled_back_transaction_waiting(LOCK_WAIT, f)
    }

    /// Like `with_rolled_back_transaction`, but waits at most `lock_wait`
    /// for another connection's write lock and returns `AgletError::Busy`
    /// after that. Nested calls are savepoints and never wait.
    pub fn with_rolled_back_transaction_waiting<T>(
        &self,
        lock_wait: Duration,
        f: impl FnOnce(&Store) -> Result<T>,
    ) -> Result<T> {
        let rollback = if self.conn.is_autocommit() {
            self.conn.busy_timeout(lock_wait)?;
            let begun = self.conn.execute_batch("BEGIN IMMEDIATE TRANSACTION");
            self.conn.busy_timeout(LOCK_WAIT)?;
            match begun {
                Err(rusqlite::Error::SqliteFailure(err, _))
                    if err.code == rusqlite::ErrorCode::DatabaseBusy =>
                {
                    return Err(AgletError::Busy);
                }
                other => other?,
            }
            "ROLLBACK"
        } else {
            self.conn.execute_batch("SAVEPOINT aglet_preview")?;
            "ROLLBACK TO SAVEPOINT aglet_preview; RELEASE SAVEPOINT aglet_preview"
        };
        let result = f(self);
        self.conn.execute_batch(rollback)?;
        result
    }

    // ── Open, schema, and upgrade ──────────────────────────────

    /// Create any missing reserved category. Reserved categories have
    /// implicit string matching disabled: "Done", "When", "Entry" should not
    /// auto-match item text containing those common words.
    fn ensure_reserved_categories(&self) -> Result<()> {
        for name in RESERVED_CATEGORY_NAMES {
            let existing_id: Option<Option<Uuid>> = self
                .conn
                .query_row(
                    "SELECT id FROM categories WHERE name = ?1 COLLATE NOCASE LIMIT 1",
                    params![name],
                    |row| opt_text(row, 0),
                )
                .optional()?;
            if existing_id.flatten().is_some() {
                continue;
            }
            let added = self
                .conn
                .execute(
                    "INSERT INTO categories (
                    id, name, parent_id, is_exclusive, is_actionable, enable_implicit_string, note,
                    created_at, modified_at, condition_match_mode, sort_order, conditions_json,
                    actions_json, value_kind, numeric_format_json
                 ) VALUES (?1, ?2, NULL, 0, 0, 0, NULL, ?3, ?3, 'Any', ?4, '[]', '[]', 'Tag', 'null')",
                    params![
                        Uuid::new_v4().to_string(),
                        name,
                        Timestamp::now().to_string(),
                        self.next_category_sort_order(None)?
                    ],
                )
                .map_err(|err| map_write_error(err, name, "categories.name"));
            unless_just_added(added.map(drop))?;
        }
        Ok(())
    }

    fn ensure_default_view(&self) -> Result<()> {
        let exists: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM views WHERE name = ?1 COLLATE NOCASE LIMIT 1",
                params![DEFAULT_VIEW_NAME],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            unless_just_added(self.insert_view(&View::new(DEFAULT_VIEW_NAME.to_string())))?;
        }
        Ok(())
    }

    /// Every step of opening a file rechecks what it finds, so it can run
    /// again when another process is creating or upgrading the same file.
    /// SQLite's own wait does not cover the switch to WAL mode.
    fn init(&self) -> Result<()> {
        let started = std::time::Instant::now();
        loop {
            match self.try_init() {
                Err(err) if is_locked(&err) && started.elapsed() < LOCK_WAIT => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                opened => return opened,
            }
        }
    }

    fn try_init(&self) -> Result<()> {
        // Allow short waits on write contention so transactional claim paths can
        // resolve to precondition failures instead of immediate lock errors.
        self.conn.busy_timeout(LOCK_WAIT)?;

        // Decide before any persistent change, so a refused file is left
        // byte-for-byte as it was.
        // The table is looked for first: if another process creates the schema
        // in between, the version is then already current.
        let has_items = self.has_items_table()?;
        let version = self.user_version()?;
        let fresh = version == 0 && !has_items;
        if !fresh && !(20..=SCHEMA_VERSION).contains(&version) {
            return Err(unsupported_schema_version(version));
        }

        // WAL mode for crash safety and concurrent reads.
        self.conn.pragma_update(None, "journal_mode", "wal")?;
        // Enable foreign key enforcement.
        self.conn.pragma_update(None, "foreign_keys", "ON")?;

        if fresh {
            self.create_schema()?;
        } else if version < SCHEMA_VERSION {
            self.upgrade()?;
        }
        self.track_rule_inputs()?;

        self.ensure_reserved_categories()?;
        self.ensure_default_view()?;
        self.make_done_dates_local(jiff::tz::TimeZone::system())
    }

    /// Converts, once per file, the done times that builds up to v0.2.1 wrote
    /// in UTC. The Done assignment records the same moment as a timestamp, so
    /// a done time that matches it in UTC is one of theirs. Others, already
    /// local or without that record, stay as they are, and so does the
    /// deletion log.
    fn make_done_dates_local(&self, zone: jiff::tz::TimeZone) -> Result<()> {
        if self.get_app_setting(DONE_DATES_LOCAL_KEY)?.is_some() {
            return Ok(());
        }
        self.with_immediate_transaction(|store| -> Result<()> {
            if store.get_app_setting(DONE_DATES_LOCAL_KEY)?.is_some() {
                return Ok(());
            }
            let rows: Vec<(String, Option<DateTime>, Option<Timestamp>)> = store
                .conn
                .prepare(
                    "SELECT i.id, i.done_date, a.assigned_at
                     FROM items i
                     JOIN assignments a ON a.item_id = i.id
                     JOIN categories c ON c.id = a.category_id
                     WHERE i.is_done = 1 AND c.name = 'Done' COLLATE NOCASE",
                )?
                .query_map([], |row| {
                    Ok((row.get(0)?, opt_text(row, 1)?, opt_text(row, 2)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            for (item_id, done_date, assigned_at) in rows {
                let (Some(done_date), Some(assigned_at)) = (done_date, assigned_at) else {
                    continue;
                };
                let Ok(as_utc) = done_date.to_zoned(jiff::tz::TimeZone::UTC) else {
                    continue;
                };
                let apart = as_utc.timestamp().duration_since(assigned_at);
                if apart.abs() < jiff::SignedDuration::from_mins(1) {
                    let local = as_utc.with_time_zone(zone.clone()).datetime();
                    store.conn.execute(
                        "UPDATE items SET done_date = ?1 WHERE id = ?2",
                        params![text(local), item_id],
                    )?;
                }
            }
            store.set_app_setting(DONE_DATES_LOCAL_KEY, "1")
        })
    }

    fn user_version(&self) -> Result<i32> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    /// Create the current schema and stamp its version in one transaction,
    /// rechecking under the write lock in case another process got there
    /// first.
    fn create_schema(&self) -> Result<()> {
        self.with_immediate_transaction(|store| -> Result<()> {
            let version = store.user_version()?;
            if version == SCHEMA_VERSION {
                return Ok(());
            }
            if version != 0 || store.has_items_table()? {
                return Err(unsupported_schema_version(version));
            }
            store.conn.execute_batch(SCHEMA_SQL)?;
            store
                .conn
                .pragma_update(None, "user_version", SCHEMA_VERSION)?;
            Ok(())
        })
    }

    /// Upgrade a v20 file (aglet v0.1.0), a v21 file (v0.2), or a v22 file to the current
    /// schema in one transaction, writing `<file>.v<version>-backup.ag` first.
    /// Both happen under the write lock, so the backup holds every committed
    /// write, and a process that opens the file meanwhile waits and then finds
    /// it upgraded. On failure the file keeps its version and the backup is
    /// deleted.
    fn upgrade(&self) -> Result<()> {
        let mut backup = None;
        let upgraded = self.with_immediate_transaction(|store| -> Result<()> {
            let version = store.user_version()?;
            if version == SCHEMA_VERSION {
                return Ok(());
            }
            backup = store.backup_before_upgrade(version)?;
            if version == 20 {
                store.upgrade_v20_to_v21()?;
            }
            if version < 22 {
                // Dates under categories.
                store
                    .conn
                    .execute_batch("ALTER TABLE assignments ADD COLUMN date_value TEXT")?;
            }
            // v23: the rest of what an item is, so that a restore loses nothing.
            store.conn.execute_batch(
                "ALTER TABLE deletion_log ADD COLUMN created_at TEXT;
                 ALTER TABLE deletion_log ADD COLUMN recurrence_rule_json TEXT;
                 ALTER TABLE deletion_log ADD COLUMN recurrence_series_id TEXT;
                 ALTER TABLE deletion_log ADD COLUMN recurrence_parent_item_id TEXT;
                 ALTER TABLE deletion_log ADD COLUMN links_json TEXT NOT NULL DEFAULT '[]';
                 ALTER TABLE deletion_log ADD COLUMN vetoes_json TEXT NOT NULL DEFAULT '[]';",
            )?;
            store
                .conn
                .pragma_update(None, "user_version", SCHEMA_VERSION)?;
            Ok(())
        });
        if let (Err(_), Some(backup)) = (&upgraded, backup) {
            // The file is unchanged, and a retry needs the name free.
            let _ = std::fs::remove_file(backup);
        }
        upgraded
    }

    /// Copy the file as last committed to `<file>.v<version>-backup.ag`, never
    /// overwriting one, and return that path. In-memory databases get none.
    fn backup_before_upgrade(&self, version: i32) -> Result<Option<String>> {
        let Some(path) = self.conn.path().filter(|path| !path.is_empty()) else {
            return Ok(None);
        };
        let backup = format!("{path}.v{version}-backup.ag");
        if Path::new(&backup).exists() {
            return Err(AgletError::InvalidOperation {
                message: format!(
                    "upgrading this database to schema v{SCHEMA_VERSION} needs a backup at {backup}, \
                     but that file already exists; move it aside and try again"
                ),
            });
        }
        // VACUUM cannot run inside this connection's transaction.
        if let Err(err) = Connection::open(path)?.execute("VACUUM INTO ?1", params![backup]) {
            let _ = std::fs::remove_file(&backup);
            return Err(err.into());
        }
        Ok(Some(backup))
    }

    fn has_items_table(&self) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'items')",
            [],
            |row| row.get(0),
        )?)
    }

    /// v21 drops `assignments.source`: the explanation is the provenance.
    /// Rows whose explanation is null or unreadable become
    /// `AssignmentExplanation::Legacy { source }`, which is how they already
    /// behaved. Deletion-log JSON is rewritten to the new assignment shape.
    /// See `docs/plans/schema-squash-v21.md`.
    fn upgrade_v20_to_v21(&self) -> Result<()> {
        /// An assignment as v20 stored it in deletion-log JSON.
        #[derive(serde::Deserialize)]
        struct V20Assignment {
            source: AssignmentSource,
            assigned_at: Timestamp,
            sticky: bool,
            origin: Option<String>,
            #[serde(default)]
            explanation: Option<AssignmentExplanation>,
            #[serde(default)]
            numeric_value: Option<Decimal>,
        }

        let rows: Vec<(String, String, String, String)> = self
            .conn
            .prepare("SELECT item_id, category_id, source, explanation_json FROM assignments")?
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (item_id, category_id, source, explanation_json) in rows {
            if serde_json::from_str::<AssignmentExplanation>(&explanation_json).is_ok() {
                continue;
            }
            let source = serde_json::from_value::<AssignmentSource>(source.into())
                .unwrap_or(AssignmentSource::Manual);
            self.conn.execute(
                "UPDATE assignments SET explanation_json = ?1 WHERE item_id = ?2 AND category_id = ?3",
                params![
                    serde_json::to_string(&AssignmentExplanation::Legacy { source })?,
                    item_id,
                    category_id
                ],
            )?;
        }

        self.conn.execute_batch(
            "CREATE TABLE assignments_v21 (
                item_id     TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
                category_id TEXT NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
                assigned_at TEXT NOT NULL,
                sticky      INTEGER NOT NULL DEFAULT 1,
                origin      TEXT,
                explanation_json TEXT NOT NULL,
                numeric_value TEXT,
                PRIMARY KEY (item_id, category_id)
            );
            INSERT INTO assignments_v21
                SELECT item_id, category_id, assigned_at, sticky, origin, explanation_json, numeric_value
                FROM assignments;
            DROP TABLE assignments;
            ALTER TABLE assignments_v21 RENAME TO assignments;
            CREATE INDEX idx_assignments_item ON assignments(item_id);
            CREATE INDEX idx_assignments_category ON assignments(category_id);",
        )?;

        let entries: Vec<(String, String)> = self
            .conn
            .prepare("SELECT id, assignments_json FROM deletion_log")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, assignments_json) in entries {
            let Ok(old) =
                serde_json::from_str::<BTreeMap<CategoryId, V20Assignment>>(&assignments_json)
            else {
                continue;
            };
            let new: BTreeMap<CategoryId, Assignment> = old
                .into_iter()
                .map(|(category_id, old)| {
                    let explanation = old
                        .explanation
                        .unwrap_or(AssignmentExplanation::Legacy { source: old.source });
                    let assignment = Assignment {
                        explanation,
                        assigned_at: old.assigned_at,
                        sticky: old.sticky,
                        origin: old.origin,
                        numeric_value: old.numeric_value,
                        date_value: None,
                    };
                    (category_id, assignment)
                })
                .collect();
            self.conn.execute(
                "UPDATE deletion_log SET assignments_json = ?1 WHERE id = ?2",
                params![serde_json::to_string(&new)?, id],
            )?;
        }
        Ok(())
    }
}

/// Another connection holds the write lock.
fn is_locked(err: &AgletError) -> bool {
    let source = match err {
        AgletError::Busy => return true,
        AgletError::StorageError { source } => source,
        _ => return false,
    };
    if let Some(inner) = source.downcast_ref::<AgletError>() {
        return is_locked(inner);
    }
    let code = source
        .downcast_ref::<rusqlite::Error>()
        .and_then(rusqlite::Error::sqlite_error_code);
    matches!(
        code,
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

/// Every open adds the built-in categories and view that are missing. Another
/// process opening the same new file may have added one since the check.
fn unless_just_added(added: Result<()>) -> Result<()> {
    match added {
        Err(AgletError::DuplicateName { .. }) => Ok(()),
        added => added,
    }
}

fn unsupported_schema_version(version: i32) -> AgletError {
    let message = if version > SCHEMA_VERSION {
        format!(
            "this database uses schema v{version}, newer than this aglet supports \
             (v{SCHEMA_VERSION}); upgrade aglet"
        )
    } else {
        format!(
            "this database uses schema v{version}, which this aglet no longer upgrades; \
             open it once with aglet v0.1.0, then try again"
        )
    };
    AgletError::InvalidOperation { message }
}

/// Map a SQLite write error to a domain error, detecting unique-name violations.
/// `table_column` is e.g. `"categories.name"` or `"views.name"` for the fallback
/// message-based detection path.
fn map_write_error(err: rusqlite::Error, name: &str, table_column: &str) -> AgletError {
    match err {
        rusqlite::Error::SqliteFailure(sqlite_err, ref message)
            if sqlite_err.code == rusqlite::ErrorCode::ConstraintViolation
                && (sqlite_err.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
                    || message.as_ref().is_some_and(|m| m.contains(table_column))) =>
        {
            AgletError::DuplicateName {
                name: name.to_string(),
            }
        }
        other => AgletError::from(other),
    }
}

fn storage_data_error(message: String) -> AgletError {
    AgletError::StorageError {
        source: Box::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            message,
        )),
    }
}

fn parse_db_uuid(raw: &str, field: &'static str) -> Result<Uuid> {
    Uuid::parse_str(raw)
        .map_err(|e| storage_data_error(format!("invalid UUID in {field}: {raw} ({e})")))
}

fn item_link_kind_from_db(kind: &str) -> Result<ItemLinkKind> {
    [ItemLinkKind::DependsOn, ItemLinkKind::Related]
        .into_iter()
        .find(|known| known.as_str() == kind)
        .ok_or_else(|| storage_data_error(format!("invalid item link kind in database: {kind}")))
}

/// Unknown status text reads as `Pending`.
fn suggestion_status_from_db(status: &str) -> SuggestionStatus {
    match status {
        "accepted" => SuggestionStatus::Accepted,
        "rejected" => SuggestionStatus::Rejected,
        "superseded" => SuggestionStatus::Superseded,
        _ => SuggestionStatus::Pending,
    }
}

fn suggestion_status_label(status: SuggestionStatus) -> &'static str {
    match status {
        SuggestionStatus::Pending => "pending",
        SuggestionStatus::Accepted => "accepted",
        SuggestionStatus::Rejected => "rejected",
        SuggestionStatus::Superseded => "superseded",
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
