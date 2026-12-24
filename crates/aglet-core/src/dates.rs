use std::cmp::Reverse;
use std::str::FromStr;

use jiff::civil::{Date, DateTime, Weekday};
use jiff::{Span, Timestamp};

use crate::model::{
    days_in_month, weekday_from_u8, weekday_to_u8, RecurrenceFrequency, RecurrenceRule,
};

/// Renders a stored datetime for human-facing surfaces: date-only when the
/// time component is midnight, otherwise `YYYY-MM-DD HH:MM`. Display-only —
/// the `YYYY-MM-DD HH:MM:SS` store contract is untouched.
pub fn format_human_datetime(dt: DateTime) -> String {
    if dt.hour() == 0 && dt.minute() == 0 && dt.second() == 0 && dt.subsec_nanosecond() == 0 {
        dt.strftime("%Y-%m-%d").to_string()
    } else {
        dt.strftime("%Y-%m-%d %H:%M").to_string()
    }
}

/// Renders a created/modified timestamp in local time without sub-second
/// precision, with a relative suffix: `2026-05-09 17:53 (31 days ago)`.
/// `now` is injected for testability.
pub fn format_human_timestamp(ts: Timestamp, now: Timestamp) -> String {
    let zoned = ts.to_zoned(jiff::tz::TimeZone::system());
    let base = zoned.strftime("%Y-%m-%d %H:%M").to_string();
    let delta_secs = now.as_second() - ts.as_second();
    let days = delta_secs / 86_400;
    let suffix = if days == 0 && delta_secs >= 0 {
        "today".to_string()
    } else if days == 1 {
        "1 day ago".to_string()
    } else if days > 1 {
        format!("{days} days ago")
    } else if days == -1 || (days == 0 && delta_secs < 0) {
        "upcoming".to_string()
    } else {
        format!("in {} days", -days)
    };
    format!("{base} ({suffix})")
}

/// Parses date/time expressions from item text.
pub trait DateParser: Send + Sync {
    /// Extract a date/time from item text.
    ///
    /// Returns `None` when no supported date expression is found.
    /// Returns `Some(ParsedDate)` when an expression is found and resolved
    /// against `reference_date`.
    fn parse(&self, text: &str, reference_date: Date) -> Option<ParsedDate>;
}

/// Parsed date/time data and source provenance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedDate {
    /// Absolute local datetime resolved during parsing.
    pub datetime: DateTime,
    /// Matched source span as UTF-8 byte offsets in `text`, half-open: `[start, end)`.
    ///
    /// When valid, `&text[start..end]` yields the matched expression.
    pub span: (usize, usize),
}

/// Policy for interpreting ambiguous `this <weekday>` and `next <weekday>` phrases.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WeekdayDisambiguationPolicy {
    /// `next <weekday>` means the weekday in the following calendar week.
    ///
    /// Example from Monday 2026-02-16:
    /// - `this Tuesday` => 2026-02-17
    /// - `next Tuesday` => 2026-02-24
    #[default]
    StrictNextWeek,
    /// `next <weekday>` means the next occurrence strictly after the reference date.
    ///
    /// Example from Monday 2026-02-16:
    /// - `this Tuesday` => 2026-02-17
    /// - `next Tuesday` => 2026-02-17
    InclusiveNext,
}

/// Deterministic parser for supported date expressions.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BasicDateParser {
    weekday_policy: WeekdayDisambiguationPolicy,
}

impl BasicDateParser {
    pub const fn with_weekday_policy(policy: WeekdayDisambiguationPolicy) -> Self {
        Self {
            weekday_policy: policy,
        }
    }

    pub const fn weekday_policy(&self) -> WeekdayDisambiguationPolicy {
        self.weekday_policy
    }
}

/// A recognized date expression: the resolved date and the end of the match.
type DateHit = Option<(Date, usize)>;

