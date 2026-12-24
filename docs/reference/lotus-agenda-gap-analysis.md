---
title: Aglet against Lotus Agenda, from two 1992 courses
created: 2026-12-23
updated: 2026-12-23
---

# Aglet against Lotus Agenda, from two 1992 courses

Sources: "Applied Self Management Using Lotus Agenda" (cited as ASM 5.8) and the general "Lotus Agenda" course (cited as LA 7.4). Aglet was tested with the installed binary built from `main` at 2be114d, on scratch databases, through the CLI and through the TUI in a 130x36 terminal. "Today" in the tests was Wednesday 23 December 2026.

The first four gaps have been closed since those tests. The tables below describe Aglet after that; the step-by-step notes for the exercises that were affected say so.

## Closed since the tests

| Gap | Now |
|---|---|
| Wrong dates with no warning | "last Friday" is the Friday just past. A phrase Aglet only half understands sets no date |
| `Meetings` missed "Meeting with Fred" | Singular, plural, and -ing, -er, -ed forms match each other |
| A date condition for a day missed items with a time | An ISO date covers its whole day. Conditions saved before this need adding again |
| No columns or totals in a datebook | The same columns, totals and sort in every interval |
| The sort was lost on a view change | Saved with its section |
| Vital / Important / Some value sorted as B, C, A | An exclusive category sorts in the order of its children |
| An empty category could not be a column in the TUI | It can; a name typed in a cell becomes its first child |
| Column width only from the CLI | `W` in the TUI. The narrowest is still 8 |
| `view section add` on a datebook did nothing | Refused, with what to use |

## Summary

ASM has six build exercises. Three can be done as written apart from how dates are shown, one works, and two need tags in place of date categories.

| Exercise | Result | What stops it |
|---|---|---|
| ASM 4 projplan | Partly | No `Finish` date category, no End category in the datebook. Dependencies work. |
| ASM 5 timelog | Works | Nothing. |
| ASM 5 tasks | Works | No relative dates. Narrow columns are 8 wide, not 3. |
| ASM 6 goals | Works | Nothing in this exercise. |
| ASM 7 memos | Works another way | `Sent` and `Reply` must be tags with dates as child categories. |
| ASM 8 budget | Works | No relative dates. |

The general course has procedures, not named exercises. Entering items, categories, columns, notes, views, filters, done and numeric columns work. Date phrases, date columns, matching symbols, making items from note text, and printing are the weak areas.

### Recommended order

1. **More date phrases** ("every month", "every day", "in two weeks", "23 November").
2. **User date categories.** This is the largest gap in the model, but also the most work, and tags with ISO dates cover memos and most of projplan until then. The datebook End category depends on it.
3. **Date display format** on a When column (relative, day of week).

I would not build printing, passwords, macros, unindexed categories or the matching symbols for these videos. No ASM exercise needs them.

## Gap table

Size is about code, not time. Small: one place, no model change. Medium: several files. Large: model, storage and every surface.

