---
title: Feature Parity Gaps
updated: 2026-12-23
---

# Domain and Product Gaps

What `docs/specs/product/target.md` describes and Aglet does not do. For the
comparison with Lotus Agenda itself, see
`docs/reference/lotus-agenda-gap-analysis.md`.

The February 2026 version of this file also listed recurrence, numeric values,
column totals, condition modes, category aliases, suggestion review, and undo.
All of those have shipped.

## Model

- **Date values on categories.** They have storage and CLI. The TUI cannot set
  one, and conditions and datebooks cannot use one. Plan:
  `docs/plans/date-categories.md`.
- **Text values on categories.** `target.md` lists them; nothing has needed them.

## Dates

- The parser reads the phrases people use most. It does not read "end of next
  month", "first Saturday of November", "one week from today", or day-first
  numbers such as 23/12/26. It sets no date for those
  (`docs/decisions/product-decisions.md` 48).

## Data integrity

- Some row decoding in `crates/aglet-core/src/store.rs` replaces a malformed
  value with a default (`unwrap_or_default`) and reports nothing.
- Restoring a deleted item does not bring back its links, repeat rule, or
  creation date.