impl DateParser for BasicDateParser {
    /// Tries every expression at every word start and drops those that are only
    /// part of a longer phrase; the earliest match wins, then the longest, then
    /// the first listed below.
    fn parse(&self, text: &str, reference_date: Date) -> Option<ParsedDate> {
        use PhraseKind::{Calendar, Day, InUnits, Period, Weekday};
        let bytes = text.as_bytes();
        let mut hits = Vec::new();
        for start in word_starts(bytes) {
            let weekday = weekday_phrase(bytes, start, reference_date, self.weekday_policy);
            let at_start: [(PhraseKind, DateHit); 8] = [
                (Day, relative_day(bytes, start, reference_date)),
                (Weekday, weekday),
                (Period, period_phrase(bytes, start, reference_date)),
                (InUnits, in_n_units(bytes, start, reference_date)),
                (Calendar, named_month_date(bytes, start, reference_date)),
                (Calendar, fixed_width_date(bytes, start, "-")),
                (Calendar, fixed_width_date(bytes, start, "")),
                (Calendar, numeric_mdy(bytes, start)),
            ];
            hits.extend(at_start.into_iter().filter_map(|(kind, hit)| {
                let (date, end) = hit?;
                let parsed = ParsedDate {
                    datetime: at_midnight(date),
                    span: (start, end),
                };
                is_whole_phrase(bytes, kind, parsed.span).then_some((kind, parsed))
            }));
        }
        // "Friday, Jan 8" means January 8.
        let names_a_calendar_date = |kind: PhraseKind, (_, end): (usize, usize)| {
            let next = skip_comma(bytes, end);
            kind == Weekday
                && hits
                    .iter()
                    .any(|(kind, parsed)| *kind == Calendar && parsed.span.0 == next)
        };
        hits.iter()
            .filter(|(kind, parsed)| !names_a_calendar_date(*kind, parsed.span))
            .map(|(_, parsed)| *parsed)
            .min_by_key(|parsed| span_rank(parsed.span))
            .map(|parsed| attach_trailing_time(bytes, parsed))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PhraseKind {
    /// "today", "tomorrow", "yesterday".
    Day,
    Weekday,
    /// "next week", "end of month".
    Period,
    /// "in 2 weeks".
    InUnits,
    /// A month and day, or a numeric date.
    Calendar,
}

/// Whether the words around `span` leave its meaning alone. "today" in "one week
/// from today" and "Saturday" in "first Saturday of May" are parts of phrases
/// this parser does not know, and no date is better than a wrong one.
fn is_whole_phrase(bytes: &[u8], kind: PhraseKind, (start, end): (usize, usize)) -> bool {
    const COUNTED: [&str; 11] = [
        "day",
        "days",
        "week",
        "weeks",
        "fortnight",
        "month",
        "months",
        "quarter",
        "quarters",
        "year",
        "years",
    ];
    const PART_OF_WEEKDAY: [&str; 16] = [
        "last", "past", "previous", "every", "each", "other", "first", "second", "third", "fourth",
        "fifth", "1st", "2nd", "3rd", "4th", "5th",
    ];
    let is = |word: &str, words: &[&str]| words.iter().any(|w| word.eq_ignore_ascii_case(w));
    let is_weekday = |word: &str| WEEKDAYS.iter().any(|(w, _)| word.eq_ignore_ascii_case(w));
    let is_month = |word: &str| month_names().any(|(m, _)| word.eq_ignore_ascii_case(m));

    let (before, before_start) = word_before(bytes, start);
    let (before_that, before_that_start) = word_before(bytes, before_start);
    let (next, next_end) = word_after(bytes, end);
    let (next_that, _) = word_after(bytes, next_end);

    if is(before, &["from", "before", "after", "ago"]) && is(before_that, &COUNTED) {
        return false;
    }
    match kind {
        PhraseKind::Day | PhraseKind::Calendar => true,
        PhraseKind::InUnits => !is(next, &["from", "after"]),
        PhraseKind::Weekday => {
            let counted = is(before, &PART_OF_WEEKDAY) || is(before, &COUNTED);
            let of_a_period =
                is(next, &["of"]) || (is(next, &["next", "last"]) && is(next_that, &COUNTED));
            let numbered = next_that.starts_with(|c: char| c.is_ascii_digit());
            let day_of_month = (is(next, &["the"]) && numbered)
                || (next.parse::<u8>().is_ok() && is_month(next_that));
            let on_day_of_a_period = is(before, &["on"])
                && is(before_that, &COUNTED)
                && is(
                    word_before(bytes, before_that_start).0,
                    &["next", "last", "this", "following"],
                );
            !(counted || of_a_period || day_of_month || on_day_of_a_period)
        }
        PhraseKind::Period => {
            let part_of_it = is_weekday(before)
                || is(before, &["late", "mid", "middle"])
                || (is(before, &["of"]) && !is(before_that, &["beginning", "start"]));
            let day_in_it = is_weekday(next)
                || (is(next, &["on"]) && (is_weekday(next_that) || is(next_that, &["the"])));
            !(part_of_it || day_in_it)
        }
    }
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

const WEEKDAYS: [(&str, Weekday); 7] = [
    ("monday", Weekday::Monday),
    ("tuesday", Weekday::Tuesday),
    ("wednesday", Weekday::Wednesday),
    ("thursday", Weekday::Thursday),
    ("friday", Weekday::Friday),
    ("saturday", Weekday::Saturday),
    ("sunday", Weekday::Sunday),
];

/// Counts written as words. "a" is left out: "once in a week" is no date.
const NUMBER_WORDS: [(&str, u16); 12] = [
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
    ("ten", 10),
    ("eleven", 11),
    ("twelve", 12),
];

/// Units for "in N <unit>" (the first six rows) and "every N <unit>" (all rows).
const UNITS: [(&str, RecurrenceFrequency); 8] = [
    ("day", RecurrenceFrequency::Daily),
    ("days", RecurrenceFrequency::Daily),
    ("week", RecurrenceFrequency::Weekly),
    ("weeks", RecurrenceFrequency::Weekly),
    ("month", RecurrenceFrequency::Monthly),
    ("months", RecurrenceFrequency::Monthly),
    ("year", RecurrenceFrequency::Yearly),
    ("years", RecurrenceFrequency::Yearly),
];

/// Month names to match: the full names, then their three-letter abbreviations.
fn month_names() -> impl Iterator<Item = (&'static str, i8)> {
    let full = MONTHS.into_iter().zip(1..);
    full.clone()
        .chain(full.map(|(name, month)| (&name[..3], month)))
}

/// "today", "tomorrow", "yesterday".
fn relative_day(bytes: &[u8], start: usize, reference: Date) -> DateHit {
    let table = [("today", 0), ("tomorrow", 1), ("yesterday", -1)];
    let (days, end) = match_word(bytes, start, &table)?;
    Some((add_days(reference, days)?, end))
}

/// "this <weekday>", "next <weekday>", "last <weekday>", or a bare weekday.
fn weekday_phrase(
    bytes: &[u8],
    start: usize,
    reference: Date,
    policy: WeekdayDisambiguationPolicy,
) -> DateHit {
    let current = reference.weekday();
    let (days, end) = if let Some(pos) = after_word_space(bytes, start, "this") {
        let (weekday, end) = match_word(bytes, pos, &WEEKDAYS)?;
        (days_until_weekday_this(current, weekday), end)
    } else if let Some(pos) = after_word_space(bytes, start, "next") {
        let (weekday, end) = match_word(bytes, pos, &WEEKDAYS)?;
        (days_until_weekday_next(current, weekday, policy), end)
    } else if let Some(pos) = after_word_space(bytes, start, "last") {
        // The most recent one before the reference date.
        let (weekday, end) = match_word(bytes, pos, &WEEKDAYS)?;
        (days_until_weekday_this(current, weekday) - 7, end)
    } else {
        // Unlike "this tuesday", which can be today, a bare weekday always
        // advances: typing "monday" on a Monday means next Monday.
        let (weekday, end) = match_word(bytes, start, &WEEKDAYS)?;
        (days_until_weekday_after(current, weekday), end)
    };
    Some((add_days(reference, days)?, end))
}

/// Days from `current` forward to `target`, 0 when they are the same day.
fn days_until_weekday_this(current: Weekday, target: Weekday) -> i64 {
    let current_idx = current.to_monday_zero_offset() as i64;
    let target_idx = target.to_monday_zero_offset() as i64;
    (target_idx - current_idx + 7) % 7
}

/// Days from `current` forward to `target`, 7 when they are the same day.
fn days_until_weekday_after(current: Weekday, target: Weekday) -> i64 {
    match days_until_weekday_this(current, target) {
        0 => 7,
        days => days,
    }
}

fn days_until_weekday_next(
    current: Weekday,
    target: Weekday,
    policy: WeekdayDisambiguationPolicy,
) -> i64 {
    match policy {
        WeekdayDisambiguationPolicy::InclusiveNext => days_until_weekday_after(current, target),
        WeekdayDisambiguationPolicy::StrictNextWeek => {
            7 + target.to_monday_zero_offset() as i64 - current.to_monday_zero_offset() as i64
        }
    }
}

fn monday_offset(date: Date) -> i64 {
    date.weekday().to_monday_zero_offset() as i64
}

/// Resolves a period phrase against the reference date.
type PeriodResolver = fn(Date) -> Option<Date>;

const PERIOD_PHRASES: [(&str, PeriodResolver); 7] = [
    // Monday of next ISO week
    ("next week", |d| add_days(d, 7 - monday_offset(d))),
    // Monday of previous ISO week
    ("last week", |d| add_days(d, -(monday_offset(d) + 7))),
    // 1st of next month
    ("next month", |d| {
        d.first_of_month().checked_add(Span::new().months(1)).ok()
    }),
    // 1st of previous month
    ("last month", |d| {
        d.first_of_month().checked_add(Span::new().months(-1)).ok()
    }),
    // Friday of current ISO week
    ("end of week", |d| add_days(d, 4 - monday_offset(d))),
    // Last day of current month
    ("end of month", |d| {
        add_days(
            d.first_of_month().checked_add(Span::new().months(1)).ok()?,
            -1,
        )
    }),
    // January 1st of next year
    ("next year", |d| Date::new(d.year() + 1, 1, 1).ok()),
];

/// "next week", "last week", "next month", "last month", "end of week",
/// "end of month", "next year".
fn period_phrase(bytes: &[u8], start: usize, reference: Date) -> DateHit {
    let (resolve, end) = match_word(bytes, start, &PERIOD_PHRASES)?;
    Some((resolve(reference)?, end))
}

/// A count in digits or as a word ("two").
fn count(bytes: &[u8], start: usize) -> Option<(u16, usize)> {
    parse_number(bytes, start).or_else(|| match_word(bytes, start, &NUMBER_WORDS))
}

/// "in N days", "in N weeks", "in N months".
fn in_n_units(bytes: &[u8], start: usize, reference: Date) -> DateHit {
    let (n, num_end) = count(bytes, after_word_space(bytes, start, "in")?)?;
    let (unit, end) = match_word(bytes, after_space(bytes, num_end)?, &UNITS[..6])?;
    Some((advance(reference, unit, n)?, end))
}

/// A day of a named month, "May 25th" or "25 May": the month, the day, and the
/// end of the match.
fn month_and_day(bytes: &[u8], start: usize) -> Option<(i8, i8, usize)> {
    month_then_day(bytes, start).or_else(|| day_then_month(bytes, start))
}

/// "May 25", "may 25th".
fn month_then_day(bytes: &[u8], start: usize) -> Option<(i8, i8, usize)> {
    let (month, pos) = month_names()
        .find_map(|(name, month)| Some((month, after_word_space(bytes, start, name)?)))?;
    let (day, end) = day_number(bytes, pos)?;
    Some((month, day, end))
}

/// "25 May", "25th of May".
fn day_then_month(bytes: &[u8], start: usize) -> Option<(i8, i8, usize)> {
    let (day, day_end) = day_number(bytes, start)?;
    // "10-12 May" and "1.5 May" are more than a day.
    let stands_alone = start == 0
        || bytes[start - 1].is_ascii_whitespace()
        || matches!(bytes[start - 1], b'(' | b'"' | b'\'');
    // "10 to 12 May" starts on the 10th.
    let (before, before_start) = word_before(bytes, start);
    let ends_a_range = ["to", "and", "or", "through", "until"]
        .iter()
        .any(|word| before.eq_ignore_ascii_case(word))
        && word_before(bytes, before_start)
            .0
            .starts_with(|c: char| c.is_ascii_digit());
    if !stands_alone || ends_a_range {
        return None;
    }
    let pos = after_space(bytes, day_end)?;
    let month_start = after_word_space(bytes, pos, "of").unwrap_or(pos);
    let (month, end) = month_names()
        .find_map(|(name, month)| Some((month, word_at(bytes, month_start, name)?)))?;
    let (next, next_end) = word_after(bytes, end);
    // In "chapter 5 May 3" the month belongs to the second number.
    let has_later_day = next.parse::<u8>().is_ok() && bytes.get(next_end) != Some(&b':');
    // "The top 3 may change", "5 march in the parade".
    let is_verb = [&b"may"[..], b"march"].contains(&&bytes[month_start..end])
        && !next.is_empty()
        && !next.eq_ignore_ascii_case("at")
        && year_after(bytes, end).is_none();
    (!has_later_day && !is_verb).then_some((month, day, end))
}

/// A day of the month, "25" or "25th", and its end.
fn day_number(bytes: &[u8], start: usize) -> Option<(i8, usize)> {
    let (day, end) = parse_digits(bytes, start, 1, 2)?;
    let end = word_end(bytes, skip_ordinal_suffix(bytes, end))?;
    (1..=31).contains(&day).then_some((day as i8, end))
}

/// The four-digit year after a day and month ending at `pos`, and its end.
fn year_after(bytes: &[u8], pos: usize) -> Option<(i16, usize)> {
    let year_start = skip_comma(bytes, pos);
    if year_start == pos {
        return None;
    }
    let (year, end) = parse_digits(bytes, year_start, 4, 4)?;
    Some((year as i16, word_end(bytes, end)?))
}

/// "May 25, 2026", "25 May 2026", or without a year the next such day on or
/// after the reference date.
fn named_month_date(bytes: &[u8], start: usize, reference: Date) -> DateHit {
    let (month, day, end) = month_and_day(bytes, start)?;
    if let Some((year, year_end)) = year_after(bytes, end) {
        return Some((Date::new(year, month, day).ok()?, year_end));
    }
    let this_year = Date::new(reference.year(), month, day).ok()?;
    if this_year < reference {
        Some((Date::new(reference.year() + 1, month, day).ok()?, end))
    } else {
        Some((this_year, end))
    }
}

/// "YYYY<sep>MM<sep>DD" with fixed-width fields, e.g. "2026-02-16" or "20260216".
fn fixed_width_date(bytes: &[u8], start: usize, sep: &str) -> DateHit {
    let (year, year_end) = parse_digits(bytes, start, 4, 4)?;
    let (month, month_end) = parse_digits(bytes, after(bytes, year_end, sep)?, 2, 2)?;
    let (day, day_end) = parse_digits(bytes, after(bytes, month_end, sep)?, 2, 2)?;
    let end = word_end(bytes, day_end)?;
    Some((Date::new(year as i16, month as i8, day as i8).ok()?, end))
}

/// "M/D/YY", read as a year in the 2000s.
fn numeric_mdy(bytes: &[u8], start: usize) -> DateHit {
    let (month, month_end) = parse_digits(bytes, start, 1, 2)?;
    let (day, day_end) = parse_digits(bytes, after(bytes, month_end, "/")?, 1, 2)?;
    let (year, year_end) = parse_digits(bytes, after(bytes, day_end, "/")?, 2, 2)?;
    let end = word_end(bytes, year_end)?;
    Some((
        Date::new(2000 + year as i16, month as i8, day as i8).ok()?,
        end,
    ))
}

/// Extends `parsed` with a following "at <time>" ("at 6pm", ", at 9:30am",
/// "at noon", "at 14:00").
fn attach_trailing_time(bytes: &[u8], parsed: ParsedDate) -> ParsedDate {
    let Some((hour, minute, end)) = parse_trailing_time(bytes, parsed.span.1) else {
        return parsed;
    };
    ParsedDate {
        datetime: parsed.datetime.date().at(hour, minute, 0, 0),
        span: (parsed.span.0, end),
    }
}

/// The hour, minute, and match end of an "at <time>" phrase.
fn parse_trailing_time(bytes: &[u8], start_after_date: usize) -> Option<(i8, i8, usize)> {
    let start = after_word_space(bytes, skip_comma(bytes, start_after_date), "at")?;
    if let Some(end) = word_at(bytes, start, "noon") {
        return Some((12, 0, end));
    }

    let (hour, hour_end) = parse_digits(bytes, start, 1, 2)?;
    let (minute, pos) = match after(bytes, hour_end, ":") {
        Some(minute_start) => {
            let (minute, minute_end) = parse_digits(bytes, minute_start, 2, 2)?;
            if minute > 59 {
                return None;
            }
            (minute, minute_end)
        }
        None => (0, hour_end),
    };

    let meridiem = [("am", 0), ("pm", 12)];
    if let Some((offset, end)) = match_word(bytes, skip_whitespace(bytes, pos), &meridiem) {
        if hour == 0 || hour > 12 {
            return None;
        }
        return Some(((hour % 12 + offset) as i8, minute as i8, end));
    }

    // Without am/pm, a bare hour ("at 5") is not a time.
    if pos == hour_end || hour > 23 {
        return None;
    }
    Some((hour as i8, minute as i8, word_end(bytes, pos)?))
}

/// Ranks matches: the earliest start wins, then the longest.
fn span_rank((start, end): (usize, usize)) -> (usize, Reverse<usize>) {
    (start, Reverse(end))
}

/// Reads `min_len..=max_len` (`min_len >= 1`) ASCII digits at `start`,
/// stopping after `max_len`.
fn parse_digits(
    bytes: &[u8],
    start: usize,
    min_len: usize,
    max_len: usize,
) -> Option<(u32, usize)> {
    let digit_count = bytes
        .get(start..)?
        .iter()
        .take(max_len)
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digit_count < min_len {
        return None;
    }
    let end = start + digit_count;
    let value = std::str::from_utf8(&bytes[start..end]).ok()?.parse().ok()?;
    Some((value, end))
}

/// Reads a run of ASCII digits of any length at `start` as a `T`.
fn parse_number<T: FromStr>(bytes: &[u8], start: usize) -> Option<(T, usize)> {
    let digit_count = bytes
        .get(start..)?
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let end = start + digit_count;
    let value = std::str::from_utf8(&bytes[start..end]).ok()?.parse().ok()?;
    Some((value, end))
}

fn matches_ascii_insensitive(haystack: &[u8], start: usize, needle_lower_ascii: &[u8]) -> bool {
    if start + needle_lower_ascii.len() > haystack.len() {
        return false;
    }

    haystack[start..start + needle_lower_ascii.len()]
        .iter()
        .zip(needle_lower_ascii.iter())
        .all(|(input, expected)| input.to_ascii_lowercase() == *expected)
}

/// The position after `literal` (lowercase ASCII) when it appears at `start`.
fn after(bytes: &[u8], start: usize, literal: &str) -> Option<usize> {
    matches_ascii_insensitive(bytes, start, literal.as_bytes()).then_some(start + literal.len())
}

/// The position after a non-empty run of whitespace at `pos`.
fn after_space(bytes: &[u8], pos: usize) -> Option<usize> {
    bytes
        .get(pos)
        .is_some_and(u8::is_ascii_whitespace)
        .then(|| skip_whitespace(bytes, pos))
}

/// The position after `word` and the whitespace that must follow it.
fn after_word_space(bytes: &[u8], start: usize, word: &str) -> Option<usize> {
    after_space(bytes, after(bytes, start, word)?)
}

/// `end`, when it ends a word.
fn word_end(bytes: &[u8], end: usize) -> Option<usize> {
    has_right_boundary(bytes, end).then_some(end)
}

/// The end of `word` when it appears at `start` as a whole word.
fn word_at(bytes: &[u8], start: usize, word: &str) -> Option<usize> {
    word_end(bytes, after(bytes, start, word)?)
}

/// The value and end of the first `table` word found at `start` as a whole word.
fn match_word<T: Copy>(bytes: &[u8], start: usize, table: &[(&str, T)]) -> Option<(T, usize)> {
    table
        .iter()
        .find_map(|&(word, value)| Some((value, word_at(bytes, start, word)?)))
}

/// Skips an ordinal suffix ("st", "nd", "rd", "th") at `pos`, if present.
fn skip_ordinal_suffix(bytes: &[u8], pos: usize) -> usize {
    let has_suffix = bytes.get(pos..pos + 2).is_some_and(|suffix| {
        ["st", "nd", "rd", "th"]
            .iter()
            .any(|ordinal| suffix.eq_ignore_ascii_case(ordinal.as_bytes()))
    });
    if has_suffix {
        pos + 2
    } else {
        pos
    }
}

fn skip_whitespace(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    pos
}

/// Skips whitespace with at most one comma in it.
fn skip_comma(bytes: &[u8], pos: usize) -> usize {
    let pos = skip_whitespace(bytes, pos);
    match bytes.get(pos) {
        Some(b',') => skip_whitespace(bytes, pos + 1),
        _ => pos,
    }
}

/// The word that ends just before `pos`, with only whitespace between, and its
/// start; empty when there is none.
fn word_before(bytes: &[u8], pos: usize) -> (&str, usize) {
    let is_space = |at: usize| bytes[at].is_ascii_whitespace();
    let end = (0..pos)
        .rev()
        .find(|&at| !is_space(at))
        .map_or(0, |at| at + 1);
    let start = (0..end)
        .rev()
        .find(|&at| !is_word_byte(bytes[at]))
        .map_or(0, |at| at + 1);
    (ascii_word(&bytes[start..end]), start)
}

/// The word that starts just after `pos`, with only whitespace between, and its
/// end; empty when there is none.
fn word_after(bytes: &[u8], pos: usize) -> (&str, usize) {
    let start = skip_whitespace(bytes, pos);
    let length = bytes[start..]
        .iter()
        .take_while(|byte| is_word_byte(**byte))
        .count();
    let end = start + length;
    (ascii_word(&bytes[start..end]), end)
}

fn ascii_word(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).expect("word bytes are ASCII")
}

/// Positions where a word can start.
fn word_starts(bytes: &[u8]) -> impl Iterator<Item = usize> + '_ {
    (0..bytes.len()).filter(|&start| has_left_boundary(bytes, start))
}

fn has_left_boundary(bytes: &[u8], start: usize) -> bool {
    start == 0 || !is_word_byte(bytes[start - 1])
}

fn has_right_boundary(bytes: &[u8], end: usize) -> bool {
    end == bytes.len() || !is_word_byte(bytes[end])
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn at_midnight(date: Date) -> DateTime {
    date.at(0, 0, 0, 0)
}

fn add_days(date: Date, days: i64) -> Option<Date> {
    date.checked_add(Span::new().days(days)).ok()
}

/// Advances `date` by `n` units of `frequency`.
pub(crate) fn advance(date: Date, frequency: RecurrenceFrequency, n: u16) -> Option<Date> {
    let span = match frequency {
        RecurrenceFrequency::Daily => Span::new().days(i64::from(n)),
        RecurrenceFrequency::Weekly => Span::new().weeks(i64::from(n)),
        RecurrenceFrequency::Monthly => Span::new().months(i32::from(n)),
        RecurrenceFrequency::Yearly => Span::new().years(i32::from(n)),
    };
    date.checked_add(span).ok()
}

// ---------------------------------------------------------------------------
// Recurrence-aware parsing
// ---------------------------------------------------------------------------

/// Result of parsing a date expression that may be a one-time date or a
/// recurring pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DateParseResult {
    OneTime(ParsedDate),
    Recurring {
        first_date: ParsedDate,
        rule: RecurrenceRule,
    },
}

impl BasicDateParser {
    /// Parse `text` and detect recurrence patterns ("every Monday", "daily",
    /// "monthly on the 15th") in addition to one-time dates.
    ///
    /// Recurrence scanners run first; if none match, falls back to the standard
    /// `DateParser::parse` wrapped in `OneTime`.
    pub fn parse_with_recurrence(
        &self,
        text: &str,
        reference_date: Date,
    ) -> Option<DateParseResult> {
        self.parse_recurring(text, reference_date, true)
    }

