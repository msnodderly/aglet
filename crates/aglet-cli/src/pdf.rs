//! `aglet view pdf`: a view as pages of fixed-width text.
//!
//! [`layout`] turns the groups of a view into pages of lines, counted in
//! characters. [`draw`] writes those pages as a PDF. Only `draw` knows about
//! points, fonts, and krilla.

use crate::*;
use krilla::geom::{PathBuilder, Point};
use krilla::metadata::Metadata;
use krilla::page::PageSettings;
use krilla::paint::Stroke;
use krilla::text::{Font, GlyphId, KrillaGlyph};
use skrifa::MetadataProvider;
use std::collections::BTreeSet;

const REGULAR: &[u8] = include_bytes!("../fonts/IBMPlexMono-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../fonts/IBMPlexMono-Bold.ttf");

/// Sizes in points. Every Plex Mono character is 0.6 of the font size wide.
const ADVANCE: f32 = 0.6;
const FONT_SIZE: f32 = 9.0;
const TITLE_SIZE: f32 = 14.0;
const LINE_HEIGHT: f32 = 13.0;
const MARGIN: f32 = 48.0;

/// Between two columns of a table, in characters.
const GAP: usize = 2;
/// The column at the left of every table that marks done items.
const DONE_WIDTH: usize = 2;
/// Columns are not made narrower than a date.
const MIN_COLUMN: usize = 10;

pub(crate) fn cmd_view_pdf(store: &Store, args: ViewPdfArgs) -> CliResult {
    let view = view_by_name(store, &args.name)?;
    let categories = store.get_hierarchy()?;
    let mut items = store.list_items()?;
    if args.name.eq_ignore_ascii_case(READY_QUEUE_VIEW_NAME) {
        let claimable = claimable_item_ids(store, &items, resolved_workflow_or_err(store)?)?;
        items.retain(|item| claimable.contains(&item.id));
    }
    let blocked = blocked_item_ids(store, &items)?;
    let today = jiff::Zoned::now().date();
    let mut result = resolve_view(&view, &items, &categories, today);
    if view.hide_dependent_items {
        result.retain_items(|item| !blocked.contains(&item.id));
    }

    let (short, long) = args.paper.points();
    let (width, height) = if args.landscape {
        (long, short)
    } else {
        (short, long)
    };
    let sheet = Sheet::fitting(width, height);
    let groups = page_groups(&view, view_groups(result), &categories, args.notes);
    let subtitle = match view.hide_dependent_items {
        true => format!("{today}  Blocked items are hidden"),
        false => today.to_string(),
    };
    let pages = layout(&view.name, &subtitle, &groups, sheet)?;
    let (bytes, missing) = draw(&view.name, &pages, width, height)?;

    let path = args
        .output
        .unwrap_or_else(|| PathBuf::from(default_file_name(&view.name)));
    write_new_file(&path, &bytes, args.force)?;
    if !missing.is_empty() {
        let missing: Vec<String> = missing.iter().map(char::to_string).collect();
        eprintln!(
            "warning: the PDF's font does not have these characters, which show as boxes: {}",
            missing.join(" ")
        );
    }
    let count = pages.len();
    let plural = if count == 1 { "" } else { "s" };
    println!("wrote {} ({count} page{plural})", path.display());
    Ok(())
}

/// The view's name as a file name in the current folder.
fn default_file_name(view_name: &str) -> String {
    let safe = view_name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-");
    // A leading dot would hide the file.
    format!("{}.pdf", safe.trim().trim_start_matches('.'))
}

