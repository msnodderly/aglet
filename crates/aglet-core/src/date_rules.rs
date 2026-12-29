use std::collections::HashMap;

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Span, Zoned};

use crate::dates::{BasicDateParser, DateParser};
use crate::model::{
    Assignment, CategoryId, DateCompareOp, DateMatcher, DateSource, DateValueExpr, Item,
};

#[derive(Debug, Clone)]
pub struct EvaluationContext {
    now: Zoned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolvedValue {
    Date(Date),
    DateTime(DateTime),
}

impl EvaluationContext {
    pub fn now() -> Self {
        Self { now: Zoned::now() }
    }

    pub fn from_zoned(now: Zoned) -> Self {
        Self { now }
    }

    pub fn for_date(today: Date) -> Self {
        let tz = TimeZone::system();
        let now = today
            .to_zoned(tz)
            .expect("midnight should be representable for evaluation date");
        Self { now }
    }

    pub fn today(&self) -> Date {
        self.now.date()
    }

    /// All that date conditions read from this context: the local date, and
    /// the time zone, which gives an item's entry time its local date. A zone
    /// without a name is given by its offset.
    pub(crate) fn day_and_zone(&self) -> String {
        self.now.strftime("%F %Q").to_string()
    }
}

pub fn category_uses_date_conditions(conditions: &[crate::model::Condition]) -> bool {
    conditions
        .iter()
        .any(|condition| matches!(condition, crate::model::Condition::Date { .. }))
}

pub fn parse_date_value_expr(input: &str) -> Result<DateValueExpr, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("date value cannot be empty".to_string());
    }

    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "today" => return Ok(DateValueExpr::Today),
        "tomorrow" => return Ok(DateValueExpr::Tomorrow),
        _ => {}
    }

    if let Some(days) = lower.strip_prefix('+').and_then(|n| n.parse().ok()) {
        return Ok(DateValueExpr::DaysFromToday(days));
    }
    if let Some(days) = lower.strip_prefix('-').and_then(|n| n.parse().ok()) {
        return Ok(DateValueExpr::DaysAgo(days));
    }
    if let Some(days) = parse_relative_day_count(&lower, "days from today") {
        return Ok(DateValueExpr::DaysFromToday(days));
    }
    if let Some(days) = parse_relative_day_count(&lower, "days ago") {
        return Ok(DateValueExpr::DaysAgo(days));
    }

    if let Some(prefix) = lower.strip_suffix(" today") {
        let time = parse_time_expr(prefix.trim())?;
        return Ok(DateValueExpr::TimeToday(time));
    }

    if let Ok(datetime) = trimmed.replace(' ', "T").parse::<DateTime>() {
        // A date alone also parses, as its midnight.
        return Ok(if trimmed.contains(':') {
            DateValueExpr::AbsoluteDateTime(datetime)
        } else {
            DateValueExpr::AbsoluteDate(datetime.date())
        });
    }

    let parser = BasicDateParser::default();
    if let Some(parsed) = parser.parse(trimmed, Zoned::now().date()) {
        if parsed.span == (0, trimmed.len()) {
            if expression_has_explicit_time(&lower) {
                return Ok(DateValueExpr::AbsoluteDateTime(parsed.datetime));
            }
            return Ok(DateValueExpr::AbsoluteDate(parsed.datetime.date()));
        }
    }

    Err(format!(
        "could not parse date condition value from '{trimmed}'"
    ))
}

/// "Due before today". `source` is from [`DateSource::name`].
pub fn render_date_condition(source: &str, matcher: &DateMatcher) -> String {
    match matcher {
        DateMatcher::Compare { op, value } => format!(
            "{source} {} {}",
            render_compare_op(*op),
            render_date_value_expr(value)
        ),
        DateMatcher::Range { from, through } => match (from, through) {
            (DateValueExpr::TimeToday(time), DateValueExpr::Today)
                if *time == default_afternoon_start() =>
            {
                format!("{source} this afternoon")
            }
            (DateValueExpr::TimeToday(time), DateValueExpr::Today) => {
                format!("{source} today, after {}", render_time(*time))
            }
            (DateValueExpr::Today, DateValueExpr::TimeToday(time)) => {
                format!("{source} today, before {}", render_time(*time))
            }
            _ => format!(
                "{source} from {} through {}",
                render_date_value_expr(from),
                render_date_value_expr(through)
            ),
        },
    }
}

pub fn render_compare_op(op: DateCompareOp) -> &'static str {
    match op {
        DateCompareOp::On => "on",
        DateCompareOp::Before => "before",
        DateCompareOp::After => "after",
        DateCompareOp::AtOrBefore => "at or before",
        DateCompareOp::AtOrAfter => "at or after",
    }
}