    /// Like `parse_with_recurrence`, for a date phrase inside an item's title.
    /// A bare "daily" or "weekly" is no repeat there: it usually describes the
    /// item ("Weekly report").
    pub fn parse_title(&self, title: &str, reference_date: Date) -> Option<DateParseResult> {
        self.parse_recurring(title, reference_date, false)
    }

    fn parse_recurring(
        &self,
        text: &str,
        reference_date: Date,
        frequency_words: bool,
    ) -> Option<DateParseResult> {
        let bytes = text.as_bytes();
        if let Some((first_date, rule)) = scan_recurrence(bytes, reference_date, frequency_words) {
            return Some(DateParseResult::Recurring { first_date, rule });
        }
        // "every month on the last Friday" is a repeat this parser does not
        // know, not a date.
        if word_starts(bytes).any(|start| every_units(bytes, start).is_some()) {
            return None;
        }
        self.parse(text, reference_date)
            .map(DateParseResult::OneTime)
    }
}

/// Reads what was typed as an item's date: an ISO date or date and time, or a
/// phrase, with the repeat that the phrase names.
pub fn parse_when(input: &str, reference_date: Date) -> Option<(DateTime, Option<RecurrenceRule>)> {
    let input = input.trim();
    // A date alone also parses, as its midnight.
    if let Ok(datetime) = input.replace(' ', "T").parse() {
        return Some((datetime, None));
    }
    match BasicDateParser::default().parse_with_recurrence(input, reference_date)? {
        DateParseResult::OneTime(parsed) => Some((parsed.datetime, None)),
        DateParseResult::Recurring { first_date, rule } => Some((first_date.datetime, Some(rule))),
    }
}

/// A recognized recurrence: its first date, the end of the match, and the rule.
type RecurrenceHit = Option<(Date, usize, RecurrenceRule)>;

/// Scan for recurrence patterns, ranked like one-time dates. A trailing time
/// ("at 6pm") and a "starting <date>" anchor adjust the first date.
fn scan_recurrence(
    bytes: &[u8],
    reference_date: Date,
    frequency_words: bool,
) -> Option<(ParsedDate, RecurrenceRule)> {
    let mut hits = Vec::new();
    for start in word_starts(bytes) {
        let at_start: [RecurrenceHit; 7] = [
            every_weekday(bytes, start, reference_date),
            every_business_day(bytes, start, reference_date),
            every_n_units(bytes, start, reference_date),
            every_month_on_day(bytes, start, reference_date),
            ordinal_of_every_month(bytes, start, reference_date),
            every_month_date(bytes, start, reference_date),
            frequency_words
                .then(|| frequency_word(bytes, start, reference_date))
                .flatten(),
        ];
        hits.extend(at_start.into_iter().flatten().map(|(date, end, rule)| {
            let first_date = ParsedDate {
                datetime: at_midnight(date),
                span: (start, end),
            };
            (first_date, rule)
        }));
    }
    let (first_date, rule) = hits
        .into_iter()
        .min_by_key(|(first_date, _)| span_rank(first_date.span))?;
    let first_date = attach_trailing_time(bytes, first_date);
    let first_date = attach_starting_anchor(bytes, first_date, &rule, reference_date);
    Some((first_date, rule))
}

/// Check for "starting <date>" after the recurrence span and override first_date.
fn attach_starting_anchor(
    bytes: &[u8],
    parsed: ParsedDate,
    rule: &RecurrenceRule,
    reference_date: Date,
) -> ParsedDate {
    let Some(pos) = after(bytes, skip_whitespace(bytes, parsed.span.1), "starting ") else {
        return parsed;
    };
    let pos = skip_whitespace(bytes, pos);

    // Parse the anchor date using the standard one-time parser.
    let Some(anchor_parsed) = std::str::from_utf8(&bytes[pos..])
        .ok()
        .and_then(|rest| BasicDateParser::default().parse(rest, reference_date))
    else {
        return parsed;
    };
    let anchor_date = anchor_parsed.datetime.date();

    // For weekly rules with a specific weekday, find the first occurrence
    // of that weekday on or after the anchor date.
    let first_date = match (rule.frequency, rule.weekday) {
        (RecurrenceFrequency::Weekly, Some(weekday)) => {
            let days_ahead =
                days_until_weekday_this(anchor_date.weekday(), weekday_from_u8(weekday));
            add_days(anchor_date, days_ahead).unwrap_or(anchor_date)
        }
        _ => anchor_date,
    };

    // Preserve time from the original parsed result (e.g., "at 6pm" was already attached).
    let datetime = first_date.at(
        parsed.datetime.hour(),
        parsed.datetime.minute(),
        parsed.datetime.second(),
        0,
    );
    ParsedDate {
        datetime,
        span: (parsed.span.0, pos + anchor_parsed.span.1),
    }
}

/// A rule with only frequency and interval set.
fn rule(frequency: RecurrenceFrequency, interval: u16) -> RecurrenceRule {
    RecurrenceRule {
        frequency,
        interval,
        weekday: None,
        day_of_month: None,
        month: None,
        weekdays_only: None,
    }
}

/// The position after "every " or "each " at `start`.
fn after_every(bytes: &[u8], start: usize) -> Option<usize> {
    after(bytes, start, "every ").or_else(|| after(bytes, start, "each "))
}

/// "every Monday", "every other tuesday", "every 2 weeks on friday", "weekly on
/// friday"
fn every_weekday(bytes: &[u8], start: usize, reference: Date) -> RecurrenceHit {
    let weeks = match every_units(bytes, start) {
        Some((RecurrenceFrequency::Weekly, n, end)) => Some((n, end)),
        _ => word_at(bytes, start, "weekly").map(|end| (1, end)),
    };
    let (interval, pos) = if let Some((n, end)) = weeks {
        (n, after_word_space(bytes, after_space(bytes, end)?, "on")?)
    } else {
        let pos = after_every(bytes, start)?;
        after(bytes, pos, "other ").map_or((1, pos), |pos| (2, pos))
    };
    let (weekday, end) = match_word(bytes, pos, &WEEKDAYS)?;
    let first = add_days(
        reference,
        days_until_weekday_after(reference.weekday(), weekday),
    )?;
    let rule = RecurrenceRule {
        weekday: Some(weekday_to_u8(weekday)),
        ..rule(RecurrenceFrequency::Weekly, interval)
    };
    Some((first, end, rule))
}

/// "every weekday", "every business day"
fn every_business_day(bytes: &[u8], start: usize, reference: Date) -> RecurrenceHit {
    let pos = after_every(bytes, start)?;
    let end = word_at(bytes, pos, "weekday").or_else(|| word_at(bytes, pos, "business day"))?;
    // first_date: next weekday (Mon–Fri) from reference_date
    let mut first = add_days(reference, 1).expect("day advance overflow");
    while matches!(first.weekday(), Weekday::Saturday | Weekday::Sunday) {
        first = add_days(first, 1).unwrap();
    }
    let rule = RecurrenceRule {
        weekdays_only: Some(true),
        ..rule(RecurrenceFrequency::Daily, 1)
    };
    Some((first, end, rule))
}

/// "every day", "every other week", "every 3 months", "every two years": the
/// unit, how many, and the end of the match.
fn every_units(bytes: &[u8], start: usize) -> Option<(RecurrenceFrequency, u16, usize)> {
    let pos = after_every(bytes, start)?;
    let counted = count(bytes, pos).or_else(|| Some((2, word_at(bytes, pos, "other")?)));
    let (n, pos) = match counted {
        Some((n, end)) => (n, after_space(bytes, end)?),
        None => (1, pos),
    };
    let (frequency, end) = match_word(bytes, pos, &UNITS)?;
    (n > 0).then_some((frequency, n, end))
}

/// A repeat of [`every_units`], unless the next words narrow it down to a day
/// ("every month on the last Friday", "every year in June").
fn every_n_units(bytes: &[u8], start: usize, reference: Date) -> RecurrenceHit {
    let (frequency, n, end) = every_units(bytes, start)?;
    let (next, _) = word_after(bytes, end);
    let narrowed = ["on", "in", "the", "first", "last", "except"]
        .into_iter()
        .chain(WEEKDAYS.map(|(name, _)| name))
        .any(|word| next.eq_ignore_ascii_case(word));
    if narrowed {
        return None;
    }
    Some((advance(reference, frequency, n)?, end, rule(frequency, n)))
}

/// "every month on the 15th", "monthly on the 1st"
fn every_month_on_day(bytes: &[u8], start: usize, reference: Date) -> RecurrenceHit {
    let pos = after_every(bytes, start)
        .and_then(|pos| after(bytes, pos, "month on the "))
        .or_else(|| after(bytes, start, "monthly on the "))?;
    let (day, num_end) = parse_number::<u8>(bytes, pos)?;
    if !(1..=31).contains(&day) {
        return None;
    }
    let end = word_end(bytes, skip_ordinal_suffix(bytes, num_end))?;
    monthly_on_day(reference, day, end)
}

/// "1st of every month", "13th of each month"
fn ordinal_of_every_month(bytes: &[u8], start: usize, reference: Date) -> RecurrenceHit {
    let (day, day_end) = parse_digits(bytes, start, 1, 2)?;
    if day == 0 || day > 31 {
        return None;
    }
    let pos = skip_whitespace(bytes, skip_ordinal_suffix(bytes, day_end));
    let pos = skip_whitespace(bytes, after(bytes, pos, "of ")?);
    let end = word_at(bytes, after_every(bytes, pos)?, "month")?;
    monthly_on_day(reference, day as u8, end)
}

/// A monthly rule on `day`, first falling on the next such day after the
/// reference date (clamped to the month's length).
fn monthly_on_day(reference: Date, day: u8, end: usize) -> RecurrenceHit {
    let base = if reference.day() as u8 >= day {
        // Already past this day in the current month, go to next
        reference.checked_add(Span::new().months(1)).ok()?
    } else {
        reference
    };
    let max_day = days_in_month(i32::from(base.year()), base.month() as u8);
    let first = Date::new(base.year(), base.month(), day.min(max_day) as i8).ok()?;
    let rule = RecurrenceRule {
        day_of_month: Some(day),
        ..rule(RecurrenceFrequency::Monthly, 1)
    };
    Some((first, end, rule))
}

/// "every january 1", "every march 15th", "every 15 march"
fn every_month_date(bytes: &[u8], start: usize, reference: Date) -> RecurrenceHit {
    let (month, day, end) = month_and_day(bytes, after_every(bytes, start)?)?;
    let (month, day) = (month as u8, day as u8);
    // This year if not yet past, else next year; the day is clamped to the month.
    let in_year = |year: i16| {
        let max_day = days_in_month(i32::from(year), month);
        Date::new(year, month as i8, day.min(max_day) as i8).ok()
    };
    let this_year = in_year(reference.year())?;
    let first = if this_year > reference {
        this_year
    } else {
        in_year(reference.year() + 1)?
    };
    let rule = RecurrenceRule {
        day_of_month: Some(day),
        month: Some(month),
        ..rule(RecurrenceFrequency::Yearly, 1)
    };
    Some((first, end, rule))
}

const FREQUENCY_WORDS: [(&str, RecurrenceFrequency, u16); 8] = [
    ("daily", RecurrenceFrequency::Daily, 1),
    ("weekly", RecurrenceFrequency::Weekly, 1),
    ("monthly", RecurrenceFrequency::Monthly, 1),
    ("yearly", RecurrenceFrequency::Yearly, 1),
    ("annually", RecurrenceFrequency::Yearly, 1),
    ("biweekly", RecurrenceFrequency::Weekly, 2),
    ("bimonthly", RecurrenceFrequency::Monthly, 2),
    ("quarterly", RecurrenceFrequency::Monthly, 3),
];

/// "daily", "weekly", "monthly", "yearly", "quarterly", "biweekly", "bimonthly"
fn frequency_word(bytes: &[u8], start: usize, reference: Date) -> RecurrenceHit {
    let &(word, frequency, interval) = FREQUENCY_WORDS
        .iter()
        .find(|(word, ..)| matches_ascii_insensitive(bytes, start, word.as_bytes()))?;
    let end = start + word.len();
    // "monthly on the Nth" is handled by every_month_on_day; skip if followed by " on "
    if frequency == RecurrenceFrequency::Monthly && matches_ascii_insensitive(bytes, end, b" on ") {
        return None;
    }
    let end = word_end(bytes, end)?;
    if word == "quarterly" {
        // Snap to next quarter boundary: Jan 1, Apr 1, Jul 1, Oct 1.
        let next_quarter = (reference.month() - 1) / 3 * 3 + 4; // 4, 7, 10, or 13
        let first = if next_quarter > 12 {
            Date::new(reference.year() + 1, 1, 1)
        } else {
            Date::new(reference.year(), next_quarter, 1)
        };
        let rule = RecurrenceRule {
            day_of_month: Some(1),
            ..rule(frequency, interval)
        };
        return Some((first.ok()?, end, rule));
    }
    Some((
        advance(reference, frequency, interval)?,
        end,
        rule(frequency, interval),
    ))
}

#[cfg(test)]
mod tests {
    use super::{BasicDateParser, DateParser, WeekdayDisambiguationPolicy};
    use jiff::civil::{Date, DateTime};

