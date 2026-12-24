---
title: PDF Output of a View
status: draft
created: 2026-12-24
updated: 2026-12-24
---

# PDF Output of a View

## Problem

A view can be read in the TUI or as text from the CLI. There is no file you can
send to someone, read on a tablet, or keep as a record of how things stood. The
courses print schedules, memo lists and budgets. Aglet will not print to paper, but
it should write the page as a PDF.

## Result

```bash
aglet view pdf Budget                       # writes Budget.pdf
aglet view pdf Schedule -o plan.pdf --landscape
aglet view pdf Memos --notes
```

The PDF holds what `view show` holds: the view's title, its sections in order, its
columns, sort, aliases and totals. The CLI comes first. A key in the TUI can call
the same code later.

## Design

**One source of rows.** `view show` already works out sections, cells and totals.
The PDF takes the same values, so the two cannot disagree. Where that code writes
straight to the terminal, it is first split into "work out the rows" and "write
them", with no change in what `view show` prints.

**How the PDF is made.** The choices, with versions as of 2026-12-24:

| Choice | For | Against |
|---|---|---|
| `krilla` 0.8 | Embeds and subsets fonts, gives selectable text. MIT or Apache-2.0 | A new dependency. Needs Rust 1.92 |
| `pdf-writer` 0.16 | Smallest. Writes PDF objects directly | Font embedding would be our own code |
| `typst` 0.15 | Does all the layout | A whole typesetting system inside a small tool |
| `printpdf` 0.14 | Maintained, also reads PDFs | Large, for features Aglet does not need |
| Write HTML and let a browser print it | No dependency | Not a PDF, and page breaks depend on the browser |

Recommended: `krilla`, with IBM Plex Mono built in (Open Font License). In a fixed
width font a column is a number of characters, so the layout is the CLI's table
layout plus page breaks. No system fonts are used, so the same view gives the same
page on every machine.

**Page.** Black on white. The view's title and the date at the top of page one; the
view's name and "page 2 of 5" at the foot of each page. Portrait unless
`--landscape`. The title column takes the width left by the others, and long titles
wrap.

**Page breaks.** A section heading stays with its first item. A section that
continues repeats its heading and column heads. A total stays with the last item.

**Empty sections** follow the view's own setting: shown, one line, or left out.

**Existing files.** An existing file is not overwritten without `--force`.

## Steps

Each step works on its own.

1. Split "work out the rows" from "write them" in `view show`. Its current tests
   must pass unchanged.
2. Try the library: one page, one table, the built-in font. Measure what it adds
   to the binary and check that all five release targets still build. Stop and
   report if either is bad.
3. The page layout, with tests on where lines and pages break. Tests read the
   layout, not the PDF bytes.
4. `aglet view pdf` with its options, and the docs.
5. `--notes`: each item's note under its row.

The feature only reads the database. To undo it, remove the command and the
dependency.

## Not included

- Printing to paper, headers and footers you can edit, and fonts to choose from.
- Colour, and lanes side by side. A view with horizontal lanes prints its sections
  one after another.
- Links, checkboxes or form fields in the PDF.

## Questions for Matt

1. Letter or A4 by default? Recommended: Letter, with `--paper a4`.
2. The built-in font adds to the size of the binary for everyone. Is that fine, or
   should PDF output be a build option? Recommended: built in, if step 2 finds the
   whole feature adds less than about 3 MB.
3. Is IBM Plex Mono right for the page as well, or do you want a proportional font?
   Recommended: Plex Mono. It looks like Aglet and keeps the layout simple.
4. A key in the TUI in the first version? Recommended: no, the CLI first.
