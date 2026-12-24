//! N5b's rules for a table: every legacy table gets the one shape that the
//! admin's editor stores (data-migration.md §7.1, N5b (3); editor.md §3.7
//! and §5.2 step 10).
//!
//! The reference is the editor: what its paste filter does to a table
//! (`normalizeTable` in admin/src/rich-text/paste/paste-structure.ts) and
//! what its load does to the cells (`cellHintStyle` in
//! admin/src/rich-text/extensions/site-table.ts, and `table_grid.rs` for the
//! spans). For each table, in document order:
//!
//! 1. **The caption** becomes a paragraph in front of the table
//!    ([`Rule::TableCaptionMoved`]), with its attributes, which N7 reviews.
//!    Blocks inside it are `structure.rs`'s, which splits the paragraph
//!    around them.
//! 2. A table **without a cell** goes ([`Rule::TableEmptyRemoved`]).
//! 3. **The table's own width** goes ([`Rule::TableWidthDropped`]): `width`,
//!    `min-width` and the `width` attribute. Everything else that a legacy
//!    table carries is N7's: it drops the `border`, `cellspacing` and
//!    `cellpadding` as planned, writes the locked declarations, and lists
//!    the rest for review.
//! 4. **One `tbody`** ([`Rule::TableSectionsMerged`]). The rows stand in the
//!    order in which a browser shows them today, whatever the order of the
//!    source: those of the first `thead`, then the other sections in their
//!    order, then those of the first `tfoot`. A `rowspan` ends with its
//!    section, as in a browser, before the sections meet. A `th` stays one.
//! 5. **The cells keep their layout.** A cell's `align`, `valign`,
//!    `bgcolor`, `width` and `height` become the declarations that a browser
//!    maps them to, in front of the cell's `style`, which wins as it does in
//!    a browser ([`Rule::CellAttributeMapped`],
//!    [`Rule::CellAttributeDropped`]). A value that a cell cannot store
//!    (`width="50%"`) stays for N7's review.
//! 6. **The width of a column** (`col`, `colgroup`) goes to the first row's
//!    cell, which gets the sum of the columns it spans when every one of
//!    them has a width in px and the cell has none
//!    ([`Rule::TableColumnWidthMoved`]). A cell that is at least as wide on
//!    its own needs none: a browser takes the wider of the two. The column
//!    elements then go ([`Rule::TableColumnsDropped`]). One with a width
//!    that no cell can take, or with another attribute, stays for N7's
//!    review, as every value does that the shape would lose unseen (D168).
//!    No body of the **[500]** corpus has one.
//! 7. **The spans and the short rows** (`table_grid.rs`): a span that cannot
//!    stay is narrowed ([`Rule::TableSpanCorrected`]) and a short row is
//!    padded with empty cells at its end ([`Rule::TableCellAdded`]).
//! 8. **The height of a row** goes to its first cell, which may be one that
//!    rule 7 added ([`Rule::TableRowHeightMoved`]). Where that cell has a
//!    height of its own, the row's just goes when a cell of the row is at
//!    least as high, and stays for N7's review otherwise.
//!
//! **Before N7.** An element whose attributes N7 has to see is never removed
//! with them (D146, D168). An emptied `<thead class="…">` stays, empty, for
//! N7 to unwrap and list, and an empty `tbody` that N7 leaves behind goes in
//! the next pass. A table without a cell and a caption that shows nothing go
//! beside the body instead ([`dom::set_aside`]), where N7 lists what they
//! carried: content-v1 has a table and a paragraph, so N7 would store them
//! empty.
//!
//! **Cost.** Each table is read and written a constant number of times, and
//! what a table with large spans asks for beyond that, in steps and in added
//! cells, comes out of the pass's [`Growth`]. Like everything under
//! `src/domain/`, the module is pure (ADR 0008).

use cssparser::color::parse_named_color;
use ego_tree::NodeId;
use html5ever::{LocalName, local_name};
use scraper::Html;
use scraper::node::Element;

use super::NormaliseError;
use super::blocks;
use super::dom;
use super::growth::Growth;
use super::kinds::{self, Block};
use super::report::{NormaliseReport, Rule};
use super::sanitise::declared_name;
use super::table_grid::{self, Spans};
use crate::domain::rich_text::attrs::{self, Decision};
use crate::domain::rich_text::css::declarations::{self, Declaration};
use crate::domain::rich_text::css::sanitize_style;
use crate::domain::rich_text::css::values::{Hundredths, length_px};
use crate::domain::rich_text::policy::SanitizePolicy;
use crate::domain::rich_text::report::RemovalRule;

/// The most columns that HTML lets a `colspan` or a `span` take.
const MAX_COLUMNS: usize = 1000;

/// The most rows that HTML lets a `rowspan` take.
const MAX_ROWS: usize = 65_534;

/// Reads the value of a presentational attribute as the CSS value that a
/// browser maps it to, or `None` for one that it ignores or that a cell
/// cannot store.
type ReadHint = fn(&str) -> Option<String>;

/// The presentational attributes of a cell, each with the property that a
/// browser maps it to: the hints that `cellHintStyle` reads, in its order.
const CELL_HINTS: [(&str, &str, ReadHint); 5] = [
    ("align", "text-align", alignment),
    ("valign", "vertical-align", vertical_alignment),
    ("bgcolor", "background-color", colour),
    ("width", "width", dimension),
    ("height", "height", dimension),
];

/// A cell and the spans that a browser reads from it.
#[derive(Debug, Clone, Copy)]
struct Cell {
    id: NodeId,
    spans: Spans,
}

/// A row and its cells.
#[derive(Debug)]
struct Row {
    id: NodeId,
    cells: Vec<Cell>,
}

/// The parts of a table, each kind in document order.
#[derive(Debug, Default)]
struct Parts {
    captions: Vec<NodeId>,
    /// The `colgroup` elements that hold a `col`.
    groups: Vec<NodeId>,
    /// The elements that stand for columns: each `col`, and a `colgroup`
    /// without one.
    columns: Vec<NodeId>,
    sections: Vec<NodeId>,
}