    fn date(y: i16, m: i8, d: i8) -> Date {
        Date::new(y, m, d).expect("valid date")
    }

    fn datetime(y: i16, m: i8, d: i8, h: i8, min: i8) -> DateTime {
        date(y, m, d).at(h, min, 0, 0)
    }

    fn parser_with_policy(policy: WeekdayDisambiguationPolicy) -> BasicDateParser {
        BasicDateParser::with_weekday_policy(policy)
    }

    #[test]
    fn format_human_datetime_elides_midnight() {
        assert_eq!(
            super::format_human_datetime(datetime(2026, 6, 13, 0, 0)),
            "2026-06-13"
        );
        assert_eq!(
            super::format_human_datetime(datetime(2026, 6, 13, 15, 30)),
            "2026-06-13 15:30"
        );
    }

    #[test]
    fn format_human_timestamp_renders_relative_suffix() {
        let now: jiff::Timestamp = "2026-06-09T12:00:00Z".parse().expect("now");
        let month_ago: jiff::Timestamp = "2026-05-09T11:00:00Z".parse().expect("ts");
        let rendered = super::format_human_timestamp(month_ago, now);
        assert!(
            rendered.contains("(31 days ago)"),
            "expected relative suffix: {rendered}"
        );
        assert!(
            !rendered.contains('T') && !rendered.contains('Z'),
            "no machine separators: {rendered}"
        );

        let today: jiff::Timestamp = "2026-06-09T08:00:00Z".parse().expect("ts");
        assert!(
            super::format_human_timestamp(today, now).contains("(today)"),
            "same-day timestamps read as today"
        );
    }

    #[test]
    fn month_name_full_date_parses_with_exact_span() {
        let parser = BasicDateParser::default();
        let text = "meet May 25, 2026";

        let parsed = parser
            .parse(text, date(2026, 2, 16))
            .expect("expected parse");

        let expected = "May 25, 2026";
        let start = text
            .find(expected)
            .expect("expected substring in test text");
        let end = start + expected.len();

        assert_eq!(parsed.datetime, datetime(2026, 5, 25, 0, 0));
        assert_eq!(parsed.span, (start, end));
        assert_eq!(&text[parsed.span.0..parsed.span.1], expected);
    }

    #[test]
    fn iso_dashed_date_parses() {
        let parser = BasicDateParser::default();
        let text = "deadline 2026-05-25";

        let parsed = parser
            .parse(text, date(2026, 2, 16))
            .expect("expected parse");

        assert_eq!(parsed.datetime, datetime(2026, 5, 25, 0, 0));
        assert_eq!(&text[parsed.span.0..parsed.span.1], "2026-05-25");
    }

    #[test]
    fn iso_compact_date_parses() {
        let parser = BasicDateParser::default();
        let text = "deadline 20260525";

        let parsed = parser
            .parse(text, date(2026, 2, 16))
            .expect("expected parse");

        assert_eq!(parsed.datetime, datetime(2026, 5, 25, 0, 0));
        assert_eq!(&text[parsed.span.0..parsed.span.1], "20260525");
    }

    #[test]
    fn numeric_mdy_with_two_digit_year_parses() {
        let parser = BasicDateParser::default();
        let text = "ship by 12/5/26";

        let parsed = parser
            .parse(text, date(2026, 2, 16))
            .expect("expected parse");

        assert_eq!(parsed.datetime, datetime(2026, 12, 5, 0, 0));
        assert_eq!(&text[parsed.span.0..parsed.span.1], "12/5/26");
    }

    #[test]
    fn month_day_without_year_stays_in_reference_year_when_not_past() {
        let parser = BasicDateParser::default();

        let parsed = parser
            .parse("December 5", date(2026, 2, 16))
            .expect("expected parse");

        assert_eq!(parsed.datetime, datetime(2026, 12, 5, 0, 0));
    }

    #[test]
    fn month_day_without_year_rolls_forward_if_past() {
        let parser = BasicDateParser::default();

        let parsed = parser
            .parse("December 5", date(2026, 12, 10))
            .expect("expected parse");

        assert_eq!(parsed.datetime, datetime(2027, 12, 5, 0, 0));
    }