fn write_new_file(path: &std::path::Path, bytes: &[u8], force: bool) -> CliResult {
    let mut options = fs::OpenOptions::new();
    options.write(true);
    if force {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    let written = options
        .open(path)
        .and_then(|mut file| file.write_all(bytes));
    written.map_err(|err| {
        let path = path.display();
        if err.kind() == io::ErrorKind::AlreadyExists {
            format!("{path} already exists; pass --force to replace it, or -o for another file")
        } else {
            format!("cannot write {path}: {err}")
        }
        .into()
    })
}

// ── What goes on the pages ──────────────────────────────────────────

struct PageGroup {
    title: Option<String>,
    /// `None` for a heading with nothing of its own under it.
    table: Option<PageTable>,
}

struct PageTable {
    headers: Vec<String>,
    item_column: usize,
    numeric: Vec<bool>,
    rows: Vec<PageRow>,
    totals: Option<Vec<String>>,
}

struct PageRow {
    is_done: bool,
    cells: Vec<String>,
    note: Option<String>,
}

fn page_groups(
    view: &View,
    groups: Vec<ViewGroup>,
    categories: &[Category],
    notes: bool,
) -> Vec<PageGroup> {
    // As on the board, a category is shown by its alias in cells.
    let mut names = category_name_map(categories);
    let aliases = view.category_aliases.iter();
    names.extend(
        aliases
            .filter(|(_, alias)| !alias.trim().is_empty())
            .map(|(id, alias)| (*id, alias.trim().to_string())),
    );
    // As on the board, hidden sections are shown when every section is empty.
    let has_items = |group: &ViewGroup| group.items.as_ref().is_some_and(|i| !i.is_empty());
    let hide_empty = view.empty_sections == EmptySections::Hide && groups.iter().any(has_items);

    let mut out: Vec<PageGroup> = Vec::new();
    // The heading of a section with subsections, until one of them is shown.
    let mut held: Option<PageGroup> = None;
    for group in groups {
        let empty = !has_items(&group);
        let Some(items) = group.items else {
            held = Some(PageGroup {
                title: group.title.map(|title| clean(&title)),
                table: None,
            });
            continue;
        };
        if empty && hide_empty {
            continue;
        }
        out.extend(held.take().filter(|_| group.is_subsection));
        let title = group
            .title
            .map(|title| format!("{} ({})", clean(&title), items.len()));
        let collapsed = empty && view.empty_sections == EmptySections::Collapse;
        let table = (!collapsed).then(|| {
            let sort = |index| section_sort_keys(view, index, &[]);
            let table = group
                .section_index
                .and_then(|i| section_table(view, i, &items, &names, sort(i), categories));
            let mut table = table.unwrap_or_else(|| {
                let sort = group.section_index.map_or(&[][..], sort);
                plain_table(&items, &names, sort, categories)
            });
            let label = view.item_column_label.as_deref().map(str::trim);
            let label = label.filter(|label| !label.is_empty()).unwrap_or("Item");
            table.headers[table.item_column] = label.to_string();
            page_table(table, notes)
        });
        out.push(PageGroup { title, table });
    }
    out
}

/// The board's own columns, for a section that defines none.
fn plain_table<'a>(
    items: &'a [Item],
    names: &HashMap<CategoryId, String>,
    sort_keys: &[SortKey],
    categories: &[Category],
) -> SectionTable<'a> {
    let rows = sorted_rows(items, sort_keys, categories);
    let rows = rows.into_iter().map(|item| {
        let when = item.when_date.map(aglet_core::dates::format_human_datetime);
        let leaves = display_category_ids(item, categories);
        let leaves: Vec<&str> = leaves
            .iter()
            .filter_map(|id| names.get(id).map(String::as_str))
            .collect();
        let cells = vec![
            item.text.clone(),
            when.unwrap_or_default(),
            leaves.join(", "),
        ];
        (item, cells)
    });
    SectionTable {
        headers: vec![String::new(), "When".to_string(), "Categories".to_string()],
        item_column: 0,
        numeric: vec![false; 3],
        rows: rows.collect(),
        totals: None,
    }
}

fn page_table(table: SectionTable<'_>, notes: bool) -> PageTable {
    let totals = table.totals.map(|totals| {
        let mut cells: Vec<String> = totals
            .into_iter()
            .map(|total| {
                // The label first, so that the digits line up with the column.
                total.map_or_else(String::new, |(summary_fn, value)| {
                    format!("{} {value}", summary_fn.label())
                })
            })
            .collect();
        cells[table.item_column] = "Total".to_string();
        cells
    });
    let rows = table.rows.into_iter().map(|(item, cells)| PageRow {
        is_done: item.is_done,
        cells: cells.iter().map(|cell| clean(cell)).collect(),
        note: item
            .note
            .clone()
            .filter(|note| notes && !note.trim().is_empty()),
    });
    PageTable {
        rows: rows.collect(),
        headers: table.headers.iter().map(|header| clean(header)).collect(),
        item_column: table.item_column,
        numeric: table.numeric,
        totals,
    }
}