/// Applies the table rules (see the module documentation) to every table of
/// `html`, and counts what they changed in `report`.
///
/// - `html`: a parsed body, after N5b's image and embed rules.
/// - `policy`: the sanitiser's policy, whose rule reads a span.
/// - `growth`: the budget of the pass.
/// - `report`: the report of the current run.
///
/// # Errors
///
/// When the budget is spent.
pub(super) fn shape_tables(
    html: &mut Html,
    policy: &SanitizePolicy,
    growth: &mut Growth,
    report: &mut NormaliseReport,
) -> Result<(), NormaliseError> {
    let tables = kinds::blocks(html)
        .into_iter()
        .filter(|&(_, block)| block == Block::Table);
    for (table, _) in tables {
        shape(html, table, policy, growth, report)?;
    }
    Ok(())
}

/// Applies the table rules to the table `table`.
fn shape(
    html: &mut Html,
    table: NodeId,
    policy: &SanitizePolicy,
    growth: &mut Growth,
    report: &mut NormaliseReport,
) -> Result<(), NormaliseError> {
    let parts = Parts::of(html, table);
    for &caption in &parts.captions {
        move_caption(html, table, caption);
        report.record(Rule::TableCaptionMoved);
    }
    let sections = shown_order(html, &parts.sections);
    let rows: Vec<Row> = sections
        .iter()
        .flat_map(|&section| rows_of(html, section))
        .collect();
    if rows.iter().all(|row| row.cells.is_empty()) {
        remove_empty(html, table, &parts);
        report.record(Rule::TableEmptyRemoved);
        return Ok(());
    }
    if dom::edit_element(html, table, drop_width) == Some(true) {
        report.record(Rule::TableWidthDropped);
    }
    merge_sections(html, &parts.sections, &sections, report);
    for cell in rows.iter().flat_map(|row| &row.cells) {
        dom::edit_element(html, cell.id, |cell| map_attributes(cell, report));
    }
    let first = rows.first().map_or(&[][..], |row| &row.cells);
    move_column_widths(html, &parts, first, report);
    repair_spans(html, &rows, policy, growth, report)?;
    for row in &rows {
        move_row_height(html, row, report);
    }
    Ok(())
}

impl Parts {
    /// The parts of `table`. The parser puts every row into a section.
    fn of(html: &Html, table: NodeId) -> Self {
        let mut parts = Self::default();
        for id in dom::children(html, table) {
            match dom::html_name(dom::node(html, id)) {
                Some("caption") => parts.captions.push(id),
                Some("colgroup") => {
                    let columns = children_named(html, id, &["col"]);
                    if columns.is_empty() {
                        parts.columns.push(id);
                    } else {
                        parts.columns.extend(columns);
                        parts.groups.push(id);
                    }
                }
                Some("col") => parts.columns.push(id),
                Some("thead" | "tbody" | "tfoot") => parts.sections.push(id),
                _ => {}
            }
        }
        parts
    }
}

/// The children of `id` with one of the tag names `names`, in order.
fn children_named(html: &Html, id: NodeId, names: &[&str]) -> Vec<NodeId> {
    dom::children(html, id)
        .into_iter()
        .filter(|&child| {
            dom::html_name(dom::node(html, child)).is_some_and(|name| names.contains(&name))
        })
        .collect()
}

/// Puts what the caption `caption` shows in front of its table `table`, as a
/// paragraph with the caption's attributes, and what it holds unseen as it
/// is.
fn move_caption(html: &mut Html, table: NodeId, caption: NodeId) {
    let children = dom::children(html, caption);
    let shows = children.iter().any(|&child| kinds::shows(html, child));
    // Also for one that goes: N7 reads a `caption` only inside a table.
    dom::edit_element(html, caption, |element| {
        dom::rename(element, local_name!("p"));
    });
    if shows {
        dom::move_before(html, table, caption);
    } else {
        for child in children {
            dom::move_before(html, table, child);
        }
        dom::set_aside(html, caption);
    }
}

/// Takes the table `table`, which has no cell, out of the body, and leaves
/// N7 only what has an attribute or what it would list anywhere. A part that
/// N7 would unwrap for its name alone is no loss in a table that shows
/// nothing, and neither are the widths, which every table loses as planned.
///
/// - `parts`: the parts of the table.
fn remove_empty(html: &mut Html, table: NodeId, parts: &Parts) {
    dom::edit_element(html, table, drop_width);
    for &column in parts.columns.iter().chain(&parts.groups) {
        drop_column(html, column);
    }
    for &section in &parts.sections {
        dom::edit_element(html, section, |section| {
            if section.attrs.is_empty() {
                dom::rename(section, local_name!("tbody"));
            }
        });
    }
    kinds::remove_block(html, table, |html| dom::set_aside(html, table));
}

/// The sections `sections` in the order in which a browser shows them: the
/// first `thead` first and the first `tfoot` last; a further one stands
/// where a `tbody` would (CSS 2.2 §17.2, `table-header-group`).
///
/// - `sections`: the sections of one table, in document order.
fn shown_order(html: &Html, sections: &[NodeId]) -> Vec<NodeId> {
    let first = |name: &str| {
        sections
            .iter()
            .copied()
            .find(|&id| dom::html_name(dom::node(html, id)) == Some(name))
    };
    let (head, foot) = (first("thead"), first("tfoot"));
    let between = sections
        .iter()
        .copied()
        .filter(|&id| Some(id) != head && Some(id) != foot);
    head.into_iter().chain(between).chain(foot).collect()
}

/// The rows of the section `section`, with the spans that a browser reads:
/// no `rowspan` reaches out of the section, and `rowspan="0"` reaches to its
/// end.
fn rows_of(html: &Html, section: NodeId) -> Vec<Row> {
    let rows = children_named(html, section, &["tr"]);
    let height = rows.len();
    rows.into_iter()
        .enumerate()
        .map(|(row, id)| {
            let below = height - row;
            let cells = children_named(html, id, &["td", "th"])
                .into_iter()
                .map(|id| {
                    let node = dom::node(html, id);
                    let read = |name: &str| {
                        let raw = node.value().as_element().and_then(|cell| cell.attr(name));
                        whole_number(raw?)
                    };
                    let spans = Spans {
                        columns: read("colspan").unwrap_or(1).clamp(1, MAX_COLUMNS),
                        rows: match read("rowspan") {
                            Some(0) => below,
                            Some(rows) => rows.min(MAX_ROWS).min(below),
                            None => 1,
                        },
                    };
                    Cell { id, spans }
                })
                .collect();
            Row { id, cells }
        })
        .collect()
}

