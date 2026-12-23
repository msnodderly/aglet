# aglet

aglet is a free-form personal information manager (PIM) modeled after [Lotus
Agenda](https://en.wikipedia.org/wiki/Lotus_Agenda), re-imagined as a modern
TUI.

It allows you to input unstructured notes and to-dos, then categorize them
either manually or with automatic rules based on the text (in aglet there is
experimental support for LLM-based categorization).

This is a project I've had in my mind for literally 20 years, ever since watching the slow motion [Chandler](https://www.dreamingincode.com/) disaster unfold in realtime back in the mid-2000's and learning about the original (ancient, even then) Lotus Agenda that was its inspiration.


Currently I use this software to manage my GTD-style todo list, track basic
financial budgets and recurring bills, and track motorcycle maintenance. It
also acts as a backing store for my own personal knowledgebase db, inspired by
Andrej Karpathy's [LLM
wiki](https://gist.github.com/karpathy/442a6bf555914893e9891c11519de94f)
concept, and Garry Tan's [gbrain](https://github.com/garrytan/gbrain).


Aglet views act as dashboards over the same database: todo lists, project plans, research notes, finance tracking, and agenda items are all saved perspectives of the same items, organized by categories.

Screenshot:

![Aglet Areas Dashboard showing categorized work, personal, health, finance, and motorcycle sections with custom columns and totals](docs/images/aglet-areas-dashboard.png)


## Installation

### Homebrew (macOS and Linux)

```bash
brew install msnodderly/tap/aglet
```

Or tap first, then install:

```bash
brew tap msnodderly/tap
brew install aglet
```

Installs the latest tagged release for your platform (macOS arm64/x86_64, Linux
x86_64/arm64). Upgrade later with `brew upgrade aglet`.

### Prebuilt binaries

Download the tarball for your platform from the
[releases page](https://github.com/msnodderly/aglet/releases), extract it, and
put the `aglet` binary on your `PATH`. Each release ships a `.sha256` checksum.

### From source

```bash
cargo install --path crates/aglet-cli
```


## Manual

The user manual is available in three formats:

- **HTML** — <https://msnodderly.github.io/aglet/>
- **PDF** — <https://msnodderly.github.io/aglet/aglet-manual.pdf> (typeset book)
- **Markdown** — [Concepts](docs/aglet-manual.md) · [TUI Guide](docs/aglet-tui.md) · [CLI Reference](docs/aglet-cli.md)


## What was Lotus Agenda?

1. Kapor et al ACM paper (1990):
   - PDF: https://dl.acm.org/doi/pdf/10.1145/79204.79212

2. James Fallows Atlantic article (May 1992):
   - PDF: [Hidden Powers: Agenda Can Organize Your Life Better Than Ordinary Programs](https://cdn.theatlantic.com/media/archives/1992/05/269-5/132676110.pdf) 

## What is aglet?

aglet is a terminal UI for managing items, categories, views, and item dependency
links. It also includes a CLI, primarily for ease of use by LLM coding agents.

It currently implements the basic feature set of Lotus Agenda. aglet's
keybindings are different, but otherwise pretty much all of the historical
Agenda articles and tutorials you can find online can be accomplished within
aglet.

Of the original Lotus Agenda, Wikipedia notes 
> Its flexibility proved to be its weakness. New users confronted with so
> much flexibility were often overpowered by the steep learning curve required
> to use the program.

But aglet is experimental software built by and for a single person (me). Part
of the motivation is to revisit some of these concepts and see if there is
anything to be learned, are there concepts or ideas ready to be revived 35+
years later. If anyone else actually decides to use it or finds it  useful, that 
will be a fun bonus.

## Quick Start

```bash
cargo run --bin aglet -- --db aglet-features.ag
cargo run --bin aglet -- --db aglet-features.ag list --view "All Items"
```

Running `aglet` without a subcommand opens the TUI.  

## Getting Started

aglet stores everything in a SQLite database file. The examples below use
`getting-started.ag`; replace that path with any `.ag` file you want to keep
using.

```bash
cargo run --bin aglet -- --db getting-started.ag
```

The first screen is a view over your items. If the database is new, aglet
creates the built-in categories and the `All Items` view for you. Press `?` at
any time to open the full in-app help panel.

### Add items

1. Press `n` to open the new-item editor.
2. Type an item, such as `Review Work budget Friday`.
3. Use `Tab` to move through the editor fields. Add a note if you want longer
   context.
4. Press `Ctrl-S` to save from any editor field. `Enter` also saves from the
   title field; `Esc` cancels.
5. Repeat for a few more items, such as `Buy groceries` or `Schedule motorcycle
   maintenance next week`.

aglet parses dates from item text when it can, and matching category names in
the item text or note can be assigned automatically.

![Aglet Add Item panel with description, note, and category checklist fields](docs/images/aglet-add-new-item.png)

### Add categories

Categories are the basic filing system. A category can be assigned manually,
or, when implicit string matching is enabled, aglet can assign it automatically
when the category name appears in an item's text or note.

1. Press `c` or `F9` to open the category manager.
2. Press `n` to create a category at the selected category's level, or `N` to
   create a child category.
3. Enter names like `Work`, `Personal`, and `Urgent`.
4. Use the details pane to adjust category settings such as exclusivity,
   implicit matching, and notes.
5. Press `S` or `Ctrl-S` to save category edits, then `Esc` to return to the
   main view.

To assign a category manually, return to the main view, select an item, press
`a`, choose a category, and press `Space` to toggle the assignment without
closing. Press `Enter` to apply the current result and close the picker. Press
`/` to filter categories; from the filter box, `Tab`, `Shift-Tab`, `Up`, or
`Down` returns focus to the narrowed list.

Category manager:
![Aglet Category Manager with a category tree, category flags, matching rules, actions, and notes](docs/images/aglet-category-manager.png)

### Add views

Views are saved lenses over the same item database. A view can focus on a
category, hide completed items, and group matching items into sections.

1. Press `v`, `V`, or `F8` to open the view picker.
2. Press `n` to create a new view.
3. Name it something like `Work Queue`.
4. Add criteria such as include `Work` and exclude `Done`.
5. Add sections if you want grouped lanes, such as an `Urgent` section that
   includes the `Urgent` category.
6. Press `S` or `Ctrl-S` to save the view.

Include criteria are AND-based, so a view with both `Work` and `Urgent`
includes only items that have both categories. Use OR criteria when any one of
several categories should match.

Views list:
![Aglet View Palette listing saved views over a finance review board](docs/images/aglet-view-palette.png)

The view editor configures filters, sections, columns, layout, aliases, and
preview behavior.

View manager:
![Aglet View Editor for a Finance and Cost Review view with section details and live preview](docs/images/aglet-view-editor.png)

### Example saved views

A research view can group reference notes and follow-up work while sharing the
same status model as task views.

![Aglet Agenda Research view with reference and LLM Wiki sections](docs/images/aglet-agenda-research-view.png)

A finance view can use numeric columns and section totals for budgets, renewal
costs, or maintenance planning.

![Aglet Finance and Cost Review view showing custom columns and per-section sums](docs/images/aglet-finance-cost-review.png)

A Project dashboard can show the same items grouped by project with task metadata
such as status, priority, dates, and effort.

![Aglet Projects Dashboard showing Project Orion, LLM Wiki, Aglet, and Project Lyra sections with status and effort columns](docs/images/aglet-projects-dashboard.png)

The same project work can also be viewed Kanban-style by status, with horizontal
lanes for Not Started, In Progress, Waiting/Blocked, and Completed.

![Aglet Status by Project Kanban view with project tasks arranged in status lanes](docs/images/aglet-status-by-project-kanban.png)

Datebook views bucket dated items into calendar ranges, making upcoming work,
appointments, renewals, and deadlines visible together.

![Aglet Scheduling datebook view with weekly date buckets and dated items](docs/images/aglet-datebook-scheduling-view.png)

### Keybinding Cheat Sheet

<!-- BEGIN GENERATED KEYMAP (regenerate: UPDATE_README=1 cargo test -p aglet-tui readme_keymap) -->
| Area | Keys | Action |
| --- | --- | --- |
| Items | `n` | Add a new item to the focused section |
| Items | `Enter` | Open the item full screen; add one when empty |
| Items | `e` | Edit the title |
| Items | `w` | Set the date |
| Items | `a` | Set categories (assign picker for a selection) |
| Items | `o` | Write in the note |
| Items | `d / D` | Toggle done on selected item(s) |
| Items | `r / x` | Remove from view / delete selected item(s) |
| Items | `b / B` | Link: blocked by / blocks another item |
| Items | `=` | Classify selected item(s) now |
| Items | `p / i` | Toggle the side pane / switch it to info |
| Items | `PgUp/PgDn` | Scroll the side pane |
| Selection | `Space` | Toggle selection on current item |
| Selection | `a/d/x/=` | Batch assign, done, delete, or classify |
| Selection | `b / B` | Link selected items with a dependency |
| Selection | `Esc` | Clear selection |
| Navigation | `↑/k ↓/j` | Move between items |
| Navigation | `←/h →/l` | Move between sections or columns |
| Navigation | `Tab/S-Tab` | Next / previous section; J/K jump section |
| Navigation | `[/] or S-↑/S-↓` | Move item to previous / next section |
| Navigation | `m / z` | Cycle lane layout / card size |
| Search | `/ / g/` | Search focused section / all sections |
| Search | `Esc` | Clear active section filter |
| Columns | `Enter` | Edit column value (on a column cell) |
| Columns | `+/-` | Add / remove board column |
| Columns | `H/L` | Move board column left / right |
| Columns | `f` | Cycle numeric column format |
| Columns | `F` | Cycle numeric column summary (Sum/Avg/Min/Max) |
| Columns | `s/S or </>` | Sort section by column (asc / desc) |
| Views | `v/V/F8 ,/. ga` | Views, previous/next view, All Items |
| Datebook | `{/} (/) 0` | Step previous / next bucket; (/) step window; 0 today |
| Global | `C` | Review pending classification suggestions |
| Global | `g s / F10` | Open Global Settings |
| Global | `c / F9` | Open the category manager |
| Global | `u` | Toggle hide-dependent-items filter |
| Global | `Ctrl-G` | Edit the note or title in $EDITOR |
| Global | `Ctrl-L` | Reload data from disk |
| Global | `Ctrl-Z` | Undo |
| Global | `C-S-Z` | Redo |
| Global | `?` | Toggle this help panel |
| Global | `q` | Quit |
<!-- END GENERATED KEYMAP -->

## Standalone Binary Build

Build a release-mode standalone package for the current platform:

```bash
scripts/build-standalone-aglet.sh
```

The package is written to `dist/aglet-<version>-<platform>.tar.gz` with a
matching SHA-256 checksum file. GitHub Actions runs the same procedure on every
pull request, publishes the packaged binaries to the rolling `aglet-latest`
prerelease when changes land on `main` or `master`, and cuts a versioned release
(updating the Homebrew tap) when a `v*.*.*` tag is pushed.

### Cutting a release

1. Bump the `version` in `crates/aglet-cli/Cargo.toml` (the release workflow
   fails if the tag and crate version disagree).
2. Commit, then tag and push:

   ```bash
   git tag v0.1.0
   git push origin v0.1.0
   ```

The workflow builds all platforms, publishes the `v0.1.0` GitHub release, and
regenerates `Formula/aglet.rb` in `msnodderly/homebrew-tap`. The tap push
requires a `HOMEBREW_TAP_TOKEN` repository secret — a fine-grained or classic
personal access token with **Contents: write** on `msnodderly/homebrew-tap`.

## License

aglet is licensed under the [GNU General Public License v3.0 or later](LICENSE).

## References

- Bob Newell's Agenda Page. — Archive of original documentation, FAQs, macros,
  and add-ons. <https://www.bobnewell.net/agenda.html>
- Kapor, M., Belove, E., Kaplan, J. (1990). "AGENDA: A Personal Information
  Manager." *Communications of the ACM*, 33(7). — The foundational paper
  describing the item/category data model.
  [PDF](https://dl.acm.org/doi/pdf/10.1145/79204.79212) ·
  [DOI](https://dl.acm.org/doi/10.1145/79204.79212)
- Fallows, James. (May 1992). "Hidden Powers: Agenda Can Organize Your Life Better
  Than Ordinary Programs." *The Atlantic Monthly*. — The best plain-English
  description of what Agenda does and why it matters.
  [PDF](https://cdn.theatlantic.com/media/archives/1992/05/269-5/132676110.pdf) ·
  [Draft text mirror](https://www.bobnewell.net/agenda/atlantic.txt.html)
- Ormandy, Tavis. (2020). "Lotus Agenda." — Modern hands-on exploration with
  working examples. <https://lock.cmpxchg8b.com/lotusagenda.html>