/// One line of text: white space becomes single cells, and characters that take
/// no cell are left out.
fn clean(text: &str) -> String {
    let no_cell = |ch: &char| matches!(ch, '\u{200B}'..='\u{200F}' | '\u{FE00}'..='\u{FE0F}');
    text.trim_end()
        .chars()
        .map(|ch| if ch.is_whitespace() { ' ' } else { ch })
        .filter(|ch| !ch.is_control() && !no_cell(ch))
        .collect()
}

// ── Layout, in characters ───────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Title,
    Bold,
    Plain,
}

#[derive(Clone, Debug)]
struct Line {
    text: String,
    style: Style,
    /// Draw a thin line across the page under it.
    ruled: bool,
}

impl Line {
    fn new(style: Style, text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            text: text.trim_end().to_string(),
            style,
            ruled: false,
        }
    }

    fn ruled(mut self) -> Self {
        self.ruled = true;
        self
    }
}

/// How many characters fit across a page and lines down it, not counting the
/// foot of the page.
#[derive(Clone, Copy, Debug)]
struct Sheet {
    columns: usize,
    lines: usize,
}

impl Sheet {
    fn fitting(width: f32, height: f32) -> Self {
        let fit = |length: f32, step: f32| ((length - 2.0 * MARGIN) / step).floor() as usize;
        Self {
            columns: fit(width, FONT_SIZE * ADVANCE),
            // Two lines are kept for the page number.
            lines: fit(height, LINE_HEIGHT) - 2,
        }
    }
}

/// The pages under construction.
struct Pager {
    pages: Vec<Vec<Line>>,
    lines: usize,
}

impl Pager {
    fn page(&mut self) -> &mut Vec<Line> {
        self.pages.last_mut().expect("there is always a page")
    }

    fn room(&mut self) -> usize {
        self.lines - self.page().len()
    }

    /// Adds lines, starting a page whenever one is full.
    fn push(&mut self, lines: impl IntoIterator<Item = Line>) {
        for line in lines {
            if self.room() == 0 {
                self.pages.push(Vec::new());
            }
            self.page().push(line);
        }
    }
}

fn layout(
    title: &str,
    subtitle: &str,
    groups: &[PageGroup],
    sheet: Sheet,
) -> CliResult<Vec<Vec<Line>>> {
    let mut pager = Pager {
        pages: vec![Vec::new()],
        lines: sheet.lines,
    };
    let title_columns = (sheet.columns as f32 * FONT_SIZE / TITLE_SIZE) as usize;
    let title = wrap(&clean(title), title_columns);
    pager.push(title.into_iter().map(|line| Line::new(Style::Title, line)));
    pager.push([Line::new(Style::Plain, subtitle)]);
    if groups.is_empty() {
        pager.push([
            Line::new(Style::Plain, ""),
            Line::new(Style::Plain, "No items"),
        ]);
    }

    // Tables with the same columns get the same widths, so that they line up.
    let mut widths: HashMap<&[String], Vec<ColumnWidth>> = HashMap::new();
    for table in groups.iter().filter_map(|group| group.table.as_ref()) {
        let columns = widths.entry(&table.headers).or_insert_with(|| {
            table
                .headers
                .iter()
                .map(|h| ColumnWidth::headed(h))
                .collect()
        });
        let rows = table.rows.iter().map(|row| &row.cells);
        for cells in rows.chain(&table.totals) {
            for (column, (cell, numeric)) in
                columns.iter_mut().zip(cells.iter().zip(&table.numeric))
            {
                column.hold(cell.chars().count(), *numeric);
            }
        }
    }

    // Headings of sections that hold only subsections, waiting for the first one.
    let mut pending: Vec<Line> = Vec::new();
    for group in groups {
        let heading = group.title.iter().flat_map(|title| {
            let lines = wrap(title, sheet.columns).into_iter();
            lines.map(|line| Line::new(Style::Bold, line))
        });
        let heading: Vec<Line> = heading.collect();
        if pending.is_empty() {
            pending.push(Line::new(Style::Plain, ""));
        }
        pending.extend(heading.iter().cloned());
        let Some(table) = &group.table else {
            continue;
        };
        let widths = fit_widths(
            &widths[table.headers.as_slice()],
            table.item_column,
            sheet.columns,
        )?;
        push_table(
            &mut pager,
            table,
            &widths,
            &heading,
            std::mem::take(&mut pending),
        );
    }
    // A section shown as its heading alone.
    if pending.len() > pager.room() {
        pager.pages.push(Vec::new());
    }
    pager.push(pending);
    Ok(pager.pages)
}

