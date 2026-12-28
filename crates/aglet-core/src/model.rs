use jiff::civil::{Date, DateTime, Time};
use jiff::Timestamp;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

/// Defines a fieldless `Copy` enum plus `next()`, which cycles through the
/// variants in declaration order, `label()`, the display text given after
/// each variant's `=>`, and `from_label()`, its case-insensitive inverse.
macro_rules! cycling_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident => $label:literal,)+
        }
    ) => {
        $(#[$meta])*
        pub enum $name {
            $($(#[$variant_meta])* $variant,)+
        }

        impl $name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The next variant in declaration order, wrapping around.
            pub fn next(self) -> Self {
                let index = Self::ALL.iter().position(|v| *v == self).unwrap_or(0);
                Self::ALL[(index + 1) % Self::ALL.len()]
            }

            pub fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label,)+
                }
            }

            pub fn from_label(label: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.label().eq_ignore_ascii_case(label))
            }
        }
    };
}

/// Names of the three built-in categories that are always present and cannot
/// be renamed or deleted.
pub const RESERVED_CATEGORY_NAME_WHEN: &str = "When";
pub const RESERVED_CATEGORY_NAME_ENTRY: &str = "Entry";
pub const RESERVED_CATEGORY_NAME_DONE: &str = "Done";
pub const RESERVED_CATEGORY_NAMES: [&str; 3] = [
    RESERVED_CATEGORY_NAME_WHEN,
    RESERVED_CATEGORY_NAME_ENTRY,
    RESERVED_CATEGORY_NAME_DONE,
];

/// True for `When`, `Entry`, or `Done`, ignoring ASCII case.
pub fn is_reserved_category_name(name: &str) -> bool {
    RESERVED_CATEGORY_NAMES
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(name))
}

pub type CategoryId = Uuid;
pub type ItemId = Uuid;

/// Canonical `origin` string constants used in [`Assignment::origin`] and [`ItemLink::origin`].
///
/// These are stored as-is in the database, so changing a value here is a breaking
/// change that requires a migration. For subsumption origins, the category name is
/// appended: `format!("{}:{category_name}", ORIGIN_SUBSUMPTION)`.
pub mod origin {
    /// Explicit user assignment (generic).
    pub const MANUAL: &str = "manual";
    /// User marked the item done.
    pub const MANUAL_DONE: &str = "manual:done";
    /// User entered a numeric value for a category.
    pub const MANUAL_NUMERIC: &str = "manual:numeric";
    /// User entered a date for a category.
    pub const MANUAL_DATE: &str = "manual:date";
    /// User created an item link.
    pub const MANUAL_LINK: &str = "manual:link";
    /// User explicitly edited the When datetime.
    pub const MANUAL_WHEN: &str = "manual:when";
    /// NLP date parser inferred a When date.
    pub const NLP_DATE: &str = "nlp:date";
    /// Engine auto-assigned via category hierarchy subsumption.
    /// Full value: `format!("{}:{category_name}", SUBSUMPTION)`.
    pub const SUBSUMPTION: &str = "subsumption";
    /// Assignment carried forward from a completed recurrence parent.
    pub const RECURRENCE_CARRY: &str = "recurrence:carry";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemLinkKind {
    #[serde(rename = "depends-on")]
    DependsOn,
    #[serde(rename = "related")]
    Related,
}

impl ItemLinkKind {
    /// The serde name, also the stored `item_links.kind` text.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DependsOn => "depends-on",
            Self::Related => "related",
        }
    }
}