| Agenda feature | Source | Aglet status | Workaround | Blocks | Size |
|---|---|---|---|---|---|
| User-defined date categories | ASM 2.8, 4.3, 7.3; LA 7.1 | Not possible. `--type` takes `tag` or `numeric` | A tag parent with ISO dates as children | projplan, memos | Large: value kind, a date on the assignment, schema upgrade, column editor, sort, conditions, datebook source |
| Datebook End category | ASM 4.4 | Not possible. An item sits on one date | None | projplan | Medium after date categories: change bucketing from a point to an overlap |
| Sort sections alphabetically | ASM 7.4 | Not possible | Reorder the children with `J` / `K` in the category manager | Nothing | Small |
| Sort the children of a category | LA 3.6 | Not possible | `J` / `K` one at a time | Nothing | Small |
| Date phrases | LA 7.4, 7.5 | Partly (table below) | Type ISO dates | All, lightly | Medium, all in `dates.rs` |
| Day-first dates | LA 7.3, ASM 2.12 | Not possible. 5/3/27 is read as May 3; 23/12/26 is ignored | ISO dates | Nothing | Small to medium: needs a setting |
| Relative date format, date column properties | ASM 5.7, 5.8, 8.4; LA 7.3 | Not possible. Always ISO | Sections by date range (Today, Tomorrow, This Week) in the view editor | tasks, budget (cosmetic) | Medium: listed as deferred item 3c in `docs/plans/datebook-view-implementation.md` |
| Category short names | ASM 5.6; LA 3.3 | Works another way: an alias, set per view, shown in the TUI only | Set it in each view | Nothing | Medium for a name on the category |
| Hide done items | ASM 5.7; LA 5.1 | Works another way: exclude `Done` in the view criteria | - | Nothing | None needed |
| Suffix matching | LA 6.1 | Partly. est, ful, able, ly, ment, al are not handled | Also Match terms | Nothing | Small: `normalize_token` |
| Proper names (John matches John Smith) | LA 6.1 | Not possible by itself | Also Match terms John, Smith | Nothing | Small to medium |
| Matching symbols ; , ! " ^ ~ ? * | LA 6.2 | Not possible, by decision | `;` as Also Match lines; `,` and `!` as profile conditions | Nothing | Medium |
| Item or category from marked note text | LA 4.5 | Not possible | Retype it, or cut and paste | Nothing | Medium |
| Note files: import, export, external | LA 4.6, 10.1 | Partly | `Ctrl-G` opens `$EDITOR`; CLI `edit --note-stdin` | Nothing | Small |
| Printing views, categories, notes | LA 9.1, 9.2 | Not possible, by decision | `view show`, `export`. Export leaves out numeric values | Nothing | Small to put values in the export |
| Unindexed categories | LA 3.3 | Not possible | A normal category with Auto-match off | Nothing | Medium |
| Collapse one section | LA 2.13 | Not possible. Empty sections can be collapsed or hidden for the whole view | - | Nothing | Small to medium |
| Last view key, hop to next occurrence | LA 2.12, 2.13 | Not possible. `,` and `.` step in list order | View picker | Nothing | Small |
| File open, file description, password | LA 2.1, 2.2 | Not possible inside Aglet | Quit and use `--db` | Nothing | Medium (open); passwords large |
| Macros, STF import and export | LA 10.2 | No macros. CSV import, Markdown and JSON output | Shell scripts over the CLI | Nothing | Large (macros) |

### Date phrases from the course, tested

| Result | Phrases |
|---|---|
| Correct | today, tomorrow, yesterday, next Monday, last Friday, next month, each Thursday, beginning of next month, end of month, November 23, in 2 weeks, every weekday, every friday, every 2 weeks, monthly on the 15th, Friday at 3pm |
| **Wrong date, no warning** | 1/3/92 (3 Jan 2092, by decision) |
| Not recognised, no date set | one week from today, the day before yesterday, first Saturday of November, end of next month, in five working days from Wednesday, every month last Friday, 14/06/89, 14-Jun-1989, 23 November, the 23rd November, the second of the month, the fourth of July, tonight, tmorow, 1 day ago, two weeks ago, in two weeks, in a fortnight, last April, two weeks after the first of June, this week, this month, this year, end of next March, every day, every week, every month, every year |

"Every month" and "every day" matter most, because ASM 5.8 and 8.4 are about recurring items. "monthly on the 1st" works in a title. `daily`, `weekly` and `monthly` work in `edit --recurrence`.

## Exercises

CLI commands leave out `--db FILE`. TUI steps are from the board unless noted.

Agenda starts a new file with an Initial View and Initial Section to rename. Aglet starts with a fixed `All Items` view that cannot be renamed or edited, so every exercise begins by creating a view.

### ASM 4: projplan (4.3 to 4.5)

| Step | Result |
|---|---|
| Section `Task`, category `People` | Works |
| `Finish` as a date category | Not possible |
| Columns People, When, Finish | Works; Finish as a tag |
| When and Finish 8 wide | Works: `W`, `8`, `Enter` |
| Type people into the People column | Works. A new name creates the category |
| Type start dates in When | Works |
| View Task Assignments, children of People | Works |
| View Schedule, datebook, month, daily | Works, without an End category |
| Set dependencies, hide dependent items | Works |
| Mark prerequisites done, dependents return | Works |
| Show View for prerequisites | Works another way |

TUI, verified:

