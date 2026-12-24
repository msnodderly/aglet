---
title: Date Categories
status: shipped
created: 2026-12-23
updated: 2026-12-24
shipped: 2026-12-24
---

# Date Categories

## Problem

An item has one date you can set, `When`. It cannot hold both "start Monday" and
"due Friday", or the day a memo was sent and the day it was answered. Two of the
six course exercises need this (project plan, memos). Until now the way around it
is a tag with ISO dates as children, which no date condition or datebook can use,
and which puts a new category in the tree for every date.

## Result

A category can be of type `date`, as it can be `numeric` today. Assigning it to an
item gives the item a date under that name.

```bash
aglet category create Due --type date
aglet add "Write the report next monday" --value "Due=next friday"
aglet view column add Tasks 0 Due
aglet view create-datebook Deadlines --date-source Due
```

`When` stays as it is: the one date that titles set, that repeats move, and that
the Today and Overdue filters use.

## Design

**Storage.** One new nullable column, `assignments.date_value`, next to
`numeric_value`. It uses the same text format as `items.when_date`, local time
with an optional time of day. `Assignment` gets `date_value: Option<DateTime>`.
`CategoryValueKind` gets `Date`.

The other choice was one typed value column for numbers and dates. It would
rewrite every stored number and all the code that reads one, for no gain a user
would see.

**Rules.**

- Assigned means dated. Setting a date assigns the category, clearing the date
  removes it. "Not answered" is then the filter `--exclude Reply`.
- A date category has no children, as with numeric.
- An existing category can become a date category only while it has no children
  and no items. There is no conversion of the ISO-date tags.
- The word "due" in an item's text does not assign `Due`, since there would be no
  date to give it. The text classifier and the LLM both skip date categories.
- A phrase in the title still sets `When` only.

**Date sources.** `DateSource` (When, Entry, Done) gets a fourth case,
`Category(id)`. Conditions and datebooks already read their date through it, so
both accept date categories once it exists.

**Upgrade.** Schema 21 becomes 22. Opening a v21 file:

1. Writes `<file>.v21-backup.ag` with `VACUUM INTO`, and never overwrites one.
2. In one transaction, adds the column and stamps 22.

This is the existing v20 upgrade path with a different step. A v20 file goes
through both steps with one backup.

## Rollback

- Before the upgrade commits, a failure leaves the file at v21, unchanged.
- After it, go back by installing the earlier build and moving the backup over
  the file. Changes made since the upgrade are lost. The earlier build refuses a
  v22 file instead of misreading it.
- Each phase below is one pull request. Reverting phase 2, 3, or 4 needs no
  change to the file, except that views and conditions using a date category
  must be removed first.

## Phases

Each one is usable without the next.

1. **Store and CLI.** Schema 22, `--type date`, `--value Due=<date>` on `add` and
   `edit`, `category set-value`, clearing by unassigning. The date shows in
   `show`, `export`, and view columns, and `--sort Due` works. Delete and restore
   keep it, and so does CSV import.
2. **TUI.** Create one in the category manager. A `Due` column shows dates, `Enter`
   opens the same date field `When` uses, and `s` sorts. The item view lists
   the date and can set it. Undo and redo cover all of it.
3. **Conditions.** `category add-date-condition Late --source Due --before today`,
   and the same in the category manager.
4. **Datebook.** `--date-source Due` and the same choice in the view editor.
   Adding an item in a day sets that date, as it does for `When`.

Phase 1 is built (2026-12-23, branch `date-categories`), phase 2 (2026-12-24,
branch `date-categories-tui`), phase 3 (2026-12-24, branch
`date-categories-conditions`), and phase 4 (2026-12-24, branch
`date-categories-datebook`).

Schema 23 followed with phase 3; it is about the deletion log, not dates
(`docs/decisions/product-decisions.md` 51).

Phase 1 also moves the dates of a repeating item (decision 1). Phase 2 also adds
read-only `Entry` and `Done` columns, because a column can then show any date
source. They are refused today.

## Not in this plan

- **An End date in the datebook**, so that an item covers every day from start to
  end. It needs its own plan after phase 4.
- Today, Overdue, and similar filters on date categories. Conditions cover them.
- An action that sets a date category. `--set-when` stays the only date action.
- Relative display such as "tomorrow" in date columns.

## Done when

- A v21 file and a v20 file with items, numbers, and deleted entries both open at
  v22 with a backup and with every value unchanged.
- One item holds a start and a due date, and both can be set, sorted, exported,
  undone, deleted, and restored from the TUI and the CLI.
- The project plan and memos exercises work as the course has them, apart from
  the End date.
- Decision record written, manual updated, gap report updated.

## Decisions

Matt, 2026-12-23:

1. When a repeating item is marked done, the next one gets every date category
   moved by the same number of days as `When`.
2. The CLI sets a date with `--value Due=friday`. There is no separate flag.
3. Read-only `Entry` and `Done` columns are part of phase 2.

Matt, 2026-12-24:

4. A date category cannot be deleted while a condition or datebook reads it. The
   error names them.
