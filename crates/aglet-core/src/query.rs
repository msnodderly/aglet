use jiff::civil::{Date, DateTime, Time};
use jiff::Span;
use std::borrow::Borrow;
use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};

use crate::model::{
    is_reserved_category_name, AssignmentSource, Category, CategoryId, CategoryValueKind,
    DateSource, DatebookAnchor, DatebookConfig, DatebookInterval, DatebookPeriod, Item, ItemId,
    Query, Section, View, WhenBucket,
};

/// Category id to name, for rendering assignments.
pub fn category_name_map(categories: &[Category]) -> HashMap<CategoryId, String> {
    categories
        .iter()
        .map(|category| (category.id, category.name.clone()))
        .collect()
}

pub use crate::model::{SortDirection, SortField, SortKey};

/// Order two items by `keys`; the first key that tells them apart wins.
/// Items with no value for a key sort last in both directions. Shared by the
/// CLI `--sort` flag and the sort saved with a section.
pub fn compare_items_by_sort_keys(
    left: &Item,
    right: &Item,
    keys: &[SortKey],
    categories: &[Category],
) -> Ordering {
    keys.iter()
        .map(|key| compare_items_by_sort_key(left, right, *key, categories))
        .find(|order| *order != Ordering::Equal)
        .unwrap_or(Ordering::Equal)
}

fn compare_items_by_sort_key(
    left: &Item,
    right: &Item,
    key: SortKey,
    categories: &[Category],
) -> Ordering {
    match key.field {
        SortField::ItemText => compare_present(
            left.text.to_ascii_lowercase(),
            right.text.to_ascii_lowercase(),
            key.direction,
        ),
        SortField::WhenDate => compare_optional(left.when_date, right.when_date, key.direction),
        SortField::EntryDate => compare_present(left.created_at, right.created_at, key.direction),
        SortField::DoneDate => compare_optional(left.done_date, right.done_date, key.direction),
        SortField::Category(category_id) => {
            let Some(category) = categories.iter().find(|c| c.id == category_id) else {
                return Ordering::Equal;
            };
            if category.value_kind == CategoryValueKind::Date {
                let date = |item: &Item| item.assignments.get(&category_id)?.date_value;
                compare_optional(date(left), date(right), key.direction)
            } else if category.value_kind == CategoryValueKind::Numeric {
                let value = |item: &Item| {
                    item.assignments
                        .get(&category_id)
                        .and_then(|assignment| assignment.numeric_value)
                };
                compare_optional(value(left), value(right), key.direction)
            } else if category.is_exclusive {
                let rank = |item: &Item| category_sort_rank(item, category);
                compare_optional(rank(left), rank(right), key.direction)
            } else {
                compare_optional(
                    category_sort_text(left, category, categories),
                    category_sort_text(right, category, categories),
                    key.direction,
                )
            }
        }
    }
}

/// The position of the item's child of an exclusive category, such as a
/// priority, in the order the children have in the category tree.
fn category_sort_rank(item: &Item, category: &Category) -> Option<usize> {
    category
        .children
        .iter()
        .position(|child_id| item.assignments.contains_key(child_id))
}

/// The lowercase text an item sorts by under any other tag category.
fn category_sort_text(item: &Item, category: &Category, categories: &[Category]) -> Option<String> {
    if category.children.is_empty() {
        return item
            .assignments
            .contains_key(&category.id)
            .then(|| category.name.to_ascii_lowercase());
    }
    let mut names: Vec<String> = category
        .children
        .iter()
        .filter(|child_id| item.assignments.contains_key(child_id))
        .map(|child_id| {
            categories
                .iter()
                .find(|candidate| candidate.id == *child_id)
                .map(|candidate| candidate.name.to_ascii_lowercase())
                .unwrap_or_else(|| child_id.to_string())
        })
        .collect();
    if names.is_empty() {
        return None;
    }
    names.sort();
    Some(names.join(", "))
}

fn compare_optional<T: Ord>(
    left: Option<T>,
    right: Option<T>,
    direction: SortDirection,
) -> Ordering {
    match (left, right) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(left), Some(right)) => compare_present(left, right, direction),
    }
}

fn compare_present<T: Ord>(left: T, right: T, direction: SortDirection) -> Ordering {
    match direction {
        SortDirection::Asc => left.cmp(&right),
        SortDirection::Desc => right.cmp(&left),
    }
}

/// Category IDs an item should display by default: direct assignments only
/// (any provenance other than `Subsumption`), excluding the reserved
/// plumbing categories (`When`/`Entry`/`Done` and their descendants),
/// sorted leaf-first (deepest first, then by name).
///
/// "Direct" is computed from assignment provenance, not tree position: a
/// parent category assigned manually is a direct assignment and is kept.
pub fn display_category_ids(item: &Item, categories: &[Category]) -> Vec<CategoryId> {
    let mut reserved: HashSet<CategoryId> = categories
        .iter()
        .filter(|category| category.parent.is_none() && is_reserved_category_name(&category.name))
        .map(|category| category.id)
        .collect();
    // Expand to descendants of reserved roots (e.g. When date buckets).
    loop {
        let before = reserved.len();
        for category in categories {
            if let Some(parent) = category.parent {
                if reserved.contains(&parent) {
                    reserved.insert(category.id);
                }
            }
        }
        if reserved.len() == before {
            break;
        }
    }

    let parent_by_id: HashMap<CategoryId, Option<CategoryId>> =
        categories.iter().map(|c| (c.id, c.parent)).collect();
    let name_by_id: HashMap<CategoryId, &str> =
        categories.iter().map(|c| (c.id, c.name.as_str())).collect();
    let depth_of = |id: CategoryId| {
        std::iter::successors(Some(id), |id| parent_by_id.get(id).copied().flatten())
            .skip(1)
            .take(64) // Hop guard against malformed parent cycles.
            .count()
    };

    let mut ids: Vec<CategoryId> = item
        .assignments
        .iter()
        .filter(|(category_id, assignment)| {
            assignment.source() != AssignmentSource::Subsumption && !reserved.contains(category_id)
        })
        .map(|(category_id, _)| *category_id)
        .collect();
    ids.sort_by_key(|id| {
        let name = name_by_id.get(id).copied().unwrap_or("");
        (Reverse(depth_of(*id)), name.to_ascii_lowercase())
    });
    ids
}

/// Display header for a configured section column: the view's category alias
/// when set, the category name otherwise, and `(deleted category)` for
/// dangling headings.
pub fn section_column_header(
    view: &View,
    column: &crate::model::Column,
    category_names: &HashMap<CategoryId, String>,
) -> String {
    if let Some(alias) = view.category_aliases.get(&column.heading) {
        return alias.clone();
    }
    category_names
        .get(&column.heading)
        .cloned()
        .unwrap_or_else(|| "(deleted category)".to_string())
}

/// Cell value for a configured section column — one definition shared by the
/// TUI board and CLI `view show` so the two surfaces render identically.
///
/// - `When` columns render the item's when-date humanely (midnight elided).
/// - `Entry` and `Done` columns render the day alone.
/// - Numeric headings render the assignment value via the category's
///   `numeric_format`.
/// - Date headings render the item's date under them like a `When` column.
/// - Tag headings list the heading's assigned child categories; one with no
///   children shows its own name on the items assigned to it.
pub fn section_column_cell(
    item: &Item,
    column: &crate::model::Column,
    categories: &[Category],
    category_names: &HashMap<CategoryId, String>,
) -> String {
    use crate::model::ColumnKind;

    match column.kind {
        ColumnKind::When => item
            .when_date
            .map(crate::dates::format_human_datetime)
            .unwrap_or_else(|| "\u{2013}".to_string()),
        ColumnKind::Entry | ColumnKind::Done => column
            .kind
            .date_source()
            .and_then(|source| extract_item_date(item, source))
            .map(|date| date.date().to_string())
            .unwrap_or_else(|| "\u{2013}".to_string()),
        ColumnKind::Standard => {
            let heading_category = categories
                .iter()
                .find(|category| category.id == column.heading);
            let kind = heading_category
                .map(|category| category.value_kind)
                .unwrap_or_default();
            if kind == CategoryValueKind::Date {
                item.assignments
                    .get(&column.heading)
                    .and_then(|assignment| assignment.date_value)
                    .map(crate::dates::format_human_datetime)
                    .unwrap_or_else(|| "\u{2013}".to_string())
            } else if kind == CategoryValueKind::Numeric {
                let value = item
                    .assignments
                    .get(&column.heading)
                    .and_then(|assignment| assignment.numeric_value);
                crate::numeric_format::format_numeric_cell(
                    value,
                    heading_category.and_then(|category| category.numeric_format.as_ref()),
                )
            } else {
                let shown = match heading_category {
                    Some(category) if !category.children.is_empty() => category.children.as_slice(),
                    _ => std::slice::from_ref(&column.heading),
                };
                let mut matches: Vec<String> = shown
                    .iter()
                    .filter(|child_id| item.assignments.contains_key(child_id))
                    .map(|child_id| {
                        category_names
                            .get(child_id)
                            .cloned()
                            .unwrap_or_else(|| child_id.to_string())
                    })
                    .collect();
                if matches.is_empty() {
                    "\u{2013}".to_string()
                } else {
                    matches.sort_by_key(|name| name.to_ascii_lowercase());
                    matches.join(", ")
                }
            }
        }
    }
}

/// Resolve a `when_date` into its most-specific virtual `WhenBucket` for a given reference date.
///
/// Used for grouping/display where a single bucket label is needed. For *filter matching*
/// against a set of buckets (where buckets can overlap, e.g. `ThisMonth` ⊂ `ThisYear`),
/// use [`bucket_contains`] instead.
pub fn resolve_when_bucket(when_date: Option<DateTime>, reference_date: Date) -> WhenBucket {
    if when_date.is_none() {
        return WhenBucket::NoDate;
    }
    // Most specific first; the first bucket that contains the date wins.
    [
        WhenBucket::Overdue,
        WhenBucket::Today,
        WhenBucket::Tomorrow,
        WhenBucket::ThisWeek,
        WhenBucket::NextWeek,
        WhenBucket::ThisMonth,
    ]
    .into_iter()
    .find(|bucket| bucket_contains(*bucket, when_date, reference_date))
    .unwrap_or(WhenBucket::Future)
}

/// Returns true if `when_date` falls within the date range described by `bucket`,
/// for the given reference date. Unlike [`resolve_when_bucket`], buckets here are
/// treated as overlapping ranges — a Today date is also in `ThisWeek`, `ThisMonth`,
/// `ThisYear`, `Next12Months`, and `Future`.
pub fn bucket_contains(
    bucket: WhenBucket,
    when_date: Option<DateTime>,
    reference_date: Date,
) -> bool {
    let Some(when_datetime) = when_date else {
        return matches!(bucket, WhenBucket::NoDate);
    };
    let when_day = when_datetime.date();
    let in_week_from = |start: Date| {
        let end = start
            .checked_add(Span::new().days(6))
            .expect("valid week range");
        when_day >= start && when_day <= end
    };

    match bucket {
        WhenBucket::NoDate => false,
        WhenBucket::Overdue => when_day < reference_date,
        WhenBucket::Today => when_day == reference_date,
        WhenBucket::Tomorrow => reference_date
            .checked_add(Span::new().days(1))
            .is_ok_and(|tomorrow| when_day == tomorrow),
        WhenBucket::ThisWeek => in_week_from(start_of_iso_week(reference_date)),
        WhenBucket::NextWeek => in_week_from(
            start_of_iso_week(reference_date)
                .checked_add(Span::new().days(7))
                .expect("valid next week start"),
        ),
        WhenBucket::ThisMonth => {
            when_day.year() == reference_date.year() && when_day.month() == reference_date.month()
        }
        WhenBucket::NextMonth => {
            let (year, month) = if reference_date.month() == 12 {
                (reference_date.year() + 1, 1)
            } else {
                (reference_date.year(), reference_date.month() + 1)
            };
            when_day.year() == year && when_day.month() == month
        }
        WhenBucket::ThisYear => when_day.year() == reference_date.year(),
        WhenBucket::Next12Months => {
            let end = reference_date
                .checked_add(Span::new().months(12))
                .unwrap_or(reference_date);
            when_day >= reference_date && when_day < end
        }
        WhenBucket::Future => when_day > reference_date,
    }
}