1. `c`, `n`, `People`, `Enter`. Repeat for `Task` and `Finish`. `Esc`.
2. `v`, `n`, `Tasks`, `Enter`. `Tab`, `f`, move to Task, `Space`, `Enter`. The section takes the name Task. `S`.
3. `+`, `People`, `Enter`. `+`, `When`, `Enter`.
4. `n`, task text, `Enter`. The item is assigned to Task.
5. On a People cell: `Enter`, a name, `Enter`. On a When cell: `Enter`, `next monday`, `Enter`.
6. Task Assignments: `v`, `n`, name, `Enter`, `Tab`, `f`, People, `Space`, `Enter`, `Tab`, down to Section layout, `Enter`, `S`.
7. Schedule: `v`, `n`, name, `Enter`, `t` for Datebook, `Tab`, `Enter` for Month, down twice to Anchor, `Enter` for Start of month, `S`.
8. Dependency: on the dependent item `b`, part of the prerequisite's title, `Enter`. It gets an `&` mark.
9. Hide dependents: `v`, `e`, `d`, `S`. `u` does the same for the session.
10. `d` on the prerequisite, then `n` ("done only") to keep the link. The dependent item returns.
11. Prerequisites: `Enter` or `p` on the dependent item shows "Blocked by open | ...". `list --blocked` lists all blocked items. There is no view of a whole chain.

Finish workaround: type `2027-01-29` in the Finish column. It becomes a child category. It sorts correctly in ISO form, but "next friday" would become a category with that name, and the datebook cannot use it.

Friction: a month by day is 31 lanes and about seven fit on the screen. In the view editor press `e` twice (Empty sections: Hide), or once to collapse. The category picker in the view editor has no search, so letters such as `k` move the cursor.

### ASM 5: timelog (5.3, 5.4)

| Step | Result |
|---|---|
| `Usage` with nine children, exclusive | Works |
| Numeric `Duration`, 0 decimals | Works |
| Time Log datebook | Works |
| Duration left of the item, Usage right | Works. `H` moves a column to the left of the item |
| Analysis view, a section per Usage child | Works |
| When and Duration columns, average | Works |
| Sort by When | Works: `s` on the column |

```bash
aglet category create Usage --exclusive
aglet category create Planning --parent Usage      # and the other eight
aglet category create Duration --type numeric
aglet category format Duration --decimals 0
aglet view create-datebook "Time Log" --period day --interval hourly --anchor today
aglet view column add "Time Log" 0 Duration
aglet view column add "Time Log" 0 Usage
aglet view create Analysis
aglet view section add Analysis Usage --include Usage --show-children
aglet view column add Analysis 0 When --kind when
aglet view column add Analysis 0 Duration --summary avg
aglet add "Telephone Carol yesterday at 3pm" --value Duration=20
aglet view section update Analysis 0 --sort when
```

"Meeting with the printers" is assigned to `Meetings` and "Plan the course" to `Planning`. Friction: all sections of an hourly day are shown unless Empty sections is Hide.

### ASM 5: tasks (5.6 to 5.9)

| Step | Result |
|---|---|
| Task Type, Prty, No, Routine Tasks | Works |
| Short names A, B, C | Works another way: view aliases, one view at a time |
| Ad-hoc Tasks, a section per Task Type child | Works |
| Hide done items | Works another way: `--exclude Done` |
| Prty and No left of the item | Works with `H` |
| Prty and No 3 wide | Not possible. The TUI draws at least 8 |
| When as a relative date | Not possible |
| Routine tasks view, recurring items | Works. A repeat shows as `↻` |
| Weekly Tasks datebook with three columns | Works |
| Sort by Prty and No | Works. `Prty` must be exclusive to sort in its own order |
| Routine assigned when in Routine Tasks | Works |
| Re-execute all assignments | Not needed. Adding a condition checks every item at once |

```bash
aglet view create "Ad-hoc Tasks" --exclude Done
aglet view section add "Ad-hoc Tasks" "Task Type" --include "Task Type" --show-children
aglet view column add "Ad-hoc Tasks" 0 Prty
aglet view column add "Ad-hoc Tasks" 0 No
aglet view column add "Ad-hoc Tasks" 0 When --kind when
aglet view alias set "Ad-hoc Tasks" Vital A        # and B, C
aglet category add-condition Routine --and "Routine Tasks"
aglet add "Weekly team meeting every monday at 10am" --category "Routine Tasks" --category Vital
aglet view create-datebook "Weekly Tasks" --period week --interval daily
aglet view column add "Weekly Tasks" 0 Prty                 # then No, When
aglet view section update "Weekly Tasks" 0 --sort Prty --sort No
```