impl ItemLink {
    /// The item this links `item_id` to.
    pub fn other_end(&self, item_id: ItemId) -> ItemId {
        if self.item_id == item_id {
            self.other_item_id
        } else {
            self.item_id
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemLink {
    /// Endpoint semantics depend on `kind`:
    /// - DependsOn: item_id = dependent, other_item_id = dependency
    /// - Related: normalized unordered pair (item_id < other_item_id)
    pub item_id: ItemId,
    pub other_item_id: ItemId,
    pub kind: ItemLinkKind,
    pub created_at: Timestamp,
    /// How this link was created. See [`origin`] for canonical values.
    pub origin: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ItemLinksForItem {
    pub depends_on: Vec<ItemId>,
    pub blocks: Vec<ItemId>,
    pub related: Vec<ItemId>,
}

/// The frequency component of a [`RecurrenceRule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecurrenceFrequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// Defines how a recurring item generates its next instance when marked done.
///
/// The rule is stored on the item itself. When `mark_item_done` fires, the engine
/// uses this rule to compute the successor's `when_date` from the completed item's
/// anchor date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurrenceRule {
    pub frequency: RecurrenceFrequency,
    /// Repeat every `interval` units (1 = every, 2 = every other, etc.).
    pub interval: u16,
    /// For weekly: which day of the week (1=Mon .. 7=Sun). `None` means same weekday
    /// as the anchor. Stored as u8 because jiff::civil::Weekday doesn't impl Serialize.
    pub weekday: Option<u8>,
    /// For monthly/yearly: which day of the month (1–31). Clamped to the last day
    /// of the target month when the month has fewer days.
    pub day_of_month: Option<u8>,
    /// For yearly: which month (1–12).
    pub month: Option<u8>,
    /// When `true` on a Daily rule, skip Saturday and Sunday.
    #[serde(default)]
    pub weekdays_only: Option<bool>,
}

impl RecurrenceRule {
    /// Compute the next occurrence date after `anchor`.
    ///
    /// For monthly rules with `day_of_month` exceeding the target month's length,
    /// the date is clamped to the last day of that month.
    pub fn next_date(&self, anchor: jiff::civil::DateTime) -> jiff::civil::DateTime {
        use jiff::civil::Weekday;
        use RecurrenceFrequency::*;

        // Monthly and yearly rules advance from the 1st of the month so
        // month arithmetic never overflows, then pick the day.
        let start = match self.frequency {
            Daily | Weekly => anchor.date(),
            Monthly => anchor.date().first_of_month(),
            Yearly => {
                let month = self.month.unwrap_or(anchor.month() as u8);
                Date::new(anchor.year(), month as i8, 1).expect("valid yearly month")
            }
        };
        let base = crate::dates::advance(start, self.frequency, self.interval)
            .expect("recurrence advance overflow");
        let shift = |days: i64| {
            let date = base.checked_add(jiff::Span::new().days(days));
            date.expect("weekday adjust overflow")
                .to_datetime(anchor.time())
        };
        match self.frequency {
            Daily => {
                // A weekdays-only rule rolls a weekend date forward to Monday.
                let skip = match base.weekday() {
                    Weekday::Saturday if self.weekdays_only == Some(true) => 2,
                    Weekday::Sunday if self.weekdays_only == Some(true) => 1,
                    _ => 0,
                };
                shift(skip)
            }
            Weekly => {
                // Adjust to the target weekday within the same week.
                let target_wd = self.weekday.map_or(anchor.weekday(), weekday_from_u8);
                shift(
                    i64::from(target_wd.to_monday_zero_offset())
                        - i64::from(base.weekday().to_monday_zero_offset()),
                )
            }
            Monthly | Yearly => {
                // The target day, clamped to the month's length.
                let target_day = self.day_of_month.unwrap_or(anchor.day() as u8);
                let day = target_day.min(base.days_in_month() as u8);
                let date = Date::new(base.year(), base.month(), day as i8).expect("valid date");
                date.at(anchor.hour(), anchor.minute(), anchor.second(), 0)
            }
        }
    }

    /// Human-readable description of the rule.
    pub fn display(&self) -> String {
        match self.frequency {
            RecurrenceFrequency::Daily if self.weekdays_only == Some(true) => {
                "every weekday".to_string()
            }
            RecurrenceFrequency::Daily if self.interval == 1 => "daily".to_string(),
            RecurrenceFrequency::Daily => format!("every {} days", self.interval),
            RecurrenceFrequency::Weekly if self.interval == 1 => match self.weekday {
                Some(wd) => format!("every {}", weekday_name(wd)),
                None => "weekly".to_string(),
            },
            RecurrenceFrequency::Weekly => match self.weekday {
                Some(wd) => format!("every {} weeks on {}", self.interval, weekday_name(wd)),
                None => format!("every {} weeks", self.interval),
            },
            RecurrenceFrequency::Monthly if self.interval == 1 => match self.day_of_month {
                Some(d) => format!("monthly on the {}", ordinal(d)),
                None => "monthly".to_string(),
            },
            RecurrenceFrequency::Monthly if self.interval == 3 && self.day_of_month == Some(1) => {
                "quarterly".to_string()
            }
            RecurrenceFrequency::Monthly => match self.day_of_month {
                Some(d) => format!("every {} months on the {}", self.interval, ordinal(d)),
                None => format!("every {} months", self.interval),
            },
            RecurrenceFrequency::Yearly if self.interval == 1 => {
                match (self.month, self.day_of_month) {
                    (Some(m), Some(d)) => format!("every {} {}", month_name(m), d),
                    _ => "yearly".to_string(),
                }
            }
            RecurrenceFrequency::Yearly => format!("every {} years", self.interval),
        }
    }
}

/// Convert 1=Mon .. 7=Sun to jiff::civil::Weekday (the serde boundary —
/// jiff's Weekday doesn't implement Serialize). Clamps invalid values to
/// Monday.
pub fn weekday_from_u8(n: u8) -> jiff::civil::Weekday {
    i8::try_from(n)
        .ok()
        .and_then(|n| jiff::civil::Weekday::from_monday_one_offset(n).ok())
        .unwrap_or(jiff::civil::Weekday::Monday)
}

/// Convert jiff::civil::Weekday to 1=Mon .. 7=Sun.
pub fn weekday_to_u8(wd: jiff::civil::Weekday) -> u8 {
    wd.to_monday_one_offset() as u8
}

/// English name of weekday `n` (1=Mon .. 7=Sun); January 1-7, 2024 ran
/// Monday to Sunday.
fn weekday_name(n: u8) -> String {
    let day = weekday_from_u8(n).to_monday_one_offset();
    jiff::civil::date(2024, 1, day).strftime("%A").to_string()
}

/// English name of month `m`, or `"???"` outside 1-12.
fn month_name(m: u8) -> String {
    i8::try_from(m)
        .ok()
        .and_then(|m| Date::new(2000, m, 1).ok())
        .map_or("???".to_string(), |date| date.strftime("%B").to_string())
}

fn ordinal(n: u8) -> String {
    let suffix = match (n % 10, n % 100) {
        (1, 11) | (2, 12) | (3, 13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// Returns the number of days in the given month (1–12) for the given year.
/// Out-of-range inputs fall back to 30 (matching the old hand-rolled table).
pub fn days_in_month(year: i32, month: u8) -> u8 {
    i16::try_from(year)
        .ok()
        .zip(i8::try_from(month).ok())
        .and_then(|(year, month)| jiff::civil::Date::new(year, month, 1).ok())
        .map(|date| date.days_in_month() as u8)
        .unwrap_or(30)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    pub text: String,
    pub note: Option<String>,
    pub created_at: Timestamp,
    pub modified_at: Timestamp,
    pub when_date: Option<jiff::civil::DateTime>,
    pub done_date: Option<jiff::civil::DateTime>,
    pub is_done: bool,
    pub assignments: HashMap<CategoryId, Assignment>,
    /// Recurrence rule for succession-based recurring items.
    #[serde(default)]
    pub recurrence_rule: Option<RecurrenceRule>,
    /// Groups all items in the same recurrence series.
    #[serde(default)]
    pub recurrence_series_id: Option<Uuid>,
    /// Points to the completed item that spawned this successor.
    #[serde(default)]
    pub recurrence_parent_item_id: Option<ItemId>,
}

/// One category on one item, and why it is there. `explanation` is the
/// provenance; `source()` is derived from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub explanation: AssignmentExplanation,
    pub assigned_at: Timestamp,
    /// Survives re-evaluation. Not derivable from `explanation`: older
    /// rule-derived rows were written sticky. Name matches are written sticky
    /// too, but see `is_name_match`.
    pub sticky: bool,
    /// Free-text audit string shown by `aglet show`. See [`origin`] for
    /// canonical values. Carries detail `explanation` lacks, such as
    /// `manual:done`, `recurrence:carry`, and the category name an LLM chose.
    pub origin: Option<String>,
    /// Only under a Numeric category.
    #[serde(default)]
    pub numeric_value: Option<Decimal>,
    /// Always set under a Date category, and only there.
    #[serde(default)]
    pub date_value: Option<jiff::civil::DateTime>,
}

/// What a user enters for an item under a Numeric or Date category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryValue {
    Number(Decimal),
    Date(jiff::civil::DateTime),
}

impl std::fmt::Display for CategoryValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(number) => number.fmt(f),
            Self::Date(date) => f.write_str(&crate::dates::format_human_datetime(*date)),
        }
    }
}

impl Assignment {
    pub fn value(&self) -> Option<CategoryValue> {
        let number = self.numeric_value.map(CategoryValue::Number);
        number.or(self.date_value.map(CategoryValue::Date))
    }

    pub fn source(&self) -> AssignmentSource {
        self.explanation.source()
    }

    /// Whether the category's name or a match term was found in the item's
    /// text. Such an assignment ends when the text stops matching, whatever
    /// `sticky` says.
    pub fn is_name_match(&self) -> bool {
        match &self.explanation {
            AssignmentExplanation::AutoClassified { provider_id, .. } => {
                provider_id == crate::classification::PROVIDER_ID_IMPLICIT_STRING
            }
            _ => false,
        }
    }

    /// The category's name as a name match found it, before any rename.
    pub fn matched_category_name(&self) -> Option<&str> {
        match &self.explanation {
            AssignmentExplanation::AutoClassified {
                rationale: Some(rationale),
                ..
            } => rationale
                .strip_prefix(crate::classification::MATCHED_NAME_PREFIX)?
                .strip_suffix('\''),
            _ => None,
        }
    }