/// A number as HTML's "rules for parsing non-negative integers" read it:
/// leading digits, whatever follows them; one that is too large for the type
/// is the largest.
///
/// - `raw`: the attribute's value.
fn whole_number(raw: &str) -> Option<usize> {
    let raw = raw.trim_ascii_start();
    let raw = raw.strip_prefix('+').unwrap_or(raw);
    let digits = raw.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = &raw[..raw.len() - digits.len()];
    (!digits.is_empty()).then(|| digits.parse().unwrap_or(usize::MAX))
}

/// Takes the table's own width off it (rule 3 of the module documentation),
/// and returns whether it had one.
fn drop_width(table: &mut Element) -> bool {
    let declared = !blocks::cut_declarations(table, &["width", "min-width"]).is_empty();
    dom::remove_attribute(table, "width").is_some() || declared
}

/// Puts the content of every section into one `tbody` (rule 4 of the module
/// documentation).
///
/// - `sections`: the sections in document order.
/// - `shown`: the same sections in the order in which a browser shows them.
fn merge_sections(
    html: &mut Html,
    sections: &[NodeId],
    shown: &[NodeId],
    report: &mut NormaliseReport,
) {
    let is_body = |html: &Html, id: NodeId| dom::html_name(dom::node(html, id)) == Some("tbody");
    let body = sections.iter().copied().find(|&id| is_body(html, id));
    if sections.len() == 1 && body.is_some() {
        return;
    }
    let Some(target) = body.or_else(|| shown.first().copied()) else {
        return;
    };
    if body.is_none() {
        dom::edit_element(html, target, |section| {
            dom::rename(section, local_name!("tbody"));
        });
        report.record(Rule::TableSectionsMerged);
    }
    let content: Vec<NodeId> = shown
        .iter()
        .flat_map(|&section| dom::children(html, section))
        .collect();
    dom::append(html, target, &content);
    for &section in sections.iter().filter(|&&section| section != target) {
        if dom::edit_element(html, section, |section| is_plain(section)) == Some(true) {
            dom::detach(html, section);
        }
        report.record(Rule::TableSectionsMerged);
    }
}

/// Whether the section `section` has no attribute that N7 has to see: none
/// at all, or only the `style` that content-v1 locks on a `tbody`.
fn is_plain(section: &Element) -> bool {
    section.attrs.iter().all(|(name, value)| {
        &*name.local == "style" && sanitize_style(&section.name.local, value).rejected == 0
    })
}

/// Turns the presentational attributes of the cell `cell` into declarations
/// (rule 5 of the module documentation).
fn map_attributes(cell: &mut Element, report: &mut NormaliseReport) {
    let style = cell.attr("style").unwrap_or_default();
    let declared: Vec<String> = blocks::declaration_texts(style)
        .into_iter()
        .filter_map(|(text, _)| declared_name(text))
        .collect();
    let mut hints = Vec::new();
    for (attribute, property, read) in CELL_HINTS {
        let Some(value) = cell.attr(attribute) else {
            continue;
        };
        // The declaration wins whether or not a cell can store its value, as
        // it does in a browser (`styleReplacesHint` in site-table.ts).
        let replaced = declared.iter().any(|name| {
            name == property
                || name == "all"
                || (name == "background" && property == "background-color")
        });
        if replaced {
            report.record(Rule::CellAttributeDropped);
        } else if let Some(hint) = read(value).and_then(|value| stored(cell, property, &value)) {
            hints.push(hint);
            report.record(Rule::CellAttributeMapped);
        } else {
            continue;
        }
        dom::remove_attribute(cell, attribute);
    }
    if !hints.is_empty() {
        dom::prepend_declaration(cell, &hints.join("; "));
    }
}

/// The declaration `property: value`, or `None` when content-v1 does not
/// keep it on the cell `cell`.
fn stored(cell: &Element, property: &str, value: &str) -> Option<String> {
    let declaration = format!("{property}: {value}");
    let style = sanitize_style(&cell.name.local, &declaration);
    (style.rejected == 0 && style.css.is_some()).then_some(declaration)
}

/// The `text-align` of an `align` value on a cell.
fn alignment(value: &str) -> Option<String> {
    let value = value.trim_ascii().to_ascii_lowercase();
    match value.as_str() {
        "middle" | "absmiddle" => Some("center".to_owned()),
        "left" | "right" | "center" | "justify" => Some(value),
        _ => None,
    }
}

/// The `vertical-align` of a `valign` value.
fn vertical_alignment(value: &str) -> Option<String> {
    let value = value.trim_ascii().to_ascii_lowercase();
    ["top", "middle", "bottom", "baseline"]
        .contains(&value.as_str())
        .then_some(value)
}

/// The colour of a `bgcolor` value, for the spellings that HTML's legacy
/// colour rules and CSS read alike (`colourHint` in site-table.ts): a named
/// colour, `#rgb`, `#rrggbb` and `rrggbb`.
fn colour(value: &str) -> Option<String> {
    let value = value.trim_ascii();
    let is_hex = |digits: &str, lengths: &[usize]| {
        lengths.contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit())
    };
    if value
        .strip_prefix('#')
        .is_some_and(|digits| is_hex(digits, &[3, 6]))
    {
        Some(value.to_owned())
    } else if is_hex(value, &[6]) {
        Some(format!("#{value}"))
    } else {
        parse_named_color(value).ok().map(|_| value.to_owned())
    }
}

/// The length of a `width` or `height` value, as HTML's "rules for parsing
/// dimension values" read it: leading digits and a fraction, whatever
/// follows them. A percentage is none, because a cell stores px only.
fn dimension(value: &str) -> Option<String> {
    let value = value.trim_ascii();
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(value);
    if end == 0 {
        return None;
    }
    if let Some(fraction) = value[end..].strip_prefix('.') {
        let fraction = digits(fraction);
        if fraction > 0 {
            end += 1 + fraction;
        }
    }
    (!value[end..].starts_with('%')).then(|| format!("{}px", &value[..end]))
}