/// Adds a table under `opening`, its heading with a blank line above. A page that
/// continues the table repeats `heading` and the column heads.
fn push_table(
    pager: &mut Pager,
    table: &PageTable,
    widths: &[usize],
    heading: &[Line],
    mut opening: Vec<Line>,
) {
    let row_lines = |style, mark: &str, cells: &[String]| -> Vec<Line> {
        table_lines(mark, cells, widths, &table.numeric)
            .into_iter()
            .map(|text| Line::new(style, text))
            .collect()
    };
    let ruled_last = |mut lines: Vec<Line>| {
        if let Some(last) = lines.pop() {
            lines.push(last.ruled());
        }
        lines
    };
    let column_heads = ruled_last(row_lines(Style::Bold, "", &table.headers));
    opening.extend(column_heads.iter().cloned());

    let mut blocks: Vec<Vec<Line>> = table
        .rows
        .iter()
        .map(|row| {
            let mark = if row.is_done { "\u{2713}" } else { "" };
            let mut lines = row_lines(Style::Plain, mark, &row.cells);
            if let Some(note) = &row.note {
                let before = widths[..table.item_column].iter().map(|width| width + GAP);
                let indent = DONE_WIDTH + before.sum::<usize>() + 2;
                let columns = DONE_WIDTH + widths.iter().sum::<usize>() + GAP * (widths.len() - 1);
                let note = note.trim_end().lines().map(clean);
                let note = note.flat_map(|line| wrap(&line, columns - indent));
                lines.extend(
                    note.map(|line| {
                        Line::new(Style::Plain, format!("{}{line}", " ".repeat(indent)))
                    }),
                );
            }
            lines
        })
        .collect();
    if blocks.is_empty() {
        blocks.push(vec![Line::new(
            Style::Plain,
            format!("{}No items", " ".repeat(DONE_WIDTH)),
        )]);
    }
    if let Some(totals) = &table.totals {
        // The total stays with the last item.
        let last = ruled_last(blocks.pop().unwrap_or_default());
        let totals = row_lines(Style::Bold, "", totals);
        blocks.push(last.into_iter().chain(totals).collect());
    }

    let continued = || {
        let mut lines = heading.to_vec();
        if let Some(last) = lines.last_mut() {
            last.text.push_str(" continued");
        }
        lines.extend(column_heads.iter().cloned());
        lines
    };
    for block in blocks {
        // The first block brings the heading with it.
        let needed = opening.len() + block.len();
        let fits_on_a_page = needed.max(column_heads.len() + block.len()) <= pager.lines;
        let too_little_room = pager.room() < opening.len() + 3;
        if needed > pager.room() && (fits_on_a_page || too_little_room) {
            // No blank line above a heading at the top of a page.
            let top = match opening.is_empty() {
                true => continued(),
                false => opening.drain(..).skip(1).collect(),
            };
            pager.pages.push(top);
        }
        pager.page().append(&mut opening);
        for line in block {
            if pager.room() == 0 {
                pager.pages.push(continued());
            }
            pager.page().push(line);
        }
    }
}

/// How wide a column would like to be, and how narrow it can be made.
#[derive(Clone, Copy, Debug)]
struct ColumnWidth {
    wanted: usize,
    least: usize,
}

impl ColumnWidth {
    fn headed(header: &str) -> Self {
        let wanted = header.chars().count();
        Self {
            wanted,
            least: wanted.min(MIN_COLUMN),
        }
    }

    /// Makes room for a cell. A number is never broken over two lines.
    fn hold(&mut self, cell: usize, numeric: bool) {
        self.wanted = self.wanted.max(cell);
        let least = if numeric { cell } else { cell.min(MIN_COLUMN) };
        self.least = self.least.max(least);
    }
}

