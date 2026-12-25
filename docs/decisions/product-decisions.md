# Design Decisions

Outcomes of design discussions that clarify intent beyond what the spec
covers. These are reference material for implementers and reviewers.

---

## 1. Two levels of auto-assignment

**Date**: 2026-02-15
**Relevant tasks**: T015-T022 (Phase 3)

The engine evaluates two kinds of conditions, each serving a different
level of automation:

**Level 1 — ImplicitString (name-based, zero-config)**

Creating a category named "Sarah" automatically assigns all items containing
"Sarah." No user configuration needed. This is the entry-level "aha moment"
that makes the system feel intelligent.

Controlled by the `enable_implicit_string` bool on Category. Reserved
categories (When, Entry, Done) have this set to `false` so common words
don't trigger false matches.

**Level 2 — Profile (assignment-based, user-configured)**

A Profile condition matches when an item is already assigned to a specific
combination of categories. This lets users build rules like:

> "If an item is in both `Urgent` AND `Project Alpha`, also assign it to
> `Escalated`."

The input is the item's current assignment set, not its text. This creates
cascading behavior — one assignment can trigger another, which triggers
another. The fixed-point loop (T018) handles convergence.

**Example cascade:**

1. User types "Project Alpha deadline moved up" → `Project Alpha` matches
   by name (ImplicitString)
2. User manually marks it `Urgent`
3. Engine re-evaluates → item is in both `Urgent` AND `Project Alpha` →
   Profile on `Escalated` fires → auto-assigned to `Escalated`
4. `Escalated` has an Assign action targeting `Notify-Boss` → item also
   goes to `Notify-Boss`