/// The width or height of a column, a row or a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Length {
    /// It has none.
    Unset,
    /// A length that has a value in px.
    Px(Hundredths),
    /// Anything else, such as a percentage.
    Other,
}

impl Length {
    /// The `property` of `element`: its last declaration of it, or else the
    /// attribute of the same name.
    ///
    /// - `element`: the element.
    /// - `property`: `width` or `height`.
    fn of(element: &Element, property: &str) -> Self {
        let declared = declarations::read(element.attr("style").unwrap_or_default()).read;
        if let Some(last) = declared.iter().rfind(|last| last.name == property) {
            return Self::declared(last);
        }
        match element.attr(property) {
            None => Self::Unset,
            Some(value) => dimension(value)
                .and_then(|value| declarations::read(&format!("width: {value}")).read.pop())
                .map_or(Self::Other, |declaration| Self::declared(&declaration)),
        }
    }

    /// The length that `declaration` declares.
    fn declared(declaration: &Declaration) -> Self {
        match declaration.value.as_slice() {
            [value] => length_px(value).map_or(Self::Other, Self::Px),
            _ => Self::Other,
        }
    }
}

/// A column element: its width and how many columns it stands for.
#[derive(Debug, Clone, Copy)]
struct Column {
    width: Length,
    count: usize,
}

/// Moves the widths of the columns to the cells of the first row and removes
/// the column elements (rule 6 of the module documentation). The columns are
/// read as runs, `<col span="1000">` as one, so the work grows with the
/// elements. What stays is only for N7, which unwraps it, so the next pass
/// reads no column.
///
/// - `parts`: the parts of the table.
/// - `first_row`: the cells of the first row that is shown, with the spans
///   that a browser reads.
fn move_column_widths(
    html: &mut Html,
    parts: &Parts,
    first_row: &[Cell],
    report: &mut NormaliseReport,
) {
    if parts.columns.is_empty() {
        return;
    }
    let columns: Vec<Column> = parts
        .columns
        .iter()
        .filter_map(|&id| {
            let element = dom::node(html, id).value().as_element()?;
            Some(Column {
                width: Length::of(element, "width"),
                count: element
                    .attr("span")
                    .and_then(whole_number)
                    .unwrap_or(1)
                    .clamp(1, MAX_COLUMNS),
            })
        })
        .collect();
    // For how many of its columns each element's width reached a cell.
    let mut placed = vec![0; columns.len()];
    // The column element that the next cell starts in, and how many of its
    // columns the cells before took.
    let (mut at, mut taken) = (0, 0);
    for cell in first_row {
        let mut reached = Vec::new();
        let mut left = cell.spans.columns;
        let mut width = Some(0_u64);
        while left > 0 {
            let Some(column) = columns.get(at) else {
                width = None;
                break;
            };
            let covered = left.min(column.count - taken);
            reached.push((at, covered));
            width = match (width, column.width) {
                (Some(sum), Length::Px(px)) => {
                    Some(sum + u64::from(px.hundredths()) * covered as u64)
                }
                _ => None,
            };
            left -= covered;
            taken += covered;
            if taken == column.count {
                at += 1;
                taken = 0;
            }
        }
        let Some(width) = width
            .and_then(|sum| u32::try_from(sum).ok())
            .map(Hundredths::from_hundredths)
        else {
            continue;
        };
        let (moved, covered) = dom::edit_element(html, cell.id, |cell| {
            let covered = matches!(Length::of(cell, "width"), Length::Px(own) if own >= width);
            (give_length(cell, "width", width), covered)
        })
        .expect("a cell is an element");
        if moved {
            report.record(Rule::TableColumnWidthMoved);
        }
        if moved || covered {
            for (column, count) in reached {
                placed[column] += count;
            }
        }
    }
    let mut dropped = false;
    for ((&id, column), placed) in parts.columns.iter().zip(columns).zip(placed) {
        let settled = column.width == Length::Unset || placed == column.count;
        dropped |= settled && drop_column(html, id);
    }
    for &group in &parts.groups {
        let width = dom::node(html, group)
            .value()
            .as_element()
            .map_or(Length::Unset, |group| Length::of(group, "width"));
        dropped |= width == Length::Unset && drop_column(html, group);
    }
    if dropped {
        report.record(Rule::TableColumnsDropped);
    }
}

/// Gives the cell `cell` the length `length`, when it has none of its own
/// and can store it, and returns whether it got it.
///
/// - `cell`: a `td` or `th`, after [`map_attributes`].
/// - `property`: `width` or `height`.
/// - `length`: the length.
fn give_length(cell: &mut Element, property: &str, length: Hundredths) -> bool {
    if Length::of(cell, property) != Length::Unset {
        return false;
    }
    let Some(declaration) = stored(cell, property, &format!("{length}px")) else {
        return false;
    };
    dom::prepend_declaration(cell, &declaration);
    true
}

/// Removes the `col` or `colgroup` element `column` with its `width` and
/// `span`, and returns whether it is gone. One with another attribute, or
/// around a `col` that stayed, stays for N7.
fn drop_column(html: &mut Html, column: NodeId) -> bool {
    let plain = dom::edit_element(html, column, |element| {
        blocks::cut_declarations(element, &["width"]);
        dom::remove_attribute(element, "width");
        dom::remove_attribute(element, "span");
        element.attrs.is_empty()
    });
    let goes = plain == Some(true) && children_named(html, column, &["col"]).is_empty();
    if goes {
        dom::detach(html, column);
    }
    goes
}

/// Moves the height of the row `row` to its first cell (rule 8 of the module
/// documentation). A height that no cell can take stays for N7.
fn move_row_height(html: &mut Html, row: &Row, report: &mut NormaliseReport) {
    let height = |html: &Html, id: NodeId| {
        dom::node(html, id)
            .value()
            .as_element()
            .map_or(Length::Unset, |element| Length::of(element, "height"))
    };
    let Length::Px(own) = height(html, row.id) else {
        return;
    };
    // A row that had no cell may have an added one.
    let Some(first) = row
        .cells
        .first()
        .map(|cell| cell.id)
        .or_else(|| children_named(html, row.id, &["td", "th"]).first().copied())
    else {
        return;
    };
    let moved = dom::edit_element(html, first, |cell| give_length(cell, "height", own))
        == Some(true)
        || row
            .cells
            .iter()
            .any(|cell| matches!(height(html, cell.id), Length::Px(cell) if cell >= own));
    if moved {
        dom::edit_element(html, row.id, |row| {
            blocks::cut_declarations(row, &["height"]);
            dom::remove_attribute(row, "height");
        });
        report.record(Rule::TableRowHeightMoved);
    }
}