    /// The explanation, or `None` for a [`AssignmentExplanation::Legacy`] row.
    pub fn recorded_explanation(&self) -> Option<&AssignmentExplanation> {
        match &self.explanation {
            AssignmentExplanation::Legacy { .. } => None,
            explanation => Some(explanation),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssignmentSource {
    Manual,
    AutoMatch,
    AutoClassified,
    SuggestionAccepted,
    Action,
    Subsumption,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextMatchSource {
    CategoryName,
    AlsoMatch,
}

impl TextMatchSource {
    /// What matched, as used in explanation summaries.
    fn noun(self) -> &'static str {
        match self {
            Self::CategoryName => "category name",
            Self::AlsoMatch => "alias",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssignmentActionKind {
    Assign,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssignmentExplanation {
    Manual {
        origin: Option<String>,
    },
    ImplicitMatch {
        matched_term: String,
        matched_source: TextMatchSource,
        /// Name of the category the text matched into. Added 2026-07 so the
        /// origin string is derivable; empty on rows written before then.
        #[serde(default)]
        owner_category_name: String,
    },
    ProfileCondition {
        owner_category_name: String,
        condition_index: usize,
        rendered_rule: String,
    },
    DateCondition {
        owner_category_name: String,
        condition_index: usize,
        rendered_rule: String,
    },
    NumericCondition {
        owner_category_name: String,
        condition_index: usize,
        rendered_rule: String,
    },
    ConditionGroup {
        owner_category_name: String,
        match_mode: ConditionMatchMode,
        rendered_rules: Vec<String>,
    },
    Action {
        trigger_category_name: String,
        kind: AssignmentActionKind,
    },
    Subsumption {
        parent_category_name: String,
        via_child_category_name: String,
    },
    SuggestionAccepted {
        provider_id: String,
        model: Option<String>,
        rationale: Option<String>,
    },
    AutoClassified {
        provider_id: String,
        model: Option<String>,
        rationale: Option<String>,
    },
    /// An assignment made before explanations were recorded; only the kind
    /// is known. Created by the v21 schema upgrade from null explanations.
    Legacy {
        source: AssignmentSource,
    },
}

impl AssignmentExplanation {
    /// The kind of assignment this explanation describes.
    pub fn source(&self) -> AssignmentSource {
        match self {
            Self::Manual { .. } => AssignmentSource::Manual,
            Self::ImplicitMatch { .. }
            | Self::ProfileCondition { .. }
            | Self::DateCondition { .. }
            | Self::NumericCondition { .. }
            | Self::ConditionGroup { .. } => AssignmentSource::AutoMatch,
            Self::Action { .. } => AssignmentSource::Action,
            Self::Subsumption { .. } => AssignmentSource::Subsumption,
            Self::SuggestionAccepted { .. } => AssignmentSource::SuggestionAccepted,
            Self::AutoClassified { .. } => AssignmentSource::AutoClassified,
            Self::Legacy { source } => *source,
        }
    }

    /// Canonical `origin` string for this explanation — the single source the
    /// writers derive [`Assignment::origin`] from, so the two provenance
    /// fields cannot drift. Returns `None` for [`Self::AutoClassified`],
    /// whose origin encodes the candidate kind and stays caller-supplied, and
    /// for [`Self::Legacy`].
    pub fn origin(&self) -> Option<String> {
        match self {
            Self::Manual { origin } => {
                Some(origin.clone().unwrap_or_else(|| origin::MANUAL.to_string()))
            }
            Self::ImplicitMatch {
                owner_category_name,
                ..
            } => Some(format!("cat:{owner_category_name}")),
            Self::ProfileCondition {
                owner_category_name,
                ..
            } => Some(format!("profile:{owner_category_name}")),
            Self::DateCondition {
                owner_category_name,
                ..
            } => Some(format!("match:date:{owner_category_name}")),
            Self::NumericCondition {
                owner_category_name,
                ..
            } => Some(format!("match:numeric:{owner_category_name}")),
            Self::ConditionGroup {
                owner_category_name,
                ..
            } => Some(format!("match:conditions:all:{owner_category_name}")),
            Self::Action {
                trigger_category_name,
                ..
            } => Some(format!("action:{trigger_category_name}")),
            Self::Subsumption {
                via_child_category_name,
                ..
            } => Some(format!("{}:{via_child_category_name}", origin::SUBSUMPTION)),
            Self::SuggestionAccepted { provider_id, .. } => {
                Some(format!("suggestion:accepted:{provider_id}"))
            }
            Self::AutoClassified { .. } | Self::Legacy { .. } => None,
        }
    }

    pub fn summary(&self) -> String {
        match self {
            Self::Manual { .. } => "Assigned manually".to_string(),
            Self::ImplicitMatch {
                matched_term,
                matched_source,
                ..
            } => format!("Matched {} \"{matched_term}\"", matched_source.noun()),
            Self::ProfileCondition { .. }
            | Self::DateCondition { .. }
            | Self::NumericCondition { .. } => {
                let (kind, owner, index, rule) = self.single_rule().expect("rule variant");
                let kind = kind.to_lowercase();
                format!("Derived from {kind} rule {} on {owner}: {rule}", index + 1)
            }
            Self::ConditionGroup {
                owner_category_name,
                match_mode,
                rendered_rules,
            } => {
                let mode = match_mode.label().to_uppercase();
                if rendered_rules.is_empty() {
                    format!("Derived from {mode} rules on {owner_category_name}")
                } else {
                    format!(
                        "Derived from {mode} rules on {}: {}",
                        owner_category_name,
                        rendered_rules.join(" AND ")
                    )
                }
            }
            Self::Action {
                trigger_category_name,
                kind,
            } => match kind {
                AssignmentActionKind::Assign => {
                    format!("Assigned by action on {trigger_category_name}")
                }
                AssignmentActionKind::Remove => {
                    format!("Removed by action on {trigger_category_name}")
                }
            },
            Self::Subsumption {
                via_child_category_name,
                ..
            } => format!("Inherited from child {via_child_category_name}"),
            Self::SuggestionAccepted {
                provider_id,
                rationale,
                ..
            } => rationale
                .as_ref()
                .map(|rationale| format!("Accepted suggestion from {provider_id}: {rationale}"))
                .unwrap_or_else(|| format!("Accepted suggestion from {provider_id}")),
            Self::AutoClassified {
                provider_id,
                rationale,
                ..
            } => rationale
                .as_ref()
                .map(|rationale| format!("Auto-classified by {provider_id}: {rationale}"))
                .unwrap_or_else(|| format!("Auto-classified by {provider_id}")),
            Self::Legacy { source } => format!("{source:?} (no recorded explanation)"),
        }
    }

    pub fn removal_summary(&self) -> String {
        match self {
            Self::Manual { .. } => "Removed manually".to_string(),
            Self::ImplicitMatch {
                matched_term,
                matched_source,
                ..
            } => format!(
                "Text no longer matched {} \"{matched_term}\"",
                matched_source.noun()
            ),
            Self::ProfileCondition { .. }
            | Self::DateCondition { .. }
            | Self::NumericCondition { .. } => {
                let (kind, owner, index, _) = self.single_rule().expect("rule variant");
                format!("{kind} rule {} on {owner} no longer matched", index + 1)
            }
            Self::ConditionGroup {
                owner_category_name,
                match_mode,
                ..
            } => match match_mode {
                ConditionMatchMode::Any => {
                    format!("No rules on {} matched anymore", owner_category_name)
                }
                ConditionMatchMode::All => {
                    format!("Not all rules on {} matched anymore", owner_category_name)
                }
            },
            Self::Action {
                trigger_category_name,
                kind,
            } => {
                match kind {
                    AssignmentActionKind::Assign => {
                        format!("Removed after action-triggered assignment from {trigger_category_name}")
                    }
                    AssignmentActionKind::Remove => {
                        format!("Removed by action on {trigger_category_name}")
                    }
                }
            }
            Self::Subsumption {
                via_child_category_name,
                ..
            } => format!(
                "Supporting child {} is no longer assigned",
                via_child_category_name
            ),
            Self::SuggestionAccepted { provider_id, .. } => {
                format!("Accepted suggestion from {provider_id} was removed")
            }
            Self::AutoClassified { provider_id, .. } => {
                format!("Auto-classified assignment from {provider_id} was removed")
            }
            Self::Legacy { source } => format!("{source:?} assignment was removed"),
        }
    }

    /// `(kind, owner category, condition index, rendered rule)` for the
    /// single-rule variants (`ProfileCondition`, `DateCondition`,
    /// `NumericCondition`), which share one shape; kind is capitalized.
    fn single_rule(&self) -> Option<(&'static str, &str, usize, &str)> {
        let (kind, owner, index, rule) = match self {
            Self::ProfileCondition {
                owner_category_name,
                condition_index,
                rendered_rule,
            } => (
                "Profile",
                owner_category_name,
                condition_index,
                rendered_rule,
            ),
            Self::DateCondition {
                owner_category_name,
                condition_index,
                rendered_rule,
            } => ("Date", owner_category_name, condition_index, rendered_rule),
            Self::NumericCondition {
                owner_category_name,
                condition_index,
                rendered_rule,
            } => (
                "Numeric",
                owner_category_name,
                condition_index,
                rendered_rule,
            ),
            _ => return None,
        };
        Some((kind, owner, *index, rule))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignmentEventKind {
    Assigned,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignmentEvent {
    pub kind: AssignmentEventKind,
    pub category_id: CategoryId,
    pub category_name: String,
    pub summary: String,
}

impl AssignmentEvent {
    pub fn concise_summary(&self) -> String {
        match self.kind {
            AssignmentEventKind::Assigned if self.summary == "Assigned manually" => {
                format!("Added {}", self.category_name)
            }
            AssignmentEventKind::Removed if self.summary == "Removed manually" => {
                format!("Removed {}", self.category_name)
            }
            AssignmentEventKind::Assigned => {
                format!("Auto-added {} ({})", self.category_name, self.summary)
            }
            AssignmentEventKind::Removed => {
                format!("Auto-removed {} ({})", self.category_name, self.summary)
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Category {
    pub id: CategoryId,
    pub name: String,
    pub parent: Option<CategoryId>,
    pub children: Vec<CategoryId>,
    pub is_exclusive: bool,
    pub is_actionable: bool,
    pub enable_implicit_string: bool,
    #[serde(default = "default_true")]
    pub enable_semantic_classification: bool,
    #[serde(default = "default_true")]
    pub match_category_name: bool,
    #[serde(default)]
    pub also_match: Vec<String>,
    pub note: Option<String>,
    pub created_at: Timestamp,
    pub modified_at: Timestamp,
    #[serde(default)]
    pub condition_match_mode: ConditionMatchMode,
    pub conditions: Vec<Condition>,
    pub actions: Vec<Action>,
    #[serde(default)]
    pub value_kind: CategoryValueKind,
    #[serde(default)]
    pub numeric_format: Option<NumericFormat>,
    /// Must be true for a Delete action to be attached or to fire.
    #[serde(default)]
    pub allow_delete_action: bool,
}

const fn default_true() -> bool {
    true
}

cycling_enum! {
    /// Labels are also the stored `value_kind` text.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    pub enum CategoryValueKind {
        #[default]
        Tag => "Tag",
        Numeric => "Numeric",
        /// An item under it has a date there. See `docs/plans/date-categories.md`.
        Date => "Date",
    }
}

cycling_enum! {
    /// Labels are also the stored `condition_match_mode` text.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    pub enum ConditionMatchMode {
        #[default]
        Any => "Any",
        All => "All",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NumericFormat {
    #[serde(default = "default_numeric_decimal_places")]
    pub decimal_places: u8,
    #[serde(default)]
    pub currency_symbol: Option<String>,
    #[serde(default)]
    pub use_thousands_separator: bool,
}

const fn default_numeric_decimal_places() -> u8 {
    2
}

impl Default for NumericFormat {
    fn default() -> Self {
        Self {
            decimal_places: default_numeric_decimal_places(),
            currency_symbol: None,
            use_thousands_separator: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Condition {
    /// Legacy no-op marker kept only so old `conditions_json` rows decode;
    /// the store strips it on load. Implicit text matching is governed by
    /// [`Category::enable_implicit_string`].
    ImplicitString,
    Profile {
        criteria: Box<Query>,
    },
    Date {
        source: DateSource,
        matcher: DateMatcher,
    },
    /// Agenda's numeric condition: the item must be assigned to a numeric
    /// category with a value inside (or, with `outside`, not inside) the
    /// [min, max] range. An unbounded side is open. With no bounds at all the
    /// condition is a plain "assigned to this numeric category" test.
    Numeric {
        category_id: CategoryId,
        min: Option<Decimal>,
        max: Option<Decimal>,
        #[serde(default)]
        outside: bool,
    },
}

impl Condition {
    /// Human-readable rule text, e.g. "Bug + Core", "When before today",
    /// "Cost >= 100". `resolve` maps a category id to its display name.
    /// The single renderer used by engine explanations and the CLI.
    pub fn render(&self, resolve: &impl Fn(CategoryId) -> String) -> String {
        match self {
            Condition::ImplicitString => "ImplicitString".to_string(),
            Condition::Profile { criteria } => criteria.format_trigger(resolve),
            Condition::Date { source, matcher } => {
                crate::date_rules::render_date_condition(&source.name(resolve), matcher)
            }
            Condition::Numeric {
                category_id,
                min,
                max,
                outside,
            } => render_numeric_condition(&resolve(*category_id), *min, *max, *outside),
        }
    }
}

/// Which of an item's dates a condition or datebook reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateSource {
    When,
    Entry,
    Done,
    /// The date the item has under this Date category.
    Category(CategoryId),
}

impl DateSource {
    /// The dates every item can have, whatever categories the file has.
    pub const BUILT_IN: [Self; 3] = [Self::When, Self::Entry, Self::Done];

    /// `When`, `Entry`, or `Done`; `None` for a Date category.
    pub fn built_in_name(self) -> Option<&'static str> {
        match self {
            Self::When => Some(RESERVED_CATEGORY_NAME_WHEN),
            Self::Entry => Some(RESERVED_CATEGORY_NAME_ENTRY),
            Self::Done => Some(RESERVED_CATEGORY_NAME_DONE),
            Self::Category(_) => None,
        }
    }

    /// The built-in name, or the category's name from `resolve`.
    pub fn name(self, resolve: &impl Fn(CategoryId) -> String) -> String {
        match self {
            Self::Category(category_id) => resolve(category_id),
            built_in => built_in.built_in_name().unwrap_or_default().to_string(),
        }
    }

    /// Every source `categories` offers: the built-in ones, then each Date
    /// category in the order given.
    pub fn available(categories: &[Category]) -> Vec<Self> {
        let dated = categories
            .iter()
            .filter(|category| category.value_kind == CategoryValueKind::Date)
            .map(|category| Self::Category(category.id));
        Self::BUILT_IN.into_iter().chain(dated).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateCompareOp {
    On,
    Before,
    After,
    AtOrBefore,
    AtOrAfter,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateValueExpr {
    Today,
    Tomorrow,
    DaysFromToday(i32),
    DaysAgo(i32),
    AbsoluteDate(Date),
    AbsoluteDateTime(DateTime),
    TimeToday(Time),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateMatcher {
    Compare {
        op: DateCompareOp,
        value: DateValueExpr,
    },
    Range {
        from: DateValueExpr,
        through: DateValueExpr,
    },
}

/// Human-readable form of a numeric condition, shared by engine explanations
/// and CLI display: "Cost in [100, 250]", "Cost >= 100", "assigned to Cost".
pub fn render_numeric_condition(
    category_name: &str,
    min: Option<Decimal>,
    max: Option<Decimal>,
    outside: bool,
) -> String {
    match (min, max) {
        (None, None) => format!("assigned to {category_name}"),
        (Some(low), None) if !outside => format!("{category_name} >= {low}"),
        (Some(low), None) => format!("{category_name} < {low}"),
        (None, Some(high)) if !outside => format!("{category_name} <= {high}"),
        (None, Some(high)) => format!("{category_name} > {high}"),
        (Some(low), Some(high)) if !outside => format!("{category_name} in [{low}, {high}]"),
        (Some(low), Some(high)) => format!("{category_name} outside [{low}, {high}]"),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Action {
    Assign {
        targets: HashSet<CategoryId>,
    },
    Remove {
        targets: HashSet<CategoryId>,
    },
    /// Agenda's numeric action: assign to a numeric category *with a value*.
    AssignNumeric {
        target: CategoryId,
        value: Decimal,
    },
    /// Agenda's date action: stamp the item's When date from an expression
    /// (resolved against the evaluation context when the action fires).
    SetWhen {
        value: DateValueExpr,
    },
    /// Agenda's "designate as done" special action.
    MarkDone,
    /// Agenda's "discard item" special action. Only fires when the owning
    /// category's `allow_delete_action` flag is set; every deletion lands in
    /// the persistent deletion log.
    Delete,
}

impl Action {
    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::Assign { .. } => "Assign",
            Self::Remove { .. } => "Remove",
            Self::AssignNumeric { .. } => "AssignNumeric",
            Self::SetWhen { .. } => "SetWhen",
            Self::MarkDone => "MarkDone",
            Self::Delete => "Delete",
        }
    }

    pub fn category_targets(&self) -> Option<&HashSet<CategoryId>> {
        match self {
            Self::Assign { targets } | Self::Remove { targets } => Some(targets),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct View {
    pub id: Uuid,
    pub name: String,
    pub criteria: Query,
    /// The groups of a standard view. A datebook makes its groups from dates
    /// and uses only the first section here; see [`View::layout_section`].
    pub sections: Vec<Section>,
    pub show_unmatched: bool,
    pub unmatched_label: String,
    pub remove_from_view_unassign: HashSet<CategoryId>,
    #[serde(default)]
    pub category_aliases: BTreeMap<CategoryId, String>,
    #[serde(default)]
    pub item_column_label: Option<String>,
    #[serde(default)]
    pub board_display_mode: BoardDisplayMode,
    #[serde(default)]
    pub section_flow: SectionFlow,
    #[serde(default)]
    pub empty_sections: EmptySections,
    #[serde(default)]
    pub hide_dependent_items: bool,
    #[serde(default)]
    pub datebook_config: Option<DatebookConfig>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BoardDisplayMode {
    #[default]
    SingleLine,
    MultiLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SectionFlow {
    #[default]
    Vertical,
    Horizontal,
}

// ── Datebook view types ─────────────────────────────────────────────

cycling_enum! {
    /// The total time span shown in a datebook view.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    pub enum DatebookPeriod {
        Day => "Day",
        Week => "Week",
        Month => "Month",
        Quarter => "Quarter",
        Year => "Year",
    }
}

cycling_enum! {
    /// The granularity of each auto-generated section within the period.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    pub enum DatebookInterval {
        Hourly => "Hourly",
        Daily => "Daily",
        Weekly => "Weekly",
        Monthly => "Monthly",
    }
}

/// How the base date of the datebook window is anchored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DatebookAnchor {
    Today,
    StartOfWeek,
    StartOfMonth,
    StartOfQuarter,
    StartOfYear,
    Absolute(jiff::civil::Date),
}

impl DatebookAnchor {
    /// Where a window of `period` starts unless another anchor is chosen.
    pub fn for_period(period: DatebookPeriod) -> Self {
        match period {
            DatebookPeriod::Day => Self::Today,
            DatebookPeriod::Week => Self::StartOfWeek,
            DatebookPeriod::Month => Self::StartOfMonth,
            DatebookPeriod::Quarter => Self::StartOfQuarter,
            DatebookPeriod::Year => Self::StartOfYear,
        }
    }

    pub fn next(&self) -> Self {
        match self {
            Self::Today => Self::StartOfWeek,
            Self::StartOfWeek => Self::StartOfMonth,
            Self::StartOfMonth => Self::StartOfQuarter,
            Self::StartOfQuarter => Self::StartOfYear,
            Self::StartOfYear => Self::Today,
            Self::Absolute(_) => Self::Today,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::StartOfWeek => "Start of week",
            Self::StartOfMonth => "Start of month",
            Self::StartOfQuarter => "Start of quarter",
            Self::StartOfYear => "Start of year",
            Self::Absolute(_) => "Absolute date",
        }
    }
}

cycling_enum! {
    /// Controls how empty sections are displayed on the board.
    ///
    /// Defined as a standalone enum so it can later be promoted to a view-level
    /// setting without restructuring.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    pub enum EmptySections {
        /// All sections rendered with equal space (default).
        #[default]
        Show => "Show all",
        /// Empty sections collapse to a single header line.
        Collapse => "Collapse",
        /// Empty sections are hidden entirely.
        Hide => "Hide",
    }
}

/// Configuration for a datebook (time-interval) view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatebookConfig {
    pub period: DatebookPeriod,
    pub interval: DatebookInterval,
    pub anchor: DatebookAnchor,
    /// The date that places an item, or its start when `end_source` is set.
    pub date_source: DateSource,
    /// The date an item ends on. It is then in every section from its start to
    /// its end; see [`crate::query::datebook_item_span`].
    #[serde(default)]
    pub end_source: Option<DateSource>,
    /// How to display empty time-slot sections.
    #[serde(default)]
    pub empty_sections: EmptySections,
    /// Signed offset: +1 = shift forward by one period, -1 backward.
    #[serde(default)]
    pub browse_offset: i32,
    /// Signed offset in bucket intervals, applied on top of `browse_offset`
    /// (TUI `{`/`}` step one bucket; `(`/`)` step the full window).
    #[serde(default)]
    pub browse_interval_offset: i32,
}

impl DatebookConfig {
    /// Validate that the interval is finer than the period.
    pub fn is_valid(&self) -> bool {
        use DatebookInterval as I;
        use DatebookPeriod as P;
        matches!(
            (self.period, self.interval),
            (P::Day, I::Hourly)
                | (P::Week, I::Hourly | I::Daily)
                | (P::Month, I::Daily | I::Weekly)
                | (P::Quarter | P::Year, I::Weekly | I::Monthly)
        )
    }
}

impl Default for DatebookConfig {
    fn default() -> Self {
        Self {
            period: DatebookPeriod::Week,
            interval: DatebookInterval::Daily,
            anchor: DatebookAnchor::StartOfWeek,
            date_source: DateSource::When,
            end_source: None,
            empty_sections: EmptySections::default(),
            browse_offset: 0,
            browse_interval_offset: 0,
        }
    }
}

// ── Section ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Section {
    pub title: String,
    pub criteria: Query,
    #[serde(default)]
    pub columns: Vec<Column>,
    #[serde(default)]
    pub item_column_index: usize,
    pub on_insert_assign: HashSet<CategoryId>,
    pub on_remove_unassign: HashSet<CategoryId>,
    pub show_children: bool,
    #[serde(default)]
    pub board_display_mode_override: Option<BoardDisplayMode>,
    /// The order of the section's items: the first key that tells two apart
    /// wins. Empty keeps the order the items were added in.
    #[serde(default)]
    pub sort: Vec<SortKey>,
}

impl Section {
    /// Removes the column at `index`, and the sort by it.
    pub fn remove_column(&mut self, index: usize) -> Column {
        let column = self.columns.remove(index);
        let field = column.sort_field();
        self.sort.retain(|key| key.field != field);
        column
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortField {
    ItemText,
    WhenDate,
    EntryDate,
    DoneDate,
    /// A date category sorts by its date, a numeric one by its value, and an
    /// exclusive one by the order of its children. Any other category sorts by the names of the item's
    /// assigned children, or by its own name when it has none.
    Category(CategoryId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortKey {
    pub field: SortField,
    pub direction: SortDirection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ColumnKind {
    When,
    /// The day the item was added. Read-only.
    Entry,
    /// The day the item was marked done. Read-only.
    Done,
    #[default]
    Standard,
}

impl ColumnKind {
    /// The kind of column that `heading` names.
    pub fn for_heading(heading: &str) -> Self {
        [Self::When, Self::Entry, Self::Done]
            .into_iter()
            .find(|kind| {
                kind.date_source()
                    .and_then(DateSource::built_in_name)
                    .is_some_and(|name| name.eq_ignore_ascii_case(heading))
            })
            .unwrap_or_default()
    }

    /// The item date the column shows. A standard column depends on its
    /// category instead.
    pub fn date_source(self) -> Option<DateSource> {
        match self {
            Self::When => Some(DateSource::When),
            Self::Entry => Some(DateSource::Entry),
            Self::Done => Some(DateSource::Done),
            Self::Standard => None,
        }
    }
}

cycling_enum! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SummaryFn {
        #[default]
        None => "none",
        Sum => "sum",
        Avg => "avg",
        Min => "min",
        Max => "max",
        Count => "count",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Column {
    #[serde(default)]
    pub kind: ColumnKind,
    pub heading: CategoryId,
    /// Characters. A column at [`Column::DEFAULT_WIDTH`] also shares the space
    /// the item text does not need; any other width is used as it is.
    pub width: u16,
    #[serde(default)]
    pub summary_fn: Option<SummaryFn>,
}

impl Column {
    pub const DEFAULT_WIDTH: u16 = 12;

    pub fn sort_field(&self) -> SortField {
        match self.kind {
            ColumnKind::When => SortField::WhenDate,
            ColumnKind::Entry => SortField::EntryDate,
            ColumnKind::Done => SortField::DoneDate,
            ColumnKind::Standard => SortField::Category(self.heading),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CriterionMode {
    And,
    Not,
    Or,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Criterion {
    pub mode: CriterionMode,
    pub category_id: CategoryId,
}

/// Serializes in the `criteria` format; deserializes that or the old
/// include/exclude format (see [`RawQuery`]).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(from = "RawQuery")]
pub struct Query {
    pub criteria: Vec<Criterion>,
    pub virtual_include: HashSet<WhenBucket>,
    pub virtual_exclude: HashSet<WhenBucket>,
    pub text_search: Option<String>,
}

impl Query {
    /// Iterator over the category IDs of criteria in `mode`.
    fn category_ids(&self, mode: CriterionMode) -> impl Iterator<Item = CategoryId> + '_ {
        self.criteria
            .iter()
            .filter(move |c| c.mode == mode)
            .map(|c| c.category_id)
    }

    /// Iterator over And-mode category IDs.
    pub fn and_category_ids(&self) -> impl Iterator<Item = CategoryId> + '_ {
        self.category_ids(CriterionMode::And)
    }

    /// Iterator over Not-mode category IDs.
    pub fn not_category_ids(&self) -> impl Iterator<Item = CategoryId> + '_ {
        self.category_ids(CriterionMode::Not)
    }

    /// Iterator over Or-mode category IDs.
    pub fn or_category_ids(&self) -> impl Iterator<Item = CategoryId> + '_ {
        self.category_ids(CriterionMode::Or)
    }

    /// Add or replace a criterion for the given category ID. No duplicate cat_ids.
    pub fn set_criterion(&mut self, mode: CriterionMode, category_id: CategoryId) {
        if let Some(existing) = self
            .criteria
            .iter_mut()
            .find(|c| c.category_id == category_id)
        {
            existing.mode = mode;
        } else {
            self.criteria.push(Criterion { mode, category_id });
        }
    }

    /// Remove criterion by category ID.
    pub fn remove_criterion(&mut self, category_id: CategoryId) {
        self.criteria.retain(|c| c.category_id != category_id);
    }

    /// Get the mode for a category ID, if present.
    pub fn mode_for(&self, category_id: CategoryId) -> Option<CriterionMode> {
        self.criteria
            .iter()
            .find(|c| c.category_id == category_id)
            .map(|c| c.mode)
    }

    /// Format criteria as a human-readable trigger description.
    ///
    /// `resolve` maps CategoryId → display name.
    ///
    /// Examples:
    ///   - "Waiting/Blocked" (single OR)
    ///   - "Bug + Core" (multiple AND)
    ///   - "Work, not in Delegated" (AND + NOT)
    ///   - "Mom or Dad" (multiple OR)
    pub fn format_trigger(&self, resolve: &impl Fn(CategoryId) -> String) -> String {
        let groups = [
            (CriterionMode::And, "", " + "),
            (CriterionMode::Or, "", " or "),
            (CriterionMode::Not, "not in ", ", "),
        ];
        let parts: Vec<String> = groups
            .into_iter()
            .filter_map(|(mode, prefix, separator)| {
                let names: Vec<String> = self.category_ids(mode).map(resolve).collect();
                (!names.is_empty()).then(|| format!("{prefix}{}", names.join(separator)))
            })
            .collect();
        if parts.is_empty() {
            "(empty)".to_string()
        } else {
            parts.join(", ")
        }
    }
}

/// Stored query JSON in either the current `criteria` format or the old
/// format with `include`/`exclude` category sets.
#[derive(Deserialize)]
struct RawQuery {
    // New format field
    #[serde(default)]
    criteria: Option<Vec<Criterion>>,
    // Old format fields
    #[serde(default)]
    include: Option<HashSet<CategoryId>>,
    #[serde(default)]
    exclude: Option<HashSet<CategoryId>>,
    // Common fields
    #[serde(default)]
    virtual_include: HashSet<WhenBucket>,
    #[serde(default)]
    virtual_exclude: HashSet<WhenBucket>,
    #[serde(default)]
    text_search: Option<String>,
}

impl From<RawQuery> for Query {
    fn from(raw: RawQuery) -> Self {
        // Migrate the old format: include -> And, exclude -> Not.
        let criteria = raw.criteria.unwrap_or_else(|| {
            let include = raw
                .include
                .into_iter()
                .flatten()
                .map(|id| (CriterionMode::And, id));
            let exclude = raw
                .exclude
                .into_iter()
                .flatten()
                .map(|id| (CriterionMode::Not, id));
            include
                .chain(exclude)
                .map(|(mode, category_id)| Criterion { mode, category_id })
                .collect()
        });
        Query {
            criteria,
            virtual_include: raw.virtual_include,
            virtual_exclude: raw.virtual_exclude,
            text_search: raw.text_search,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WhenBucket {
    Overdue,
    Today,
    Tomorrow,
    ThisWeek,
    NextWeek,
    ThisMonth,
    NextMonth,
    ThisYear,
    Next12Months,
    Future,
    NoDate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeletionLogEntry {
    pub id: Uuid,
    pub item_id: Uuid,
    pub text: String,
    pub note: Option<String>,
    pub when_date: Option<jiff::civil::DateTime>,
    pub done_date: Option<jiff::civil::DateTime>,
    pub is_done: bool,
    pub assignments_json: String,
    pub deleted_at: Timestamp,
    pub deleted_by: String,
    pub created_at: Timestamp,
    pub recurrence_rule: Option<RecurrenceRule>,
    pub recurrence_series_id: Option<Uuid>,
    pub recurrence_parent_item_id: Option<ItemId>,
    pub links: Vec<ItemLink>,
    /// Categories the user had removed it from for good.
    pub vetoes: Vec<CategoryId>,
}

impl Item {
    pub fn new(text: String) -> Self {
        let now = Timestamp::now();
        Self {
            id: Uuid::new_v4(),
            text,
            note: None,
            created_at: now,
            modified_at: now,
            when_date: None,
            done_date: None,
            is_done: false,
            assignments: HashMap::new(),
            recurrence_rule: None,
            recurrence_series_id: None,
            recurrence_parent_item_id: None,
        }
    }

    /// `"done"` or `"open"`, the status word every item rendering shows.
    pub fn status_label(&self) -> &'static str {
        if self.is_done {
            "done"
        } else {
            "open"
        }
    }
}

impl Category {
    pub fn new(name: String) -> Self {
        let now = Timestamp::now();
        Self {
            id: Uuid::new_v4(),
            name,
            parent: None,
            children: Vec::new(),
            is_exclusive: false,
            is_actionable: true,
            enable_implicit_string: true,
            enable_semantic_classification: true,
            match_category_name: true,
            also_match: Vec::new(),
            note: None,
            created_at: now,
            modified_at: now,
            condition_match_mode: ConditionMatchMode::Any,
            conditions: Vec::new(),
            actions: Vec::new(),
            value_kind: CategoryValueKind::Tag,
            numeric_format: None,
            allow_delete_action: false,
        }
    }

    /// Whether it is assigned only when every one of its conditions holds,
    /// so that a text match alone is not enough.
    pub fn needs_all_conditions(&self) -> bool {
        self.condition_match_mode == ConditionMatchMode::All
            && self
                .conditions
                .iter()
                .any(|condition| !matches!(condition, Condition::ImplicitString))
    }
}

impl View {
    /// The section that gives group `index` its columns and sort. All the
    /// intervals of a datebook share the first section.
    pub fn layout_section(&self, index: usize) -> Option<&Section> {
        self.sections.get(self.layout_index(index))
    }

    /// Where in `sections` the layout of group `index` is.
    pub fn layout_index(&self, index: usize) -> usize {
        match self.datebook_config {
            Some(_) => 0,
            None => index,
        }
    }

    /// [`View::layout_section`] for a change; a datebook without one gets it.
    pub fn layout_section_mut(&mut self, index: usize) -> Option<&mut Section> {
        if self.datebook_config.is_some() && self.sections.is_empty() {
            self.sections.push(Section::default());
        }
        let index = self.layout_index(index);
        self.sections.get_mut(index)
    }

    pub fn new(name: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            name,
            criteria: Query::default(),
            sections: Vec::new(),
            show_unmatched: true,
            unmatched_label: "Unassigned".to_string(),
            remove_from_view_unassign: HashSet::new(),
            category_aliases: BTreeMap::new(),
            item_column_label: None,
            board_display_mode: BoardDisplayMode::SingleLine,
            section_flow: SectionFlow::Vertical,
            empty_sections: EmptySections::Show,
            hide_dependent_items: false,
            datebook_config: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Column, EmptySections, ItemLinkKind, RecurrenceFrequency, RecurrenceRule, SectionFlow,
        SummaryFn, View,
    };
    use serde_json::Value;
    use uuid::Uuid;

    fn dt(year: i16, month: i8, day: i8, hour: i8, min: i8) -> jiff::civil::DateTime {
        jiff::civil::date(year, month, day).at(hour, min, 0, 0)
    }

    #[test]
    fn recurrence_daily_advances_one_day() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Daily,
            interval: 1,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        let anchor = dt(2026, 4, 1, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2026, 4, 2, 9, 0));
    }

    #[test]
    fn recurrence_daily_interval_3() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Daily,
            interval: 3,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        let anchor = dt(2026, 4, 1, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2026, 4, 4, 9, 0));
    }

    #[test]
    fn recurrence_weekly_same_weekday() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Weekly,
            interval: 1,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        // 2026-04-01 is a Wednesday
        let anchor = dt(2026, 4, 1, 9, 0);
        let next = rule.next_date(anchor);
        assert_eq!(next, dt(2026, 4, 8, 9, 0));
        assert_eq!(next.date().weekday(), jiff::civil::Weekday::Wednesday);
    }

    #[test]
    fn recurrence_weekly_specific_weekday() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Weekly,
            interval: 1,
            weekday: Some(5), // Friday
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        // 2026-04-01 is a Wednesday; next week's Friday = 2026-04-10
        let anchor = dt(2026, 4, 1, 9, 0);
        let next = rule.next_date(anchor);
        assert_eq!(next.date().weekday(), jiff::civil::Weekday::Friday);
        assert_eq!(next, dt(2026, 4, 10, 9, 0));
    }

    #[test]
    fn recurrence_every_2_weeks() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Weekly,
            interval: 2,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        let anchor = dt(2026, 4, 1, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2026, 4, 15, 9, 0));
    }

    #[test]
    fn recurrence_monthly_same_day() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Monthly,
            interval: 1,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        let anchor = dt(2026, 4, 15, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2026, 5, 15, 9, 0));
    }

    #[test]
    fn recurrence_monthly_specific_day() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Monthly,
            interval: 1,
            weekday: None,
            day_of_month: Some(1),
            month: None,
            weekdays_only: None,
        };
        let anchor = dt(2026, 4, 15, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2026, 5, 1, 9, 0));
    }

    #[test]
    fn recurrence_monthly_31st_clamps_to_feb_28() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Monthly,
            interval: 1,
            weekday: None,
            day_of_month: Some(31),
            month: None,
            weekdays_only: None,
        };
        // Jan 31 → Feb: should clamp to 28 (non-leap 2026)
        let anchor = dt(2026, 1, 31, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2026, 2, 28, 9, 0));
    }

    #[test]
    fn recurrence_monthly_31st_clamps_to_feb_29_leap() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Monthly,
            interval: 1,
            weekday: None,
            day_of_month: Some(31),
            month: None,
            weekdays_only: None,
        };
        // Jan 31, 2028 (leap year) → Feb: should clamp to 29
        let anchor = dt(2028, 1, 31, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2028, 2, 29, 9, 0));
    }

    #[test]
    fn recurrence_monthly_31st_clamps_to_apr_30() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Monthly,
            interval: 1,
            weekday: None,
            day_of_month: Some(31),
            month: None,
            weekdays_only: None,
        };
        // Mar 31 → Apr: should clamp to 30
        let anchor = dt(2026, 3, 31, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2026, 4, 30, 9, 0));
    }

    #[test]
    fn recurrence_monthly_crosses_year_boundary() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Monthly,
            interval: 1,
            weekday: None,
            day_of_month: Some(15),
            month: None,
            weekdays_only: None,
        };
        let anchor = dt(2026, 12, 15, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2027, 1, 15, 9, 0));
    }

    #[test]
    fn recurrence_every_3_months() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Monthly,
            interval: 3,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        let anchor = dt(2026, 1, 15, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2026, 4, 15, 9, 0));
    }