pub fn render_date_value_expr(value: &DateValueExpr) -> String {
    match value {
        DateValueExpr::Today => "today".to_string(),
        DateValueExpr::Tomorrow => "tomorrow".to_string(),
        DateValueExpr::DaysFromToday(days) => format!("{days} days from today"),
        DateValueExpr::DaysAgo(days) => format!("{days} days ago"),
        DateValueExpr::AbsoluteDate(date) => date.to_string(),
        DateValueExpr::AbsoluteDateTime(datetime) => datetime.to_string().replace('T', " "),
        DateValueExpr::TimeToday(time) => format!("{} today", render_time(*time)),
    }
}

/// `assignments` are the item's as they stand in this run, which `item` may
/// not have yet.
pub fn item_matches_date_condition(
    item: &Item,
    assignments: &HashMap<CategoryId, Assignment>,
    source: DateSource,
    matcher: &DateMatcher,
    ctx: &EvaluationContext,
) -> bool {
    let Some(item_value) = item_date_value(item, assignments, source, ctx) else {
        return false;
    };

    match matcher {
        DateMatcher::Compare { op, value } => compare_item_value(item_value, *op, value, ctx),
        DateMatcher::Range { from, through } => item_in_range(item_value, from, through, ctx),
    }
}

/// A date covers its whole day; a datetime only its own instant.
fn compare_item_value(
    item_value: DateTime,
    op: DateCompareOp,
    value: &DateValueExpr,
    ctx: &EvaluationContext,
) -> bool {
    let at_or_after = || is_at_or_after(item_value, value, ctx);
    let at_or_before = || is_at_or_before(item_value, value, ctx);
    match op {
        DateCompareOp::On => at_or_after() && at_or_before(),
        DateCompareOp::Before => !at_or_after(),
        DateCompareOp::After => !at_or_before(),
        DateCompareOp::AtOrBefore => at_or_before(),
        DateCompareOp::AtOrAfter => at_or_after(),
    }
}

fn item_in_range(
    item_value: DateTime,
    from: &DateValueExpr,
    through: &DateValueExpr,
    ctx: &EvaluationContext,
) -> bool {
    is_at_or_after(item_value, from, ctx) && is_at_or_before(item_value, through, ctx)
}

/// `item_value` is not before the start of `value`'s day or instant.
fn is_at_or_after(item_value: DateTime, value: &DateValueExpr, ctx: &EvaluationContext) -> bool {
    match resolve_value(value, ctx) {
        ResolvedValue::Date(date) => item_value >= at_midnight(date),
        ResolvedValue::DateTime(datetime) => item_value >= datetime,
    }
}

/// `item_value` is not after the end of `value`'s day or instant.
fn is_at_or_before(item_value: DateTime, value: &DateValueExpr, ctx: &EvaluationContext) -> bool {
    match resolve_value(value, ctx) {
        ResolvedValue::Date(date) => item_value < start_of_next_day(date),
        ResolvedValue::DateTime(datetime) => item_value <= datetime,
    }
}

fn item_date_value(
    item: &Item,
    assignments: &HashMap<CategoryId, Assignment>,
    source: DateSource,
    ctx: &EvaluationContext,
) -> Option<DateTime> {
    match source {
        DateSource::When => item.when_date,
        DateSource::Done => item.done_date,
        DateSource::Entry => Some(
            item.created_at
                .to_zoned(ctx.now.time_zone().clone())
                .datetime(),
        ),
        DateSource::Category(category_id) => assignments.get(&category_id)?.date_value,
    }
}

/// Resolve a date expression to a concrete civil DateTime against the
/// evaluation context; bare dates resolve to midnight.
pub fn resolve_date_value_expr(value: &DateValueExpr, ctx: &EvaluationContext) -> DateTime {
    match resolve_value(value, ctx) {
        ResolvedValue::Date(date) => at_midnight(date),
        ResolvedValue::DateTime(datetime) => datetime,
    }
}

fn resolve_value(value: &DateValueExpr, ctx: &EvaluationContext) -> ResolvedValue {
    let days_from_today = |days: i64| {
        let date = ctx.today().checked_add(Span::new().days(days));
        ResolvedValue::Date(date.expect("relative day should be representable"))
    };
    match value {
        DateValueExpr::Today => ResolvedValue::Date(ctx.today()),
        DateValueExpr::Tomorrow => days_from_today(1),
        DateValueExpr::DaysFromToday(days) => days_from_today(i64::from(*days)),
        DateValueExpr::DaysAgo(days) => days_from_today(-i64::from(*days)),
        DateValueExpr::AbsoluteDate(date) => ResolvedValue::Date(*date),
        DateValueExpr::AbsoluteDateTime(datetime) => ResolvedValue::DateTime(*datetime),
        DateValueExpr::TimeToday(time) => {
            ResolvedValue::DateTime(ctx.today().at(time.hour(), time.minute(), 0, 0))
        }
    }
}