/// Widths that fill `columns` characters. The item column gets what the others
/// leave; when that is too little, the widest of the others give way.
fn fit_widths(natural: &[ColumnWidth], item: usize, columns: usize) -> CliResult<Vec<usize>> {
    let mut widths: Vec<usize> = natural.iter().map(|column| column.wanted).collect();
    let fixed = DONE_WIDTH + GAP * (widths.len() - 1);
    let wanted = widths[item].min(columns * 2 / 5).max(MIN_COLUMN);
    loop {
        let others = widths.iter().sum::<usize>() - widths[item] + fixed;
        let left = columns.saturating_sub(others);
        let can_shrink = |i: &usize| *i != item && widths[*i] > natural[*i].least;
        let widest = (0..widths.len())
            .filter(can_shrink)
            .max_by_key(|i| widths[*i]);
        match widest {
            Some(widest) if left < wanted => widths[widest] -= 1,
            _ if left >= MIN_COLUMN => {
                widths[item] = left;
                return Ok(widths);
            }
            _ => {
                return Err(
                    "the view's columns do not fit across the page; try --landscape, \
                            or remove a column"
                        .into(),
                )
            }
        }
    }
}

/// One table row as lines of text, each cell wrapped to its width.
fn table_lines(mark: &str, cells: &[String], widths: &[usize], numeric: &[bool]) -> Vec<String> {
    let wrapped: Vec<Vec<String>> = cells
        .iter()
        .zip(widths)
        .map(|(cell, width)| wrap(cell, *width))
        .collect();
    let height = wrapped.iter().map(Vec::len).max().unwrap_or(1);
    (0..height)
        .map(|index| {
            let cells = wrapped.iter().zip(widths).zip(numeric);
            let cells: Vec<String> = cells
                .map(|((lines, &width), numeric)| {
                    let text = lines.get(index).map_or("", String::as_str);
                    if *numeric {
                        format!("{text:>width$}")
                    } else {
                        format!("{text:<width$}")
                    }
                })
                .collect();
            let mark = if index == 0 { mark } else { "" };
            format!("{mark:<DONE_WIDTH$}{}", cells.join(&" ".repeat(GAP)))
        })
        .collect()
}

/// Breaks `text` at spaces into lines of at most `width` characters, and inside
/// a word only when the word alone is longer. Never returns no lines.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest: Vec<char> = text.chars().collect();
    while rest.len() > width {
        // A space just past the edge still ends a full line.
        let space = rest[..=width].iter().rposition(|ch| *ch == ' ');
        let words_before = space.is_some_and(|at| rest[..at].iter().any(|ch| *ch != ' '));
        let cut = space.filter(|_| words_before).unwrap_or(width);
        let line: String = rest.drain(..cut).collect();
        lines.push(line.trim_end().to_string());
        let spaces = rest.iter().take_while(|ch| **ch == ' ').count();
        rest.drain(..spaces);
    }
    if !rest.is_empty() || lines.is_empty() {
        lines.push(rest.into_iter().collect());
    }
    lines
}

// ── Drawing, in points ──────────────────────────────────────────────

/// A font and the way from its characters to its glyphs.
struct Face {
    font: Font,
    glyphs: skrifa::charmap::Charmap<'static>,
}

impl Face {
    fn new(bytes: &'static [u8]) -> CliResult<Self> {
        let font = Font::new(bytes.into(), 0).ok_or("cannot read the PDF's font")?;
        let glyphs = skrifa::FontRef::new(bytes)?.charmap();
        Ok(Self { font, glyphs })
    }
}