    #[test]
    fn invalid_date_is_rejected() {
        let parser = BasicDateParser::default();

        assert_eq!(parser.parse("2026-02-30", date(2026, 2, 16)), None);
    }

    #[test]
    fn today_parses_with_exact_span() {
        let parser = BasicDateParser::default();
        let text = "do this today please";

        let parsed = parser
            .parse(text, date(2026, 2, 16))
            .expect("expected parse");

        assert_eq!(parsed.datetime, datetime(2026, 2, 16, 0, 0));
        assert_eq!(&text[parsed.span.0..parsed.span.1], "today");
    }

    #[test]
    fn tomorrow_and_yesterday_parse_relative_to_reference_date() {
        let parser = BasicDateParser::default();

        let tomorrow = parser
            .parse("tomorrow", date(2026, 2, 16))
            .expect("expected parse");
        let yesterday = parser
            .parse("yesterday", date(2026, 2, 16))
            .expect("expected parse");

        assert_eq!(tomorrow.datetime, datetime(2026, 2, 17, 0, 0));
        assert_eq!(yesterday.datetime, datetime(2026, 2, 15, 0, 0));
    }

    #[test]
    fn default_weekday_disambiguation_policy_is_strict_next_week() {
        assert_eq!(
            BasicDateParser::default().weekday_policy(),
            WeekdayDisambiguationPolicy::StrictNextWeek
        );
    }

    #[test]
    fn this_and_next_tuesday_behavior_is_pinned_per_mode() {
        let reference = date(2026, 2, 16); // Monday
        let strict = parser_with_policy(WeekdayDisambiguationPolicy::StrictNextWeek);
        let inclusive = parser_with_policy(WeekdayDisambiguationPolicy::InclusiveNext);

        let strict_this = strict
            .parse("this Tuesday", reference)
            .expect("expected strict this parse");
        let strict_next = strict
            .parse("next Tuesday", reference)
            .expect("expected strict next parse");
        let inclusive_this = inclusive
            .parse("this Tuesday", reference)
            .expect("expected inclusive this parse");
        let inclusive_next = inclusive
            .parse("next Tuesday", reference)
            .expect("expected inclusive next parse");

        assert_eq!(strict_this.datetime, datetime(2026, 2, 17, 0, 0));
        assert_eq!(strict_next.datetime, datetime(2026, 2, 24, 0, 0));
        assert_eq!(inclusive_this.datetime, datetime(2026, 2, 17, 0, 0));
        assert_eq!(inclusive_next.datetime, datetime(2026, 2, 17, 0, 0));
    }

    #[test]
    fn weekday_disambiguation_modes_are_deterministic_for_all_weekdays() {
        let reference = date(2026, 2, 16); // Monday
        let strict = parser_with_policy(WeekdayDisambiguationPolicy::StrictNextWeek);
        let inclusive = parser_with_policy(WeekdayDisambiguationPolicy::InclusiveNext);

        struct Case {
            weekday: &'static str,
            this_expected: DateTime,
            strict_next_expected: DateTime,
            inclusive_next_expected: DateTime,
        }

        let cases = [
            Case {
                weekday: "Monday",
                this_expected: datetime(2026, 2, 16, 0, 0),
                strict_next_expected: datetime(2026, 2, 23, 0, 0),
                inclusive_next_expected: datetime(2026, 2, 23, 0, 0),
            },
            Case {
                weekday: "Tuesday",
                this_expected: datetime(2026, 2, 17, 0, 0),
                strict_next_expected: datetime(2026, 2, 24, 0, 0),
                inclusive_next_expected: datetime(2026, 2, 17, 0, 0),
            },
            Case {
                weekday: "Wednesday",
                this_expected: datetime(2026, 2, 18, 0, 0),
                strict_next_expected: datetime(2026, 2, 25, 0, 0),
                inclusive_next_expected: datetime(2026, 2, 18, 0, 0),
            },
            Case {
                weekday: "Thursday",
                this_expected: datetime(2026, 2, 19, 0, 0),
                strict_next_expected: datetime(2026, 2, 26, 0, 0),
                inclusive_next_expected: datetime(2026, 2, 19, 0, 0),
            },
            Case {
                weekday: "Friday",
                this_expected: datetime(2026, 2, 20, 0, 0),
                strict_next_expected: datetime(2026, 2, 27, 0, 0),
                inclusive_next_expected: datetime(2026, 2, 20, 0, 0),
            },
            Case {
                weekday: "Saturday",
                this_expected: datetime(2026, 2, 21, 0, 0),
                strict_next_expected: datetime(2026, 2, 28, 0, 0),
                inclusive_next_expected: datetime(2026, 2, 21, 0, 0),
            },
            Case {
                weekday: "Sunday",
                this_expected: datetime(2026, 2, 22, 0, 0),
                strict_next_expected: datetime(2026, 3, 1, 0, 0),
                inclusive_next_expected: datetime(2026, 2, 22, 0, 0),
            },
        ];

        for case in cases {
            let this_phrase = format!("this {}", case.weekday);
            let next_phrase = format!("next {}", case.weekday);

            let strict_this = strict
                .parse(&this_phrase, reference)
                .expect("expected strict this parse");
            let strict_next = strict
                .parse(&next_phrase, reference)
                .expect("expected strict next parse");
            let inclusive_this = inclusive
                .parse(&this_phrase, reference)
                .expect("expected inclusive this parse");
            let inclusive_next = inclusive
                .parse(&next_phrase, reference)
                .expect("expected inclusive next parse");

            assert_eq!(
                strict_this.datetime, case.this_expected,
                "strict this failed"
            );
            assert_eq!(
                strict_next.datetime, case.strict_next_expected,
                "strict next failed"
            );
            assert_eq!(
                inclusive_this.datetime, case.this_expected,
                "inclusive this failed"
            );
            assert_eq!(
                inclusive_next.datetime, case.inclusive_next_expected,
                "inclusive next failed"
            );
        }
    }

    #[test]
    fn relative_weekday_parsing_is_case_insensitive() {
        let parser = BasicDateParser::default();

        let parsed = parser
            .parse("NEXT tuesday", date(2026, 2, 16))
            .expect("expected parse");

        assert_eq!(parsed.datetime, datetime(2026, 2, 24, 0, 0));
    }

    #[test]
    fn relative_phrase_boundaries_prevent_false_positives() {
        let parser = BasicDateParser::default();

        assert_eq!(parser.parse("todayish", date(2026, 2, 16)), None);
        // "annext tuesday" — "annext" is not "next", but bare "tuesday" is valid.
        let parsed = parser
            .parse("annext tuesday", date(2026, 2, 16))
            .expect("bare weekday should match");
        assert_eq!(&"annext tuesday"[parsed.span.0..parsed.span.1], "tuesday");
    }

    #[test]
    fn compound_with_12_hour_time_parses() {
        let parser = BasicDateParser::default();
        let text = "next Tuesday at 3pm";

        let parsed = parser
            .parse(text, date(2026, 2, 18))
            .expect("expected parse");

        assert_eq!(parsed.datetime, datetime(2026, 2, 24, 15, 0));
        assert_eq!(parsed.span, (0, text.len()));
        assert_eq!(&text[parsed.span.0..parsed.span.1], text);
    }

    #[test]
    fn compound_with_24_hour_time_parses() {
        let parser = BasicDateParser::default();
        let text = "meet May 25, 2026 at 15:00";

        let parsed = parser
            .parse(text, date(2026, 2, 16))
            .expect("expected parse");

        assert_eq!(parsed.datetime, datetime(2026, 5, 25, 15, 0));
        assert_eq!(&text[parsed.span.0..parsed.span.1], "May 25, 2026 at 15:00");
    }

    #[test]
    fn compound_with_noon_parses() {
        let parser = BasicDateParser::default();
        let text = "today at noon";

        let parsed = parser
            .parse(text, date(2026, 2, 16))
            .expect("expected parse");

        assert_eq!(parsed.datetime, datetime(2026, 2, 16, 12, 0));
        assert_eq!(parsed.span, (0, text.len()));
    }

    #[test]
    fn invalid_compound_time_falls_back_to_date_only() {
        let parser = BasicDateParser::default();

        let parsed = parser
            .parse("today at 25:00", date(2026, 2, 16))
            .expect("expected parse");

        assert_eq!(parsed.datetime, datetime(2026, 2, 16, 0, 0));
        assert_eq!(parsed.span, (0, 5));
    }

    #[test]
    fn compound_time_parsing_is_case_insensitive() {
        let parser = BasicDateParser::default();

        let pm = parser
            .parse("today AT 3PM", date(2026, 2, 16))
            .expect("expected parse");
        let noon = parser
            .parse("today at NOON", date(2026, 2, 16))
            .expect("expected parse");

        assert_eq!(pm.datetime, datetime(2026, 2, 16, 15, 0));
        assert_eq!(noon.datetime, datetime(2026, 2, 16, 12, 0));
    }

    #[test]
    fn time_only_phrases_are_still_out_of_scope() {
        let parser = BasicDateParser::default();

        assert_eq!(parser.parse("at 3pm", date(2026, 2, 16)), None);
        assert_eq!(parser.parse("at 15:00", date(2026, 2, 16)), None);
        assert_eq!(parser.parse("at noon", date(2026, 2, 16)), None);
    }

    #[test]
    fn non_date_text_does_not_false_positive() {
        let parser = BasicDateParser::default();

        assert_eq!(parser.parse("May I ask", date(2026, 2, 16)), None);
    }

    // ── Year-boundary edge cases ───────────────────────────────────────────────