/// Narrows the spans that cannot stay and pads the short rows (rule 7 of the
/// module documentation).
///
/// - `rows`: the rows in the order of the one `tbody`.
///
/// # Errors
///
/// When the budget is spent.
fn repair_spans(
    html: &mut Html,
    rows: &[Row],
    policy: &SanitizePolicy,
    growth: &mut Growth,
    report: &mut NormaliseReport,
) -> Result<(), NormaliseError> {
    let mut spans: Vec<Vec<Spans>> = rows
        .iter()
        .map(|row| row.cells.iter().map(|cell| cell.spans).collect())
        .collect();
    let lacking = table_grid::lay_out(&mut spans, |steps| growth.take(steps))?;
    for ((row, spans), lacking) in rows.iter().zip(spans).zip(lacking) {
        for (cell, spans) in row.cells.iter().zip(spans) {
            let corrected = dom::edit_element(html, cell.id, |cell| {
                let columns = write_span(cell, "colspan", spans.columns, policy);
                write_span(cell, "rowspan", spans.rows, policy) || columns
            });
            if corrected == Some(true) {
                report.record(Rule::TableSpanCorrected);
            }
        }
        growth.take(lacking.saturating_mul("<td></td>".len()))?;
        // The type of the row's first cell, as the editor pads.
        let name = row
            .cells
            .first()
            .and_then(|cell| dom::html_name(dom::node(html, cell.id)))
            .map_or(local_name!("td"), LocalName::from);
        for _ in 0..lacking {
            dom::append_new(html, row.id, dom::new_element(name.clone(), &[]));
        }
        report.record_many(Rule::TableCellAdded, lacking);
    }
    Ok(())
}