/// The PDF, and the characters that the font does not have.
fn draw(
    title: &str,
    pages: &[Vec<Line>],
    width: f32,
    height: f32,
) -> CliResult<(Vec<u8>, BTreeSet<char>)> {
    let (regular, bold) = (Face::new(REGULAR)?, Face::new(BOLD)?);
    let mut missing = BTreeSet::new();
    let mut document = krilla::Document::new();
    document.set_metadata(
        Metadata::new()
            .title(title.to_string())
            .creator(format!("aglet {}", env!("CARGO_PKG_VERSION"))),
    );
    let settings = PageSettings::from_wh(width, height).ok_or("bad page size")?;
    for (index, lines) in pages.iter().enumerate() {
        let mut page = document.start_page_with(settings.clone());
        let mut surface = page.surface();
        let mut text = |x: f32, y: f32, face: &Face, size: f32, text: &str| {
            let glyphs: Vec<KrillaGlyph> = text
                .char_indices()
                .map(|(at, ch)| {
                    let id = face.glyphs.map(ch).map_or_else(
                        || {
                            missing.insert(ch);
                            0
                        },
                        |id| id.to_u32(),
                    );
                    let range = at..at + ch.len_utf8();
                    KrillaGlyph::new(GlyphId::new(id), ADVANCE, 0.0, 0.0, 0.0, range, None)
                })
                .collect();
            let start = Point::from_xy(x, y);
            surface.draw_glyphs(start, &glyphs, face.font.clone(), text, size, false);
        };
        let baseline = |line: usize| MARGIN + LINE_HEIGHT * (line as f32 + 1.0) - 4.0;
        for (at, line) in lines.iter().enumerate() {
            let (face, size) = match line.style {
                Style::Title => (&bold, TITLE_SIZE),
                Style::Bold => (&bold, FONT_SIZE),
                Style::Plain => (&regular, FONT_SIZE),
            };
            text(MARGIN, baseline(at), face, size, &line.text);
        }
        let number = format!("page {} of {}", index + 1, pages.len());
        let number_width = number.chars().count() as f32 * FONT_SIZE * ADVANCE;
        let columns =
            ((width - 2.0 * MARGIN - number_width) / (FONT_SIZE * ADVANCE)) as usize - GAP;
        let foot = height - MARGIN;
        text(
            MARGIN,
            foot,
            &regular,
            FONT_SIZE,
            &shortened(&clean(title), columns),
        );
        text(
            width - MARGIN - number_width,
            foot,
            &regular,
            FONT_SIZE,
            &number,
        );

        surface.set_stroke(Some(Stroke {
            width: 0.5,
            ..Stroke::default()
        }));
        for (at, _) in lines.iter().enumerate().filter(|(_, line)| line.ruled) {
            let y = baseline(at) + 3.5;
            let mut path = PathBuilder::new();
            path.move_to(MARGIN, y);
            path.line_to(width - MARGIN, y);
            if let Some(path) = path.finish() {
                surface.draw_path(&path);
            }
        }
        surface.finish();
        page.finish();
    }
    let bytes = document
        .finish()
        .map_err(|err| format!("cannot make the PDF: {err:?}"))?;
    Ok((bytes, missing))
}