In the TUI the condition is: `c`, select Routine, `Tab` to Conditions, `Enter`, `a`, move to Routine Tasks, `Space`, `Enter`.

Create `No` and `Task Type` with `--disable-implicit-string`, or the word "no" in an item will match the category.

### ASM 6: goals (6.3)

Every step works.

```bash
aglet category create Goals --disable-implicit-string
aglet category create "Learn Agenda" --parent Goals
aglet category create Goal --parent "Task Type" --disable-implicit-string
aglet category add-condition Goal --and Goals
aglet view create Goals --hide-unmatched
aglet view section add Goals Goals --include Goals --show-children
aglet view column add Goals 0 When --kind when     # then Prty, No
aglet add "Read chapter 3 tomorrow" --category "Learn Agenda" --category Vital --value No=1
```

The new items appear in Weekly Tasks with `Goal`, as ASM 6.3 says. `i` in the item pane explains why ("Derived from profile rule 1 on Goal: Goals"), which is worth showing. This is the best first video, apart from the setup it takes from the tasks exercise.

### ASM 7: memos (7.3 to 7.5)

| Step | Result |
|---|---|
| Subject, To, Keywords | Works |
| Sent and Reply as dates | Works another way: tags with ISO dates as children |
| Memos view, columns, widths | Works |
| Memo text in the note | Works: `o`, type, `Esc` |
| Several keywords in one cell | Works: `Enter`, `Tab`, `Space` on each, `Enter` |
| By recipient, by keyword | Works |
| Sort sections alphabetically | By hand with `J` / `K` |
| Not Replied To (not assigned to Reply) | Works: `--exclude Reply` |

```bash
aglet category create Sent --disable-implicit-string        # same for Subject, To, Reply, Keywords
aglet category create 2026-12-20 --parent Sent
aglet view create Memos
aglet view section add Memos Subject --include Subject
aglet view column add Memos 0 To --width 15                 # then Sent, Reply, Keywords
aglet view create "Memos by recipient"
aglet view section add "Memos by recipient" To --include To --show-children
aglet view create "Memos Not Replied To" --exclude Reply
aglet view section add "Memos Not Replied To" Subject --include Subject
```

Category names are unique in the file, so the same date cannot be under both Sent and Reply. A memo sent and another answered on the same day need different names, for example `Sent 2026-12-20` and `Reply 2026-12-20`.

Friction: "Training budget for next year" gets a When date of 1 January 2027 from "next year".

### ASM 8: budget (8.3 to 8.5)

| Step | Result |
|---|---|
| Type with Income and Expenses, Amount | Works |
| Income view with Amount and When | Works |
| No total on Amount | Works. No total is the default |
| When as a relative date, 30 wide | Width works. Relative not possible |
| Recurring income | Works: "Salary monthly on the 15th" |
| Copy the view to Expenses, swap the section | Works: `v`, `c`, or `view clone` |
| Negative amounts | Works in a cell and as `a`, `amount -88.5`. Shown as `$-88.50` |
| Budget datebook, quarter by week | Works |
| Type and Amount columns, weekly totals | Works |

```bash
aglet category create Type --exclusive --disable-implicit-string
aglet category create Income --parent Type
aglet category create Expenses --parent Type
aglet category create Amount --type numeric
aglet category format Amount --decimals 2 --currency '$' --thousands
aglet add "Rent monthly on the 1st" --category Expenses --value Amount=-1500
aglet view create-datebook Budget --period quarter --interval weekly --anchor start-of-quarter
aglet view column add Budget 0 Type
aglet view column add Budget 0 Amount --summary sum
```

A recurring item exists once, at its next date. Marking it done creates the next one with the same amount. A quarter's budget therefore shows one salary, not three, unless you enter each month. I could not confirm what Agenda's datebook showed here.

### General course