/// Writes the span `span` into the attribute `name` of `cell`, unless N7
/// reads that number from it already, and returns whether it changed
/// anything.
fn write_span(cell: &mut Element, name: &str, span: usize, policy: &SanitizePolicy) -> bool {
    let Some(raw) = cell.attr(name) else {
        // A browser reads 1, and no rule widens a cell.
        return false;
    };
    let kept = match attrs::decide(policy, &cell.name.local, name, raw) {
        Decision::Keep(value) => value.parse() == Ok(span),
        Decision::Drop(rule) => rule == RemovalRule::DefaultValueOmitted && span == 1,
    };
    if kept {
        return false;
    }
    let value = (span > 1).then(|| span.to_string());
    dom::put_attribute(cell, name, value.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::rich_text::SanitizeError;
    use proptest::prelude::*;

    /// The table rules over `body` within a budget of `limit`: the result and
    /// the report.
    fn within(body: &str, limit: usize) -> Result<(String, NormaliseReport), NormaliseError> {
        let mut html = dom::parse(body);
        let mut report = NormaliseReport::default();
        shape_tables(
            &mut html,
            &SanitizePolicy::content_v1(),
            &mut Growth::new(limit),
            &mut report,
        )?;
        Ok((dom::serialise(&html), report))
    }

    /// [`within`] a budget that no test here spends.
    fn shaped(body: &str) -> (String, NormaliseReport) {
        within(body, 1 << 20).expect("within the budget")
    }

    /// Asserts that `body` becomes `expected` with exactly the hits `hits`,
    /// and that the result stays as it is.
    fn assert_shaped(body: &str, expected: &str, hits: &[(Rule, usize)]) {
        let (output, report) = shaped(body);
        assert_eq!(output, expected, "{body}");
        assert_eq!(report.hits().collect::<Vec<_>>(), hits, "{body}");
        let (again, report) = shaped(&output);
        assert_eq!(again, output, "{body}");
        assert!(!report.has_hits(), "{body}: {report:?}");
    }

    /// A table with the rows `rows` in its one `tbody`.
    fn table(rows: &str) -> String {
        format!("<table><tbody>{rows}</tbody></table>")
    }

    /// Asserts that a table with the rows `rows` becomes one with the rows
    /// `expected`, as [`assert_shaped`] does.
    fn assert_rows(rows: &str, expected: &str, hits: &[(Rule, usize)]) {
        assert_shaped(&table(rows), &table(expected), hits);
    }

    #[test]
    fn a_table_loses_its_own_width_and_nothing_else() {
        let rest = "<tbody><tr><td>a</td></tr></tbody></table>";
        for (start, expected) in [
            (r#"<table style="width: 1000px">"#, "<table>"),
            (r#"<table width="1000">"#, "<table>"),
            (
                r#"<table border="1" style="width:100%;height:200px;min-width: 3px" width="5">"#,
                r#"<table style="height:200px" border="1">"#,
            ),
        ] {
            assert_shaped(
                &format!("{start}{rest}"),
                &format!("{expected}{rest}"),
                &[(Rule::TableWidthDropped, 1)],
            );
        }
        let kept = format!(r#"<table style="max-width: 9px" class="x">{rest}"#);
        assert_shaped(&kept, &kept, &[]);
    }

    #[test]
    fn the_sections_become_one_in_the_order_that_a_browser_shows() {
        assert_shaped(
            concat!(
                "<table><tfoot><tr><td>foot</td></tr></tfoot><tbody><tr><td>a</td></tr></tbody>",
                "<thead><tr><th>head</th></tr></thead><tbody><tr><td>b</td></tr></tbody>",
                "<thead><tr><th>second</th></tr></thead></table>",
            ),
            &table(concat!(
                "<tr><th>head</th></tr><tr><td>a</td></tr><tr><td>b</td></tr>",
                "<tr><th>second</th></tr><tr><td>foot</td></tr>",
            )),
            &[(Rule::TableSectionsMerged, 4)],
        );
        assert_shaped(
            "<table><thead><tr><th>a</th></tr></thead></table>",
            &table("<tr><th>a</th></tr>"),
            &[(Rule::TableSectionsMerged, 1)],
        );
    }

    #[test]
    fn a_rowspan_ends_with_its_section_as_in_a_browser() {
        assert_shaped(
            concat!(
                r#"<table><thead><tr><th rowspan="3">a</th><th>b</th></tr></thead>"#,
                r#"<tbody><tr><td rowspan="0">c</td><td>d</td></tr><tr><td>e</td></tr></tbody></table>"#,
            ),
            &table(concat!(
                "<tr><th>a</th><th>b</th></tr>",
                r#"<tr><td rowspan="2">c</td><td>d</td></tr><tr><td>e</td></tr>"#,
            )),
            &[
                (Rule::TableSectionsMerged, 1),
                (Rule::TableSpanCorrected, 2),
            ],
        );
    }

    #[test]
    fn a_section_with_an_attribute_stays_empty_for_n7() {
        let (output, _) = shaped(concat!(
            r#"<table><thead class="x"><tr><th>a</th></tr></thead>"#,
            r#"<tbody style="display: table-row-group"><tr><td>b</td></tr></tbody>"#,
            r#"<tbody style="display: table-row-group"><tr><td>c</td></tr></tbody></table>"#,
        ));
        assert_eq!(
            output,
            concat!(
                r#"<table><thead class="x"></thead><tbody style="display: table-row-group">"#,
                "<tr><th>a</th></tr><tr><td>b</td></tr><tr><td>c</td></tr></tbody></table>",
            )
        );
    }

    #[test]
    fn a_caption_becomes_a_paragraph_in_front() {
        let rest = "<tbody><tr><td>a</td></tr></tbody></table>";
        for (caption, expected) in [
            (
                "<caption>Az <strong>első</strong></caption>",
                "<p>Az <strong>első</strong></p>",
            ),
            (
                r#"<caption style="text-align: left">a</caption>"#,
                r#"<p style="text-align: left">a</p>"#,
            ),
            ("<caption> </caption>", " "),
            ("<caption><!-- b --></caption>", "<!-- b -->"),
        ] {
            assert_shaped(
                &format!("<table>{caption}{rest}"),
                &format!("{expected}<table>{rest}"),
                &[(Rule::TableCaptionMoved, 1)],
            );
        }
    }

    #[test]
    fn a_table_without_a_cell_goes_and_its_caption_stays() {
        for body in [
            "<table></table>",
            "<table><tbody></tbody></table>",
            "<table><tr></tr><tr></tr></table>",
            r#"<table><colgroup><col width="9"></colgroup><thead><tr></tr></thead></table>"#,
        ] {
            assert_shaped(body, "", &[(Rule::TableEmptyRemoved, 1)]);
        }
        assert_shaped(
            "<table><caption>a</caption></table>",
            "<p>a</p>",
            &[(Rule::TableCaptionMoved, 1), (Rule::TableEmptyRemoved, 1)],
        );
    }

    #[test]
    fn a_short_row_is_padded_at_its_end_with_the_type_of_its_first_cell() {
        assert_rows(
            "<tr><td>a</td><td>b</td><td>c</td></tr><tr><th>d</th></tr><tr></tr>",
            concat!(
                "<tr><td>a</td><td>b</td><td>c</td></tr><tr><th>d</th><th></th><th></th></tr>",
                "<tr><td></td><td></td><td></td></tr>",
            ),
            &[(Rule::TableCellAdded, 5)],
        );
        // A row that rowspans cover lacks nothing.
        let covered = table(r#"<tr><td rowspan="2">a</td><td rowspan="2">b</td></tr><tr></tr>"#);
        assert_shaped(&covered, &covered, &[]);
    }

    #[test]
    fn a_span_that_cannot_stay_is_narrowed() {
        assert_rows(
            concat!(
                r#"<tr><td>a</td><td rowspan="2">b</td></tr>"#,
                r#"<tr><td colspan="2">c</td></tr>"#,
            ),
            r#"<tr><td>a</td><td rowspan="2">b</td></tr><tr><td>c</td></tr>"#,
            &[(Rule::TableSpanCorrected, 1)],
        );
        // The second row is short, so the first cell keeps no column in which
        // no cell starts.
        assert_rows(
            r#"<tr><td colspan="5000" rowspan="1">a</td></tr><tr><td>b</td></tr>"#,
            r#"<tr><td rowspan="1">a</td></tr><tr><td>b</td></tr>"#,
            &[(Rule::TableSpanCorrected, 1)],
        );
        assert_rows(
            r#"<tr><td rowspan="9">a</td><td>b</td></tr><tr><td>c</td></tr>"#,
            r#"<tr><td rowspan="2">a</td><td>b</td></tr><tr><td>c</td></tr>"#,
            &[(Rule::TableSpanCorrected, 1)],
        );
    }

    #[test]
    fn a_span_is_read_as_a_browser_reads_it() {
        for (raw, expected) in [
            ("2", Some(2)),
            (" 2x", Some(2)),
            ("+3", Some(3)),
            ("0", Some(0)),
            ("99999999999999999999999", Some(usize::MAX)),
            ("", None),
            ("x2", None),
            ("-2", None),
        ] {
            assert_eq!(whole_number(raw), expected, "{raw:?}");
        }
        assert_rows(
            r#"<tr><td colspan="2px">a</td></tr><tr><td>b</td><td colspan="0">c</td></tr>"#,
            r#"<tr><td colspan="2">a</td></tr><tr><td>b</td><td>c</td></tr>"#,
            &[(Rule::TableSpanCorrected, 2)],
        );
        // What the sanitiser reads as the same number is N7's to re-spell.
        let kept = table(r#"<tr><td colspan=" 02" rowspan="1">a</td></tr>"#);
        assert_shaped(&kept, &kept, &[]);
    }

    #[test]
    fn the_attributes_of_a_cell_become_its_style() {
        assert_rows(
            r##"<tr><td align="middle" valign="TOP" bgcolor="#FFF" width="80.5" height="20px">a</td></tr>"##,
            concat!(
                r#"<tr><td style="text-align: center; vertical-align: top; "#,
                r#"background-color: #FFF; width: 80.5px; height: 20px">a</td></tr>"#,
            ),
            &[(Rule::CellAttributeMapped, 5)],
        );
        assert_rows(
            r#"<tr><th align="right" bgcolor="ff0000" style="border: 1px solid red">a</th></tr>"#,
            concat!(
                r#"<tr><th style="text-align: right; background-color: #ff0000; "#,
                r#"border: 1px solid red">a</th></tr>"#,
            ),
            &[(Rule::CellAttributeMapped, 2)],
        );
    }

    #[test]
    fn a_declaration_of_the_cell_wins_over_its_attribute() {
        assert_rows(
            r#"<tr><td width="9" bgcolor="red" height="20%" style="WIDTH: 50%;background:blue;height:2px">a</td></tr>"#,
            r#"<tr><td style="WIDTH: 50%;background:blue;height:2px">a</td></tr>"#,
            &[(Rule::CellAttributeDropped, 3)],
        );
        assert_rows(
            r#"<tr><td align="left" style="all: unset">a</td></tr>"#,
            r#"<tr><td style="all: unset">a</td></tr>"#,
            &[(Rule::CellAttributeDropped, 1)],
        );
    }

    #[test]
    fn a_cell_attribute_that_a_cell_cannot_store_stays_for_n7() {
        for attribute in [
            r#"width="50%""#,
            r#"width="0""#,
            r#"height="auto""#,
            r#"align="char""#,
            r#"bgcolor="transparent""#,
            r#"bgcolor="currentcolor""#,
            r##"bgcolor="#12""##,
            r#"valign="super""#,
            r#"nowrap="""#,
        ] {
            let kept = table(&format!("<tr><td {attribute}>a</td></tr>"));
            assert_shaped(&kept, &kept, &[]);
        }
    }

    #[test]
    fn a_column_gives_its_width_to_the_cell_of_the_first_row() {
        let row = r#"<tr><td colspan="2">a</td><td>b</td></tr>"#;
        let rest = format!("<tbody>{row}</tbody></table>");
        let wide = concat!(
            r#"<tr><td colspan="2" style="width: 60.5px">a</td>"#,
            r#"<td style="width: 96px">b</td></tr>"#,
        );
        for columns in [
            r#"<colgroup><col width="20.5"><col style="width: 40px"><col style="width: 1in"></colgroup>"#,
            r#"<colgroup span="2" width="30.25"></colgroup><col width="96">"#,
        ] {
            assert_shaped(
                &format!("<table>{columns}{rest}"),
                &table(wide),
                &[
                    (Rule::TableColumnWidthMoved, 2),
                    (Rule::TableColumnsDropped, 1),
                ],
            );
        }
        // A cell that is at least as wide on its own loses nothing, and the
        // first row is the first one that is shown.
        assert_shaped(
            concat!(
                r#"<table><col width="9"><tbody><tr><td>a</td></tr></tbody>"#,
                r#"<thead><tr><th style="width: 9px">b</th></tr></thead></table>"#,
            ),
            &table(r#"<tr><th style="width: 9px">b</th></tr><tr><td>a</td></tr>"#),
            &[
                (Rule::TableSectionsMerged, 1),
                (Rule::TableColumnsDropped, 1),
            ],
        );
    }

    #[test]
    fn a_column_whose_width_no_cell_can_take_stays_for_n7() {
        let kept = |columns: &str, cell: &str| {
            let table = format!("<table>{columns}<tbody><tr>{cell}</tr></tbody></table>");
            assert_shaped(&table, &table, &[]);
        };
        let cell = "<td>a</td>";
        kept(r#"<colgroup><col style="width: 50%"></colgroup>"#, cell);
        kept(r#"<colgroup width="50%"></colgroup>"#, cell);
        kept(
            r#"<colgroup><col style="background: red"></colgroup>"#,
            cell,
        );
        // A narrower cell, a column that no cell reaches, and one beside a
        // column without a width under the same cell.
        kept(
            r#"<colgroup><col width="9"></colgroup>"#,
            r#"<td style="width: 5px">a</td>"#,
        );
        kept(
            r#"<colgroup><col width="9"><col width="9"></colgroup>"#,
            r#"<td colspan="2" style="width: 9px">a</td>"#,
        );
        assert_shaped(
            r#"<table><col><col width="9"><tbody><tr><td colspan="2">a</td></tr></tbody></table>"#,
            concat!(
                r#"<table><colgroup><col width="9"></colgroup><tbody>"#,
                r#"<tr><td colspan="2">a</td></tr></tbody></table>"#,
            ),
            &[(Rule::TableColumnsDropped, 1)],
        );
        assert_shaped(
            r#"<table><col width="9" span="2"><tbody><tr><td>a</td></tr></tbody></table>"#,
            concat!(
                r#"<table><colgroup><col span="2" width="9"></colgroup><tbody>"#,
                r#"<tr><td style="width: 9px">a</td></tr></tbody></table>"#,
            ),
            &[(Rule::TableColumnWidthMoved, 1)],
        );
        // The width of a group is a minimum for its columns together.
        assert_shaped(
            r#"<table><colgroup width="99"><col width="9"></colgroup><tbody><tr><td>a</td></tr></tbody></table>"#,
            concat!(
                r#"<table><colgroup width="99"></colgroup><tbody>"#,
                r#"<tr><td style="width: 9px">a</td></tr></tbody></table>"#,
            ),
            &[
                (Rule::TableColumnWidthMoved, 1),
                (Rule::TableColumnsDropped, 1),
            ],
        );
    }

    #[test]
    fn what_n7_reviews_of_a_table_or_caption_that_shows_nothing_is_set_aside() {
        for (body, expected, aside) in [
            (
                concat!(
                    r#"<table class="x" width="9"><colgroup><col width="9"><col id="z"></colgroup>"#,
                    r#"<thead><tr></tr></thead><tfoot id="y"><tr lang="hu"></tr></tfoot></table>"#,
                ),
                "",
                concat!(
                    r#"<table class="x"><colgroup><col id="z"></colgroup>"#,
                    r#"<tbody><tr></tr></tbody><tfoot id="y"><tr lang="hu"></tr></tfoot></table>"#,
                ),
            ),
            (
                r#"<table><caption class="x"> </caption><tbody><tr><td>a</td></tr></tbody></table>"#,
                " <table><tbody><tr><td>a</td></tr></tbody></table>",
                r#"<p class="x"></p>"#,
            ),
        ] {
            let mut html = dom::parse(body);
            shape_tables(
                &mut html,
                &SanitizePolicy::content_v1(),
                &mut Growth::new(1 << 20),
                &mut NormaliseReport::default(),
            )
            .expect("within the budget");
            assert_eq!(dom::serialise(&html), expected, "{body}");
            assert_eq!(dom::serialise_aside(&html), aside, "{body}");
        }
    }

    #[test]
    fn the_height_of_a_row_goes_to_its_first_cell() {
        let moved = [(Rule::TableRowHeightMoved, 1)];
        assert_rows(
            r#"<tr style="height: 15pt"><td>a</td><td>b</td></tr>"#,
            r#"<tr><td style="height: 20px">a</td><td>b</td></tr>"#,
            &moved,
        );
        // Excel writes the height on both.
        assert_rows(
            r#"<tr height="20" style="height: 15pt"><td style="height: 15pt">a</td></tr>"#,
            r#"<tr><td style="height: 15pt">a</td></tr>"#,
            &moved,
        );
        // As the editor does, whatever the other cells have.
        assert_rows(
            r#"<tr height="20"><td>a</td><td style="height: 30px">b</td></tr>"#,
            r#"<tr><td style="height: 20px">a</td><td style="height: 30px">b</td></tr>"#,
            &moved,
        );
        assert_rows(
            r#"<tr height="20"><td style="height: 9px">a</td><td style="height: 30px">b</td></tr>"#,
            r#"<tr><td style="height: 9px">a</td><td style="height: 30px">b</td></tr>"#,
            &moved,
        );
        // A row without a cell of its own gives it to the one it gets.
        assert_rows(
            r#"<tr><td>a</td></tr><tr height="9"></tr>"#,
            r#"<tr><td>a</td></tr><tr><td style="height: 9px"></td></tr>"#,
            &[(Rule::TableCellAdded, 1), (Rule::TableRowHeightMoved, 1)],
        );
        for kept in [
            r#"<tr style="height: 50%"><td>a</td></tr>"#,
            r#"<tr style="height: 30px"><td style="height: 20px">a</td></tr>"#,
            r#"<tr style="color: red"><td>a</td></tr>"#,
        ] {
            assert_rows(kept, kept, &[]);
        }
    }

    #[test]
    fn a_table_in_a_cell_is_shaped_too_and_one_that_n7_removes_is_not() {
        let inner = "<table><thead><tr><td>a</td></tr></thead></table>";
        assert_rows(
            &format!("<tr><td>{inner}</td></tr>"),
            &format!("<tr><td>{}</td></tr>", table("<tr><td>a</td></tr>")),
            &[(Rule::TableSectionsMerged, 1)],
        );
        let unseen = format!("<object>{inner}</object>");
        assert_shaped(&unseen, &unseen, &[]);
    }

    #[test]
    fn a_table_that_asks_for_too_much_is_refused_before_it_is_built() {
        let wide = format!(
            "<tr>{}</tr>{}",
            "<td></td>".repeat(50),
            "<tr></tr>".repeat(50)
        );
        assert!(within(&table(&wide), 50 * 50 * 9).is_ok());
        let refused = within(&table(&wide), 50 * 50 * 9 - 1).expect_err("a cell too many");
        assert!(matches!(
            refused,
            NormaliseError::SanitiseRefused(SanitizeError::OutputTooLarge { .. })
        ));
        let deep = format!(
            "<tr>{}</tr>{}",
            r#"<td rowspan="65534"></td>"#.repeat(50),
            "<tr></tr>".repeat(50)
        );
        assert!(within(&table(&deep), 50 * 50).is_ok());
        assert!(within(&table(&deep), 50 * 50 - 1).is_err());
    }

    /// Two columns with a width, as the serialiser writes them.
    const COLUMNS: &str = r#"<colgroup><col span="2" width="9"></colgroup>"#;

    /// A table with sections, spans, widths and rows of any length.
    fn any_table() -> impl Strategy<Value = String> {
        let attribute = prop::sample::select(vec![
            "",
            "",
            "",
            r#" colspan="2""#,
            r#" colspan="3""#,
            r#" colspan="0""#,
            r#" rowspan="2""#,
            r#" rowspan="0""#,
            r#" rowspan="9""#,
            r#" width="30""#,
            r#" align="right""#,
            r#" colspan="2" rowspan="2""#,
            r#" style="height: 9px""#,
        ]);
        let cell = (prop::sample::select(vec!["td", "th"]), attribute)
            .prop_map(|(name, attribute)| format!("<{name}{attribute}>x</{name}>"));
        let row = (
            prop::sample::select(vec!["", "", r#" height="9""#]),
            prop::collection::vec(cell, 0..5),
        )
            .prop_map(|(attribute, cells)| format!("<tr{attribute}>{}</tr>", cells.concat()));
        let section = (
            prop::sample::select(vec!["thead", "tbody", "tbody", "tfoot"]),
            prop::collection::vec(row, 0..4),
        )
            .prop_map(|(name, rows)| format!("<{name}>{}</{name}>", rows.concat()));
        (
            prop::sample::select(vec!["", "<caption>x</caption>", COLUMNS]),
            prop::collection::vec(section, 0..4),
        )
            .prop_map(|(head, sections)| format!("<table>{head}{}</table>", sections.concat()))
    }

    proptest! {
        /// Whatever the table, no text goes, one more run changes nothing
        /// once N7 unwrapped a column that stayed, and a change is always
        /// counted.
        #[test]
        fn a_table_keeps_its_text_and_settles(body in any_table()) {
            let before = dom::serialise(&dom::parse(&body));
            let (output, report) = shaped(&body);
            let count = |html: &str| html.matches(">x<").count();
            prop_assert_eq!(count(&output), count(&before));
            prop_assert_eq!(output != before, report.has_hits());
            let output = output.replace(COLUMNS, "");
            let (again, report) = shaped(&output);
            prop_assert_eq!(&again, &output);
            prop_assert!(!report.has_hits(), "{:?}", report);
        }
    }
}