fn at_midnight(date: Date) -> DateTime {
    date.at(0, 0, 0, 0)
}

fn start_of_next_day(date: Date) -> DateTime {
    let next = date
        .checked_add(Span::new().days(1))
        .expect("next day should be representable");
    at_midnight(next)
}

fn parse_relative_day_count(lower: &str, suffix: &str) -> Option<i32> {
    let prefix = lower.strip_suffix(suffix)?.trim();
    let number = prefix.strip_suffix(" day").unwrap_or(prefix);
    let number = number.strip_suffix(" days").unwrap_or(number);
    number.parse::<i32>().ok()
}

fn parse_time_expr(input: &str) -> Result<Time, String> {
    let value = input.trim();
    if value.is_empty() {
        return Err("time value before 'today' cannot be empty".to_string());
    }
    let parser = BasicDateParser::default();
    let phrase = format!("today at {value}");
    let reference = Zoned::now().date();
    let parsed = parser
        .parse(&phrase, reference)
        .ok_or_else(|| format!("could not parse time from '{value}'"))?;
    Ok(parsed.datetime.time())
}

fn expression_has_explicit_time(input: &str) -> bool {
    input.contains(':')
        || input.contains(" am")
        || input.contains(" pm")
        || input.ends_with("am")
        || input.ends_with("pm")
        || input.contains("noon")
        || input.contains("midnight")
}

/// "1:00pm", "12:05am".
fn render_time(time: Time) -> String {
    time.strftime("%-I:%M%P").to_string()
}

fn default_afternoon_start() -> Time {
    Time::new(13, 0, 0, 0).expect("1pm should be representable")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DateMatcher, DateSource, DateValueExpr, Item};
    use jiff::civil::date;

    #[test]
    fn parse_relative_day_expressions() {
        assert_eq!(
            parse_date_value_expr("7 days from today").unwrap(),
            DateValueExpr::DaysFromToday(7)
        );
        assert_eq!(
            parse_date_value_expr("2 days ago").unwrap(),
            DateValueExpr::DaysAgo(2)
        );
        assert_eq!(
            parse_date_value_expr("+7").unwrap(),
            DateValueExpr::DaysFromToday(7)
        );
        assert_eq!(
            parse_date_value_expr("-2").unwrap(),
            DateValueExpr::DaysAgo(2)
        );
    }

    #[test]
    fn parse_month_name_absolute_date() {
        assert_eq!(
            parse_date_value_expr("Nov 12, 1990").unwrap(),
            DateValueExpr::AbsoluteDate(date(1990, 11, 12))
        );
    }

    #[test]
    fn an_iso_date_covers_its_whole_day() {
        assert_eq!(
            parse_date_value_expr("2027-01-03").unwrap(),
            DateValueExpr::AbsoluteDate(date(2027, 1, 3))
        );
        assert_eq!(
            parse_date_value_expr("2027-01-03 14:00").unwrap(),
            DateValueExpr::AbsoluteDateTime(date(2027, 1, 3).at(14, 0, 0, 0))
        );
    }

    #[test]
    fn compare_before_today_uses_start_of_day() {
        let ctx = EvaluationContext::from_zoned(
            "2026-02-16T09:30:00-08:00[America/Los_Angeles]"
                .parse()
                .unwrap(),
        );
        let mut item = Item::new("demo".to_string());
        item.when_date = Some(DateTime::new(2026, 2, 15, 23, 59, 0, 0).unwrap());
        assert!(item_matches_date_condition(
            &item,
            &item.assignments,
            DateSource::When,
            &DateMatcher::Compare {
                op: DateCompareOp::Before,
                value: DateValueExpr::Today,
            },
            &ctx
        ));
    }

    #[test]
    fn compare_at_or_after_time_today_is_open_ended() {
        let ctx = EvaluationContext::from_zoned(
            "2026-04-04T09:30:00-07:00[America/Los_Angeles]"
                .parse()
                .unwrap(),
        );
        let mut item = Item::new("demo".to_string());
        item.when_date = Some(DateTime::new(2026, 4, 5, 14, 0, 0, 0).unwrap());
        assert!(item_matches_date_condition(
            &item,
            &item.assignments,
            DateSource::When,
            &DateMatcher::Compare {
                op: DateCompareOp::AtOrAfter,
                value: DateValueExpr::TimeToday(jiff::civil::Time::new(13, 0, 0, 0).unwrap()),
            },
            &ctx
        ));
    }
}