fn shortened(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let kept: String = text.chars().take(width.saturating_sub(1)).collect();
    format!("{}\u{2026}", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: usize, total: bool) -> PageTable {
        let row = |index: usize| PageRow {
            is_done: index == 1,
            cells: vec![format!("Item {index}"), "5".to_string()],
            note: None,
        };
        PageTable {
            headers: vec!["Item".to_string(), "Cost".to_string()],
            item_column: 0,
            numeric: vec![false, true],
            rows: (1..=rows).map(row).collect(),
            totals: total.then(|| vec!["Total".to_string(), "sum 5".to_string()]),
        }
    }

    fn group(title: &str, table: Option<PageTable>) -> PageGroup {
        PageGroup {
            title: Some(title.to_string()),
            table,
        }
    }

    /// Each page's lines, with `_` after a line that is ruled.
    fn pages(groups: &[PageGroup], columns: usize, lines: usize) -> Vec<Vec<String>> {
        let pages = layout("Plan", "today", groups, Sheet { columns, lines }).unwrap();
        let line = |line: &Line| line.text.clone() + if line.ruled { "_" } else { "" };
        let page = |page: &Vec<Line>| page.iter().map(line).collect();
        pages.iter().map(page).collect()
    }

    #[test]
    fn a_table_has_ruled_heads_done_marks_and_a_total() {
        assert_eq!(
            pages(&[group("Open", Some(table(2, true)))], 20, 20),
            [[
                "Plan",
                "today",
                "",
                "Open",
                "  Item          Cost_",
                "✓ Item 1           5",
                "  Item 2           5_",
                "  Total        sum 5",
            ]]
        );
    }

    #[test]
    fn a_page_break_keeps_headings_and_totals_with_their_items() {
        // Room for the headings of B but not its first item.
        let two = [
            group("A", Some(table(2, false))),
            group("B", Some(table(1, false))),
        ];
        let broken = pages(&two, 20, 10);
        assert_eq!(broken[0].len(), 7);
        assert_eq!(broken[1][0], "B");
        // Room for the last item but not the total.
        let broken = pages(&[group("A", Some(table(4, true)))], 20, 9);
        assert_eq!(broken[0].last().unwrap(), "  Item 3           5");
        assert_eq!(
            broken[1],
            [
                "A continued",
                "  Item          Cost_",
                "  Item 4           5_",
                "  Total        sum 5"
            ]
        );
        // The heading of a section goes where its first subsection goes.
        let nested = [
            group("A", Some(table(2, false))),
            group("Team", None),
            group("Ana", Some(table(1, false))),
        ];
        let broken = pages(&nested, 20, 11);
        assert_eq!(broken[1][..2], ["Team", "Ana"]);
    }

    #[test]
    fn an_item_longer_than_a_page_runs_on() {
        let mut long = table(1, true);
        let note: Vec<String> = (1..=12).map(|index| format!("note {index}")).collect();
        long.rows[0].note = Some(note.join("\n"));
        let broken = pages(&[group("A", Some(long))], 20, 8);
        let notes = broken.iter().flatten().filter(|line| line.contains("note"));
        assert_eq!(notes.count(), 12);
        assert_eq!(broken[0].last().unwrap(), "    note 2");
        assert_eq!(
            broken[1][..3],
            ["A continued", "  Item          Cost_", "    note 3"]
        );
        assert!(broken.iter().all(|page| page.len() <= 8));
        assert_eq!(
            broken.last().unwrap().last().unwrap(),
            "  Total        sum 5"
        );
    }

    #[test]
    fn text_wraps_at_spaces_and_inside_long_words() {
        assert_eq!(wrap("call the bank", 8), ["call the", "bank"]);
        assert_eq!(wrap("  - first point", 9), ["  - first", "point"]);
        assert_eq!(wrap("abcdefghij kl", 4), ["abcd", "efgh", "ij", "kl"]);
        assert_eq!(wrap("", 4), [""]);
    }

    #[test]
    fn wide_columns_give_way_to_the_item_until_nothing_fits() {
        let column = |header: &str, cell, numeric| {
            let mut column = ColumnWidth::headed(header);
            column.hold(cell, numeric);
            column
        };
        let item = column("Item", 40, false);
        let fit = |second, columns| fit_widths(&[item, second], 0, columns);
        assert_eq!(fit(column("Who", 60, false), 80).unwrap(), [32, 44]);
        assert_eq!(fit(column("Who", 6, false), 80).unwrap(), [70, 6]);
        // A long heading wraps over its numbers, which are never broken.
        assert_eq!(fit(column("Money spent", 12, true), 30).unwrap(), [14, 12]);
        assert_eq!(
            fit(column("Money spent on it", 4, true), 30).unwrap(),
            [12, 14]
        );
        assert!(fit(column("Cost", 12, true), 20).is_err());
    }

    #[test]
    fn empty_sections_follow_the_view() {
        let section = |title: &str, is_subsection, items| ViewGroup {
            title: Some(title.to_string()),
            is_subsection,
            section_index: Some(0),
            items,
        };
        let shown = |empty_sections| -> Vec<(String, bool)> {
            let mut view = View::new("Plan".to_string());
            view.empty_sections = empty_sections;
            let groups = vec![
                section("Team", false, None),
                section("Ana", true, Some(Vec::new())),
                section("Now", false, Some(vec![Item::new("Pay rent".to_string())])),
            ];
            let groups = page_groups(&view, groups, &[], false).into_iter();
            let shown = groups.map(|group| (group.title.unwrap(), group.table.is_some()));
            shown.collect()
        };
        let named = |title: &str, table| (title.to_string(), table);
        let (team, now) = (named("Team", false), named("Now (1)", true));
        let ana = |table| named("Ana (0)", table);
        assert_eq!(
            shown(EmptySections::Show),
            [team.clone(), ana(true), now.clone()]
        );
        assert_eq!(
            shown(EmptySections::Collapse),
            [team, ana(false), now.clone()]
        );
        assert_eq!(shown(EmptySections::Hide), [now]);
    }

    #[test]
    fn a_view_name_makes_a_safe_file_name() {
        assert_eq!(default_file_name("Q1/Q2: plan"), "Q1-Q2- plan.pdf");
        assert_eq!(default_file_name("../x"), "-x.pdf");
    }

    #[test]
    fn drawing_reports_characters_the_font_lacks() {
        let page = vec![Line::new(Style::Plain, "✓ café — 日本")];
        let (bytes, missing) = draw("Plan", &[page], 612.0, 792.0).unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        assert_eq!(missing.into_iter().collect::<String>(), "日本");
    }
}