| Topic | Page | Result |
|---|---|---|
| Rename the first section, add a section | LA 2.3, 2.4 | Works in the view editor. No key to add a section from the board |
| Enter items | LA 2.5 | Works: `n`. Typing straight onto the board does not start an item |
| Add a column, assign through it | LA 2.6, 2.7 | Works |
| Item properties | LA 2.8 | Works: `Enter`, then `i` for the reasons |
| Mark items, act on the group, make dependent | LA 2.12, 2.13 | Works: `Space`, then `a`, `d`, `x`, `b` |
| Add, promote, demote categories | LA 3.1, 3.2 | Works: `n`, `N`, `H`, `L` |
| Exclusive children | LA 3.6 | Works: `e` in the category manager |
| Notes on items and categories | LA 4.1 | Works |
| Mark, cut, copy, paste | LA 4.3, 4.4 | Not verified. Keys are `Shift` with arrows, `Ctrl-X`, `Ctrl-C`, `Ctrl-V`. They need a desktop clipboard; without one `clipboard.rs` does nothing |
| Views, several sections, filters | LA 5.1 to 5.5 | Works. Each section is added separately, or all children at once with Section layout |
| Hide column heads, number items, view protection | LA 5.1 | No such settings in the view editor or CLI |
| Done date | LA 7.2 | Works: `d`. The date is always now |
| Entry and Done date columns | LA 7.3 | Not possible. The CLI accepts the column but every cell is empty |
| Count, total, average, minimum, maximum | LA 7.6 | Works, one per column. Percent of total and negative style are missing |
| Save, autosave, abandon | LA 8.1, 8.2 | Not needed. Each change is saved; `Ctrl-Z` and the deletion log undo |
| Conditions | LA 10.1 | Profile and date conditions work. Text conditions only as Also Match terms |
| Actions | LA 10.1 | Works: assign, remove, set When, mark done, delete |

## Where Aglet changes how an exercise is done

- Conditions apply to existing items at once, so ASM 5.9's "re-execute" step disappears.
- Recurring dates are read from the title.
- An item explains each of its categories.
- Undo exists, so a mistake while recording costs one key.
- `list --not-blocked` answers "what can I start?" without a special view (ASM 4.4).
- Horizontal lanes (`m`) suit Task Assignments.
- The whole setup can be scripted in the CLI, so a video can start from a prepared file.

## Differences that look deliberate

| Difference | Where |
|---|---|
| No printing | `docs/specs/product/target.md` section 6, "Never" |
| No calendar pop-up | Same list ("Calendar UI"); the datebook plan still has it as a deferred item 3b |
| Macros deferred | `target.md` sections 2.7 and 6 |
| No matching symbols or wildcards | `docs/plans/also-match-and-suffix-normalization.md`, Explicit Non-Goals |
| Parent actions do not fire for a child | `docs/decisions/product-decisions.md` 47, which names Agenda's behaviour |
| "next Tuesday" is in the next calendar week | `product-decisions.md` 23 |
| Two-digit years are 20xx | `product-decisions.md` 20 |
| Removing a date phrase does not clear When | `product-decisions.md` 22 |
| Chains of dependencies get a separate viewer, not built yet | `docs/decisions/implementation-decisions.md`, "Dependency tree browsing" |

## Bugs still open

1. **`category add-action --set-when +7` is refused**, although the help lists `+N`. `"7 days from today"` works.
2. **`export` leaves out numeric values**: "Categories: Amount" with no number.
3. **`edit --when "every friday"` sets the date but not the repeat.** The item keeps its old rule.

## Existing docs that are out of date

- `docs/specs/product/gaps.md` lists recurrence, numeric values, column summaries, condition modes, suggestion review and undo as missing. All have shipped. Typed date values and richer date phrases are still missing.
- `docs/specs/product/tasks.md` still has recurrence (T050) and undo (T021 to T023) open.
- `product-decisions.md` 33 says there is no undo.

## Not verified

- How Agenda itself behaved. Everything about it comes from the courses unless marked here.
- Whether Agenda's datebook showed a recurring item once or on every date. Lotus support notes from 1990 describe marking a recurring item done to create the next one, as Aglet does, but do not settle this ([Agenda 2.0 Q&A](https://www.bobnewell.net/agenda/ag2qanda.txt.html), not from the courses).
- What the End category did exactly. The courses only name it; "an item spans its start and end" is my reading.
- Whether Agenda matched "meeting" to `Meetings`. LA 6.1's suffix table implies it.
- Cut, copy and paste in notes. The test terminal had no desktop clipboard.
- LLM classification was off. A model might assign some of the items that text matching missed.
- Sizes come from reading the code.