    #[test]
    fn yesterday_on_jan_1_wraps_to_previous_year() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("yesterday", date(2026, 1, 1))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2025, 12, 31, 0, 0));
    }

    #[test]
    fn tomorrow_on_dec_31_wraps_to_next_year() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("tomorrow", date(2025, 12, 31))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 1, 1, 0, 0));
    }

    #[test]
    fn this_weekday_crossing_year_boundary() {
        // 2026-12-28 is a Monday; "this Sunday" is 6 days later = 2027-01-03.
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("this Sunday", date(2026, 12, 28))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2027, 1, 3, 0, 0));
    }

    #[test]
    fn next_weekday_crossing_year_boundary_strict() {
        // 2026-12-28 is a Monday; "next Sunday" (StrictNextWeek) is 13 days
        // later = 2027-01-10.
        let parser = parser_with_policy(WeekdayDisambiguationPolicy::StrictNextWeek);
        let parsed = parser
            .parse("next Sunday", date(2026, 12, 28))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2027, 1, 10, 0, 0));
    }

    // ── Leap-year edge cases ───────────────────────────────────────────────────

    #[test]
    fn feb_29_parses_on_leap_year() {
        // 2024 is a leap year; Feb 29 should be accepted.
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("February 29", date(2024, 1, 1))
            .expect("expected parse on leap year");
        assert_eq!(parsed.datetime, datetime(2024, 2, 29, 0, 0));
    }

    #[test]
    fn feb_29_on_non_leap_year_is_rejected() {
        // 2026 is not a leap year; Feb 29 2026 is not a valid date.
        let parser = BasicDateParser::default();
        assert_eq!(
            parser.parse("February 29", date(2026, 1, 1)),
            None,
            "Feb 29 should not parse in a non-leap year"
        );
    }

    #[test]
    fn feb_29_rolls_forward_past_reference_date_returns_none_when_next_year_is_not_leap() {
        // Reference is 2024-03-01, which is after Feb 29 2024.
        // resolve_month_day_without_year only tries this_year + 1 (= 2025),
        // which is not a leap year, so Feb 29 is invalid → None.
        let parser = BasicDateParser::default();
        assert_eq!(
            parser.parse("February 29", date(2024, 3, 1)),
            None,
            "when next year is not a leap year, Feb 29 roll-forward should return None"
        );
    }

    // ── Relative period phrases ──────────────────────────────────────────────

    #[test]
    fn next_week_resolves_to_monday_of_following_week() {
        let parser = BasicDateParser::default();
        // 2026-02-18 is a Wednesday
        let parsed = parser
            .parse("next week", date(2026, 2, 18))
            .expect("expected parse");
        // Monday of next week = 2026-02-23
        assert_eq!(parsed.datetime, datetime(2026, 2, 23, 0, 0));
    }

    #[test]
    fn next_week_from_sunday_resolves_to_next_monday() {
        let parser = BasicDateParser::default();
        // 2026-02-22 is a Sunday
        let parsed = parser
            .parse("next week", date(2026, 2, 22))
            .expect("expected parse");
        // Monday of next week = 2026-02-23
        assert_eq!(parsed.datetime, datetime(2026, 2, 23, 0, 0));
    }

    #[test]
    fn last_week_resolves_to_monday_of_previous_week() {
        let parser = BasicDateParser::default();
        // 2026-02-18 is a Wednesday
        let parsed = parser
            .parse("last week", date(2026, 2, 18))
            .expect("expected parse");
        // Monday of previous week = 2026-02-09
        assert_eq!(parsed.datetime, datetime(2026, 2, 9, 0, 0));
    }

    #[test]
    fn next_month_resolves_to_first_of_following_month() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("next month", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 3, 1, 0, 0));
    }

    #[test]
    fn next_month_from_december_wraps_to_january() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("next month", date(2026, 12, 15))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2027, 1, 1, 0, 0));
    }

    #[test]
    fn last_month_resolves_to_first_of_previous_month() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("last month", date(2026, 3, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 1, 0, 0));
    }

    #[test]
    fn last_month_from_january_wraps_to_december() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("last month", date(2026, 1, 15))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2025, 12, 1, 0, 0));
    }

    #[test]
    fn end_of_week_resolves_to_friday() {
        let parser = BasicDateParser::default();
        // 2026-02-18 is a Wednesday
        let parsed = parser
            .parse("end of week", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 20, 0, 0));
    }

    #[test]
    fn end_of_week_on_friday_returns_same_day() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("end of week", date(2026, 2, 20))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 20, 0, 0));
    }

    #[test]
    fn end_of_week_on_saturday_returns_previous_friday() {
        let parser = BasicDateParser::default();
        // 2026-02-21 is Saturday; end of (work) week = Friday = 2026-02-20
        let parsed = parser
            .parse("end of week", date(2026, 2, 21))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 20, 0, 0));
    }

    #[test]
    fn end_of_month_resolves_to_last_day() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("end of month", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 28, 0, 0));
    }

    #[test]
    fn end_of_month_in_leap_year_february() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("end of month", date(2024, 2, 10))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2024, 2, 29, 0, 0));
    }

    #[test]
    fn end_of_month_in_december() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("end of month", date(2026, 12, 5))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 12, 31, 0, 0));
    }

    // ── "in N <unit>" phrases ────────────────────────────────────────────────

    #[test]
    fn in_3_days_resolves() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("in 3 days", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 21, 0, 0));
    }

    #[test]
    fn in_1_day_singular() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("in 1 day", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 19, 0, 0));
    }

    #[test]
    fn in_2_weeks_resolves() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("in 2 weeks", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 3, 4, 0, 0));
    }

    #[test]
    fn in_1_week_singular() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("in 1 week", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 25, 0, 0));
    }

    #[test]
    fn in_3_months_resolves() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("in 3 months", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 5, 18, 0, 0));
    }

    #[test]
    fn in_1_month_singular() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("in 1 month", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 3, 18, 0, 0));
    }

    #[test]
    fn in_n_days_crossing_year_boundary() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("in 5 days", date(2026, 12, 29))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2027, 1, 3, 0, 0));
    }

    #[test]
    fn in_n_phrases_are_case_insensitive() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("IN 3 DAYS", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 21, 0, 0));
    }

    #[test]
    fn relative_period_phrases_are_case_insensitive() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("NEXT WEEK", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 23, 0, 0));
    }

    #[test]
    fn relative_period_phrases_support_trailing_time() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("next week at 9am", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 23, 9, 0));
    }

    #[test]
    fn in_n_phrases_support_trailing_time() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("in 3 days at 2pm", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 21, 14, 0));
    }

    #[test]
    fn relative_period_boundary_prevents_false_positives() {
        let parser = BasicDateParser::default();
        assert_eq!(parser.parse("nextweek", date(2026, 2, 18)), None);
        assert_eq!(parser.parse("lastmonthly", date(2026, 2, 18)), None);
    }

    #[test]
    fn in_n_boundary_prevents_false_positives() {
        let parser = BasicDateParser::default();
        assert_eq!(parser.parse("sin 3 days", date(2026, 2, 18)), None);
    }

    // ── Bare weekday (no prefix) ─────────────────────────────────────────────

    #[test]
    fn bare_weekday_resolves_like_this_weekday() {
        let parser = BasicDateParser::default();
        // 2026-02-18 is a Wednesday
        let parsed = parser
            .parse("friday", date(2026, 2, 18))
            .expect("expected parse");
        // "this friday" from Wednesday = 2 days later
        assert_eq!(parsed.datetime, datetime(2026, 2, 20, 0, 0));
    }

    #[test]
    fn bare_weekday_same_day_advances_one_week() {
        let parser = BasicDateParser::default();
        // 2026-02-18 is a Wednesday; bare "wednesday" on Wednesday = next Wednesday
        let parsed = parser
            .parse("wednesday", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 25, 0, 0));
    }

    #[test]
    fn bare_weekday_supports_trailing_time() {
        let parser = BasicDateParser::default();
        // 2026-02-18 is a Wednesday
        let parsed = parser
            .parse("tuesday at 9am", date(2026, 2, 18))
            .expect("expected parse");
        // "this tuesday" from Wednesday wraps to next week = 2026-02-24
        assert_eq!(parsed.datetime, datetime(2026, 2, 24, 9, 0));
    }

    #[test]
    fn bare_weekday_is_case_insensitive() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("FRIDAY", date(2026, 2, 18))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 20, 0, 0));
    }

    #[test]
    fn bare_weekday_boundary_prevents_false_positives() {
        let parser = BasicDateParser::default();
        assert_eq!(parser.parse("sundayish", date(2026, 2, 18)), None);
    }

    // ── Next year ────────────────────────────────────────────────────────────

    #[test]
    fn next_year_resolves_to_jan_1() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("next year", date(2026, 7, 15))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2027, 1, 1, 0, 0));
    }

    #[test]
    fn next_year_from_december_31() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("next year", date(2026, 12, 31))
            .expect("expected parse");
        assert_eq!(parsed.datetime, datetime(2027, 1, 1, 0, 0));
    }

    // ── Edge case coverage for identified gotchas ────────────────────────────

    #[test]
    fn bare_monday_works() {
        let parser = BasicDateParser::default();
        // 2026-02-18 is a Wednesday; bare "monday" = this Monday = wraps to next week
        let parsed = parser
            .parse("monday", date(2026, 2, 18))
            .expect("bare monday should parse");
        // days_until_weekday_this(Wed=2, Mon=0) = (0-2+7)%7 = 5 → 2026-02-23
        assert_eq!(parsed.datetime, datetime(2026, 2, 23, 0, 0));
    }

    #[test]
    fn bare_monday_at_time_works() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("monday at 10am", date(2026, 2, 18))
            .expect("bare monday with time should parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 23, 10, 0));
    }

    /// The date found in `text` on Wednesday 2026-12-23.
    fn on_wednesday(text: &str) -> Option<Date> {
        BasicDateParser::default()
            .parse(text, date(2026, 12, 23))
            .map(|parsed| parsed.datetime.date())
    }

    #[test]
    fn last_weekday_is_the_one_just_past() {
        for (text, day) in [
            ("last friday", 18),
            ("last tuesday", 22),
            ("last Wednesday", 16),
        ] {
            assert_eq!(on_wednesday(text), Some(date(2026, 12, day)), "{text}");
        }
    }

    #[test]
    fn a_weekday_before_a_calendar_date_does_not_replace_it() {
        for text in [
            "Friday, Jan 8",
            "Friday January 8, 2027",
            "next friday 2027-01-08",
        ] {
            assert_eq!(on_wednesday(text), Some(date(2027, 1, 8)), "{text}");
        }
    }

    #[test]
    fn part_of_a_longer_phrase_is_not_a_date() {
        for text in [
            "one week from today",
            "the day before yesterday",
            "the day after tomorrow",
            "in five working days from Wednesday",
            "in 2 weeks from friday",
            "two weeks after Jan 5",
            "a week ago Friday",
            "first Saturday of November",
            "last friday of the month",
            "every month last Friday",
            "every second friday",
            "previous friday",
            "end of next month",
            "first monday of next month",
            "friday next week",
            "next week on friday",
            "next month on the 5th",
            "Friday the 8th",
            "in two weeks from friday",
            "10-12 November",
            "10 to 12 November",
            "The top 3 may change",
            "Lesson 5 march in step",
        ] {
            assert_eq!(on_wednesday(text), None, "{text}");
        }
    }

    #[test]
    fn the_day_can_come_before_the_month() {
        for (text, year, month, day) in [
            ("23 November", 2027, 11, 23),
            ("Lunch on 24 Dec at noon", 2026, 12, 24),
            ("the 23rd of November", 2027, 11, 23),
            ("23 nov 2028", 2028, 11, 23),
            ("2 may", 2027, 5, 2),
            ("November 23rd", 2027, 11, 23),
            ("November 23rd, 2028", 2028, 11, 23),
        ] {
            assert_eq!(on_wednesday(text), Some(date(year, month, day)), "{text}");
        }
    }

    #[test]
    fn counts_can_be_words() {
        assert_eq!(on_wednesday("in two weeks"), Some(date(2027, 1, 6)));
        assert_eq!(
            on_wednesday("Call back in Ten days"),
            Some(date(2027, 1, 2))
        );
    }

    #[test]
    fn every_unit_repeats_in_titles() {
        for (text, first, shown) in [
            ("Stretch every day at 7am", date(2026, 12, 24), "daily"),
            ("Water the plants each week", date(2026, 12, 30), "weekly"),
            ("Pay the gardener every month", date(2027, 1, 23), "monthly"),
            ("Renew every year", date(2027, 12, 23), "yearly"),
            ("Bins every other week", date(2027, 1, 6), "every 2 weeks"),
            ("Bins every two weeks", date(2027, 1, 6), "every 2 weeks"),
            (
                "Team call weekly on friday",
                date(2026, 12, 25),
                "every Friday",
            ),
            (
                "Team call every 2 weeks on friday",
                date(2026, 12, 25),
                "every 2 weeks on Friday",
            ),
            (
                "Card every 23 November",
                date(2027, 11, 23),
                "every November 23",
            ),
        ] {
            let parsed = BasicDateParser::default().parse_title(text, date(2026, 12, 23));
            let Some(DateParseResult::Recurring { first_date, rule }) = parsed else {
                panic!("{text}: {parsed:?}");
            };
            assert_eq!(first_date.datetime.date(), first, "{text}");
            assert_eq!(rule.display(), shown, "{text}");
        }
    }

    #[test]
    fn a_repeat_on_a_day_this_parser_does_not_know_sets_nothing() {
        for text in [
            "every month on the last friday",
            "every month last Friday",
            "every year in June",
            "every day except Sunday",
        ] {
            let parsed = BasicDateParser::default().parse_with_recurrence(text, date(2026, 12, 23));
            assert_eq!(parsed, None, "{text}");
        }
    }

    #[test]
    fn words_around_a_date_that_do_not_change_it_are_ignored() {
        for (text, month, day) in [
            ("Finish the report before Friday", 12, 25),
            ("Away from Monday", 12, 28),
            ("beginning of next month", 1, 1),
            ("Plan next week's menu", 12, 28),
            ("Friday 2 pm", 12, 25),
            ("First Monday club meets on Jan 4", 1, 4),
            ("Café friday", 12, 25),
            ("Friday 8 January", 1, 8),
            ("Read chapter 5 May 3", 5, 3),
        ] {
            let found = on_wednesday(text).map(|found| (found.month(), found.day()));
            assert_eq!(found, Some((month, day)), "{text}");
        }
    }

    #[test]
    fn in_0_days_resolves_to_today() {
        let parser = BasicDateParser::default();
        let parsed = parser
            .parse("in 0 days", date(2026, 2, 18))
            .expect("in 0 days should parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 18, 0, 0));
    }

    #[test]
    fn end_of_week_on_sunday_returns_previous_friday() {
        let parser = BasicDateParser::default();
        // 2026-02-22 is a Sunday (to_monday_zero_offset = 6)
        // Friday offset = 4 - 6 = -2 → 2026-02-20 (previous Friday)
        let parsed = parser
            .parse("end of week", date(2026, 2, 22))
            .expect("end of week on Sunday should parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 20, 0, 0));
    }

    #[test]
    fn end_of_week_on_monday_returns_same_week_friday() {
        let parser = BasicDateParser::default();
        // 2026-02-16 is a Monday
        let parsed = parser
            .parse("end of week", date(2026, 2, 16))
            .expect("end of week on Monday should parse");
        assert_eq!(parsed.datetime, datetime(2026, 2, 20, 0, 0));
    }

    #[test]
    fn all_seven_bare_weekdays_parse() {
        let parser = BasicDateParser::default();
        let reference = date(2026, 2, 16); // Monday
        for (name, _) in super::WEEKDAYS {
            assert!(
                parser.parse(name, reference).is_some(),
                "bare '{name}' should parse"
            );
        }
    }

    // --- Recurrence parsing tests ---

    use super::{DateParseResult, RecurrenceFrequency, RecurrenceRule};

    fn assert_recurring(
        result: Option<DateParseResult>,
        expected_freq: RecurrenceFrequency,
        expected_interval: u16,
        expected_dt: DateTime,
    ) -> RecurrenceRule {
        let result = result.expect("expected recurrence parse");
        match result {
            DateParseResult::Recurring { first_date, rule } => {
                assert_eq!(first_date.datetime, expected_dt);
                assert_eq!(rule.frequency, expected_freq);
                assert_eq!(rule.interval, expected_interval);
                rule
            }
            DateParseResult::OneTime(_) => panic!("expected Recurring, got OneTime"),
        }
    }

    #[test]
    fn recurrence_every_monday() {
        let parser = BasicDateParser::default();
        // 2026-04-01 is a Wednesday
        let result = parser.parse_with_recurrence("every Monday", date(2026, 4, 1));
        let rule = assert_recurring(
            result,
            RecurrenceFrequency::Weekly,
            1,
            datetime(2026, 4, 6, 0, 0), // next Monday
        );
        assert_eq!(rule.weekday, Some(1)); // 1 = Monday
    }

    #[test]
    fn recurrence_every_friday_case_insensitive() {
        let parser = BasicDateParser::default();
        let result = parser.parse_with_recurrence("every FRIDAY", date(2026, 4, 1));
        let rule = assert_recurring(
            result,
            RecurrenceFrequency::Weekly,
            1,
            datetime(2026, 4, 3, 0, 0), // next Friday
        );
        assert_eq!(rule.weekday, Some(5)); // 5 = Friday
    }

    #[test]
    fn recurrence_daily() {
        let parser = BasicDateParser::default();
        let result = parser.parse_with_recurrence("daily", date(2026, 4, 1));
        assert_recurring(
            result,
            RecurrenceFrequency::Daily,
            1,
            datetime(2026, 4, 2, 0, 0),
        );
    }

    #[test]
    fn recurrence_weekly() {
        let parser = BasicDateParser::default();
        let result = parser.parse_with_recurrence("weekly", date(2026, 4, 1));
        assert_recurring(
            result,
            RecurrenceFrequency::Weekly,
            1,
            datetime(2026, 4, 8, 0, 0),
        );
    }

    #[test]
    fn recurrence_monthly() {
        let parser = BasicDateParser::default();
        let result = parser.parse_with_recurrence("monthly", date(2026, 4, 1));
        assert_recurring(
            result,
            RecurrenceFrequency::Monthly,
            1,
            datetime(2026, 5, 1, 0, 0),
        );
    }

    #[test]
    fn recurrence_yearly() {
        let parser = BasicDateParser::default();
        let result = parser.parse_with_recurrence("yearly", date(2026, 4, 1));
        assert_recurring(
            result,
            RecurrenceFrequency::Yearly,
            1,
            datetime(2027, 4, 1, 0, 0),
        );
    }

    #[test]
    fn recurrence_every_2_weeks() {
        let parser = BasicDateParser::default();
        let result = parser.parse_with_recurrence("every 2 weeks", date(2026, 4, 1));
        assert_recurring(
            result,
            RecurrenceFrequency::Weekly,
            2,
            datetime(2026, 4, 15, 0, 0),
        );
    }

    #[test]
    fn recurrence_every_3_months() {
        let parser = BasicDateParser::default();
        let result = parser.parse_with_recurrence("every 3 months", date(2026, 4, 1));
        assert_recurring(
            result,
            RecurrenceFrequency::Monthly,
            3,
            datetime(2026, 7, 1, 0, 0),
        );
    }

    #[test]
    fn recurrence_monthly_on_the_15th() {
        let parser = BasicDateParser::default();
        let result = parser.parse_with_recurrence("monthly on the 15th", date(2026, 4, 1));
        let rule = assert_recurring(
            result,
            RecurrenceFrequency::Monthly,
            1,
            datetime(2026, 4, 15, 0, 0),
        );
        assert_eq!(rule.day_of_month, Some(15));
    }

    #[test]
    fn recurrence_monthly_on_the_1st_past_day() {
        let parser = BasicDateParser::default();
        // Reference is April 10, day 1 already passed → next month
        let result = parser.parse_with_recurrence("monthly on the 1st", date(2026, 4, 10));
        let rule = assert_recurring(
            result,
            RecurrenceFrequency::Monthly,
            1,
            datetime(2026, 5, 1, 0, 0),
        );
        assert_eq!(rule.day_of_month, Some(1));
    }

    #[test]
    fn recurrence_embedded_in_text() {
        let parser = BasicDateParser::default();
        let result =
            parser.parse_with_recurrence("pay rent every month on the 1st", date(2026, 4, 10));
        assert!(result.is_some());
        match result.unwrap() {
            DateParseResult::Recurring { rule, .. } => {
                assert_eq!(rule.frequency, RecurrenceFrequency::Monthly);
                assert_eq!(rule.day_of_month, Some(1));
            }
            _ => panic!("expected Recurring"),
        }
    }

    #[test]
    fn non_recurrence_falls_through_to_onetime() {
        let parser = BasicDateParser::default();
        let result = parser.parse_with_recurrence("next friday", date(2026, 4, 1));
        match result.expect("should parse") {
            DateParseResult::OneTime(_) => {}
            DateParseResult::Recurring { .. } => panic!("expected OneTime"),
        }
    }

    #[test]
    fn no_false_positive_on_every_without_unit() {
        let parser = BasicDateParser::default();
        // "every" alone should not match
        let result = parser.parse_with_recurrence("review every student", date(2026, 4, 1));
        // Should not produce a Recurring result (may produce OneTime or None)
        if let Some(DateParseResult::Recurring { .. }) = result {
            panic!("unexpected Recurring");
        }
    }

    #[test]
    fn a_title_repeats_on_every_phrases_but_not_on_bare_frequency_words() {
        let parser = BasicDateParser::default();
        let today = date(2026, 4, 1);
        let rule = |title: &str| match parser.parse_title(title, today) {
            Some(super::DateParseResult::Recurring { first_date, rule }) => {
                Some((first_date.datetime, rule.display()))
            }
            _ => None,
        };
        assert_eq!(
            rule("Take out the trash every monday at 7pm"),
            Some((datetime(2026, 4, 6, 19, 0), "every Monday".to_string()))
        );
        assert!(rule("Pay rent monthly on the 1st").is_some());
        assert_eq!(rule("Weekly report"), None);
        assert_eq!(rule("Review every student"), None);
        assert_eq!(rule("Call Sam on monday"), None);
    }

    #[test]
    fn recurrence_every_weekday_at_time() {
        let parser = BasicDateParser::default();
        // 2026-04-01 is a Wednesday → next Saturday = 2026-04-04
        let rule = assert_recurring(
            parser.parse_with_recurrence("every saturday at 6pm", date(2026, 4, 1)),
            RecurrenceFrequency::Weekly,
            1,
            datetime(2026, 4, 4, 18, 0),
        );
        assert_eq!(rule.weekday, Some(6)); // 6 = Saturday
    }

    #[test]
    fn recurrence_daily_at_time() {
        let parser = BasicDateParser::default();
        assert_recurring(
            parser.parse_with_recurrence("daily at 9am", date(2026, 4, 1)),
            RecurrenceFrequency::Daily,
            1,
            datetime(2026, 4, 2, 9, 0),
        );
    }

    #[test]
    fn recurrence_every_n_unit_at_time() {
        let parser = BasicDateParser::default();
        assert_recurring(
            parser.parse_with_recurrence("every 2 weeks at 10:30am", date(2026, 4, 1)),
            RecurrenceFrequency::Weekly,
            2,
            datetime(2026, 4, 15, 10, 30),
        );
    }

    // --- Slice 1: word aliases ---

    #[test]
    fn recurrence_quarterly() {
        let parser = BasicDateParser::default();
        // 2026-04-01 → next quarter = Jul 1
        let rule = assert_recurring(
            parser.parse_with_recurrence("quarterly", date(2026, 4, 1)),
            RecurrenceFrequency::Monthly,
            3,
            datetime(2026, 7, 1, 0, 0),
        );
        assert_eq!(rule.day_of_month, Some(1));
    }

    #[test]
    fn recurrence_quarterly_in_december() {
        let parser = BasicDateParser::default();
        // Dec → next quarter = Jan 1 next year
        let rule = assert_recurring(
            parser.parse_with_recurrence("quarterly", date(2026, 12, 15)),
            RecurrenceFrequency::Monthly,
            3,
            datetime(2027, 1, 1, 0, 0),
        );
        assert_eq!(rule.day_of_month, Some(1));
    }

    #[test]
    fn recurrence_quarterly_display() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Monthly,
            interval: 3,
            weekday: None,
            day_of_month: Some(1),
            month: None,
            weekdays_only: None,
        };
        assert_eq!(rule.display(), "quarterly");
    }

    #[test]
    fn recurrence_biweekly() {
        let parser = BasicDateParser::default();
        assert_recurring(
            parser.parse_with_recurrence("biweekly", date(2026, 4, 1)),
            RecurrenceFrequency::Weekly,
            2,
            datetime(2026, 4, 15, 0, 0),
        );
    }

    #[test]
    fn recurrence_bimonthly() {
        let parser = BasicDateParser::default();
        assert_recurring(
            parser.parse_with_recurrence("bimonthly", date(2026, 4, 1)),
            RecurrenceFrequency::Monthly,
            2,
            datetime(2026, 6, 1, 0, 0),
        );
    }

    // --- Slice 2: inverted day-of-month order ---

    #[test]
    fn recurrence_1st_of_every_month() {
        let parser = BasicDateParser::default();
        // Apr 10 → past 1st, so May 1
        let rule = assert_recurring(
            parser.parse_with_recurrence("1st of every month", date(2026, 4, 10)),
            RecurrenceFrequency::Monthly,
            1,
            datetime(2026, 5, 1, 0, 0),
        );
        assert_eq!(rule.day_of_month, Some(1));
    }

    #[test]
    fn recurrence_13th_of_every_month() {
        let parser = BasicDateParser::default();
        // Apr 10 → 13th is ahead, so Apr 13
        let rule = assert_recurring(
            parser.parse_with_recurrence("13th of every month", date(2026, 4, 10)),
            RecurrenceFrequency::Monthly,
            1,
            datetime(2026, 4, 13, 0, 0),
        );
        assert_eq!(rule.day_of_month, Some(13));
    }

    #[test]
    fn recurrence_15th_of_each_month() {
        let parser = BasicDateParser::default();
        assert_recurring(
            parser.parse_with_recurrence("15th of each month", date(2026, 4, 1)),
            RecurrenceFrequency::Monthly,
            1,
            datetime(2026, 4, 15, 0, 0),
        );
    }

    #[test]
    fn recurrence_3rd_of_every_month() {
        let parser = BasicDateParser::default();
        // Apr 10 → past 3rd, so May 3
        assert_recurring(
            parser.parse_with_recurrence("3rd of every month", date(2026, 4, 10)),
            RecurrenceFrequency::Monthly,
            1,
            datetime(2026, 5, 3, 0, 0),
        );
    }

    // --- Slice 3: every other ---

    #[test]
    fn recurrence_every_other_tuesday() {
        let parser = BasicDateParser::default();
        // 2026-04-01 is a Wednesday → next Tuesday = Apr 7
        let rule = assert_recurring(
            parser.parse_with_recurrence("every other tuesday", date(2026, 4, 1)),
            RecurrenceFrequency::Weekly,
            2,
            datetime(2026, 4, 7, 0, 0),
        );
        assert_eq!(rule.weekday, Some(2)); // Tuesday
    }

    #[test]
    fn recurrence_every_other_friday() {
        let parser = BasicDateParser::default();
        // 2026-04-01 is a Wednesday → next Friday = Apr 3
        let rule = assert_recurring(
            parser.parse_with_recurrence("every other friday", date(2026, 4, 1)),
            RecurrenceFrequency::Weekly,
            2,
            datetime(2026, 4, 3, 0, 0),
        );
        assert_eq!(rule.weekday, Some(5)); // Friday
    }

    // --- Slice 5: yearly dates ---

    #[test]
    fn recurrence_every_january_1() {
        let parser = BasicDateParser::default();
        // Apr 2026 → past Jan 1, so Jan 1 2027
        let rule = assert_recurring(
            parser.parse_with_recurrence("every january 1", date(2026, 4, 1)),
            RecurrenceFrequency::Yearly,
            1,
            datetime(2027, 1, 1, 0, 0),
        );
        assert_eq!(rule.month, Some(1));
        assert_eq!(rule.day_of_month, Some(1));
    }

    #[test]
    fn recurrence_every_mar_15() {
        let parser = BasicDateParser::default();
        // Feb 2026 → Mar 15 is ahead, so this year
        let rule = assert_recurring(
            parser.parse_with_recurrence("every mar 15", date(2026, 2, 1)),
            RecurrenceFrequency::Yearly,
            1,
            datetime(2026, 3, 15, 0, 0),
        );
        assert_eq!(rule.month, Some(3));
        assert_eq!(rule.day_of_month, Some(15));
    }

    #[test]
    fn recurrence_every_march_15th() {
        let parser = BasicDateParser::default();
        let rule = assert_recurring(
            parser.parse_with_recurrence("every march 15th", date(2026, 2, 1)),
            RecurrenceFrequency::Yearly,
            1,
            datetime(2026, 3, 15, 0, 0),
        );
        assert_eq!(rule.month, Some(3));
        assert_eq!(rule.day_of_month, Some(15));
    }

    #[test]
    fn recurrence_every_december_25() {
        let parser = BasicDateParser::default();
        // Nov → Dec 25 is ahead, so this year
        assert_recurring(
            parser.parse_with_recurrence("every december 25", date(2026, 11, 1)),
            RecurrenceFrequency::Yearly,
            1,
            datetime(2026, 12, 25, 0, 0),
        );
    }

    #[test]
    fn recurrence_yearly_date_display() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Yearly,
            interval: 1,
            weekday: None,
            day_of_month: Some(15),
            month: Some(3),
            weekdays_only: None,
        };
        assert_eq!(rule.display(), "every March 15");
    }

    // --- Slice 6: starting anchor ---

    #[test]
    fn recurrence_every_3_months_starting_jan_1() {
        let parser = BasicDateParser::default();
        // From Apr 1: "starting jan 1" → past, so next Jan 1 2027
        // But the recurrence first_date should be the starting anchor
        let result =
            parser.parse_with_recurrence("every 3 months starting january 1", date(2026, 4, 1));
        let rule = assert_recurring(
            result,
            RecurrenceFrequency::Monthly,
            3,
            datetime(2027, 1, 1, 0, 0),
        );
        assert!(rule.weekday.is_none());
    }

    #[test]
    fn recurrence_weekly_starting_march_1() {
        let parser = BasicDateParser::default();
        // From Feb 1: "starting march 1" → Mar 1 is a Sunday
        // Weekly rule, so first_date = Mar 1
        assert_recurring(
            parser.parse_with_recurrence("weekly starting march 1", date(2026, 2, 1)),
            RecurrenceFrequency::Weekly,
            1,
            datetime(2026, 3, 1, 0, 0),
        );
    }

    #[test]
    fn recurrence_every_monday_starting_april_15() {
        let parser = BasicDateParser::default();
        // Apr 15 2026 is a Wednesday → first Monday on/after = Apr 20
        let rule = assert_recurring(
            parser.parse_with_recurrence("every monday starting april 15", date(2026, 4, 1)),
            RecurrenceFrequency::Weekly,
            1,
            datetime(2026, 4, 20, 0, 0),
        );
        assert_eq!(rule.weekday, Some(1)); // Monday
    }

    #[test]
    fn recurrence_biweekly_starting_next_monday() {
        let parser = BasicDateParser::default();
        // 2026-04-01 is Wednesday → next Monday = Apr 6
        assert_recurring(
            parser.parse_with_recurrence("biweekly starting next monday", date(2026, 4, 1)),
            RecurrenceFrequency::Weekly,
            2,
            datetime(2026, 4, 6, 0, 0),
        );
    }

    // --- every weekday / business day ---

    #[test]
    fn recurrence_every_weekday() {
        let parser = BasicDateParser::default();
        // 2026-04-01 is Wednesday → next weekday = Thu Apr 2
        let rule = assert_recurring(
            parser.parse_with_recurrence("every weekday", date(2026, 4, 1)),
            RecurrenceFrequency::Daily,
            1,
            datetime(2026, 4, 2, 0, 0),
        );
        assert_eq!(rule.weekdays_only, Some(true));
    }

    #[test]
    fn recurrence_every_business_day() {
        let parser = BasicDateParser::default();
        // Same as "every weekday"
        let rule = assert_recurring(
            parser.parse_with_recurrence("every business day", date(2026, 4, 1)),
            RecurrenceFrequency::Daily,
            1,
            datetime(2026, 4, 2, 0, 0),
        );
        assert_eq!(rule.weekdays_only, Some(true));
    }

    #[test]
    fn recurrence_every_weekday_from_friday_skips_weekend() {
        let parser = BasicDateParser::default();
        // 2026-04-03 is Friday → next weekday = Mon Apr 6
        let rule = assert_recurring(
            parser.parse_with_recurrence("every weekday", date(2026, 4, 3)),
            RecurrenceFrequency::Daily,
            1,
            datetime(2026, 4, 6, 0, 0),
        );
        assert_eq!(rule.weekdays_only, Some(true));
    }

    #[test]
    fn recurrence_every_weekday_from_saturday_skips_weekend() {
        let parser = BasicDateParser::default();
        // 2026-04-04 is Saturday → next weekday = Mon Apr 6
        let rule = assert_recurring(
            parser.parse_with_recurrence("every weekday", date(2026, 4, 4)),
            RecurrenceFrequency::Daily,
            1,
            datetime(2026, 4, 6, 0, 0),
        );
        assert_eq!(rule.weekdays_only, Some(true));
    }

    #[test]
    fn recurrence_every_weekday_with_time() {
        let parser = BasicDateParser::default();
        // 2026-04-01 is Wednesday → next weekday = Thu Apr 2 at 9am
        let rule = assert_recurring(
            parser.parse_with_recurrence("every weekday at 9am", date(2026, 4, 1)),
            RecurrenceFrequency::Daily,
            1,
            datetime(2026, 4, 2, 9, 0),
        );
        assert_eq!(rule.weekdays_only, Some(true));
    }

    #[test]
    fn recurrence_every_weekday_display() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Daily,
            interval: 1,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: Some(true),
        };
        assert_eq!(rule.display(), "every weekday");
    }

    #[test]
    fn recurrence_weekday_next_date_friday_to_monday() {
        // Friday → next weekday should be Monday
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Daily,
            interval: 1,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: Some(true),
        };
        // 2026-04-03 is Friday
        let anchor = datetime(2026, 4, 3, 9, 0);
        let next = rule.next_date(anchor);
        assert_eq!(next, datetime(2026, 4, 6, 9, 0)); // Monday
    }

    #[test]
    fn recurrence_weekday_next_date_thursday_to_friday() {
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Daily,
            interval: 1,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: Some(true),
        };
        // 2026-04-02 is Thursday
        let anchor = datetime(2026, 4, 2, 9, 0);
        let next = rule.next_date(anchor);
        assert_eq!(next, datetime(2026, 4, 3, 9, 0)); // Friday
    }

    #[test]
    fn recurrence_weekday_next_date_saturday_to_monday() {
        // If somehow anchored on Saturday, next weekday should be Monday
        let rule = RecurrenceRule {
            frequency: RecurrenceFrequency::Daily,
            interval: 1,
            weekday: None,
            day_of_month: None,
            month: None,
            weekdays_only: Some(true),
        };
        // 2026-04-04 is Saturday
        let anchor = datetime(2026, 4, 4, 9, 0);
        let next = rule.next_date(anchor);
        assert_eq!(next, datetime(2026, 4, 6, 9, 0)); // Monday
    }
}