**Why this matters:** The category hierarchy plus conditions and actions
forms a declarative rule engine. Users express organizational logic ("anything
that's both a Meeting and Overdue goes to Follow-Up") without writing code.
Profile conditions are what make the category tree a *program*, not just a
taxonomy.

**Implementation note:** Profile uses the `Query` struct but only the
`include` and `exclude` fields are evaluated. The other fields
(`virtual_include`, `virtual_exclude`, `text_search`) are for View filtering
in Phase 4. The engine must ignore them when evaluating Profile conditions.

---

## 2. `enable_implicit_string` is the source of truth

**Date**: 2026-02-15
**Relevant tasks**: T017 (engine condition evaluation)

There are two representations of implicit string matching in the model:
- `category.enable_implicit_string: bool` — the flag on the Category struct
- `Condition::ImplicitString` — an enum variant in the conditions vec

The bool flag is authoritative. The engine checks the flag, not the
conditions vec. The `Condition::ImplicitString` variant exists in the enum
definition but is never explicitly stored in a category's conditions list.
This avoids dual-representation bugs where the flag says one thing and the
conditions vec says another.

---

## 3. Assignment stickiness depends on provenance

**Date**: 2026-02-15 (original), updated 2026-04-02
**Relevant tasks**: T017, T018

**Manual, action-produced, and accepted-suggestion assignments are sticky**:
the engine never automatically removes them. Only the user (or an explicit
`Action::Remove`) can unassign them.

**Condition-derived assignments (`auto_match`) are non-sticky (live)**: the
engine automatically removes them when the triggering condition stops
matching — e.g., matched text is edited away, or a prerequisite category is
removed. This "auto-break" keeps derived state consistent with current item
state.

This split is critical for:
- **Termination**: The fixed-point loop still converges — condition-derived
  assignments may be added or removed, but the engine reaches a stable state
  because changes are deterministic and bounded by the finite rule set.
- **User trust**: Manual organization is never silently undone. Derived
  assignments stay accurate and self-correcting.

`Action::Remove` can also unassign — remove results are deferred until the
cascade completes (T018), preventing mid-cascade instability.

---

## 4. Remove actions apply regardless of assignment source

**Date**: 2026-02-15
**Relevant tasks**: T018

`Action::Remove` unassigns an item from a target category regardless of how
the assignment was created — Manual, AutoMatch, Action, or Subsumption.

This is intentional. Remove actions represent explicit workflow policy
configured by the user ("when an item is marked Done, remove it from active
project categories"). The user configured the rule knowing what it does; the
engine should honor it uniformly.

If Remove actions respected assignment source (e.g., "don't remove manual
assignments"), it would create confusing behavior: marking an item Done would
clean up auto-assigned categories but leave manually-assigned ones untouched,
even though the user set up a rule that says otherwise.

**Example**: Item is manually assigned to "Active Projects." Category "Done"
has a Remove action targeting "Active Projects." User marks item Done →
engine fires Remove → item is unassigned from "Active Projects" even though
it was manually assigned. This is correct — the user configured that
workflow.

---

## 5. Pass cap returns an error

**Date**: 2026-02-15
**Relevant tasks**: T018

If the fixed-point loop exceeds 10 passes, the engine returns an error
rather than silently stopping.

**Rationale**: A 10-pass cascade is a rule configuration bug (likely a cycle
or unbounded chain). Silently accepting partial results would hide the
problem — the user would see incomplete assignments with no indication that
anything went wrong. An error makes misconfigured rules fail loudly so the
user can fix them.

The error should be descriptive (e.g., "rule processing exceeded 10 passes
for item <id>; possible cycle"). If atomicity is feasible (DB transaction
around the processing run), the error should also roll back partial
assignments so the item isn't left in an inconsistent state.

**Atomicity guidance**: Attempt transaction wrapping if the Store API makes
it straightforward. If it requires substantial infrastructure changes, skip
it — document that partial writes may exist on cap-exceeded errors and
defer transactional execution to a later task.

---

## 6. Subsumption is bookkeeping, not classification

**Date**: 2026-02-15
**Relevant tasks**: T019

When assigning to a child category, subsumption creates implicit
assignments for all ancestors (`source: Subsumption`). These assignments
have two constraints:

1. **Subsumption does not fire ancestor actions.** If "Projects" has an
   Assign action targeting "Dashboard", and an item is subsumed into
   "Projects" via "Project Alpha", the "Dashboard" action does NOT fire.
   Only a direct condition match on "Projects" fires its actions.

2. **Subsumption does not count as a new assignment for the fixed-point
   loop.** Subsumption assignments are created during a pass but don't
   cause additional passes. They are bookkeeping to maintain the ancestor
   invariant, not classification events.

3. **Subsumption does not overwrite existing assignments.** If an item is
   already assigned to an ancestor (Manual, AutoMatch, etc.), the
   subsumption walk skips it. The original source and origin are preserved.

**Rationale for not firing actions**: Subsumption is structural — it means
"this item is in a child, so logically it's also in the parent." It does
not mean "this item matched the parent's conditions." Firing actions on
subsumption would create surprising cascades where adding a child category
triggers the parent's workflow rules, even though the parent's conditions
weren't evaluated.

**May revisit**: This is a reasonable MVP default, but real-world usage may
reveal cases where users expect ancestor actions to fire on subsumption.
For example, a "Work" category with an action to tag items for a dashboard
might expect all items in any child of "Work" to appear. If this becomes a
pain point, consider adding a per-category flag like
`fire_actions_on_subsumption: bool` (default false) so users can opt in.
For now, the simpler behavior avoids unexpected cascades.

---

## 7. Mutual exclusion is immediate, not deferred

**Date**: 2026-02-15
**Relevant tasks**: T020

When assigning to a child of an exclusive parent (`is_exclusive = true`),
sibling unassignment happens **immediately** — not deferred like
`Action::Remove`.

**Rationale**: Mutual exclusion is a structural invariant, not a workflow
action. The rule is: "an item can be in at most one child of this parent."
If we deferred the sibling unassignment, the item would be in two exclusive
siblings simultaneously during the cascade, violating the invariant. Other
conditions evaluated mid-cascade could see the inconsistent state and make
wrong decisions.

`Action::Remove` is deferred because it's a workflow side-effect that
shouldn't destabilize mid-cascade evaluation. Mutual exclusion is the
opposite — it *stabilizes* the state by enforcing a constraint.

**Stale subsumption**: When unassigning a sibling due to exclusion, any
subsumption assignments created for that sibling's ancestors may become
stale. For MVP, these are left in place — they're harmless bookkeeping.
Cleaning them up is deferred to hardening (Phase 11).

---

## 8. Retroactive assignment is unfiltered

**Date**: 2026-02-15
**Relevant tasks**: T021

When a category is created or modified, `evaluate_all_items` runs
`process_item` on **every item in the store** — not just items whose text
might match the category name.

This is intentionally unoptimized. Filtering items (e.g., text-searching for
the category name first) would miss:
- **Profile conditions**: A category with a Profile condition matches based on
  existing assignments, not text. No text filter would catch these.
- **Action cascades**: The new category's actions might assign to other
  categories, which have their own conditions and actions. The ripple effects
  are unpredictable from text alone.

The cost is O(items × categories) per `evaluate_all_items` call. This is
acceptable for MVP — personal information managers rarely exceed thousands of
items. If performance becomes a bottleneck, the optimization path is:
1. Text-index items for ImplicitString-only categories (no Profile, no actions).
2. Track "dirty" items that need re-evaluation.
3. Batch processing with change sets.

None of these are needed yet. Premature optimization here would add complexity
for a problem that doesn't exist at MVP scale.

---

## 9. Engine runs synchronously inline

**Date**: 2026-02-15
**Relevant tasks**: T022

The engine runs synchronously within the store operation that triggers it.
Creating an item blocks until classification completes. Creating a category
blocks until all items are retroactively evaluated.

There is no async queue, background worker, or eventual consistency. The
caller gets the fully classified result back from the same function call.

**Rationale**: Synchronous execution is simpler and guarantees consistency.
When `create_item` returns, the item is fully classified — the UI can
immediately show it in the right categories. An async model would require
the UI to poll or subscribe for classification completion, adding complexity
for negligible benefit at MVP scale.

**When to revisit**: If `evaluate_all_items` becomes noticeably slow (hundreds
of milliseconds) with large item counts, consider moving it to a background
task. But `process_item` (single item) should always remain synchronous — the
latency of classifying one item against the hierarchy is negligible.

---

## 10. Store mutation succeeds even if engine fails

**Date**: 2026-02-15
**Relevant tasks**: T022

When the integration layer creates an item and then runs the engine, a
classification failure (e.g., pass cap exceeded) does **not** roll back the
item creation. The item exists in the store; the engine error is propagated
to the caller separately.

**Rationale**: The user typed something and pressed enter. That data should
be saved regardless of whether the rule engine had trouble classifying it.
Losing user input because of a misconfigured rule would be a worse failure
than having an unclassified item.

The engine already has its own atomicity via SAVEPOINTs — if a `process_item`
run fails mid-cascade, the engine's partial assignments are rolled back. But
the store-level mutation (insert/update of the item or category itself) is
committed independently.

**Implication**: After an engine error, the item/category exists but may
have incomplete classification. The error should be surfaced to the user so
they know something went wrong with their rules, not with their data.

---

## 11. Manual assignment triggers the engine

**Date**: 2026-02-15
**Relevant tasks**: T022

When a user manually assigns an item to a category, the engine runs
`process_item` on that item afterward. This is necessary because the manual
assignment might satisfy a Profile condition on another category.

**Example**: User manually marks an item as "Urgent." Category "Escalated"
has a Profile condition: `include: {Urgent, Project Alpha}`. If the item is
already in "Project Alpha," the manual "Urgent" assignment completes the
Profile — the engine should fire and assign to "Escalated."

Without this, manual assignments would be "dead ends" that never trigger
cascading rules. The whole point of Profile conditions is that any assignment
— regardless of source — can trigger further classification.

---

## 12. WhenBuckets are date-only, computed at query time

**Date**: 2026-02-15
**Relevant tasks**: T023

WhenBucket resolution uses only the date portion of `when_date`, not the
time. An item scheduled for "today at 9am" is still in the Today bucket at
5pm — it doesn't become Overdue until tomorrow. This is intentional:
WhenBuckets represent calendar days, not moments.

Buckets are computed at query time, never stored. An item that was "Tomorrow"
yesterday is "Today" today and "Overdue" tomorrow. This means View results
are always fresh — no stale bucket assignments to clean up.

The resolution function takes a `NaiveDate` reference date rather than
reading the clock. The caller converts "now" to the user's local date before
calling. This keeps the function pure, deterministic, and testable.

**Bucket priority**: Today > Tomorrow > ThisWeek. If today is Monday,
tomorrow (Tuesday) is "Tomorrow", not "ThisWeek." ThisWeek only covers
the remainder of the week after tomorrow. There is no special-casing for
weekends — if today is Saturday, Sunday is Tomorrow.

---

## 13. Query criteria are ANDed, empty fields are permissive

**Date**: 2026-02-15
**Relevant tasks**: T024

All five Query fields (`include`, `exclude`, `virtual_include`,
`virtual_exclude`, `text_search`) are ANDed together. An item must satisfy
every non-empty criterion to match.

Empty fields are permissive — they match everything. An empty `include`
means "no category requirement." An empty `virtual_include` means "no
date bucket requirement." A `None` text_search means "no text filter."
This means `Query::default()` (all empty) matches every item.

This is the standard filter conjunction pattern. It composes well: a View
with `include: {Work}` and a Section with `virtual_include: {Today}`
effectively AND together to show "Work items due today."

**virtual_include is intersection, not union**: If `virtual_include`
contains `{Today, Tomorrow}`, an item must be in ALL listed buckets
simultaneously. Since an item can only be in one bucket, this matches
nothing. This is technically correct (intersection semantics) but
unlikely to be useful. If users need "Today OR Tomorrow," they should
use two sections. This may warrant revisiting if it becomes confusing,
but changing it to union semantics would break the consistency of "all
criteria are ANDed."

---

## 14. Query evaluator takes items as input, not a Store

**Date**: 2026-02-15
**Relevant tasks**: T024, T025

`evaluate_query` takes `&[Item]` rather than `&Store`. The caller fetches
items from the store and passes them in.

**Rationale**: This keeps the query evaluator as a pure function over data.
It's easier to test (construct items in memory, no database setup), easier
to compose (the View resolver can pass pre-filtered subsets), and has a
clearer contract (input → output, no side effects).

The downside is that the caller must load all items into memory. This is
acceptable for MVP scale. If the item set grows large enough to be a
problem, the optimization is to push filters into SQL queries — but that's
a different architecture (query planning) that doesn't belong in MVP.

---

## 15. View section membership is non-exclusive

**Date**: 2026-02-15
**Relevant tasks**: T025

An item can appear in multiple sections within the same View. If an item
matches the criteria of two sections, it appears in both. This follows
directly from the multifiling principle — one item, many homes.

The one exception is the unmatched bucket: an item appears in explicit
sections OR in unmatched, never both. If an item matches at least one
section, it is excluded from unmatched regardless of how many sections
it matches.

---

## 16. show_children only expands simple criteria

**Date**: 2026-02-15
**Relevant tasks**: T026

`show_children = true` on a Section only triggers expansion when the
section's criteria is a single category in `include` and everything else
is empty (no exclude, no virtual fields, no text_search).

**Rationale**: show_children means "break this category down by its
children." That only makes sense when the section IS a single category.
A section with `include: {A, B}` or `text_search: "meeting"` isn't
representing a single category — there's no meaningful way to "expand
its children."

Treating complex criteria as a normal flat section (ignoring show_children)
is the least surprising behavior. No error, no silent partial expansion.

**One level only**: Even if a child has its own children, subsections are
always leaf groups. Recursive expansion would produce deeply nested views
that are hard to navigate. If users want deeper structure, they can create
explicit sections for grandchildren.

---

## 17. Edit-through is assignment, not move

**Date**: 2026-02-15
**Relevant tasks**: T027

Edit-through operations are primitive assignment/unassignment operations,
not composite "move" operations. The library provides:

- `insert_in_section`: assigns categories
- `remove_from_section`: unassigns categories
- `remove_from_view`: unassigns categories

"Moving" an item between sections is a TUI-level composition: remove from
the old section, insert into the new one. The library doesn't need to know
about moves — it only knows about individual assignment changes.

**Why not a move primitive?** Because a "move" implies exclusivity — the
item leaves one section and enters another. But sections aren't exclusive
(§15). An item can be in multiple sections simultaneously. A "move" would
need to decide which sections to remove from, which depends on UI context
(which section the cursor is in) rather than data model rules. That logic
belongs in the TUI, not the core library.

---

## 18. Edit-through triggers the engine

**Date**: 2026-02-15
**Relevant tasks**: T027

Every edit-through operation runs `process_item` after applying its
assignment changes. This is necessary for the same reason as §11 (manual
assignment triggers the engine) — any assignment change might satisfy
a Profile condition or trigger an action cascade.

Insert is the obvious case: assigning to a section's categories might
complete a Profile. But remove also triggers the engine because, while
the engine won't auto-remove assignments (sticky, §3), the changed
assignment set is the new baseline for future evaluation. Running the
engine ensures any cascading from other concurrent changes is resolved.

---

## 19. View resolution is read-only, edit-through is write

**Date**: 2026-02-15
**Relevant tasks**: T025, T027

`resolve_view` is a pure read operation — it takes items and returns a
grouped result. It never modifies the store. Edit-through operations are
write operations — they modify assignments in the store and trigger the
engine.

These are deliberately separate code paths. The resolver answers "what
does the user see?" The edit-through functions answer "what happens when
the user acts?" Keeping them separate means the resolver can be called
freely without side effects (e.g., to refresh the display), and
edit-through operations are explicit, auditable mutations.

**Implication for the TUI**: The render loop calls `resolve_view`
repeatedly (on refresh, on view switch, on engine completion). User
actions call edit-through functions, which mutate the store, then the
TUI re-resolves to show the updated state. The TUI never caches
resolved results across mutations.

---

## 20. BasicDateParser selection and two-digit year policy

**Date**: 2026-02-16
**Relevant tasks**: T029

When input text contains multiple supported absolute date expressions,
`BasicDateParser` returns the earliest match in the text (lowest start
offset). If two candidates start at the same offset, it prefers the longer
span (for example, a full month-day-year match over the month-day prefix).

`M/D/YY` uses a deterministic MVP mapping of `YY -> 2000 + YY` (for example,
`12/5/26` resolves to 2026-12-05). This avoids ambiguous century inference
and keeps parser output stable.

---

## 21. BasicDateParser time composition defaults

**Date**: 2026-02-16
**Relevant tasks**: T031

Time parsing is only applied when a supported date expression has already
been matched. Supported time forms are `at 3pm`, `at 15:00`, and `at noon`,
attached as a trailing compound expression (for example, `next Tuesday at 3pm`).

Deterministic defaults:

- Date-only matches resolve to `00:00`.
- `at noon` resolves to `12:00`.
- Time-only input remains a no-match (`None`).
- If a date is followed by an invalid time token (for example `at 25:00`),
  the parser keeps the valid date match at `00:00` rather than failing.

---

## 22. Date parser integration is create/update additive

**Date**: 2026-02-16
**Relevant tasks**: T032

`Aglet` create/update flows run `BasicDateParser` before engine processing.
If parsing succeeds, `when_date` is set to the parsed datetime and persisted.
If parsing fails, existing `when_date` is left unchanged (no auto-clear).

On parse success, provenance is recorded by upserting an assignment to the
reserved `When` category with `source = AutoMatch` and
`origin = "nlp:date"`. This assignment is provenance/inspection metadata;
virtual `WhenBucket` placement continues to be computed from `when_date` at
query time.

The default create/update methods resolve `reference_date` from current UTC
date. Deterministic variants with explicit `reference_date` exist for tests
and callers that need stable date resolution behavior.

---

## 23. Weekday disambiguation policy for `this`/`next`

**Date**: 2026-02-16
**Relevant tasks**: bd-3fl

`BasicDateParser` supports two explicit policies for ambiguous relative weekday
phrases:

- `strict_next_week`
- `inclusive_next`

Default behavior in `Aglet` flows is `strict_next_week`.

Policy rules:

- `this <weekday>` resolves to the next occurrence on or after the reference
  date in both modes.
- `next <weekday>` differs by mode:
  - `strict_next_week`: the target weekday in the following calendar week.
  - `inclusive_next`: the next occurrence strictly after the reference date.

Pinned example using reference date Monday 2026-02-16:

- `this Tuesday` => 2026-02-17 (both modes)
- `next Tuesday` => 2026-02-24 (`strict_next_week`)
- `next Tuesday` => 2026-02-17 (`inclusive_next`)

---

## 24. Capture-time parsed datetime confirmation in CLI/TUI

**Date**: 2026-02-16
**Relevant tasks**: bd-198

Capture surfaces provide immediate parsed datetime feedback when item creation
produces a concrete `when_date`.

- CLI `add` prints a confirmation line: `parsed_when=<datetime>`.
- TUI add flow status line includes parsed datetime in the add confirmation.
- The confirmation is non-blocking and never requires user approval to save.

Reference-date/timezone assumption for capture parsing:

- CLI and TUI add flows resolve date phrases using local calendar date
  (`Local::now().date_naive()`) as parser reference date.
- Date parser outputs remain local naive datetimes, rendered in existing
  display format.

Example (local reference date Monday 2026-02-16):

- Input: `next Tuesday at 3pm`
- Confirmation: `parsed_when=2026-02-24 15:00:00`

---

## 25. TUI category manager is full-screen with popup config editor

**Date**: 2026-02-18
**Relevant tasks**: T010, T011

The category manager (`F9`) now uses a dedicated full-screen surface in the
main content area, with category configuration moved into a secondary popup
editor opened via `Enter`.

Interaction contract:

- `F9` opens/closes category manager.
- Category list renders as an always-expanded hierarchy (indented tree).
- `Enter` opens category config popup for selected category.
- Popup edits:
  - `is_exclusive`
  - `enable_implicit_string` (match category name)
  - `is_actionable`
  - category `note` (multiline)
- Popup uses explicit `Save`/`Cancel`.
- Quick toggles remain available from manager list:
  - `e`: exclusive
  - `i`: match category name
  - `a`: actionable

Reserved-category policy for config:

- Reserved categories are read-only for config flags and category note.
- Reserved categories remain protected by existing delete/rename invariants.

Create/delete behavior remains low-friction:

- `n` creates under selected category.
- `N` creates top-level category.
- `x` deletes selected category with explicit `y/n` confirmation.

---

## 26. TUI inline item editing uses modal text/note editors with explicit save/cancel

**Date**: 2026-02-16
**Relevant tasks**: T012, T013

Item editing in TUI is modeled as explicit input modes, not immediate
in-place mutation:

- `e` opens selected item text editor.
- `m` opens selected item note editor.
- `Enter` saves.
- `Esc` cancels.

Text edit behavior:

- Empty text is rejected (`text cannot be empty`).
- Save path updates the item through
  `Aglet::update_item_with_reference_date(...)`, using local reference date.
- This intentionally re-runs classification/date parsing so category/view
  placement stays consistent after text changes.

Note edit behavior:

- Empty note input clears the note (`None`).
- Non-empty note input stores the exact typed note value.
- Save path also routes through
  `Aglet::update_item_with_reference_date(...)` for one canonical update path.

Selection behavior after save:

- The TUI attempts to restore selection to the edited item ID after refresh.
- If the item moved/filtered out due to re-evaluation, status feedback remains
  and the current cursor position is preserved.

---

## 27. Item category edits use a unified checkbox picker; inspect is informational

**Date**: 2026-02-16
**Relevant tasks**: T014

Item category assignment and unassignment are handled in one editor flow
triggered from normal mode with `a` (and `u` alias), using checkbox toggles.
Inspect remains focused on provenance display and optional targeted operations.

Interaction contract:

- `a` or `u` opens item category editor.
- `j/k` selects category.
- `Space` toggles selected category assignment on/off.
- `n` or `/` opens freeform category-name entry (assign existing or create-and-assign).
- `Enter` exits editor.
- `Esc` cancels editor.

Why unified checkbox picker:

- It removes the assign/unassign mode split and keeps one low-friction mental
  model for item category edits.
- It matches view/category picker interaction style (`j/k` + toggle).

Current mutation path:

- Assign uses `Aglet::assign_item_manual(...)`.
- Unassign is validated through `Aglet::unassign_item_manual(...)` (see §38),
  then persisted.
- TUI restores selection to edited item ID where possible after refresh.

---

## 28. TUI mutation failures are non-fatal and reported via status line

**Date**: 2026-02-16
**Relevant tasks**: T015

The main event loop treats action-level handler errors as recoverable:

- `handle_key(...)` errors no longer terminate the TUI process.
- On error, TUI returns to `Normal` mode, clears transient input, and writes
  `Error: <message>` in the footer/status line.

This prevents one failed mutation (for example stale item IDs, invalid edits,
or transient store failures) from killing the session.

No-view fallback policy:

- If the store has zero views, refresh falls back to one slot:
  `All Items (no views configured)`.
- The app remains navigable and can still perform non-view-dependent actions.
- View picker shows `(no views configured)` and Enter returns a status message
  instead of failing.

---

## 29. TUI category structural edits are modal operations in manager context

**Date**: 2026-02-16
**Relevant tasks**: T011

Structural category edits are handled in manager context, with a dedicated
config popup for field edits:

- `r` rename selected category.
- `p` reparent selected category.
- `e` toggle `is_exclusive`.
- `i` toggle `enable_implicit_string`.
- `a` toggle `is_actionable`.
- `Enter` open config popup for checkboxes + multiline category note.

All config mutations route through `Aglet::update_category(...)` so
retroactive evaluation behavior remains consistent with existing core rules.

Reparent UX details:

- Reparent enters a dedicated picker mode (`j/k` select, `Enter` apply, `Esc`
  cancel).
- Picker includes `(root)` and excludes invalid targets (selected category
  itself and its descendants) to avoid obvious cycle attempts.

Error and constraint handling:

- Store/core invariants remain authoritative (reserved-name restrictions,
  parent-cycle checks, duplicate-name checks).
- TUI surfaces failures as status messages without exiting the session.

---

## 30. TUI smoke script uses deterministic sectioned-view seed for move/remove validation

**Date**: 2026-02-16
**Relevant tasks**: T016

`T016` requires validating `[`/`]` move and `r` remove-from-view behavior.
Those operations are only meaningful when a view has multiple slots/sections
and explicit remove-from-view unassign targets.

The smoke script therefore seeds a dedicated `Smoke Board` view with:

- criteria including `SlotA` and `SlotB`
- two explicit sections (`Slot A`, `Slot B`)
- `remove_from_view_unassign` set to both section categories

This is done deterministically with `sqlite3` JSON updates in the script so
the same TUI keystroke flow can be replayed without manual preconfiguration.

---

## 31. Unknown hashtag policy: no auto-create, non-blocking warning

**Date**: 2026-02-16
**Relevant tasks**: bd-3qv, bd-1b5

When capture text includes hashtags (`#token`), behavior is split into two
cases:

1. If `token` matches an existing category name (case-insensitive),
   assign that category as today.
2. If `token` does not match an existing category, do **not** auto-create a
   category and do **not** fail capture.

Chosen user feedback behavior for unknown hashtags:

- Capture remains successful.
- Surface a non-blocking warning listing unknown hashtags (normalized token
  names) in capture output/status.

Rationale:

- Auto-creating categories from every unknown hashtag creates taxonomy drift
  and accidental category proliferation.
- Silent ignore is low-friction but too opaque; users lose intent without
  noticing.
- Warning-without-failure preserves capture speed while making missed tagging
  explicit.

Scope guard for bd-1b5 implementation:

- Keep existing known-hashtag behavior unchanged (`#High` -> `High`,
  `#Follow-up` -> `Follow-up` when categories exist).
- Keep current rule that `#`-prefixed category names are not created.

---

## 32. Scenario-capability matrix is the conformance baseline

**Date**: 2026-02-16
**Relevant tasks**: T004 (`bd-3ih`)

Scenario-level conformance should be tracked directly in the active product
docs, using `docs/specs/product/target.md` as the reference point and
`docs/specs/product/roadmap.md`, `docs/specs/product/tasks.md`, and
`docs/specs/product/gaps.md` as the current execution record.

Policy:

- Product conformance claims should be grounded in current implementation
  evidence, not in a separate snapshot file.
- Roadmap and gap prioritization should reference scenario clusters in the
  active product docs when sequencing next phases.
- Any issue that materially changes scenario status should update the relevant
  active product docs in the same change as code/docs updates.

---

## 33. V1 safety contract: no undo, explicit recovery UX

**Date**: 2026-02-16
**Relevant tasks**: T020, T024, T025
**Status**: superseded. The TUI has had undo and redo (`Ctrl-Z`, `Ctrl-Y`, 50
steps) since 2026-05. The CLI has no undo; `deleted` and `restore` still apply.

For v1, the product will **not** ship `Ctrl-Z`/single-step undo semantics.
The chosen contract is:

- no in-session undo stack
- explicit, discoverable recovery affordances
- clear mutation confirmations for destructive operations

V1 recovery baseline:

- destructive delete confirmation in TUI
- persistent deletion log via CLI (`deleted`)
- explicit restore flow via CLI (`restore <log-id>`)
- inspect-level unassign and edit-through corrections in TUI

Rationale:

- Current architecture already has a durable delete/restore model that works
  across sessions, while `undo.rs` is unimplemented.
- Shipping partial undo quickly introduces high behavioral risk across
  move/remove/edit/assign cascades and mutual-exclusion side effects.
- A no-undo contract is acceptable for v1 if recovery is explicit and
  documented in CLI/TUI guidance.

Scope implications:

- `T021`-`T023` (minimal undo path) are out of scope unless this decision is
  revisited.
- `T024` and `T025` become the active safety-contract implementation path.

---

## 34. TUI uses item-first assignment language and in-app view management

**Date**: 2026-02-16
**Relevant tasks**: bd-1tl, bd-1ns

TUI terminology and workflows should align with user mental model:

- prefer "assign item to category" over "assign category to item"
- provide direct in-app assignment for selected item (`a`)
- provide in-app view management from view picker (`F8`) for basic create,
  rename, and include-category edit workflows

Rationale:

- This removes unnecessary CLI dependency for common daily-loop workflows
  shown in existing demos (capturing, organizing, and reshaping focus views).
- Item-first phrasing is clearer and more natural in interaction text and
  status feedback.

---

## 35. TUI annotation columns render as an aligned grid with truncation

**Date**: 2026-02-17
**Relevant tasks**: T078, T079

For the V1 annotation contract (`When | Item | All Categories`), the board
renderer uses a single width layout for both header and rows, so separators
stay aligned inside each section lane.

Chosen rendering policy:

- fixed-width selection marker prefix
- fixed target width for `When`
- flexible dominant width for `Item`
- bounded width for `All Categories`
- truncation with suffix (`...`) when a cell exceeds available width

Rationale:

- Human scanning is materially better when separators do not drift across rows.
- Grid alignment can be delivered entirely in TUI rendering code without model
  or store schema changes.
- Truncation is preferable to wrap-driven misalignment for this board-first
  workflow.

---

## 36. Section lanes are stacked top-to-bottom for information density

**Date**: 2026-02-17
**Relevant tasks**: T084

Board sections are rendered as vertically stacked lanes (top-to-bottom), not
side-by-side columns.

Chosen rendering behavior:

- each section gets full lane width for annotation columns
- rows are rendered as compact single lines
- wrap-induced blank spacing between item rows is avoided

Rationale:

- Side-by-side lanes constrain width too aggressively once annotation columns
  are visible (`When | Item | All Categories`), forcing hard truncation.
- Stacked sections preserve readability of item text and category columns while
  still keeping section boundaries explicit.

---

## 37. View creation supports include/exclude picks and Tab view cycling

**Date**: 2026-02-17
**Relevant tasks**: T079, T085

The view-create category picker now supports both include and exclude
selection directly:

- `+` (or `Space`) toggles include for the highlighted category
- `-` toggles exclude for the highlighted category
- include/exclude are mutually exclusive per category in the picker

If no include or exclude categories are selected, create falls back to using
the highlighted category as include (to preserve quick-create behavior).

Normal mode also accepts:

- `Tab`: next view
- `Shift+Tab`: previous view

Rationale:

- Include-only create flow was insufficient for common "all except X" and
  quick negative-filter workflows.
- `Tab`/`Shift+Tab` provides faster cycling ergonomics on laptops than symbol
  shortcuts alone.

---

## 38. Unassign preserves subsumption closure (no orphaned child assignment)

**Date**: 2026-02-17  
**Relevant tasks**: T086

Manual unassign must preserve hierarchy consistency:

- A category assignment cannot be removed while any assigned descendant
  category remains on the same item.
- Removal is blocked with an explicit error instructing the user to remove
  descendant assignment(s) first.

Example:

- Hierarchy: `Person -> George`
- Item assigned to `George` (therefore `Person` is present via subsumption)
- Attempting to unassign `Person` directly is rejected until `George` is
  removed.

Rationale:

- Subsumption defines a closure invariant: assigned descendants imply assigned
  ancestors.
- Allowing direct ancestor removal while descendants remain yields inconsistent
  assignment sets and confusing view results.

---

## 39. View management moves to a dedicated full-screen workflow

**Date**: 2026-02-17
**Relevant tasks**: T087, T088, T089, T090

View creation/editing should no longer be a popup-centric flow. The preferred
interaction model is a dedicated full-screen View Manager with:

- a view list pane (create/rename/delete/clone)
- a criteria-definition pane (include/exclude + boolean composition)
- a sections pane (add/remove/reorder + section-specific criteria/behavior)
- an explicit save command and live preview summary

Chosen defaults for this slice:

- save is explicit (`s`), not implicit on Enter
- include/exclude is represented as row-based rules first; freeform parser is deferred
- multiple sections remain supported
- existing model/store fields are reused where possible; schema changes are gated

Rationale:

- The current view workflow is high-friction and fragmented.
- Users need to author boolean-style criteria and section definitions in one
  contiguous flow.
- A full-screen editor provides enough information density for criteria,
  sections, and preview without mode confusion.

---

## 40. TUI view workflow docs are consolidated into one implementation contract

**Date**: 2026-02-17
**Relevant tasks**: T070, T077, T087, T088

All TUI view workflow documentation is consolidated into a single
implementation contract:

- `/Users/mds/src/aglet/docs/specs/tui/view-workflow-implementation.md`

Previously split docs remain as lightweight pointers for historical continuity,
but implementation work should use the consolidated document.

Rationale:

- Reduces drift and contradictory behavior descriptions across multiple files.
- Makes implementation sequencing and acceptance criteria easier to execute.
- Keeps keyboard model, update semantics, view-manager UX, and column evolution
  in one traceable place.

---

## 41. R3.6 executes as shell-first vertical slices with explicit checkpoints

**Date**: 2026-02-17
**Relevant tasks**: T089, T090, T091, T092

Implementation strategy for the View Manager refactor is:

1. Build and stabilize full-screen shell + navigation first (T089).
2. Add boolean criteria authoring and validation next (T090).
3. Integrate section authoring in the same surface (T091).
4. Expand regression and smoke coverage after each slice (T092).

Tracking and execution requirements:

- keep a detailed task checklist in docs
- update `docs/specs/product/tasks.md` task state as work progresses
- commit frequently at each vertical slice/test-passing checkpoint

Rationale:

- Reduces risk by isolating UI architecture concerns before complex editing logic.
- Keeps the product testable throughout implementation, not only at the end.
- Makes regressions easier to localize between shell, criteria, and section layers.

---

## 42. T090 stage-1 criteria persistence is flat include/exclude while row metadata matures

**Date**: 2026-02-17
**Relevant tasks**: T090

The View Manager Definition pane now uses row-shaped criteria editing (`sign`,
`category_id`, `join`, `depth`), but stage-1 persistence writes only the
representable subset to current model fields:

- `include` categories
- `exclude` categories

Stage-1 behavior details:

- `join` (`AND`/`OR`) and `depth` are editable UI metadata in this slice.
- Save path currently maps rows to flat include/exclude sets.
- Existing virtual include/exclude criteria remain preserved and unchanged.

Rationale:

- Delivers immediate in-manager criteria editing without model changes.
- Keeps compatibility with current `Query` persistence surface.
- Allows iterative addition of representability validation/conversion before
  committing to a richer persisted expression model.

---

## 43. Item browsing uses one preview pane; `Tab` switches focus instead of cycling views

**Date**: 2026-02-18
**Relevant tasks**: T075, T076, T090

For normal item browsing, the TUI now uses a single lower preview pane instead
of separate top-level `inspect` and `item-details` panes.

This supersedes the normal-mode `Tab`/`Shift+Tab` view-cycling portion of
Decision 37.

Chosen behavior:

- `p` toggles the lower preview pane.
- Preview defaults to `Summary` (categories + note content).
- `o` toggles preview submode between `Summary` and `Provenance`.
- `Tab`/`Shift+Tab` switches focus between board and preview when preview is open.
- `j/k` acts on the focused pane (item selection on board, scroll in preview).
- View switching in normal mode uses `,` and `.` (with existing F-key palette
  entry points unchanged).

Additional rule:

- Unassign-from-provenance (`u`) is available when preview is focused in
  `Provenance` mode; inspect provenance is still available but no longer
  presented as a separate top-level pane.

Rationale:

- Reduces top-level mode clutter and keeps item context in one place.
- Makes preview behavior discoverable (`p` to open, `o` to drill in) while
  preserving advanced provenance operations.
- Resolves keybinding conflict by reserving `Tab` for focus management rather
  than view cycling.

---

## 44. View Manager save is gated by representability; section/unmatched authoring is reachable from manager

**Date**: 2026-02-18
**Relevant tasks**: T090, T091

Given current persistence is a flat `include`/`exclude` query set, the View
Manager now blocks save when criteria rows are not representable.

Current save gate rejects rows that use:

- `OR` joins (beyond row 1)
- nesting depth (`depth > 0`)
- duplicate/conflicting category rows

Additionally, section and unmatched authoring are now reachable directly from
the full-screen manager:

- Sections pane supports `N`/`x`/`[`/`]` for add/remove/reorder.
- `Enter` from Sections opens section editor flow and returns to manager with
  draft changes.
- `u` from Sections opens unmatched settings and returns to manager with draft
  changes.
- Exiting manager with `Esc`/`q` discards unsaved manager draft changes
  (explicit `s` is required to persist).

Rationale:

- Prevents silently lossy saves for boolean row expressions that current model
  cannot persist exactly.
- Keeps section/unmatched workflows anchored in the manager instead of forcing a
  separate top-level editor path.

---

## 45. Remove actions may clear any assignment, including manual ones; user vetoes are the counterweight

**Date**: 2026-07-17

A category's `Remove` action clears the target assignment regardless of its
source — manual assignments included. This is the Lotus Agenda behavior
("Remove assignment from... all items that are assigned to the current
category") and it is what makes the canonical workflow work: a `Done`
category with a Remove→`Inbox` action must clear `Inbox` even though the
user filed the item there by hand.

The user's protection against unwanted automation is the **negative
assignment (veto)**: manually unassigning an automatically assigned category
records a per-item veto that blocks the engine from re-assigning it (Agenda's
`-` marker). Rules can be strong because the user's "no" is stronger.

Alternatives considered and rejected:

- *Remove never clears manual assignments* (Travel Planner's guard): safer
  default, but it breaks Done-style cleanup rules on manually filed items and
  makes rule behavior depend on invisible provenance.
- *Per-action `force` flag*: more machinery for a distinction users would
  have to configure and remember.

---

## 46. Rejecting a suggestion is a veto

**Date**: 2026-07-17

Rejecting a classification suggestion for a category records the same
per-(item, category) veto that manually unassigning a machine-made assignment
does. Before this, rejection only blocked re-suggestion by the same provider —
the literal text matcher in auto-apply mode could still assign the very
category the user had just declined, which reads as "I said no and it came
back anyway."

One mental model: the user's "no" (veto) blocks every machine path; the user's
"yes" (manual assignment or accepting a suggestion) clears it.

---

## 47. Subsumption does not fire parent-category actions

**Date**: 2026-07-17

Agenda's manual describes special actions firing when an item is assigned "to
this category or to one of its children." Aglet deliberately diverges: actions
fire only for the category that received the assignment event, never for
ancestors reached via subsumption.

Rationale: subsumption assignments are bookkeeping (an assigned descendant
implies its ancestors), and firing every ancestor's actions on every child
assignment would make rule behavior scale with hierarchy depth and be much
harder to reason about. A rule that should fire for a whole subtree can be
expressed directly: give the parent a profile condition on itself, or attach
the action to each child. If real workflows demand Agenda's inherited firing,
it can be added later as an opt-in category flag.

---

## 48. "last Friday" is the Friday just past; half-understood phrases set no date

**Date**: 2026-12-23

"last <weekday>" is the most recent such day before today. On a Friday, "last
Friday" is a week ago. It used to give the coming Friday, because the parser
found "Friday" and ignored the word before it.

When the words around a date phrase change its meaning in a way the parser does
not know, the item gets no date. "one week from today", "first Saturday of
November", "end of next month", and "next week on Friday" used to give the date
of the shorter phrase inside them, with no warning. An empty date is easy to
notice and fill in; a wrong one is not.

A weekday written before a calendar date does not replace it: "Friday, Jan 8" is
January 8.

---

## 49. A datebook keeps its columns and sort in its first section

**Date**: 2026-12-23

A datebook makes its sections from dates, so `View.sections` had no use there.
Its first entry now holds the columns, sort, and card size that every interval
shares, and `View::layout_section` is the one place that says so. The other
choice was a second set of the same fields in `DatebookConfig`, which every
column, total, and sort function would have had to handle too.

`view section add` and `remove` refuse a datebook, because no section with its
own title or filter would ever be shown.

A sort is stored on the section it orders. An exclusive category sorts in the
order of its children, which is how a priority is ranked; other categories hold
several values per item and sort by name.

---

## 50. A date category means the item has that date

**Date**: 2026-12-23

A category of type `date` gives an item a second date, such as `Due`. An item is
under it exactly when it has a date there. The other choice was to allow a date
category without a date, so that the word "due" in a title could assign it. Then
"has no Due" would have two meanings, and filters could not say "not answered".

So only the user can assign one, by giving a date. Name matches, the LLM,
conditions, actions, and inserting into a section all skip it. An action that
targets one is refused when it is added.

The date is in its own column, `assignments.date_value`, next to
`numeric_value`. This makes the schema v22. Matt decided the rest: a repeat moves
these dates by as many days as `When`, and the CLI sets them with the same
`--value` that sets numbers. Plan: `docs/plans/date-categories.md`.

## 51. Restoring a deleted item brings back all of it

**Date**: 2026-12-24

The deletion log kept an item's text, dates, and categories. A restore lost its
links, repeat, creation date, and the categories it had been kept out of. Undoing
a delete in the TUI went another way and also ran the category rules again.

The log now holds all of that, in six new columns, and both use
`Aglet::restore_deleted_item`. This makes the schema v23, which Matt agreed to
before v0.3.0. Opening an older file adds the columns after writing
`<file>.v<version>-backup.ag`; to go back, install the earlier build and use that
copy. Entries logged before the upgrade restore what they have.

A link needs both items. When both were deleted, restoring the first writes the
link to the log entry of the second, so it returns with that one, in either order.

## 52. Match all needs the text on every run

**Date**: 2026-12-24

`target.md` says a category in mode `all` needs its text match, when that is on,
and every condition. Changing a category followed that. Saving an item did not:
the text alone assigned the category, and so did the conditions alone. Items
therefore left the category when it was edited and came back when they were.

Both now follow the spec. Turning off text matching for the category, or for the
whole file, leaves only the conditions. The CLI says so when it sets mode `all`,
and the TUI says so above the list of rules.

## 53. A datebook with an End date repeats the item in each section

**Date**: 2026-12-24

A datebook can name a second date as its End. An item is then in every section
from its start to its end, as one row in each. The other choice was one row with
a bar across the days, which a list of sections cannot draw.

Three things follow. A total counts the full amount in every section, so it
matches the rows above it. An item with only an end is in that date's section, so
no deadline disappears. After an edit the cursor stays in the section it was in,
when the item is still there. Plan: `docs/plans/datebook-end-date.md`.

## 54. A PDF is laid out in characters

**Date**: 2026-12-24

`aglet view pdf` uses one fixed-width font, IBM Plex Mono, which is built into the
binary. A column is then a number of characters, so the page is laid out like a
text table and only the drawing knows about points. No font is read from the
system, so a view looks the same on every machine. The cost is that characters
Plex Mono lacks, such as Chinese, show as boxes; the command names them.

`view show` and the PDF take their rows from the same functions, `view_groups` and
`section_table`, so they agree on order, cells, and totals. `krilla` writes the
file. The other libraries looked at are in `docs/plans/pdf-output.md`.
