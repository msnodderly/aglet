---
title: An End Date in the Datebook
status: draft
created: 2026-12-24
updated: 2026-12-24
---

# An End Date in the Datebook

## Problem

A datebook puts an item on one date. A task that starts on Monday and finishes on
Friday shows on Monday only, so a schedule by day cannot show what is under way on
Wednesday. The course's project plan (ASM 4.4) sets an End category on its
Schedule view for this. It is the one step of the six exercises that cannot be
done at all.

An item can already hold both dates: `When` for the start, and a date category
such as `Finish`. The datebook reads one of them.

## Result

A datebook can name a second date, its End. An item is then in every section from
its start to its end.

```bash
aglet view create-datebook Schedule --period month --interval daily \
  --anchor start-of-month --end-source Finish
```

In the view editor, a row "End date" under "Date source" steps through (none),
Entry, Done and the date categories.

## Design

**Storage.** `DatebookConfig` gets `end_source: Option<DateSource>`, with a serde
default of none. The config is stored as JSON in the view, so the schema version
does not change and existing datebooks behave as they do now. An older aglet that
saves the view drops the setting; no item data is affected.

**Placement.** One function in `aglet-core/src/query.rs` decides whether an item
is in a section, and `datebook_sections` uses it. The test becomes "the item's
range overlaps the section" where it is now "the item's date is in the section".

| Item has | It is in |
|---|---|
| Start and end | Every section from the start to the end, both included |
| Start only | The start's section, as now |
| End before start | The start's section only |
| End only | See question 1 |

A date with no time of day covers its whole day, so "finish Friday" includes
Friday. A finish of Friday 15:00 ends in the 15:00 section of an hourly datebook.
An item that began before the window shows from the window's first section.

**Adding and editing.** A new item in a section gets that section's date as its
start, as now, and no end. Editing either date moves the item. Marking it done
affects it in every section, since it is one item. When a repeating item moves on,
its date categories already move by the same number of days, so its length stays.

**What an item in several sections affects.**

- Selection. The TUI finds an item again by its id and takes the first section
  that has it. After an edit on Wednesday the cursor must stay on Wednesday.
- Totals. A section's total counts each item in the section. A five day task
  costing 500 adds 500 to each of its five days. See question 2.
- Deleting a date category. It is refused while a datebook uses it as its date
  source. The same check must cover the end.

## Steps

Each step works on its own.

1. Core: the setting, the overlap test, the delete check, and tests for each row of
   the table, an hourly end, and a window that starts mid-task.
2. CLI: `--end-source`, shown by `view show` and kept by `view clone`.
3. TUI: the editor row, its preview counts, and the selection rule.
4. Docs, and the project plan exercise done again with an End.

To undo it, set End to (none). Nothing about the items changes.

## Not included

- Bars drawn across days. The item's row repeats in each section.
- Setting an end from a phrase in the title ("Monday to Friday").
- A length ("3 days") in place of an end date.

## Questions for Matt

1. An item with a finish and no start: show it on its finish day, or leave it out?
   Recommended: show it, since a deadline that vanishes is worse than one that
   shows on one day.
2. Totals for a task that covers several days: count the full amount each day, or
   only on its first day? Recommended: each day, because the total then matches the
   rows above it. The docs would say so.