    #[test]
    fn recurrence_yearly() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Yearly,
            interval: 1,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        let anchor = dt(2026, 4, 1, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2027, 4, 1, 9, 0));
    }

    #[test]
    fn recurrence_yearly_feb_29_clamps_in_non_leap() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Yearly,
            interval: 1,
            weekday: None,
            day_of_month: Some(29),
            month: Some(2),
            weekdays_only: None,
        };
        // 2028 is a leap year, 2029 is not
        let anchor = dt(2028, 2, 29, 9, 0);
        assert_eq!(rule.next_date(anchor), dt(2029, 2, 28, 9, 0));
    }

    #[test]
    fn recurrence_rule_serde_roundtrip() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Weekly,
            interval: 2,
            weekday: Some(5),
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        let json = serde_json::to_string(&rule).unwrap();
        let parsed: RecurrenceRule = serde_json::from_str(&json).unwrap();
        assert_eq!(rule, parsed);
    }

    #[test]
    fn recurrence_rule_display() {
        let daily = RecurrenceRule {
            frequency: RecurrenceFrequency::Daily,
            interval: 1,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        assert_eq!(daily.display(), "daily");

        let weekly_fri = RecurrenceRule {
            frequency: RecurrenceFrequency::Weekly,
            interval: 1,
            weekday: Some(5),
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        assert_eq!(weekly_fri.display(), "every Friday");

        let monthly_15th = RecurrenceRule {
            frequency: RecurrenceFrequency::Monthly,
            interval: 1,
            weekday: None,
            day_of_month: Some(15),
            month: None,
            weekdays_only: None,
        };
        assert_eq!(monthly_15th.display(), "monthly on the 15th");

        let every_2_weeks = RecurrenceRule {
            frequency: RecurrenceFrequency::Weekly,
            interval: 2,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: None,
        };
        assert_eq!(every_2_weeks.display(), "every 2 weeks");
    }

    #[test]
    fn item_link_kind_serde_names_are_stable() {
        let depends_on = serde_json::to_string(&ItemLinkKind::DependsOn).unwrap();
        let related = serde_json::to_string(&ItemLinkKind::Related).unwrap();

        assert_eq!(depends_on, "\"depends-on\"");
        assert_eq!(related, "\"related\"");

        let parsed_depends_on: ItemLinkKind = serde_json::from_str("\"depends-on\"").unwrap();
        let parsed_related: ItemLinkKind = serde_json::from_str("\"related\"").unwrap();

        assert_eq!(parsed_depends_on, ItemLinkKind::DependsOn);
        assert_eq!(parsed_related, ItemLinkKind::Related);
    }

    #[test]
    fn view_serde_defaults_missing_category_aliases_to_empty() {
        let view = View::new("Example".to_string());
        let mut json: Value = serde_json::to_value(view).expect("serialize view");
        json.as_object_mut()
            .expect("view object")
            .remove("category_aliases");
        json.as_object_mut()
            .expect("view object")
            .remove("hide_dependent_items");
        json.as_object_mut()
            .expect("view object")
            .remove("section_flow");
        json.as_object_mut()
            .expect("view object")
            .remove("empty_sections");

        let parsed: View = serde_json::from_value(json).expect("deserialize view");
        assert!(
            parsed.category_aliases.is_empty(),
            "missing category_aliases should default to empty"
        );
        assert!(
            !parsed.hide_dependent_items,
            "missing hide_dependent_items should default to false"
        );
        assert_eq!(
            parsed.section_flow,
            SectionFlow::Vertical,
            "missing section_flow should default to vertical"
        );
        assert_eq!(
            parsed.empty_sections,
            EmptySections::Show,
            "missing empty_sections should default to show"
        );
    }

    #[test]
    fn view_serde_roundtrips_category_aliases() {
        let mut view = View::new("Aliases".to_string());
        let category_id = Uuid::new_v4();
        view.category_aliases
            .insert(category_id, "Customer".to_string());

        let json = serde_json::to_string(&view).expect("serialize view");
        let parsed: View = serde_json::from_str(&json).expect("deserialize view");
        assert_eq!(
            parsed
                .category_aliases
                .get(&category_id)
                .map(String::as_str),
            Some("Customer")
        );
    }

    #[test]
    fn column_serde_defaults_missing_summary_fn_to_none() {
        let mut json = serde_json::json!({
            "kind": "Standard",
            "heading": Uuid::new_v4(),
            "width": 24
        });
        json.as_object_mut()
            .expect("column object")
            .remove("summary_fn");

        let parsed: Column = serde_json::from_value(json).expect("deserialize column");
        assert_eq!(parsed.summary_fn, None);
    }

    #[test]
    fn summary_fn_serde_names_are_stable() {
        assert_eq!(serde_json::to_string(&SummaryFn::Sum).unwrap(), "\"sum\"");
        assert_eq!(serde_json::to_string(&SummaryFn::Avg).unwrap(), "\"avg\"");
        assert_eq!(serde_json::to_string(&SummaryFn::Min).unwrap(), "\"min\"");
        assert_eq!(serde_json::to_string(&SummaryFn::Max).unwrap(), "\"max\"");
        assert_eq!(
            serde_json::to_string(&SummaryFn::Count).unwrap(),
            "\"count\""
        );
        assert_eq!(serde_json::to_string(&SummaryFn::None).unwrap(), "\"none\"");
    }
}