/// Evaluate a query against a slice of items, preserving input order.
pub fn evaluate_query<'a, I: Borrow<Item>>(
    query: &Query,
    items: &'a [I],
    reference_date: Date,
) -> Vec<&'a I> {
    let normalized_search = query
        .text_search
        .as_ref()
        .map(|term| term.to_ascii_lowercase());

    items
        .iter()
        .filter(|item| {
            let item = (*item).borrow();
            item_matches_query(query, item, reference_date, normalized_search.as_deref())
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct ViewSectionResult<I = Item> {
    pub section_index: usize,
    pub title: String,
    pub items: Vec<I>,
    pub subsections: Vec<ViewSubsectionResult<I>>,
}

#[derive(Debug, Clone)]
pub struct ViewSubsectionResult<I = Item> {
    pub subsection_index: usize,
    pub title: String,
    pub items: Vec<I>,
    pub on_insert_assign: HashSet<CategoryId>,
    pub on_remove_unassign: HashSet<CategoryId>,
}

/// Holds the kind of item `resolve_view` was given: `Item`, or a cheap
/// handle to one such as `Rc<Item>`.
#[derive(Debug, Clone)]
pub struct ViewResult<I = Item> {
    pub sections: Vec<ViewSectionResult<I>>,
    pub unmatched: Option<Vec<I>>,
    pub unmatched_label: Option<String>,
}

impl<I: Borrow<Item>> ViewResult<I> {
    /// Keeps only the items `keep` accepts, in every section, subsection, and
    /// the unmatched group.
    pub fn retain_items(&mut self, keep: impl Fn(&Item) -> bool) {
        let keep = |item: &I| keep(item.borrow());
        for section in &mut self.sections {
            section.items.retain(&keep);
            for subsection in &mut section.subsections {
                subsection.items.retain(&keep);
            }
        }
        if let Some(unmatched) = &mut self.unmatched {
            unmatched.retain(&keep);
        }
    }
}

/// Resolve a view into ordered section groups and an optional unmatched group.
/// Clones each item once per group it lands in, so pass handles when there are
/// many.
pub fn resolve_view<I: Borrow<Item> + Clone>(
    view: &View,
    items: &[I],
    categories: &[Category],
    reference_date: Date,
) -> ViewResult<I> {
    let view_items: Vec<I> = evaluate_query(&view.criteria, items, reference_date)
        .into_iter()
        .cloned()
        .collect();

    let mut matched_ids = HashSet::new();
    let sections = match &view.datebook_config {
        Some(config) => datebook_sections(config, &view_items, reference_date, &mut matched_ids),
        None => category_sections(
            view,
            &view_items,
            categories,
            reference_date,
            &mut matched_ids,
        ),
    };

    // Unmatched: view items that landed in no section.
    let unmatched = view.show_unmatched.then(|| {
        view_items
            .into_iter()
            .filter(|item| !matched_ids.contains(&item.borrow().id))
            .collect()
    });
    ViewResult {
        sections,
        unmatched_label: unmatched.is_some().then(|| view.unmatched_label.clone()),
        unmatched,
    }
}

/// One result per configured section, recording every item placed in
/// `matched_ids`.
fn category_sections<I: Borrow<Item> + Clone>(
    view: &View,
    view_items: &[I],
    categories: &[Category],
    reference_date: Date,
    matched_ids: &mut HashSet<ItemId>,
) -> Vec<ViewSectionResult<I>> {
    let categories_by_id: HashMap<CategoryId, &Category> = categories
        .iter()
        .map(|category| (category.id, category))
        .collect();
    view.sections
        .iter()
        .enumerate()
        .map(|(section_index, section)| {
            let section_items = evaluate_query(&section.criteria, view_items, reference_date);
            matched_ids.extend(section_items.iter().map(|item| (**item).borrow().id));
            let (items, subsections) = match expand_show_children_subsections(
                section,
                &section_items,
                &categories_by_id,
            ) {
                Some(subsections) => (Vec::new(), subsections),
                None => (section_items.into_iter().cloned().collect(), Vec::new()),
            };
            ViewSectionResult {
                section_index,
                title: section.title.clone(),
                items,
                subsections,
            }
        })
        .collect()
}

fn expand_show_children_subsections<I: Borrow<Item> + Clone>(
    section: &Section,
    section_items: &[&I],
    categories_by_id: &HashMap<CategoryId, &Category>,
) -> Option<Vec<ViewSubsectionResult<I>>> {
    let parent_id = show_children_parent_category_id(section)?;
    let parent = categories_by_id.get(&parent_id)?;

    let children: Vec<&Category> = parent
        .children
        .iter()
        .filter_map(|child_id| categories_by_id.get(child_id).copied())
        .collect();
    if children.is_empty() {
        // No child sections to expand into; keep the base section rendering.
        return None;
    }

    let items_where = |keep: &dyn Fn(&Item) -> bool| -> Vec<I> {
        section_items
            .iter()
            .filter(|item| keep((***item).borrow()))
            .map(|item| (*item).clone())
            .collect()
    };
    let mut subsections: Vec<ViewSubsectionResult<I>> = children
        .iter()
        .enumerate()
        .map(|(subsection_index, child)| {
            let mut on_insert_assign = section.on_insert_assign.clone();
            on_insert_assign.insert(child.id);
            ViewSubsectionResult {
                subsection_index,
                title: child.name.clone(),
                items: items_where(&|item| item.assignments.contains_key(&child.id)),
                on_insert_assign,
                on_remove_unassign: section.on_remove_unassign.clone(),
            }
        })
        .collect();

    let child_ids: HashSet<CategoryId> = children.iter().map(|child| child.id).collect();
    subsections.push(ViewSubsectionResult {
        subsection_index: subsections.len(),
        title: format!("{} (Other)", parent.name),
        items: items_where(&|item| !item.assignments.keys().any(|id| child_ids.contains(id))),
        on_insert_assign: section.on_insert_assign.clone(),
        on_remove_unassign: section.on_remove_unassign.clone(),
    });

    Some(subsections)
}

/// The parent category whose children a `show_children` section expands
/// into: its criteria must be exactly one And category and nothing else.
fn show_children_parent_category_id(section: &Section) -> Option<CategoryId> {
    let criteria = &section.criteria;
    if !section.show_children
        || !criteria.virtual_include.is_empty()
        || !criteria.virtual_exclude.is_empty()
        || criteria.text_search.is_some()
        || criteria.not_category_ids().next().is_some()
        || criteria.or_category_ids().next().is_some()
    {
        return None;
    }
    let mut and_ids = criteria.and_category_ids();
    match (and_ids.next(), and_ids.next()) {
        (Some(id), None) => Some(id),
        _ => None,
    }
}

fn item_matches_query(
    query: &Query,
    item: &Item,
    reference_date: Date,
    normalized_search: Option<&str>,
) -> bool {
    let assigned = |category_id: CategoryId| item.assignments.contains_key(&category_id);
    let in_bucket = |bucket: &WhenBucket| bucket_contains(*bucket, item.when_date, reference_date);
    let mut or_ids = query.or_category_ids().peekable();

    // And: all present. Not: all absent. Or: if any exist, at least one present.
    query.and_category_ids().all(assigned)
        && !query.not_category_ids().any(assigned)
        && (or_ids.peek().is_none() || or_ids.any(assigned))
        && (query.virtual_include.is_empty() || query.virtual_include.iter().any(in_bucket))
        && !query.virtual_exclude.iter().any(in_bucket)
        && normalized_search.is_none_or(|term| matches_text_search(item, term, None))
}

/// Check whether an item matches a text search term.
///
/// The `search_term` must already be ASCII-lowercased by the caller.
/// When `category_names_lower` is provided, items whose assigned category
/// names contain the search term will also match.
pub fn matches_text_search(
    item: &Item,
    search_term: &str,
    category_names_lower: Option<&HashMap<CategoryId, String>>,
) -> bool {
    let lower_contains = |text: &str| text.to_ascii_lowercase().contains(search_term);
    let id_matches = || {
        item.id.to_string().contains(search_term)
            || item
                .id
                .as_simple()
                .to_string()
                .contains(&search_term.replace('-', ""))
    };
    lower_contains(&item.text)
        || (is_uuid_search_candidate(search_term) && id_matches())
        || item.note.as_deref().is_some_and(lower_contains)
        || category_names_lower.is_some_and(|names| {
            item.assignments
                .keys()
                .any(|id| names.get(id).is_some_and(|name| name.contains(search_term)))
        })
}

/// At least three hex digits, optionally with hyphens.
fn is_uuid_search_candidate(search_term: &str) -> bool {
    let compact_len = search_term.chars().filter(|ch| *ch != '-').count();
    compact_len >= 3
        && search_term
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() || ch == '-')
}

fn start_of_iso_week(date: Date) -> Date {
    let offset = date.weekday().to_monday_zero_offset() as i64;
    date.checked_sub(Span::new().days(offset))
        .expect("valid ISO week start")
}

// ── Datebook section generation ─────────────────────────────────────

/// A dynamically generated datebook section with time boundaries.
#[derive(Debug, Clone)]
pub struct DatebookSection {
    pub title: String,
    pub range_start: DateTime,
    pub range_end: DateTime, // exclusive
}

/// Generate the section boundaries for a datebook view.
pub fn generate_datebook_sections(
    config: &DatebookConfig,
    reference_date: Date,
) -> Vec<DatebookSection> {
    let (window_start, window_end) = compute_datebook_window(config, reference_date);
    let mut sections = Vec::new();
    let mut cursor = window_start;
    while cursor < window_end {
        let next = cursor
            .checked_add(interval_span(config.interval, 1))
            .expect("interval advance overflow");
        let range_end = next.min(window_end);
        sections.push(DatebookSection {
            title: format_datebook_section_title(cursor, range_end, config.interval),
            range_start: cursor,
            range_end,
        });
        cursor = next;
    }
    sections
}

/// Compute the visible time window for a datebook config: the anchor,
/// shifted by whole periods and then by whole intervals (one section at a
/// time), spanning one period.
pub fn compute_datebook_window(
    config: &DatebookConfig,
    reference_date: Date,
) -> (DateTime, DateTime) {
    let mut anchor = resolve_datebook_anchor(&config.anchor, reference_date);
    // Month sections are calendar months wherever the window is anchored.
    if config.interval == DatebookInterval::Monthly {
        anchor = anchor.first_of_month();
    }
    let start = anchor
        .checked_add(period_span(config.period, config.browse_offset))
        .expect("browse offset overflow")
        .checked_add(interval_span(
            config.interval,
            config.browse_interval_offset,
        ))
        .expect("browse interval offset overflow");
    let end = start
        .checked_add(period_span(config.period, 1))
        .expect("period advance overflow");
    (start, end)
}

fn resolve_datebook_anchor(anchor: &DatebookAnchor, ref_date: Date) -> DateTime {
    let date = match anchor {
        DatebookAnchor::Today => ref_date,
        DatebookAnchor::StartOfWeek => start_of_iso_week(ref_date),
        DatebookAnchor::StartOfMonth => ref_date.first_of_month(),
        DatebookAnchor::StartOfQuarter => {
            let q_month = ((ref_date.month() - 1) / 3) * 3 + 1;
            Date::new(ref_date.year(), q_month, 1).expect("quarter start is valid")
        }
        DatebookAnchor::StartOfYear => ref_date.first_of_year(),
        DatebookAnchor::Absolute(d) => *d,
    };
    date.at(0, 0, 0, 0)
}

/// `n` datebook periods.
fn period_span(period: DatebookPeriod, n: i32) -> Span {
    match period {
        DatebookPeriod::Day => Span::new().days(n),
        DatebookPeriod::Week => Span::new().weeks(n),
        DatebookPeriod::Month => Span::new().months(n),
        DatebookPeriod::Quarter => Span::new().months(n * 3),
        DatebookPeriod::Year => Span::new().years(n),
    }
}

/// `n` datebook intervals (sections).
fn interval_span(interval: DatebookInterval, n: i32) -> Span {
    match interval {
        DatebookInterval::Hourly => Span::new().hours(n),
        DatebookInterval::Daily => Span::new().days(n),
        DatebookInterval::Weekly => Span::new().weeks(n),
        DatebookInterval::Monthly => Span::new().months(n),
    }
}

/// Section title per interval: "Apr 7, 09:00" hourly, "Mon, Apr 7" daily,
/// "Apr 7 - Apr 13" weekly, "April 2026" monthly.
fn format_datebook_section_title(
    start: DateTime,
    end: DateTime,
    interval: DatebookInterval,
) -> String {
    match interval {
        DatebookInterval::Hourly => start.strftime("%b %-d, %H:%M").to_string(),
        DatebookInterval::Daily => start.strftime("%a, %b %-d").to_string(),
        DatebookInterval::Weekly => {
            let last_day = end.checked_sub(Span::new().days(1)).unwrap_or(end);
            format!(
                "{} - {}",
                start.strftime("%b %-d"),
                last_day.strftime("%b %-d")
            )
        }
        DatebookInterval::Monthly => format!("{} {}", start.strftime("%B"), start.year()),
    }
}

/// Extract the relevant date from an item based on the configured date source.
pub fn extract_item_date(item: &Item, source: DateSource) -> Option<DateTime> {
    match source {
        DateSource::When => item.when_date,
        DateSource::Done => item.done_date,
        DateSource::Entry => {
            let zdt = item.created_at.to_zoned(jiff::tz::TimeZone::system());
            Some(zdt.datetime())
        }
        DateSource::Category(category_id) => item.assignments.get(&category_id)?.date_value,
    }
}

/// The first and last moment an item covers in a datebook, both included, or
/// `None` for an item with neither date.
///
/// An end with no time of day covers its whole day. Without an end, with one
/// before the start, or with only an end, the item covers that single moment.
pub fn datebook_item_span(item: &Item, config: &DatebookConfig) -> Option<(DateTime, DateTime)> {
    let end = config
        .end_source
        .filter(|source| *source != config.date_source)
        .and_then(|source| extract_item_date(item, source));
    let Some(start) = extract_item_date(item, config.date_source) else {
        return end.map(|end| (end, end));
    };
    let last = match end {
        Some(end) if end.time() == Time::midnight() => end.date().to_datetime(Time::MAX),
        Some(end) => end,
        None => start,
    };
    Some((start, last.max(start)))
}

/// One section per datebook interval, holding the view items whose span
/// overlaps it; every item placed is recorded in `matched_ids`.
fn datebook_sections<I: Borrow<Item> + Clone>(
    config: &DatebookConfig,
    view_items: &[I],
    reference_date: Date,
    matched_ids: &mut HashSet<ItemId>,
) -> Vec<ViewSectionResult<I>> {
    generate_datebook_sections(config, reference_date)
        .into_iter()
        .enumerate()
        .map(|(section_index, section)| {
            let items: Vec<I> = view_items
                .iter()
                .filter(|item| {
                    datebook_item_span((*item).borrow(), config).is_some_and(|(start, last)| {
                        start < section.range_end && last >= section.range_start
                    })
                })
                .cloned()
                .collect();
            matched_ids.extend(items.iter().map(|item| item.borrow().id));
            ViewSectionResult {
                section_index,
                title: section.title,
                items,
                subsections: Vec::new(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use jiff::civil::{Date, DateTime};
    use jiff::Timestamp;
    use uuid::Uuid;

    use super::{
        bucket_contains, compare_items_by_sort_keys, display_category_ids, evaluate_query,
        matches_text_search, resolve_view, resolve_when_bucket, SortDirection, SortField, SortKey,
    };
    use crate::model::{
        Assignment, AssignmentExplanation, AssignmentSource, Category, CategoryId, CriterionMode,
        Item, Query, Section, View, WhenBucket,
    };

    fn day(year: i16, month: i8, date: i8) -> Date {
        Date::new(year, month, date).unwrap()
    }

    fn datetime(year: i16, month: i8, date: i8, hour: i8, minute: i8) -> DateTime {
        day(year, month, date).at(hour, minute, 0, 0)
    }

    fn assignment() -> Assignment {
        Assignment {
            assigned_at: Timestamp::now(),
            sticky: true,
            origin: Some("manual:test".to_string()),
            explanation: AssignmentExplanation::Manual { origin: None },
            numeric_value: None,
            date_value: None,
        }
    }

    fn assignment_with_source(source: AssignmentSource) -> Assignment {
        Assignment {
            explanation: AssignmentExplanation::Legacy { source },
            ..assignment()
        }
    }

    #[test]
    fn display_category_ids_keeps_direct_drops_subsumed_and_reserved() {
        let finance = Category::new("Finance".to_string());
        let mut expenses = Category::new("Expenses".to_string());
        expenses.parent = Some(finance.id);
        let mut moto = Category::new("Moto".to_string());
        moto.parent = Some(expenses.id);
        let when = Category::new("When".to_string());
        let mut when_bucket = Category::new("2026-06".to_string());
        when_bucket.parent = Some(when.id);
        // A parent assigned manually (no child assigned) must be retained.
        let area = Category::new("Area".to_string());
        let cats = vec![
            finance.clone(),
            expenses.clone(),
            moto.clone(),
            when.clone(),
            when_bucket.clone(),
            area.clone(),
        ];

        let mut item = Item::new("bill".to_string());
        item.assignments
            .insert(moto.id, assignment_with_source(AssignmentSource::Manual));
        item.assignments.insert(
            expenses.id,
            assignment_with_source(AssignmentSource::Subsumption),
        );
        item.assignments.insert(
            finance.id,
            assignment_with_source(AssignmentSource::Subsumption),
        );
        item.assignments.insert(
            when_bucket.id,
            assignment_with_source(AssignmentSource::AutoMatch),
        );
        item.assignments
            .insert(area.id, assignment_with_source(AssignmentSource::Manual));

        let ids = display_category_ids(&item, &cats);
        assert_eq!(
            ids,
            vec![moto.id, area.id],
            "leaf-first direct assignments only: deepest first, manual parent retained, \
             subsumed parents and reserved When bucket excluded"
        );
    }

    fn item_with_assignments(
        text: &str,
        note: Option<&str>,
        when_date: Option<DateTime>,
        assigned_categories: &[CategoryId],
    ) -> Item {
        let mut item = Item::new(text.to_string());
        item.note = note.map(ToString::to_string);
        item.when_date = when_date;
        item.assignments = HashMap::new();

        for category_id in assigned_categories {
            item.assignments.insert(*category_id, assignment());
        }

        item
    }

    fn ids(items: &[&Item]) -> Vec<Uuid> {
        items.iter().map(|item| item.id).collect()
    }

    fn item_ids(items: &[Item]) -> Vec<Uuid> {
        items.iter().map(|item| item.id).collect()
    }

    fn include_query(category_id: CategoryId) -> Query {
        let mut query = Query::default();
        query.set_criterion(CriterionMode::And, category_id);
        query
    }

    fn section(title: &str, criteria: Query) -> Section {
        Section {
            title: title.to_string(),
            criteria,
            columns: Vec::new(),
            item_column_index: 0,
            on_insert_assign: HashSet::new(),
            on_remove_unassign: HashSet::new(),
            show_children: false,
            board_display_mode_override: None,
            sort: Vec::new(),
        }
    }

    fn view(
        criteria: Query,
        sections: Vec<Section>,
        show_unmatched: bool,
        unmatched_label: &str,
    ) -> View {
        let mut view = View::new("Test View".to_string());
        view.criteria = criteria;
        view.sections = sections;
        view.show_unmatched = show_unmatched;
        view.unmatched_label = unmatched_label.to_string();
        view
    }

    fn category(
        id: CategoryId,
        name: &str,
        parent: Option<CategoryId>,
        children: &[CategoryId],
    ) -> Category {
        let mut category = Category::new(name.to_string());
        category.id = id;
        category.parent = parent;
        category.children = children.to_vec();
        category
    }

    fn sorted_texts(items: &mut [Item], key: SortKey, categories: &[Category]) -> Vec<String> {
        items.sort_by(|left, right| compare_items_by_sort_keys(left, right, &[key], categories));
        items.iter().map(|item| item.text.clone()).collect()
    }

    #[test]
    fn sort_by_category_puts_missing_values_last_in_both_directions() {
        let mut cost = category(Uuid::new_v4(), "Cost", None, &[]);
        cost.value_kind = crate::model::CategoryValueKind::Numeric;
        let urgent = category(Uuid::new_v4(), "Urgent", None, &[]);
        let categories = vec![cost.clone(), urgent.clone()];

        let mut items: Vec<Item> = [("Ten", Some(10)), ("Missing", None), ("Five", Some(5))]
            .into_iter()
            .map(|(text, value)| {
                let mut item = item_with_assignments(text, None, None, &[]);
                if let Some(value) = value {
                    let mut cost_assignment = assignment();
                    cost_assignment.numeric_value = Some(rust_decimal::Decimal::new(value, 0));
                    item.assignments.insert(cost.id, cost_assignment);
                    item.assignments.insert(urgent.id, assignment());
                }
                item
            })
            .collect();

        let key = |field, direction| SortKey { field, direction };
        let cost_field = SortField::Category(cost.id);
        assert_eq!(
            sorted_texts(&mut items, key(cost_field, SortDirection::Asc), &categories),
            ["Five", "Ten", "Missing"]
        );
        assert_eq!(
            sorted_texts(
                &mut items,
                key(cost_field, SortDirection::Desc),
                &categories
            ),
            ["Ten", "Five", "Missing"]
        );
        // A category with no children sorts assigned items ahead of unassigned ones.
        let urgent_desc = key(SortField::Category(urgent.id), SortDirection::Desc);
        assert_eq!(
            sorted_texts(&mut items, urgent_desc, &categories)
                .last()
                .map(String::as_str),
            Some("Missing")
        );
    }

    #[test]
    fn sort_by_an_exclusive_category_follows_the_order_of_its_children() {
        let priority_id = Uuid::new_v4();
        let vital = category(Uuid::new_v4(), "Vital", Some(priority_id), &[]);
        let some = category(Uuid::new_v4(), "Some value", Some(priority_id), &[]);
        let important = category(Uuid::new_v4(), "Important", Some(priority_id), &[]);
        let children = [vital.id, important.id, some.id];
        let mut priority = category(priority_id, "Priority", None, &children);
        let item = |child: &Category| {
            item_with_assignments(&child.name, None, None, &[priority_id, child.id])
        };
        let mut items = vec![item(&important), item(&some), item(&vital)];
        let key = SortKey {
            field: SortField::Category(priority_id),
            direction: SortDirection::Asc,
        };

        let mut order = |priority: &Category| {
            let categories = [priority, &vital, &some, &important].map(Clone::clone);
            sorted_texts(&mut items, key, &categories)
        };
        priority.is_exclusive = true;
        assert_eq!(order(&priority), ["Vital", "Important", "Some value"]);
        priority.is_exclusive = false;
        assert_eq!(order(&priority), ["Important", "Some value", "Vital"]);
    }

    #[test]
    fn evaluate_query_empty_query_matches_everything() {
        let reference = day(2026, 2, 11);
        let items = vec![
            item_with_assignments("alpha", None, None, &[]),
            item_with_assignments("beta", Some("note"), Some(datetime(2026, 2, 12, 9, 0)), &[]),
            item_with_assignments("gamma", None, Some(datetime(2026, 2, 13, 9, 0)), &[]),
        ];

        let query = Query::default();
        let result = evaluate_query(&query, &items, reference);
        assert_eq!(
            ids(&result),
            items.iter().map(|item| item.id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn evaluate_query_include_single_category() {
        let reference = day(2026, 2, 11);
        let category_a = Uuid::new_v4();
        let items = vec![
            item_with_assignments("has a", None, None, &[category_a]),
            item_with_assignments("no a", None, None, &[]),
        ];

        let mut query = Query::default();
        query.set_criterion(CriterionMode::And, category_a);

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id]);
    }

    #[test]
    fn evaluate_query_include_multiple_categories_and_semantics() {
        let reference = day(2026, 2, 11);
        let category_a = Uuid::new_v4();
        let category_b = Uuid::new_v4();
        let items = vec![
            item_with_assignments("a+b", None, None, &[category_a, category_b]),
            item_with_assignments("a only", None, None, &[category_a]),
            item_with_assignments("b only", None, None, &[category_b]),
        ];

        let mut query = Query::default();
        query.set_criterion(CriterionMode::And, category_a);
        query.set_criterion(CriterionMode::And, category_b);

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id]);
    }

    #[test]
    fn evaluate_query_exclude_single_category() {
        let reference = day(2026, 2, 11);
        let category_a = Uuid::new_v4();
        let items = vec![
            item_with_assignments("has a", None, None, &[category_a]),
            item_with_assignments("no a", None, None, &[]),
        ];

        let mut query = Query::default();
        query.set_criterion(CriterionMode::Not, category_a);

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[1].id]);
    }

    #[test]
    fn evaluate_query_exclude_multiple_categories() {
        let reference = day(2026, 2, 11);
        let category_a = Uuid::new_v4();
        let category_b = Uuid::new_v4();
        let items = vec![
            item_with_assignments("has a", None, None, &[category_a]),
            item_with_assignments("has b", None, None, &[category_b]),
            item_with_assignments("clean", None, None, &[]),
        ];

        let mut query = Query::default();
        query.set_criterion(CriterionMode::Not, category_a);
        query.set_criterion(CriterionMode::Not, category_b);

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[2].id]);
    }

    #[test]
    fn evaluate_query_include_and_exclude_combined() {
        let reference = day(2026, 2, 11);
        let category_a = Uuid::new_v4();
        let category_b = Uuid::new_v4();
        let items = vec![
            item_with_assignments("a+b", None, None, &[category_a, category_b]),
            item_with_assignments("a only", None, None, &[category_a]),
        ];

        let mut query = Query::default();
        query.set_criterion(CriterionMode::And, category_a);
        query.set_criterion(CriterionMode::Not, category_b);

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[1].id]);
    }

    #[test]
    fn evaluate_query_virtual_include_filters_by_bucket() {
        let reference = day(2026, 2, 11);
        let items = vec![
            item_with_assignments("today", None, Some(datetime(2026, 2, 11, 9, 0)), &[]),
            item_with_assignments("tomorrow", None, Some(datetime(2026, 2, 12, 9, 0)), &[]),
            item_with_assignments("none", None, None, &[]),
        ];

        let mut query = Query::default();
        query.virtual_include.insert(WhenBucket::Today);

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id]);
    }

    #[test]
    fn evaluate_query_virtual_exclude_filters_by_bucket() {
        let reference = day(2026, 2, 11);
        let items = vec![
            item_with_assignments("none", None, None, &[]),
            item_with_assignments("today", None, Some(datetime(2026, 2, 11, 9, 0)), &[]),
        ];

        let mut query = Query::default();
        query.virtual_exclude.insert(WhenBucket::NoDate);

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[1].id]);
    }

    #[test]
    fn evaluate_query_text_search_matches_item_text() {
        let reference = day(2026, 2, 11);
        let items = vec![
            item_with_assignments("Team meeting", None, None, &[]),
            item_with_assignments("Buy groceries", None, None, &[]),
        ];

        let query = Query {
            text_search: Some("meeting".to_string()),
            ..Query::default()
        };

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id]);
    }

    #[test]
    fn evaluate_query_text_search_matches_note() {
        let reference = day(2026, 2, 11);
        let items = vec![
            item_with_assignments("Title", Some("Discuss roadmap"), None, &[]),
            item_with_assignments("Other", Some("Random"), None, &[]),
        ];

        let query = Query {
            text_search: Some("roadmap".to_string()),
            ..Query::default()
        };

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id]);
    }

    #[test]
    fn evaluate_query_text_search_case_insensitive() {
        let reference = day(2026, 2, 11);
        let items = vec![
            item_with_assignments("urgent task", None, None, &[]),
            item_with_assignments("normal task", None, None, &[]),
        ];

        let query = Query {
            text_search: Some("URGENT".to_string()),
            ..Query::default()
        };

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id]);
    }

    #[test]
    fn evaluate_query_text_search_matches_item_uuid_prefix() {
        let reference = day(2026, 2, 11);
        let mut matching = item_with_assignments("uuid target", None, None, &[]);
        matching.id = Uuid::parse_str("123e4567-e89b-12d3-a456-426614174000").expect("valid uuid");
        let mut other = item_with_assignments("other", None, None, &[]);
        other.id = Uuid::parse_str("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa").expect("valid uuid");
        let items = vec![matching, other];

        let query = Query {
            text_search: Some("123e4567".to_string()),
            ..Query::default()
        };

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id]);
    }

    #[test]
    fn evaluate_query_text_search_matches_compact_uuid() {
        let reference = day(2026, 2, 11);
        let mut matching = item_with_assignments("uuid target", None, None, &[]);
        matching.id = Uuid::parse_str("123e4567-e89b-12d3-a456-426614174000").expect("valid uuid");
        let mut other = item_with_assignments("other", None, None, &[]);
        other.id = Uuid::parse_str("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa").expect("valid uuid");
        let items = vec![matching, other];

        let query = Query {
            text_search: Some("123e4567e89b12d3a456426614174000".to_string()),
            ..Query::default()
        };

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id]);
    }

    #[test]
    fn evaluate_query_all_criteria_are_anded() {
        let reference = day(2026, 2, 11);
        let category_a = Uuid::new_v4();
        let category_b = Uuid::new_v4();
        let items = vec![
            item_with_assignments(
                "Team meeting",
                Some("today focus"),
                Some(datetime(2026, 2, 11, 9, 0)),
                &[category_a],
            ),
            item_with_assignments(
                "Team meeting",
                Some("today focus"),
                Some(datetime(2026, 2, 11, 9, 0)),
                &[category_a, category_b],
            ),
            item_with_assignments(
                "Team sync",
                Some("today focus"),
                Some(datetime(2026, 2, 11, 9, 0)),
                &[category_a],
            ),
        ];

        let mut query = Query {
            text_search: Some("meeting".to_string()),
            ..Query::default()
        };
        query.set_criterion(CriterionMode::And, category_a);
        query.set_criterion(CriterionMode::Not, category_b);
        query.virtual_include.insert(WhenBucket::Today);

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id]);
    }

    #[test]
    fn evaluate_query_empty_include_is_permissive() {
        let reference = day(2026, 2, 11);
        let category_a = Uuid::new_v4();
        let items = vec![
            item_with_assignments("meeting", None, None, &[category_a]),
            item_with_assignments("meeting", None, None, &[]),
        ];

        let query = Query {
            text_search: Some("meeting".to_string()),
            ..Query::default()
        };

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id, items[1].id]);
    }

    #[test]
    fn evaluate_query_virtual_include_multi_bucket_is_or() {
        let reference = day(2026, 2, 11);
        let items = vec![
            item_with_assignments("today", None, Some(datetime(2026, 2, 11, 9, 0)), &[]),
            item_with_assignments("tomorrow", None, Some(datetime(2026, 2, 12, 9, 0)), &[]),
            item_with_assignments("future", None, Some(datetime(2026, 6, 1, 9, 0)), &[]),
        ];

        let mut query = Query::default();
        query
            .virtual_include
            .extend([WhenBucket::Today, WhenBucket::Tomorrow]);

        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id, items[1].id]);
    }

    #[test]
    fn evaluate_query_virtual_include_overlapping_buckets() {
        // ThisMonth ⊂ ThisYear: a today item should match either bucket alone.
        let reference = day(2026, 2, 11);
        let items = vec![item_with_assignments(
            "today",
            None,
            Some(datetime(2026, 2, 11, 9, 0)),
            &[],
        )];

        let mut query = Query::default();
        query.virtual_include.insert(WhenBucket::ThisYear);
        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id]);

        let mut query = Query::default();
        query.virtual_include.insert(WhenBucket::ThisMonth);
        let result = evaluate_query(&query, &items, reference);
        assert_eq!(ids(&result), vec![items[0].id]);
    }

    #[test]
    fn resolve_view_basic_sections_and_unmatched() {
        let reference = day(2026, 2, 11);
        let work = Uuid::new_v4();
        let urgent = Uuid::new_v4();
        let normal = Uuid::new_v4();

        let items = vec![
            item_with_assignments("work urgent", None, None, &[work, urgent]),
            item_with_assignments("work normal", None, None, &[work, normal]),
            item_with_assignments("work only", None, None, &[work]),
            item_with_assignments("urgent only", None, None, &[urgent]),
        ];

        let view = view(
            include_query(work),
            vec![
                section("Urgent", include_query(urgent)),
                section("Normal", include_query(normal)),
            ],
            true,
            "Unassigned",
        );

        let result = resolve_view(&view, &items, &[], reference);

        assert_eq!(result.sections.len(), 2);
        assert_eq!(result.sections[0].section_index, 0);
        assert_eq!(result.sections[0].title, "Urgent");
        assert_eq!(item_ids(&result.sections[0].items), vec![items[0].id]);
        assert_eq!(result.sections[1].section_index, 1);
        assert_eq!(result.sections[1].title, "Normal");
        assert_eq!(item_ids(&result.sections[1].items), vec![items[1].id]);
        assert_eq!(
            item_ids(result.unmatched.as_ref().expect("unmatched")),
            vec![items[2].id]
        );
        assert_eq!(result.unmatched_label.as_deref(), Some("Unassigned"));
    }

    #[test]
    fn resolve_view_empty_criteria_matches_all_items() {
        let reference = day(2026, 2, 11);
        let work = Uuid::new_v4();
        let items = vec![
            item_with_assignments("work", None, None, &[work]),
            item_with_assignments("personal", None, None, &[]),
        ];

        let view = view(
            Query::default(),
            vec![section("Work", include_query(work))],
            true,
            "Unassigned",
        );

        let result = resolve_view(&view, &items, &[], reference);

        assert_eq!(item_ids(&result.sections[0].items), vec![items[0].id]);
        assert_eq!(
            item_ids(result.unmatched.as_ref().expect("unmatched")),
            vec![items[1].id]
        );
    }

    #[test]
    fn resolve_view_item_can_appear_in_multiple_sections() {
        let reference = day(2026, 2, 11);
        let work = Uuid::new_v4();
        let urgent = Uuid::new_v4();
        let important = Uuid::new_v4();

        let items = vec![item_with_assignments(
            "work urgent important",
            None,
            None,
            &[work, urgent, important],
        )];

        let view = view(
            include_query(work),
            vec![
                section("Urgent", include_query(urgent)),
                section("Important", include_query(important)),
            ],
            true,
            "Unassigned",
        );

        let result = resolve_view(&view, &items, &[], reference);

        assert_eq!(item_ids(&result.sections[0].items), vec![items[0].id]);
        assert_eq!(item_ids(&result.sections[1].items), vec![items[0].id]);
    }

    #[test]
    fn resolve_view_include_and_exclude_matches_miguel_without_alice_workflow() {
        let reference = day(2026, 2, 16);
        let work = Uuid::new_v4();
        let miguel = Uuid::new_v4();
        let alice = Uuid::new_v4();
        let project_atlas = Uuid::new_v4();
        let project_delta = Uuid::new_v4();
        let high = Uuid::new_v4();
        let medium = Uuid::new_v4();
        let priority = Uuid::new_v4();

        let items = vec![
            item_with_assignments(
                "Project Atlas: Miguel and Alice triage defects",
                None,
                None,
                &[work, miguel, alice, project_atlas, high, priority],
            ),
            item_with_assignments(
                "Project Delta: Miguel close open QA defects",
                None,
                None,
                &[work, miguel, project_delta, medium, priority],
            ),
            item_with_assignments(
                "Project Atlas: Miguel draft rollout checklist",
                None,
                None,
                &[work, miguel, project_atlas, high, priority],
            ),
        ];

        let mut criteria = Query::default();
        criteria.set_criterion(CriterionMode::And, work);
        criteria.set_criterion(CriterionMode::And, miguel);
        criteria.set_criterion(CriterionMode::Not, alice);
        let view = view(criteria, vec![], true, "Unassigned");

        let result = resolve_view(&view, &items, &[], reference);
        assert!(result.sections.is_empty());
        assert_eq!(
            item_ids(result.unmatched.as_ref().expect("unmatched items")),
            vec![items[1].id, items[2].id]
        );
    }

    #[test]
    fn resolve_view_include_and_exclude_matches_atlas_high_not_sarah_workflow() {
        let reference = day(2026, 2, 16);
        let project_atlas = Uuid::new_v4();
        let high = Uuid::new_v4();
        let priority = Uuid::new_v4();
        let sarah = Uuid::new_v4();
        let miguel = Uuid::new_v4();
        let alice = Uuid::new_v4();

        let items = vec![
            item_with_assignments(
                "Project Atlas: Sarah high-priority production hotfix",
                None,
                None,
                &[project_atlas, sarah, high, priority],
            ),
            item_with_assignments(
                "Project Atlas: Miguel and Alice triage defects",
                None,
                None,
                &[project_atlas, miguel, alice, high, priority],
            ),
            item_with_assignments(
                "Project Atlas: Miguel draft rollout checklist",
                None,
                None,
                &[project_atlas, miguel, high, priority],
            ),
        ];

        let mut criteria = Query::default();
        criteria.set_criterion(CriterionMode::And, project_atlas);
        criteria.set_criterion(CriterionMode::And, high);
        criteria.set_criterion(CriterionMode::Not, sarah);
        let view = view(criteria, vec![], true, "Unassigned");

        let result = resolve_view(&view, &items, &[], reference);
        assert!(result.sections.is_empty());
        assert_eq!(
            item_ids(result.unmatched.as_ref().expect("unmatched items")),
            vec![items[1].id, items[2].id]
        );
    }

    #[test]
    fn resolve_view_include_and_exclude_can_intentionally_result_in_empty_set() {
        let reference = day(2026, 2, 16);
        let high = Uuid::new_v4();
        let priority = Uuid::new_v4();
        let project_cicada = Uuid::new_v4();
        let priya = Uuid::new_v4();

        let items = vec![
            item_with_assignments("Clean out the garage", None, None, &[high, priority]),
            item_with_assignments(
                "Project Atlas: Miguel draft rollout checklist",
                None,
                None,
                &[high, priority],
            ),
            item_with_assignments(
                "Project Cicada: Sarah and Priya incident rehearsal",
                None,
                None,
                &[project_cicada, priya],
            ),
        ];

        let mut high_without_priority = Query::default();
        high_without_priority.set_criterion(CriterionMode::And, high);
        high_without_priority.set_criterion(CriterionMode::Not, priority);
        let high_without_priority_view = view(high_without_priority, vec![], true, "Unassigned");
        let high_without_priority_result =
            resolve_view(&high_without_priority_view, &items, &[], reference);

        assert!(high_without_priority_result.sections.is_empty());
        assert!(high_without_priority_result
            .unmatched
            .as_ref()
            .expect("unmatched")
            .is_empty());

        let mut cicada_without_priya = Query::default();
        cicada_without_priya.set_criterion(CriterionMode::And, project_cicada);
        cicada_without_priya.set_criterion(CriterionMode::Not, priya);
        let cicada_without_priya_view = view(cicada_without_priya, vec![], true, "Unassigned");
        let cicada_without_priya_result =
            resolve_view(&cicada_without_priya_view, &items, &[], reference);

        assert!(cicada_without_priya_result.sections.is_empty());
        assert!(cicada_without_priya_result
            .unmatched
            .as_ref()
            .expect("unmatched")
            .is_empty());
    }

    #[test]
    fn resolve_view_collects_unmatched_with_custom_label() {
        let reference = day(2026, 2, 11);
        let work = Uuid::new_v4();
        let urgent = Uuid::new_v4();
        let items = vec![item_with_assignments("work only", None, None, &[work])];

        let view = view(
            include_query(work),
            vec![section("Urgent", include_query(urgent))],
            true,
            "Other",
        );

        let result = resolve_view(&view, &items, &[], reference);

        assert_eq!(
            item_ids(result.unmatched.as_ref().expect("unmatched")),
            vec![items[0].id]
        );
        assert_eq!(result.unmatched_label.as_deref(), Some("Other"));
    }

    #[test]
    fn resolve_view_omits_unmatched_when_disabled() {
        let reference = day(2026, 2, 11);
        let work = Uuid::new_v4();
        let urgent = Uuid::new_v4();
        let items = vec![item_with_assignments("work only", None, None, &[work])];

        let view = view(
            include_query(work),
            vec![section("Urgent", include_query(urgent))],
            false,
            "Unused",
        );

        let result = resolve_view(&view, &items, &[], reference);

        assert!(result.unmatched.is_none());
        assert!(result.unmatched_label.is_none());
    }

    #[test]
    fn resolve_view_items_in_sections_do_not_appear_in_unmatched() {
        let reference = day(2026, 2, 11);
        let work = Uuid::new_v4();
        let urgent = Uuid::new_v4();
        let items = vec![item_with_assignments(
            "work urgent",
            None,
            None,
            &[work, urgent],
        )];

        let view = view(
            include_query(work),
            vec![section("Urgent", include_query(urgent))],
            true,
            "Unassigned",
        );

        let result = resolve_view(&view, &items, &[], reference);

        assert_eq!(item_ids(&result.sections[0].items), vec![items[0].id]);
        assert!(item_ids(result.unmatched.as_ref().expect("unmatched")).is_empty());
    }

    #[test]
    fn resolve_view_preserves_section_order_and_indexes() {
        let reference = day(2026, 2, 11);
        let work = Uuid::new_v4();
        let alpha = Uuid::new_v4();
        let beta = Uuid::new_v4();
        let items = vec![item_with_assignments(
            "work",
            None,
            None,
            &[work, alpha, beta],
        )];

        let view = view(
            include_query(work),
            vec![
                section("Beta First", include_query(beta)),
                section("Alpha Second", include_query(alpha)),
            ],
            true,
            "Unassigned",
        );

        let result = resolve_view(&view, &items, &[], reference);

        assert_eq!(result.sections[0].title, "Beta First");
        assert_eq!(result.sections[0].section_index, 0);
        assert_eq!(result.sections[1].title, "Alpha Second");
        assert_eq!(result.sections[1].section_index, 1);
    }

    #[test]
    fn resolve_view_empty_view_results_in_empty_groups() {
        let reference = day(2026, 2, 11);
        let work = Uuid::new_v4();
        let urgent = Uuid::new_v4();
        let items = vec![item_with_assignments("personal", None, None, &[urgent])];

        let view = view(
            include_query(work),
            vec![
                section("Urgent", include_query(urgent)),
                section("Normal", Query::default()),
            ],
            true,
            "Unassigned",
        );

        let result = resolve_view(&view, &items, &[], reference);

        assert!(item_ids(&result.sections[0].items).is_empty());
        assert!(item_ids(&result.sections[1].items).is_empty());
        assert!(item_ids(result.unmatched.as_ref().expect("unmatched")).is_empty());
    }

    #[test]
    fn resolve_view_supports_text_search_in_view_criteria() {
        let reference = day(2026, 2, 11);
        let work = Uuid::new_v4();
        let personal = Uuid::new_v4();
        let items = vec![
            item_with_assignments("Write report", None, None, &[work]),
            item_with_assignments("Plan trip", None, None, &[work]),
            item_with_assignments("Report receipts", None, None, &[personal]),
        ];

        let criteria = Query {
            text_search: Some("report".to_string()),
            ..Query::default()
        };

        let view = view(
            criteria,
            vec![section("Work", include_query(work))],
            true,
            "Unassigned",
        );

        let result = resolve_view(&view, &items, &[], reference);

        assert_eq!(item_ids(&result.sections[0].items), vec![items[0].id]);
        assert_eq!(
            item_ids(result.unmatched.as_ref().expect("unmatched")),
            vec![items[2].id]
        );
    }

    #[test]
    fn resolve_view_supports_virtual_include_in_view_criteria() {
        let reference = day(2026, 2, 11);
        let work = Uuid::new_v4();
        let personal = Uuid::new_v4();
        let items = vec![
            item_with_assignments(
                "work today",
                None,
                Some(datetime(2026, 2, 11, 9, 0)),
                &[work],
            ),
            item_with_assignments(
                "personal today",
                None,
                Some(datetime(2026, 2, 11, 10, 0)),
                &[personal],
            ),
            item_with_assignments(
                "work tomorrow",
                None,
                Some(datetime(2026, 2, 12, 9, 0)),
                &[work],
            ),
        ];

        let mut criteria = Query::default();
        criteria.virtual_include.insert(WhenBucket::Today);

        let view = view(
            criteria,
            vec![section("Work", include_query(work))],
            true,
            "Unassigned",
        );

        let result = resolve_view(&view, &items, &[], reference);

        assert_eq!(item_ids(&result.sections[0].items), vec![items[0].id]);
        assert_eq!(
            item_ids(result.unmatched.as_ref().expect("unmatched")),
            vec![items[1].id]
        );
    }

    #[test]
    fn resolve_view_expands_show_children_with_ordered_child_subsections_and_parent_other() {
        let reference = day(2026, 2, 11);
        let parent = Uuid::new_v4();
        let child_alpha = Uuid::new_v4();
        let child_beta = Uuid::new_v4();

        let categories = vec![
            category(parent, "Projects", None, &[child_alpha, child_beta]),
            category(child_alpha, "Project Alpha", Some(parent), &[]),
            category(child_beta, "Project Beta", Some(parent), &[]),
        ];
        let items = vec![
            item_with_assignments("alpha task", None, None, &[parent, child_alpha]),
            item_with_assignments("beta task", None, None, &[parent, child_beta]),
            item_with_assignments("parent only", None, None, &[parent]),
        ];

        let mut projects = section("Projects", include_query(parent));
        projects.show_children = true;
        let view = view(Query::default(), vec![projects], true, "View Unmatched");

        let result = resolve_view(&view, &items, &categories, reference);
        let section_result = &result.sections[0];

        assert!(section_result.items.is_empty());
        assert_eq!(section_result.subsections.len(), 3);
        assert_eq!(section_result.subsections[0].title, "Project Alpha");
        assert_eq!(
            item_ids(&section_result.subsections[0].items),
            vec![items[0].id]
        );
        assert_eq!(section_result.subsections[1].title, "Project Beta");
        assert_eq!(
            item_ids(&section_result.subsections[1].items),
            vec![items[1].id]
        );
        assert_eq!(section_result.subsections[2].title, "Projects (Other)");
        assert_eq!(
            item_ids(&section_result.subsections[2].items),
            vec![items[2].id]
        );

        assert!(item_ids(result.unmatched.as_ref().expect("unmatched")).is_empty());
    }

    #[test]
    fn resolve_view_show_children_preserves_child_order() {
        let reference = day(2026, 2, 11);
        let parent = Uuid::new_v4();
        let child_alpha = Uuid::new_v4();
        let child_beta = Uuid::new_v4();

        let categories = vec![
            category(parent, "Projects", None, &[child_beta, child_alpha]),
            category(child_alpha, "Project Alpha", Some(parent), &[]),
            category(child_beta, "Project Beta", Some(parent), &[]),
        ];
        let items = vec![item_with_assignments(
            "shared task",
            None,
            None,
            &[parent, child_alpha, child_beta],
        )];

        let mut projects = section("Projects", include_query(parent));
        projects.show_children = true;
        let view = view(Query::default(), vec![projects], true, "View Unmatched");

        let result = resolve_view(&view, &items, &categories, reference);
        let subsections = &result.sections[0].subsections;
        assert_eq!(subsections[0].title, "Project Beta");
        assert_eq!(subsections[1].title, "Project Alpha");
        assert_eq!(subsections[2].title, "Projects (Other)");
    }

    #[test]
    fn resolve_view_show_children_does_not_expand_when_disabled_or_complex() {
        let reference = day(2026, 2, 11);
        let parent = Uuid::new_v4();
        let child_alpha = Uuid::new_v4();
        let child_beta = Uuid::new_v4();
        let categories = vec![
            category(parent, "Projects", None, &[child_alpha, child_beta]),
            category(child_alpha, "Project Alpha", Some(parent), &[]),
            category(child_beta, "Project Beta", Some(parent), &[]),
        ];
        let items = vec![item_with_assignments(
            "task",
            None,
            None,
            &[parent, child_alpha],
        )];

        let mut disabled = section("Disabled", include_query(parent));
        disabled.show_children = false;
        let disabled_view = view(Query::default(), vec![disabled], true, "View Unmatched");
        let disabled_result = resolve_view(&disabled_view, &items, &categories, reference);
        assert!(disabled_result.sections[0].subsections.is_empty());
        assert_eq!(
            item_ids(&disabled_result.sections[0].items),
            vec![items[0].id]
        );

        let mut complex_query = Query::default();
        complex_query.set_criterion(CriterionMode::And, parent);
        complex_query.set_criterion(CriterionMode::And, child_alpha);
        let mut complex = section("Complex", complex_query);
        complex.show_children = true;
        let complex_view = view(Query::default(), vec![complex], true, "View Unmatched");
        let complex_result = resolve_view(&complex_view, &items, &categories, reference);
        assert!(complex_result.sections[0].subsections.is_empty());
        assert_eq!(
            item_ids(&complex_result.sections[0].items),
            vec![items[0].id]
        );
    }

    #[test]
    fn resolve_view_show_children_one_level_only_no_grandchild_subsections() {
        let reference = day(2026, 2, 11);
        let parent = Uuid::new_v4();
        let child = Uuid::new_v4();
        let grandchild = Uuid::new_v4();

        let categories = vec![
            category(parent, "Projects", None, &[child]),
            category(child, "Project Alpha", Some(parent), &[grandchild]),
            category(grandchild, "Alpha Backend", Some(child), &[]),
        ];
        let items = vec![item_with_assignments(
            "grandchild task",
            None,
            None,
            &[parent, child, grandchild],
        )];

        let mut projects = section("Projects", include_query(parent));
        projects.show_children = true;
        let view = view(Query::default(), vec![projects], true, "View Unmatched");

        let result = resolve_view(&view, &items, &categories, reference);
        let subsections = &result.sections[0].subsections;
        assert_eq!(subsections.len(), 2);
        assert_eq!(subsections[0].title, "Project Alpha");
        assert_eq!(subsections[1].title, "Projects (Other)");
    }

    #[test]
    fn resolve_view_show_children_with_no_children_keeps_base_section() {
        let reference = day(2026, 2, 11);
        let parent = Uuid::new_v4();
        let categories = vec![category(parent, "Projects", None, &[])];
        let items = vec![
            item_with_assignments("project one", None, None, &[parent]),
            item_with_assignments("project two", None, None, &[parent]),
        ];

        let mut projects = section("Projects", include_query(parent));
        projects.show_children = true;
        let view = view(Query::default(), vec![projects], true, "View Unmatched");

        let result = resolve_view(&view, &items, &categories, reference);
        let section_result = &result.sections[0];
        assert_eq!(
            item_ids(&section_result.items),
            vec![items[0].id, items[1].id]
        );
        assert!(
            section_result.subsections.is_empty(),
            "no child categories means no generated subsections"
        );
    }

    #[test]
    fn resolve_view_show_children_item_can_appear_in_multiple_child_subsections() {
        let reference = day(2026, 2, 11);
        let parent = Uuid::new_v4();
        let child_alpha = Uuid::new_v4();
        let child_beta = Uuid::new_v4();
        let categories = vec![
            category(parent, "Projects", None, &[child_alpha, child_beta]),
            category(child_alpha, "Project Alpha", Some(parent), &[]),
            category(child_beta, "Project Beta", Some(parent), &[]),
        ];
        let items = vec![item_with_assignments(
            "cross-cutting task",
            None,
            None,
            &[parent, child_alpha, child_beta],
        )];

        let mut projects = section("Projects", include_query(parent));
        projects.show_children = true;
        let view = view(Query::default(), vec![projects], true, "View Unmatched");

        let result = resolve_view(&view, &items, &categories, reference);
        let subsections = &result.sections[0].subsections;
        assert_eq!(item_ids(&subsections[0].items), vec![items[0].id]);
        assert_eq!(item_ids(&subsections[1].items), vec![items[0].id]);
    }

    #[test]
    fn resolve_view_show_children_subsections_include_effective_edit_through_sets() {
        let reference = day(2026, 2, 11);
        let parent = Uuid::new_v4();
        let child_alpha = Uuid::new_v4();
        let categories = vec![
            category(parent, "Projects", None, &[child_alpha]),
            category(child_alpha, "Project Alpha", Some(parent), &[]),
        ];
        let items = vec![
            item_with_assignments("alpha task", None, None, &[parent, child_alpha]),
            item_with_assignments("other task", None, None, &[parent]),
        ];
        let marker_insert = Uuid::new_v4();
        let marker_remove = Uuid::new_v4();

        let mut projects = section("Projects", include_query(parent));
        projects.show_children = true;
        projects.on_insert_assign.insert(marker_insert);
        projects.on_remove_unassign.insert(marker_remove);
        let view = view(Query::default(), vec![projects], true, "View Unmatched");

        let result = resolve_view(&view, &items, &categories, reference);
        let child_subsection = &result.sections[0].subsections[0];
        let other_subsection = &result.sections[0].subsections[1];

        assert!(child_subsection.on_insert_assign.contains(&marker_insert));
        assert!(child_subsection.on_insert_assign.contains(&child_alpha));
        assert_eq!(
            child_subsection.on_remove_unassign,
            HashSet::from([marker_remove])
        );
        assert_eq!(other_subsection.title, "Projects (Other)");
        assert_eq!(
            other_subsection.on_insert_assign,
            HashSet::from([marker_insert])
        );
        assert_eq!(
            other_subsection.on_remove_unassign,
            HashSet::from([marker_remove])
        );
    }

    #[test]
    fn resolve_no_date_bucket() {
        let reference = day(2026, 2, 11);
        assert_eq!(resolve_when_bucket(None, reference), WhenBucket::NoDate);
    }

    #[test]
    fn resolve_overdue_bucket() {
        let reference = day(2026, 2, 11);
        let when_date = Some(datetime(2026, 2, 10, 9, 0));
        assert_eq!(
            resolve_when_bucket(when_date, reference),
            WhenBucket::Overdue
        );
    }

    #[test]
    fn resolve_today_bucket() {
        let reference = day(2026, 2, 11);
        let when_date = Some(datetime(2026, 2, 11, 9, 0));
        assert_eq!(resolve_when_bucket(when_date, reference), WhenBucket::Today);
    }

    #[test]
    fn resolve_tomorrow_bucket() {
        let reference = day(2026, 2, 11);
        let when_date = Some(datetime(2026, 2, 12, 9, 0));
        assert_eq!(
            resolve_when_bucket(when_date, reference),
            WhenBucket::Tomorrow
        );
    }

    #[test]
    fn resolve_this_week_bucket() {
        let reference = day(2026, 2, 11);
        let when_date = Some(datetime(2026, 2, 14, 9, 0));
        assert_eq!(
            resolve_when_bucket(when_date, reference),
            WhenBucket::ThisWeek
        );
    }

    #[test]
    fn resolve_next_week_bucket() {
        let reference = day(2026, 2, 11);
        let when_date = Some(datetime(2026, 2, 16, 9, 0));
        assert_eq!(
            resolve_when_bucket(when_date, reference),
            WhenBucket::NextWeek
        );
    }

    #[test]
    fn resolve_this_month_bucket() {
        let reference = day(2026, 2, 11);
        let when_date = Some(datetime(2026, 2, 27, 9, 0));
        assert_eq!(
            resolve_when_bucket(when_date, reference),
            WhenBucket::ThisMonth
        );
    }

    #[test]
    fn resolve_future_bucket() {
        let reference = day(2026, 2, 11);
        let when_date = Some(datetime(2026, 3, 15, 9, 0));
        assert_eq!(
            resolve_when_bucket(when_date, reference),
            WhenBucket::Future
        );
    }

    #[test]
    fn today_priority_over_this_week() {
        let reference = day(2026, 2, 9); // Monday
        let when_date = Some(datetime(2026, 2, 9, 9, 0));
        assert_eq!(resolve_when_bucket(when_date, reference), WhenBucket::Today);
    }

    #[test]
    fn tomorrow_priority_over_this_week() {
        let reference = day(2026, 2, 9); // Monday
        let when_date = Some(datetime(2026, 2, 10, 9, 0));
        assert_eq!(
            resolve_when_bucket(when_date, reference),
            WhenBucket::Tomorrow
        );
    }

    #[test]
    fn time_component_is_ignored_for_bucketing() {
        let reference = day(2026, 2, 11);
        let when_date = Some(datetime(2026, 2, 11, 9, 0));
        assert_eq!(resolve_when_bucket(when_date, reference), WhenBucket::Today);
    }

    #[test]
    fn far_future_is_future_bucket() {
        let reference = day(2026, 2, 11);
        let when_date = Some(datetime(2027, 2, 11, 9, 0));
        assert_eq!(
            resolve_when_bucket(when_date, reference),
            WhenBucket::Future
        );
    }

    #[test]
    fn week_boundary_saturday_to_sunday_and_monday() {
        let reference = day(2026, 2, 14); // Saturday
        let sunday = Some(datetime(2026, 2, 15, 9, 0));
        let monday = Some(datetime(2026, 2, 16, 9, 0));

        assert_eq!(resolve_when_bucket(sunday, reference), WhenBucket::Tomorrow);
        assert_eq!(resolve_when_bucket(monday, reference), WhenBucket::NextWeek);
    }

    // ── bucket_contains tests ──

    #[test]
    fn bucket_contains_today_overlaps_this_year_and_this_month() {
        let reference = day(2026, 2, 11);
        let today = Some(datetime(2026, 2, 11, 9, 0));
        assert!(bucket_contains(WhenBucket::Today, today, reference));
        assert!(bucket_contains(WhenBucket::ThisWeek, today, reference));
        assert!(bucket_contains(WhenBucket::ThisMonth, today, reference));
        assert!(bucket_contains(WhenBucket::ThisYear, today, reference));
        assert!(bucket_contains(WhenBucket::Next12Months, today, reference));
        assert!(!bucket_contains(WhenBucket::Tomorrow, today, reference));
        assert!(!bucket_contains(WhenBucket::Future, today, reference));
        assert!(!bucket_contains(WhenBucket::NoDate, today, reference));
    }

    #[test]
    fn bucket_contains_next_month_handles_year_rollover() {
        let reference = day(2026, 12, 15);
        let jan_next = Some(datetime(2027, 1, 5, 9, 0));
        assert!(bucket_contains(WhenBucket::NextMonth, jan_next, reference));
        assert!(!bucket_contains(WhenBucket::ThisYear, jan_next, reference));
    }

    #[test]
    fn bucket_contains_next_12_months_excludes_past() {
        let reference = day(2026, 2, 11);
        let yesterday = Some(datetime(2026, 2, 10, 9, 0));
        let in_six_months = Some(datetime(2026, 8, 11, 9, 0));
        let in_two_years = Some(datetime(2028, 2, 11, 9, 0));
        assert!(!bucket_contains(
            WhenBucket::Next12Months,
            yesterday,
            reference
        ));
        assert!(bucket_contains(
            WhenBucket::Next12Months,
            in_six_months,
            reference
        ));
        assert!(!bucket_contains(
            WhenBucket::Next12Months,
            in_two_years,
            reference
        ));
    }

    #[test]
    fn bucket_contains_no_date_only_matches_no_date() {
        let reference = day(2026, 2, 11);
        let today = Some(datetime(2026, 2, 11, 9, 0));
        assert!(bucket_contains(WhenBucket::NoDate, None, reference));
        assert!(!bucket_contains(WhenBucket::NoDate, today, reference));
        assert!(!bucket_contains(WhenBucket::Today, None, reference));
    }

    // ── matches_text_search tests ──

    #[test]
    fn text_search_matches_item_text() {
        let item = item_with_assignments("Buy groceries", None, None, &[]);
        assert!(matches_text_search(&item, "groceries", None));
        assert!(!matches_text_search(&item, "meeting", None));
    }

    #[test]
    fn text_search_case_insensitive() {
        let item = item_with_assignments("URGENT task", None, None, &[]);
        assert!(matches_text_search(&item, "urgent", None));
    }

    #[test]
    fn text_search_matches_note() {
        let item = item_with_assignments("Title", Some("Discuss roadmap"), None, &[]);
        assert!(matches_text_search(&item, "roadmap", None));
        assert!(!matches_text_search(&item, "missing", None));
    }

    #[test]
    fn text_search_matches_uuid_prefix() {
        let mut item = item_with_assignments("target", None, None, &[]);
        item.id = Uuid::parse_str("123e4567-e89b-12d3-a456-426614174000").unwrap();
        assert!(matches_text_search(&item, "123e4567", None));
    }

    #[test]
    fn text_search_matches_compact_uuid() {
        let mut item = item_with_assignments("target", None, None, &[]);
        item.id = Uuid::parse_str("123e4567-e89b-12d3-a456-426614174000").unwrap();
        assert!(matches_text_search(&item, "123e4567e89b", None));
    }

    #[test]
    fn text_search_short_hex_not_treated_as_uuid() {
        let mut item = item_with_assignments("target", None, None, &[]);
        item.id = Uuid::parse_str("ab000000-0000-0000-0000-000000000000").unwrap();
        // "ab" is only 2 hex chars, below the 3-char threshold
        assert!(!matches_text_search(&item, "ab", None));
    }

    #[test]
    fn text_search_matches_category_name() {
        let cat_id = Uuid::new_v4();
        let item = item_with_assignments("Some task", None, None, &[cat_id]);
        let mut names = HashMap::new();
        names.insert(cat_id, "priority".to_string());
        assert!(matches_text_search(&item, "prio", Some(&names)));
    }

    #[test]
    fn text_search_skips_categories_when_none() {
        let cat_id = Uuid::new_v4();
        let item = item_with_assignments("Some task", None, None, &[cat_id]);
        // Without category names, "priority" should not match
        assert!(!matches_text_search(&item, "priority", None));
    }

    #[test]
    fn text_search_no_match_returns_false() {
        let item = item_with_assignments("alpha", None, None, &[]);
        assert!(!matches_text_search(&item, "zzz", None));
    }

    // ── Datebook tests ──────────────────────────────────────────────

    use super::{compute_datebook_window, extract_item_date, generate_datebook_sections};
    use crate::model::{
        DateSource, DatebookAnchor, DatebookConfig, DatebookInterval, DatebookPeriod,
    };

    fn default_datebook_config() -> DatebookConfig {
        DatebookConfig::default()
    }

    #[test]
    fn datebook_config_validation() {
        let mut c = default_datebook_config();
        // Week + Daily is valid
        assert!(c.is_valid());

        // Week + Monthly is invalid (too coarse)
        c.interval = DatebookInterval::Monthly;
        assert!(!c.is_valid());

        // Day + Hourly is valid
        c.period = DatebookPeriod::Day;
        c.interval = DatebookInterval::Hourly;
        assert!(c.is_valid());

        // Day + Daily is invalid
        c.interval = DatebookInterval::Daily;
        assert!(!c.is_valid());

        // Quarter + Monthly is valid
        c.period = DatebookPeriod::Quarter;
        c.interval = DatebookInterval::Monthly;
        assert!(c.is_valid());

        // Quarter + Daily is invalid
        c.interval = DatebookInterval::Daily;
        assert!(!c.is_valid());

        // Year + Weekly is valid
        c.period = DatebookPeriod::Year;
        c.interval = DatebookInterval::Weekly;
        assert!(c.is_valid());
    }

    #[test]
    fn datebook_week_daily_generates_7_sections() {
        let config = DatebookConfig {
            period: DatebookPeriod::Week,
            interval: DatebookInterval::Daily,
            anchor: DatebookAnchor::StartOfWeek,
            date_source: DateSource::When,
            browse_offset: 0,
            browse_interval_offset: 0,
            ..Default::default()
        };
        // 2026-04-06 is a Monday
        let reference = day(2026, 4, 6);
        let sections = generate_datebook_sections(&config, reference);
        assert_eq!(sections.len(), 7);
        assert_eq!(sections[0].range_start, datetime(2026, 4, 6, 0, 0));
        assert_eq!(sections[0].range_end, datetime(2026, 4, 7, 0, 0));
        assert_eq!(sections[6].range_start, datetime(2026, 4, 12, 0, 0));
        assert_eq!(sections[6].range_end, datetime(2026, 4, 13, 0, 0));
        // Title format: "Mon, Apr 6"
        assert!(sections[0].title.contains("Mon"));
        assert!(sections[0].title.contains("Apr"));
    }

    #[test]
    fn datebook_month_weekly_generates_sections() {
        let config = DatebookConfig {
            period: DatebookPeriod::Month,
            interval: DatebookInterval::Weekly,
            anchor: DatebookAnchor::StartOfMonth,
            date_source: DateSource::When,
            browse_offset: 0,
            browse_interval_offset: 0,
            ..Default::default()
        };
        // April 2026
        let reference = day(2026, 4, 15);
        let sections = generate_datebook_sections(&config, reference);
        // April 1 to May 1 = ~4-5 weekly sections
        assert!(sections.len() >= 4 && sections.len() <= 5);
        assert_eq!(sections[0].range_start, datetime(2026, 4, 1, 0, 0));
    }

    #[test]
    fn datebook_quarter_monthly_generates_3_sections() {
        let config = DatebookConfig {
            period: DatebookPeriod::Quarter,
            interval: DatebookInterval::Monthly,
            anchor: DatebookAnchor::StartOfQuarter,
            date_source: DateSource::When,
            browse_offset: 0,
            browse_interval_offset: 0,
            ..Default::default()
        };
        // Q2 2026
        let reference = day(2026, 5, 10);
        let sections = generate_datebook_sections(&config, reference);
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].range_start, datetime(2026, 4, 1, 0, 0));
        assert_eq!(sections[1].range_start, datetime(2026, 5, 1, 0, 0));
        assert_eq!(sections[2].range_start, datetime(2026, 6, 1, 0, 0));
        assert!(sections[0].title.contains("April"));
        assert!(sections[1].title.contains("May"));
        assert!(sections[2].title.contains("June"));
    }

    #[test]
    fn datebook_month_sections_are_calendar_months_from_any_anchor() {
        let config = DatebookConfig {
            period: DatebookPeriod::Quarter,
            interval: DatebookInterval::Monthly,
            anchor: DatebookAnchor::Today,
            ..Default::default()
        };
        let sections = generate_datebook_sections(&config, day(2026, 12, 24));
        assert_eq!(sections[0].title, "December 2026");
        assert_eq!(sections[0].range_start, datetime(2026, 12, 1, 0, 0));
        assert_eq!(sections[1].range_start, datetime(2027, 1, 1, 0, 0));
        assert_eq!(sections.len(), 3);
    }

    #[test]
    fn datebook_day_hourly_generates_24_sections() {
        let config = DatebookConfig {
            period: DatebookPeriod::Day,
            interval: DatebookInterval::Hourly,
            anchor: DatebookAnchor::Today,
            date_source: DateSource::When,
            browse_offset: 0,
            browse_interval_offset: 0,
            ..Default::default()
        };
        let reference = day(2026, 4, 6);
        let sections = generate_datebook_sections(&config, reference);
        assert_eq!(sections.len(), 24);
        assert_eq!(sections[0].range_start, datetime(2026, 4, 6, 0, 0));
        assert_eq!(sections[9].range_start, datetime(2026, 4, 6, 9, 0));
        assert_eq!(sections[23].range_start, datetime(2026, 4, 6, 23, 0));
    }

    #[test]
    fn datebook_browse_offset_shifts_window() {
        let mut config = DatebookConfig {
            period: DatebookPeriod::Week,
            interval: DatebookInterval::Daily,
            anchor: DatebookAnchor::StartOfWeek,
            date_source: DateSource::When,
            browse_offset: 0,
            browse_interval_offset: 0,
            ..Default::default()
        };
        let reference = day(2026, 4, 6); // Monday

        // No offset: Apr 6 - Apr 12
        let (start, end) = compute_datebook_window(&config, reference);
        assert_eq!(start, datetime(2026, 4, 6, 0, 0));
        assert_eq!(end, datetime(2026, 4, 13, 0, 0));

        // +1 week forward: Apr 13 - Apr 19
        config.browse_offset = 1;
        let (start, end) = compute_datebook_window(&config, reference);
        assert_eq!(start, datetime(2026, 4, 13, 0, 0));
        assert_eq!(end, datetime(2026, 4, 20, 0, 0));

        // -1 week backward: Mar 30 - Apr 5
        config.browse_offset = -1;
        let (start, end) = compute_datebook_window(&config, reference);
        assert_eq!(start, datetime(2026, 3, 30, 0, 0));
        assert_eq!(end, datetime(2026, 4, 6, 0, 0));
    }

    #[test]
    fn datebook_interval_offset_steps_window_by_one_bucket() {
        let mut config = DatebookConfig {
            period: DatebookPeriod::Year,
            interval: DatebookInterval::Monthly,
            anchor: DatebookAnchor::StartOfYear,
            date_source: DateSource::When,
            browse_offset: 0,
            browse_interval_offset: 0,
            ..Default::default()
        };
        let reference = day(2026, 6, 9);

        // +1 bucket in a month-bucketed year: window slides one month.
        config.browse_interval_offset = 1;
        let (start, end) = compute_datebook_window(&config, reference);
        assert_eq!(start, datetime(2026, 2, 1, 0, 0));
        assert_eq!(end, datetime(2027, 2, 1, 0, 0));

        // Window offset still moves a full year, composing with the bucket.
        config.browse_offset = 1;
        let (start, _) = compute_datebook_window(&config, reference);
        assert_eq!(start, datetime(2027, 2, 1, 0, 0));

        // -1 bucket from the anchor.
        config.browse_offset = 0;
        config.browse_interval_offset = -1;
        let (start, _) = compute_datebook_window(&config, reference);
        assert_eq!(start, datetime(2025, 12, 1, 0, 0));
    }

    #[test]
    fn datebook_resolve_buckets_items() {
        let config = DatebookConfig {
            period: DatebookPeriod::Week,
            interval: DatebookInterval::Daily,
            anchor: DatebookAnchor::StartOfWeek,
            date_source: DateSource::When,
            browse_offset: 0,
            browse_interval_offset: 0,
            ..Default::default()
        };
        let mut view = View::new("Week".to_string());
        view.datebook_config = Some(config);

        let reference = day(2026, 4, 6); // Monday

        let items = vec![
            item_with_assignments("Monday task", None, Some(datetime(2026, 4, 6, 10, 0)), &[]),
            item_with_assignments(
                "Wednesday task",
                None,
                Some(datetime(2026, 4, 8, 14, 30)),
                &[],
            ),
            item_with_assignments("No date task", None, None, &[]),
            item_with_assignments(
                "Outside window",
                None,
                Some(datetime(2026, 4, 20, 9, 0)),
                &[],
            ),
        ];

        let result = resolve_view(&view, &items, &[], reference);

        // 7 sections (one per day)
        assert_eq!(result.sections.len(), 7);

        // Monday task in section 0
        assert_eq!(result.sections[0].items.len(), 1);
        assert_eq!(result.sections[0].items[0].text, "Monday task");

        // Wednesday task in section 2
        assert_eq!(result.sections[2].items.len(), 1);
        assert_eq!(result.sections[2].items[0].text, "Wednesday task");

        // Unmatched: "No date task" + "Outside window"
        let unmatched = result.unmatched.as_ref().unwrap();
        assert_eq!(unmatched.len(), 2);
    }

    /// The sections that hold an item with these dates, in a week of days from
    /// Monday 6 April 2026 or, for `hourly`, in that Monday's hours.
    fn sections_of_span(
        hourly: bool,
        start: Option<DateTime>,
        finish: Option<DateTime>,
    ) -> Vec<usize> {
        let finish_id = Uuid::new_v4();
        let mut item = item_with_assignments("Task", None, start, &[]);
        if finish.is_some() {
            let date = Assignment {
                date_value: finish,
                ..assignment()
            };
            item.assignments.insert(finish_id, date);
        }
        let mut config = DatebookConfig {
            end_source: Some(DateSource::Category(finish_id)),
            ..DatebookConfig::default()
        };
        if hourly {
            config.period = DatebookPeriod::Day;
            config.interval = DatebookInterval::Hourly;
        }
        let mut view = View::new("Schedule".to_string());
        view.datebook_config = Some(config);
        let result = resolve_view(&view, &[item], &[], day(2026, 4, 6));
        let held = result.sections.iter().filter(|s| !s.items.is_empty());
        let held: Vec<usize> = held.map(|s| s.section_index).collect();
        assert_eq!(held.is_empty(), result.unmatched.unwrap().len() == 1);
        held
    }

    #[test]
    fn datebook_end_puts_an_item_in_every_section_it_covers() {
        let at = |date, hour| Some(datetime(2026, 4, date, hour, 0));
        let days = |start, finish| sections_of_span(false, start, finish);
        assert_eq!(days(at(6, 0), at(8, 0)), [0, 1, 2]);
        assert_eq!(days(at(6, 15), at(8, 9)), [0, 1, 2]);
        assert_eq!(days(at(7, 0), None), [1]);
        assert_eq!(days(at(8, 0), at(7, 0)), [2], "ends before it starts");
        assert_eq!(days(None, at(9, 0)), [3], "only an end");
        // It began before the window, ends after it, or misses it.
        assert_eq!(days(at(1, 0), at(7, 0)), [0, 1]);
        assert_eq!(days(at(11, 0), at(20, 0)), [5, 6]);
        assert!(days(at(1, 0), at(5, 0)).is_empty());
        assert!(days(None, None).is_empty());

        let hours = |start, finish| sections_of_span(true, start, finish);
        assert_eq!(hours(at(6, 13), at(6, 15)), [13, 14, 15]);
        // An end with no time covers the rest of its day.
        assert_eq!(hours(at(6, 21), at(6, 0)), [21, 22, 23]);
    }

    #[test]
    fn datebook_config_without_an_end_still_loads() {
        let mut json = serde_json::to_value(DatebookConfig::default()).unwrap();
        json.as_object_mut().unwrap().remove("end_source").unwrap();
        let config: DatebookConfig = serde_json::from_value(json).unwrap();
        assert_eq!(config, DatebookConfig::default());
    }

    #[test]
    fn datebook_boundary_item_goes_to_later_section() {
        let config = DatebookConfig {
            period: DatebookPeriod::Week,
            interval: DatebookInterval::Daily,
            anchor: DatebookAnchor::StartOfWeek,
            date_source: DateSource::When,
            browse_offset: 0,
            browse_interval_offset: 0,
            ..Default::default()
        };
        let mut view = View::new("Week".to_string());
        view.datebook_config = Some(config);
        let reference = day(2026, 4, 6);

        // Item exactly at midnight Tuesday = start of section 1 (inclusive)
        let items = vec![item_with_assignments(
            "Midnight Tuesday",
            None,
            Some(datetime(2026, 4, 7, 0, 0)),
            &[],
        )];

        let result = resolve_view(&view, &items, &[], reference);
        assert_eq!(result.sections[1].items.len(), 1); // Tuesday section
        assert_eq!(result.sections[0].items.len(), 0); // Not Monday
    }

    #[test]
    fn datebook_year_monthly_sections() {
        let config = DatebookConfig {
            period: DatebookPeriod::Year,
            interval: DatebookInterval::Monthly,
            anchor: DatebookAnchor::StartOfYear,
            date_source: DateSource::When,
            browse_offset: 0,
            browse_interval_offset: 0,
            ..Default::default()
        };
        let reference = day(2026, 6, 15);
        let sections = generate_datebook_sections(&config, reference);
        assert_eq!(sections.len(), 12);
        assert!(sections[0].title.contains("January"));
        assert!(sections[11].title.contains("December"));
    }

    #[test]
    fn datebook_anchor_start_of_quarter() {
        let config = DatebookConfig {
            period: DatebookPeriod::Quarter,
            interval: DatebookInterval::Monthly,
            anchor: DatebookAnchor::StartOfQuarter,
            date_source: DateSource::When,
            browse_offset: 0,
            browse_interval_offset: 0,
            ..Default::default()
        };
        // January -> Q1 starts Jan 1
        let (start, _) = compute_datebook_window(&config, day(2026, 1, 15));
        assert_eq!(start, datetime(2026, 1, 1, 0, 0));

        // March -> still Q1
        let (start, _) = compute_datebook_window(&config, day(2026, 3, 31));
        assert_eq!(start, datetime(2026, 1, 1, 0, 0));

        // April -> Q2
        let (start, _) = compute_datebook_window(&config, day(2026, 4, 1));
        assert_eq!(start, datetime(2026, 4, 1, 0, 0));

        // December -> Q4
        let (start, _) = compute_datebook_window(&config, day(2026, 12, 25));
        assert_eq!(start, datetime(2026, 10, 1, 0, 0));
    }

    #[test]
    fn datebook_extract_item_date_sources() {
        let mut item = Item::new("test".to_string());
        item.when_date = Some(datetime(2026, 4, 6, 10, 0));
        item.done_date = Some(datetime(2026, 4, 7, 11, 0));

        assert_eq!(
            extract_item_date(&item, DateSource::When),
            Some(datetime(2026, 4, 6, 10, 0))
        );
        assert_eq!(
            extract_item_date(&item, DateSource::Done),
            Some(datetime(2026, 4, 7, 11, 0))
        );
        // Entry is the local time of created_at.
        let created = datetime(2026, 4, 7, 23, 30);
        let local = created.to_zoned(jiff::tz::TimeZone::system()).unwrap();
        item.created_at = local.timestamp();
        assert_eq!(extract_item_date(&item, DateSource::Entry), Some(created));
    }

    #[test]
    fn datebook_month_end_clamping_feb() {
        // Monthly interval across months with different lengths
        let config = DatebookConfig {
            period: DatebookPeriod::Quarter,
            interval: DatebookInterval::Monthly,
            anchor: DatebookAnchor::StartOfQuarter,
            date_source: DateSource::When,
            browse_offset: 0,
            browse_interval_offset: 0,
            ..Default::default()
        };
        // Q1 2024 (leap year)
        let reference = day(2024, 2, 15);
        let sections = generate_datebook_sections(&config, reference);
        assert_eq!(sections.len(), 3);
        // Feb in leap year has 29 days
        assert_eq!(sections[1].range_start, datetime(2024, 2, 1, 0, 0));
        assert_eq!(sections[1].range_end, datetime(2024, 3, 1, 0, 0));
    }
}
