//! N5b's rules for a line of text: the structure of its marks, its empty
//! links and marks, and its white space (data-migration.md §7.1, N5b (4),
//! and §7.4, D147; editor.md §3.8 and §9).
//!
//! When the admin's editor loads a paragraph, it does not keep the elements
//! that it read: it gives every piece of text the list of marks it stands
//! in, in one fixed order, and writes the elements anew from those lists.
//! A legacy body whose marks are nested otherwise so changes on its first
//! save. These rules do the same to the body once, at the import. Each
//! change counts as a rule hit, as V5(b) needs for a changed row.
//!
//! **The marks** (the maintainer's answer to D147, research: DECISIONS R31):
//!
//! 1. A mark inside the same mark is unwrapped
//!    ([`Rule::NestedMarkUnwrapped`]). A span inside a span becomes one
//!    span, the inner value winning where both set a property. The same rule
//!    covers the two pairs of marks that exclude each other: in a link
//!    inside another link and in a `sub` inside a `sup`, the inner one
//!    counts, as on the editor's load and, for a link, on a click in a
//!    browser. N7 would keep the outer one of each, and so lose the address
//!    that a click opens today (ADR 0037, ADR 0013 §5); it never meets one
//!    now (data-migration.md §7.4, reading (e); ADR 0148; research: DECISIONS
//!    R89 (D408)).
//! 2. Marks nest in the editor's order, outermost first: `a`, `span`,
//!    `strong`, `em`, `s`, `u`, then `sub` or `sup` ([`slot`]). A mark that
//!    stands in a later one than itself moves out of it
//!    ([`Rule::MarkReordered`]), which splits the later one where only part
//!    of its text has the mark.
//! 3. Equal marks side by side become one ([`Rule::MarksJoined`]).
//! 4. A mark around nothing goes ([`Rule::EmptyMarkDropped`]), and so does a
//!    link around nothing ([`Rule::EmptyLinkDropped`]). A mark around white
//!    space or a `br` is not empty. A `span` that styles nothing is no mark
//!    ([`Rule::BareSpanUnwrapped`]).
//!
//! **The white space** follows what the editor keeps of a loaded body, which
//! is also what a browser shows: every run of ASCII white space, across the
//! marks, becomes one space with the marks of its first character; it goes
//! at the start and the end of the block and right after a `br`
//! ([`Rule::WhiteSpaceCollapsed`]). U+00A0 is text, so it stays and nothing
//! here writes one: editor.md §3.8 writes a longer run as U+00A0 and a
//! space, but that is for spaces typed in the editor, which a reader saw as
//! that many. V5(e) compares the count of `&nbsp;` for this reason.
//!
//! **Before N7.** The rules run before N7 (data-migration.md §7.1), so a
//! block may still hold what N7 removes or rewrites, and N7's review must
//! still see it, once (D146, D168). So an element is only ever taken apart
//! into what the text keeps of it and the rest. A `strong` with a class
//! gives its text the mark, and when the block is written anew, an empty
//! `<strong class="…">` stays behind it for N7 to report; an inline element
//! outside content-v1 (`font`, `code`) leaves such an empty element too. A
//! block that needs no change keeps its nodes as they are. The marks that
//! N7 then leaves side by side, or empty, are settled in the next pass, as
//! D147 has it.
//!
//! **Cost.** One walk reads the block, the lists of marks are of a fixed
//! length, and writing it anew moves each node once. What a split writes
//! more than it read is taken from the pass's [`Growth`]. Like everything
//! under `src/domain/`, the module is pure (ADR 0008).

use ego_tree::NodeId;
use html5ever::LocalName;
use html5ever::tendril::StrTendril;
use scraper::node::Element;
use scraper::{Html, Node};

use super::NormaliseError;
use super::blocks;
use super::dead_host;
use super::dom;
use super::growth::Growth;
use super::kinds::{Kind, kind};
use super::report::{NormaliseReport, Rule};
use crate::domain::rich_text::css::sanitize_style;
use crate::domain::rich_text::policy::SanitizePolicy;
use crate::domain::rich_text::url_rules;

/// How many places the editor's order of the marks has ([`slot`]).
const SLOTS: usize = 7;

/// The place of a link in the editor's order.
const LINK: usize = 0;

/// The place of a `span` in the editor's order.
const SPAN: usize = 1;

/// The place of the mark `name` in the editor's order, the outermost first,
/// or `None` for an element that is no mark. `sub` and `sup` share one,
/// because the editor's schema lets a text have only one of them.
///
/// - `name`: a lower-case tag name.
fn slot(name: &str) -> Option<usize> {
    Some(match name {
        "a" => LINK,
        "span" => SPAN,
        "strong" => 2,
        "em" => 3,
        "s" => 4,
        "u" => 5,
        "sub" | "sup" => 6,
        _ => return None,
    })
}

/// A mark as the text inside it has it.
#[derive(Debug, Clone, PartialEq)]
struct Mark {
    /// What makes two marks in one slot equal: the address of a link, the
    /// canonical style of a span, the name of any other mark.
    key: String,
    /// The element that writes it, without children.
    element: Element,
    /// The element of the body that it comes from.
    source: NodeId,
}

/// A mark element taken apart (see "Before N7" in the module documentation).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Reading {
    /// Its place in the editor's order.
    slot: usize,
    /// The key and the element of the mark that its text has, or `None` for
    /// a span that styles nothing.
    mark: Option<(String, Element)>,
    /// The element with everything that the text does not keep and N7 has to
    /// see, or `None` when there is nothing.
    pub(super) rest: Option<Element>,
}

/// Takes the element `element` apart, or returns `None` when it is no mark.
///
/// - `element`: an HTML element of a parsed body.
/// - `policy`: the sanitiser's policy, whose link rule judges an `href`.
pub(super) fn read_mark(element: &Element, policy: &SanitizePolicy) -> Option<Reading> {
    let name = &*element.name.local;
    let slot = slot(name)?;
    let without = |names: &[&str]| {
        let mut rest = element.clone();
        for name in names {
            dom::remove_attribute(&mut rest, name);
        }
        (!rest.attrs.is_empty()).then_some(rest)
    };
    let with = |attributes: &[(&str, Option<&str>)]| {
        let given: Vec<(&str, &str)> = attributes
            .iter()
            .filter_map(|&(name, value)| Some((name, value?)))
            .collect();
        dom::new_element(LocalName::from(name), &given)
    };
    let (mark, rest) = match slot {
        LINK => {
            // As N6 writes it later in this pass (`image_layout.rs`,
            // `keeps_src`): an address on the dead host is one that N7 keeps.
            let href = element.attr("href").filter(|href| {
                let read = dead_host::rewritten(href).unwrap_or(href);
                url_rules::link_href(policy, read).is_some()
            });
            let kept: &[&str] = if href.is_some() {
                &["href", "target", "rel"]
            } else {
                &["target", "rel"]
            };
            let link = with(&[
                ("href", href),
                ("target", element.attr("target")),
                ("rel", element.attr("rel")),
            ]);
            // An anchor without an address is not the link to "".
            let key = href.map_or_else(String::new, |href| format!("={href}"));
            (Some((key, link)), without(kept))
        }
        SPAN => {
            let raw = element.attr("style");
            let style = sanitize_style("span", raw.unwrap_or_default());
            // Where `!important` made another value count than the one that
            // is stored, N7 lists the style, and so must see it once.
            let important = blocks::declaration_texts(raw.unwrap_or_default())
                .into_iter()
                .any(|(text, _)| blocks::is_important(text));
            if style.rejected == 0 && !important {
                // N7 writes the style in its canonical spelling, and counts
                // what it re-spells.
                let mark = style.css.map(|css| (css, with(&[("style", raw)])));
                (mark, without(&["style"]))
            } else {
                let mark = style.css.map(|css| {
                    let span = with(&[("style", Some(&css))]);
                    (css, span)
                });
                (mark, without(&[]))
            }
        }
        _ => (Some((name.to_owned(), with(&[]))), without(&[])),
    };
    Some(Reading { slot, mark, rest })
}

/// The marks of one piece of text: for each place of the editor's order, the
/// index of its mark in a [`Palette`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Marks([Option<usize>; SLOTS]);

impl Marks {
    /// The marks with their slots, the outermost first.
    fn iter(self) -> impl DoubleEndedIterator<Item = (usize, usize)> {
        self.0
            .into_iter()
            .enumerate()
            .filter_map(|(slot, mark)| Some((slot, mark?)))
    }

    /// Whether there is no mark.
    pub(super) fn is_empty(self) -> bool {
        self == Self::default()
    }
}

/// The marks that a walk has met.
#[derive(Debug, Default)]
pub(super) struct Palette(Vec<Mark>);

impl Palette {
    /// The marks of the text inside a mark element that itself has the marks
    /// `marks`, and whether the element's mark stood inside one that it
    /// excludes (rule 1 of the module documentation).
    ///
    /// - `marks`: the marks around the element.
    /// - `reading`: the element, taken apart.
    /// - `source`: the element's id.
    pub(super) fn enter(
        &mut self,
        marks: Marks,
        reading: &Reading,
        source: NodeId,
    ) -> (Marks, bool) {
        let Some((key, element)) = &reading.mark else {
            return (marks, false);
        };
        let outer = marks.0[reading.slot].map(|outer| &self.0[outer]);
        let (key, element) = match outer {
            Some(outer) if outer.key == *key => return (marks, true),
            Some(outer) if reading.slot == SPAN => {
                // The later declaration wins, and both are canonical, so
                // neither can swallow the other.
                let merged = sanitize_style("span", &format!("{}; {key}", outer.key))
                    .css
                    .expect("two canonical styles are not empty");
                if merged == outer.key {
                    return (marks, true);
                }
                let span = dom::new_element(element.name.local.clone(), &[("style", &merged)]);
                (merged, span)
            }
            _ => (key.clone(), element.clone()),
        };
        let nested = outer.is_some();
        self.0.push(Mark {
            key,
            element,
            source,
        });
        let mut marks = marks;
        marks.0[reading.slot] = Some(self.0.len() - 1);
        (marks, nested)
    }

    /// Whether two marks of one slot are equal, so that they join.
    fn equal(&self, left: usize, right: usize) -> bool {
        left == right || self.0[left].key == self.0[right].key
    }

    /// How many marks, from the outermost one on, two pieces of text side by
    /// side share: the elements that stay open between them.
    fn shared(&self, left: Marks, right: Marks) -> usize {
        left.iter()
            .zip(right.iter())
            .take_while(|&((left_slot, left), (right_slot, right))| {
                left_slot == right_slot && self.equal(left, right)
            })
            .count()
    }

    /// Puts the nodes `run` into new elements for the marks `marks`.
    ///
    /// - `html`: a parsed body.
    /// - `run`: consecutive siblings, at least one.
    /// - `marks`: marks of this palette.
    /// - `growth`: the budget of the pass.
    ///
    /// # Errors
    ///
    /// When the budget is spent.
    pub(super) fn wrap(
        &self,
        html: &mut Html,
        run: &[NodeId],
        marks: Marks,
        growth: &mut Growth,
    ) -> Result<(), NormaliseError> {
        let mut inner = run.to_vec();
        for (_, mark) in marks.iter().rev() {
            let element = &self.0[mark].element;
            growth.take(written_bytes(element))?;
            inner = vec![dom::wrap(html, &inner, element.clone())];
        }
        Ok(())
    }
}

/// How many bytes the tags of `element` take at least.
///
/// - `element`: the element, whatever it holds.
pub(super) fn written_bytes(element: &Element) -> usize {
    let attributes: usize = element
        .attrs
        .iter()
        .map(|(name, value)| name.local.len() + value.len() + r#" ="""#.len())
        .sum();
    2 * element.name.local.len() + "<></>".len() + attributes
}

/// What [`Block::read`] knows of an inline element of the block.
#[derive(Debug)]
struct Inline {
    id: NodeId,
    /// The element around it, as an index into [`Block::inlines`], or `None`
    /// at the top of the block.
    within: Option<usize>,
    /// Whether it is a mark that text can have, `None` for an element
    /// outside content-v1.
    mark: Option<Found>,
    /// What N7 has to see of it.
    rest: Option<Element>,
    /// Whether anything that stays stands inside it.
    holds: bool,
}

/// How a mark element stands in its block.
#[derive(Debug, Clone, Copy)]
struct Found {
    /// A link with an address.
    link: bool,
    /// The rule that changes the element when text stands in it, `None` when
    /// it stays as it is.
    change: Option<Rule>,
}

/// A text node, a `br` or an unseen node of the block.
#[derive(Debug)]
struct Leaf {
    id: NodeId,
    /// The element around it, as in [`Inline::within`].
    within: Option<usize>,
    marks: Marks,
    content: Content,
}

/// What a [`Leaf`] is.
#[derive(Debug, PartialEq, Eq)]
enum Content {
    /// A text node with the text that it keeps; empty when none.
    Text(StrTendril),
    /// A `br`.
    Break,
    /// Something that N7 removes, or a block that no rule moved out.
    Unseen,
}

impl Leaf {
    /// Whether the node stays.
    fn stays(&self) -> bool {
        !matches!(&self.content, Content::Text(text) if text.is_empty())
    }
}

/// One line of text, read.
#[derive(Debug, Default)]
struct TextBlock {
    palette: Palette,
    inlines: Vec<Inline>,
    leaves: Vec<Leaf>,
    /// Whether the white space rule changed a text.
    respaced: bool,
}

/// Gives the block of text that `run` is the editor's marks and white space
/// (see the module documentation), and counts the changes in `report`.
///
/// - `html`: a parsed body.
/// - `run`: the nodes of the block: every child of a paragraph or heading,
///   or a run of inline nodes in a cell, an item, a quote or anywhere else.
/// - `white_space`: the rule that counts changed white space:
///   [`Rule::WhiteSpaceCollapsed`], or [`Rule::BlockWhiteSpaceRemoved`] for a
///   run between blocks that shows nothing.
/// - `policy`: the sanitiser's policy.
/// - `growth`: the budget of the pass.
/// - `report`: the report of the current run.
///
/// # Errors
///
/// When the budget is spent.
pub(super) fn normalise(
    html: &mut Html,
    run: &[NodeId],
    white_space: Rule,
    policy: &SanitizePolicy,
    growth: &mut Growth,
    report: &mut NormaliseReport,
) -> Result<(), NormaliseError> {
    let block = TextBlock::read(html, run, policy);
    if block.respaced {
        report.record(white_space);
    }
    if block.count(report) {
        return block.write(html, run, growth);
    }
    if block.respaced {
        for leaf in &block.leaves {
            if let Content::Text(text) = &leaf.content {
                if text.is_empty() {
                    dom::detach(html, leaf.id);
                } else {
                    dom::set_text(html, leaf.id, text.clone());
                }
            }
        }
    }
    Ok(())
}

impl TextBlock {
    /// Reads the nodes `run` and what is below them in one walk.
    ///
    /// - `html`: a parsed body.
    /// - `run`: the nodes of the block.
    /// - `policy`: the sanitiser's policy.
    fn read(html: &Html, run: &[NodeId], policy: &SanitizePolicy) -> Self {
        /// A step of the walk.
        enum Step {
            Enter(NodeId),
            Leave,
        }
        let mut block = Self::default();
        let mut spacing = Spacing::default();
        let mut open = vec![(Marks::default(), None)];
        let mut stack: Vec<Step> = run.iter().rev().map(|&id| Step::Enter(id)).collect();
        while let Some(step) = stack.pop() {
            let Step::Enter(id) = step else {
                open.pop();
                continue;
            };
            let &(marks, within) = open.last().expect("the block itself is open");
            let node = dom::node(html, id);
            let content = match node.value() {
                Node::Text(text) => {
                    let kept = spacing.collapse(text);
                    block.respaced |= kept.is_some();
                    Content::Text(kept.unwrap_or_else(|| text.text.clone()))
                }
                Node::Element(_) if dom::html_name(node) == Some("br") => {
                    spacing.at_break();
                    Content::Break
                }
                Node::Element(element) if kind(node) == Kind::Inline => {
                    let reading = read_mark(element, policy);
                    let (inner, mark, rest) = if let Some(reading) = reading {
                        let (inner, nested) = block.palette.enter(marks, &reading, id);
                        // A mark that excludes it, or one that belongs
                        // further in, may stand around it. What N7 has to see
                        // of a span that styles nothing it reports itself.
                        let change = if nested {
                            Some(Rule::NestedMarkUnwrapped)
                        } else if reading.mark.is_none() {
                            reading.rest.is_none().then_some(Rule::BareSpanUnwrapped)
                        } else {
                            let inverted = marks.iter().any(|(slot, _)| slot > reading.slot);
                            inverted.then_some(Rule::MarkReordered)
                        };
                        let link = element.attr("href").is_some();
                        (inner, Some(Found { link, change }), reading.rest)
                    } else {
                        (marks, None, Some(element.clone()))
                    };
                    block.inlines.push(Inline {
                        id,
                        within,
                        mark,
                        rest,
                        holds: false,
                    });
                    open.push((inner, Some(block.inlines.len() - 1)));
                    stack.push(Step::Leave);
                    stack.extend(dom::children(html, id).into_iter().rev().map(Step::Enter));
                    continue;
                }
                _ => Content::Unseen,
            };
            block.leaves.push(Leaf {
                id,
                within,
                marks,
                content,
            });
        }
        block.trim_end();
        block.note_held();
        block
    }

    /// Strips the space at the end of the block. The walk has collapsed the
    /// white space, so at most one is left, in the last text.
    fn trim_end(&mut self) {
        for leaf in self.leaves.iter_mut().rev() {
            match &mut leaf.content {
                Content::Unseen => {}
                Content::Text(text) if text.is_empty() => {}
                Content::Text(text) => {
                    if let Some(kept) = text.strip_suffix(' ') {
                        *text = StrTendril::from(kept);
                        self.respaced = true;
                    }
                    break;
                }
                Content::Break => break,
            }
        }
    }

    /// Notes which elements hold something that stays. Each element is noted
    /// once, so the walk up from a leaf ends at the first noted one.
    fn note_held(&mut self) {
        for leaf in self.leaves.iter().filter(|leaf| leaf.stays()) {
            let mut within = leaf.within;
            while let Some(inline) = within.map(|at| &mut self.inlines[at]) {
                if inline.holds {
                    break;
                }
                inline.holds = true;
                within = inline.within;
            }
        }
    }

    /// Counts what the mark rules change in the block, and returns whether
    /// they change anything. When they do not, the elements stand as the
    /// editor would write them: no element is empty, bare or inside one that
    /// belongs further in, and no two equal ones meet.
    ///
    /// - `report`: the report of the current run.
    fn count(&self, report: &mut NormaliseReport) -> bool {
        let mut changes = 0;
        let mut record = |rule: Rule| {
            report.record(rule);
            changes += 1;
        };
        for inline in &self.inlines {
            let Some(found) = inline.mark else {
                continue;
            };
            if inline.holds {
                if let Some(change) = found.change {
                    record(change);
                }
            } else if inline.rest.is_none() {
                // N7 has to see the rest of an empty element first; the next
                // pass then finds the element with nothing left to see.
                record(if found.link {
                    Rule::EmptyLinkDropped
                } else {
                    Rule::EmptyMarkDropped
                });
            }
        }
        let mut staying = self.leaves.iter().filter(|leaf| leaf.stays());
        let mut last = staying.next();
        for leaf in staying {
            if let Some(last) = last {
                let shared = self.palette.shared(last.marks, leaf.marks);
                let source = |mark: usize| self.palette.0[mark].source;
                for ((_, left), (_, right)) in last.marks.iter().zip(leaf.marks.iter()).take(shared)
                {
                    if source(left) != source(right) {
                        record(Rule::MarksJoined);
                    }
                }
            }
            last = Some(leaf);
        }
        changes > 0
    }

    /// Writes the block anew: every node that stays inside new elements for
    /// its marks, then what N7 has to see of the old elements, empty.
    ///
    /// - `html`: the parsed body.
    /// - `run`: the nodes that [`Self::read`] read, at least one.
    /// - `growth`: the budget of the pass.
    fn write(
        self,
        html: &mut Html,
        run: &[NodeId],
        growth: &mut Growth,
    ) -> Result<(), NormaliseError> {
        // Marks the place: the new nodes go in front of it, and what is left
        // of the old ones stays behind it until it is removed.
        let first = *run.first().expect("a changed block holds a node");
        let place = dom::insert_before(
            html,
            first,
            Node::Text(scraper::node::Text {
                text: StrTendril::new(),
            }),
        );
        let mut open: Vec<NodeId> = Vec::with_capacity(SLOTS);
        let mut before = Marks::default();
        for leaf in &self.leaves {
            if !leaf.stays() {
                if leaf.within.is_none() {
                    dom::detach(html, leaf.id);
                }
                continue;
            }
            open.truncate(self.palette.shared(before, leaf.marks));
            for (_, mark) in leaf.marks.iter().skip(open.len()) {
                let element = &self.palette.0[mark].element;
                growth.take(written_bytes(element))?;
                let id = match open.last() {
                    Some(&around) => dom::append_new(html, around, element.clone()),
                    None => dom::insert_before(html, place, Node::Element(element.clone())),
                };
                open.push(id);
            }
            match open.last() {
                Some(&around) => dom::append(html, around, &[leaf.id]),
                None => dom::move_before(html, place, leaf.id),
            }
            if let Content::Text(text) = &leaf.content {
                dom::set_text(html, leaf.id, text.clone());
            }
            before = leaf.marks;
        }
        for inline in self.inlines {
            if let Some(rest) = inline.rest {
                dom::insert_before(html, place, Node::Element(rest));
            }
            if inline.within.is_none() {
                dom::detach(html, inline.id);
            }
        }
        dom::detach(html, place);
        Ok(())
    }
}

/// The white space rule along one block (see the module documentation).
#[derive(Debug)]
struct Spacing {
    /// Whether white space at this point goes: at the start of the block,
    /// after a `br` and after a space that stays.
    skips: bool,
}

impl Default for Spacing {
    fn default() -> Self {
        Self { skips: true }
    }
}

impl Spacing {
    /// Goes past a `br`.
    fn at_break(&mut self) {
        self.skips = true;
    }

    /// The text that a text node keeps of `text`, or `None` when it keeps
    /// all of it as it is.
    ///
    /// - `text`: the content of the next text node of the block.
    fn collapse(&mut self, text: &str) -> Option<StrTendril> {
        let mut kept = String::with_capacity(text.len());
        for character in text.chars() {
            if !character.is_ascii_whitespace() {
                kept.push(character);
                self.skips = false;
            } else if !self.skips {
                kept.push(' ');
                self.skips = true;
            }
        }
        (kept != text).then(|| StrTendril::from(kept))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::rich_text::SanitizeError;
    use crate::domain::rich_text::search_text::html_to_search_text;
    use proptest::prelude::*;

    /// The rules over `line`, the content of one block of text, within a
    /// budget of `limit` bytes: the result and the report.
    fn within(line: &str, limit: usize) -> Result<(String, NormaliseReport), NormaliseError> {
        let mut html = dom::parse(line);
        let mut report = NormaliseReport::default();
        let run = dom::children(&html, dom::content(&html));
        normalise(
            &mut html,
            &run,
            Rule::WhiteSpaceCollapsed,
            &SanitizePolicy::content_v1(),
            &mut Growth::new(limit),
            &mut report,
        )?;
        Ok((dom::serialise(&html), report))
    }

    /// [`within`] a budget that no test here spends.
    fn shaped(line: &str) -> (String, NormaliseReport) {
        within(line, 1 << 20).expect("within the budget")
    }

    /// Asserts that `line` becomes `expected` with exactly the hits `hits`,
    /// and that the result stays as it is.
    fn assert_shaped(line: &str, expected: &str, hits: &[(Rule, usize)]) {
        let (output, report) = shaped(line);
        assert_eq!(output, expected, "{line}");
        assert_eq!(report.hits().collect::<Vec<_>>(), hits, "{line}");
        let (again, report) = shaped(&output);
        assert_eq!(again, output, "{line}");
        assert!(!report.has_hits(), "{line}: {report:?}");
    }

    #[test]
    fn a_mark_inside_the_same_mark_is_unwrapped() {
        assert_shaped(
            "<strong>a<strong>b</strong></strong>",
            "<strong>ab</strong>",
            &[(Rule::NestedMarkUnwrapped, 1)],
        );
        assert_shaped(
            "<strong>a<em>b<strong>c</strong></em></strong>",
            "<strong>a<em>bc</em></strong>",
            &[(Rule::NestedMarkUnwrapped, 1)],
        );
    }

    #[test]
    fn a_span_inside_a_span_becomes_one_and_the_inner_value_wins() {
        assert_shaped(
            r#"<span style="color: #ff0000; font-size: 2em">a<span style="color: #0000ff">b</span></span>"#,
            concat!(
                r#"<span style="color: #ff0000; font-size: 2em">a</span>"#,
                r#"<span style="color: #0000ff; font-size: 2em">b</span>"#,
            ),
            &[(Rule::NestedMarkUnwrapped, 1)],
        );
        assert_shaped(
            r#"<span style="color: #ff0000">a<span style="color: #ff0000">b</span></span>"#,
            r#"<span style="color: #ff0000">ab</span>"#,
            &[(Rule::NestedMarkUnwrapped, 1)],
        );
    }

    #[test]
    fn of_two_links_or_a_sub_in_a_sup_the_inner_one_counts() {
        // The parser never nests two links; a rule that moved one may.
        let mut html = dom::parse(r#"<a href="/a">x</a>y"#);
        let line = dom::children(&html, dom::content(&html));
        dom::wrap(
            &mut html,
            &line,
            dom::new_element(LocalName::from("a"), &[("href", "/b")]),
        );
        let mut report = NormaliseReport::default();
        let run = dom::children(&html, dom::content(&html));
        normalise(
            &mut html,
            &run,
            Rule::WhiteSpaceCollapsed,
            &SanitizePolicy::content_v1(),
            &mut Growth::new(1000),
            &mut report,
        )
        .expect("within the budget");
        assert_eq!(
            dom::serialise(&html),
            r#"<a href="/a">x</a><a href="/b">y</a>"#
        );
        assert_eq!(report.count(Rule::NestedMarkUnwrapped), 1);
        assert_shaped(
            "<sub>a<sup>b</sup></sub>",
            "<sub>a</sub><sup>b</sup>",
            &[(Rule::NestedMarkUnwrapped, 1)],
        );
    }

    #[test]
    fn marks_nest_in_the_order_of_the_editor() {
        assert_shaped(
            "<u><s><em><strong>a</strong></em></s></u>",
            "<strong><em><s><u>a</u></s></em></strong>",
            &[(Rule::MarkReordered, 3)],
        );
        assert_shaped(
            r#"<sub><span style="color: #ff0000"><a href="/a">a</a></span></sub>"#,
            r#"<a href="/a"><span style="color: #ff0000"><sub>a</sub></span></a>"#,
            &[(Rule::MarkReordered, 2)],
        );
        // The outer mark is split where only a part of it has the inner one.
        assert_shaped(
            "<em>a<strong>b</strong>c</em>",
            "<em>a</em><strong><em>b</em></strong><em>c</em>",
            &[(Rule::MarkReordered, 1)],
        );
    }

    #[test]
    fn equal_marks_side_by_side_are_joined() {
        assert_shaped(
            "<strong>a</strong><strong>b</strong>c<strong>d</strong>",
            "<strong>ab</strong>c<strong>d</strong>",
            &[(Rule::MarksJoined, 1)],
        );
        assert_shaped(
            "<strong><em>a</em></strong><strong><em>b</em></strong>",
            "<strong><em>ab</em></strong>",
            &[(Rule::MarksJoined, 2)],
        );
        assert_shaped(
            r#"<a href="/a">a</a><a href="/a" target="_self">b</a><a href="/b">c</a>"#,
            r#"<a href="/a">ab</a><a href="/b">c</a>"#,
            &[(Rule::MarksJoined, 1)],
        );
        // Something empty between them does not part them.
        assert_shaped(
            "<strong>a</strong><em></em><strong>b</strong>",
            "<strong>ab</strong>",
            &[(Rule::MarksJoined, 1), (Rule::EmptyMarkDropped, 1)],
        );
    }

    #[test]
    fn what_holds_nothing_goes_and_what_holds_a_space_or_a_break_stays() {
        assert_shaped(
            r#"a<strong></strong><em><u></u></em><a href="/a"></a><a></a>b"#,
            "ab",
            &[(Rule::EmptyMarkDropped, 4), (Rule::EmptyLinkDropped, 1)],
        );
        for kept in [
            "a<strong> </strong>b",
            "<strong>a<br></strong><br>",
            "<strong>&nbsp;</strong>",
            r#"<a href="/a"><br></a>"#,
        ] {
            assert_shaped(kept, kept, &[]);
        }
        // White space that the block does not keep leaves the mark empty.
        assert_shaped(
            "a <strong> </strong>b",
            "a b",
            &[(Rule::WhiteSpaceCollapsed, 1), (Rule::EmptyMarkDropped, 1)],
        );
    }

    #[test]
    fn a_span_that_styles_nothing_is_unwrapped() {
        assert_shaped("a<span>b</span>", "ab", &[(Rule::BareSpanUnwrapped, 1)]);
        assert_shaped(
            r#"a<span style=" ;">b</span>"#,
            "ab",
            &[(Rule::BareSpanUnwrapped, 1)],
        );
    }

    #[test]
    fn white_space_is_written_as_a_browser_shows_it() {
        for (line, expected) in [
            (" a  b\n\tc ", "a b c"),
            ("a <strong> b</strong>", "a <strong>b</strong>"),
            ("a<strong> </strong> b", "a<strong> </strong>b"),
            ("a <br> b", "a <br>b"),
            ("a<br><strong> b</strong>", "a<br><strong>b</strong>"),
            ("<strong>a </strong>", "<strong>a</strong>"),
            ("a &nbsp;  b", "a &nbsp; b"),
        ] {
            assert_shaped(line, expected, &[(Rule::WhiteSpaceCollapsed, 1)]);
        }
        for kept in [
            "a &nbsp; b",
            "&nbsp; a &nbsp;",
            "a <br>",
            "a\u{2003}\u{2003}b",
        ] {
            assert_shaped(kept, kept, &[]);
        }
    }

    #[test]
    fn what_n7_reviews_is_left_once_and_never_inside_the_text() {
        // Nothing to write anew, so nothing moves.
        for kept in [
            r#"<strong class="x">a</strong>"#,
            r#"a<a name="x"></a>b"#,
            "a<font>b</font>c",
            r#"<a href="javascript:x">a</a>"#,
            "a<!-- b -->c",
        ] {
            assert_shaped(kept, kept, &[]);
        }
        let (output, report) = shaped(r#"<strong class="x">a<strong id="y">b</strong></strong>"#);
        assert_eq!(
            output,
            r#"<strong>ab</strong><strong class="x"></strong><strong id="y"></strong>"#
        );
        assert_eq!(report.count(Rule::NestedMarkUnwrapped), 1);
        let (output, _) = shaped("<strong>a</strong><font><strong>b</strong></font>");
        assert_eq!(output, "<strong>ab</strong><font></font>");
        // A span keeps what content-v1 keeps of its style.
        let (output, _) =
            shaped(r#"<em><span style="color: #ff0000; font-family: Arial">a</span></em>"#);
        assert_eq!(
            output,
            concat!(
                r#"<span style="color: #ff0000"><em>a</em></span>"#,
                r#"<span style="color: #ff0000; font-family: Arial"></span>"#,
            )
        );
        // So does one whose `!important` value is not the one stored, also
        // when the link splits it.
        let (output, _) = shaped(concat!(
            r#"<span style="color: #ff0000 !important; color: #0000ff">a"#,
            r#"<a href="/b">b</a></span>"#,
        ));
        assert_eq!(
            output,
            concat!(
                r#"<span style="color: #0000ff">a</span>"#,
                r#"<a href="/b"><span style="color: #0000ff">b</span></a>"#,
                r#"<span style="color: #ff0000 !important; color: #0000ff"></span>"#,
            )
        );
    }

    #[test]
    fn a_link_written_anew_keeps_only_an_address_that_the_link_rule_keeps() {
        // The mark order writes both elements anew. An address that
        // `link_href` refuses (editor.md §3.6) stays behind for N7, on an
        // empty link after the text; the text gets a link without one.
        for refused in ["/storage/x.svg", "https:/storage/x.svg"] {
            let (output, report) =
                shaped(&format!(r#"<strong><a href="{refused}">a</a></strong>"#));
            assert_eq!(
                output,
                format!(r#"<a><strong>a</strong></a><a href="{refused}"></a>"#)
            );
            assert_eq!(report.count(Rule::MarkReordered), 1, "{refused}");
        }
        for kept in ["/hirek/12", "https:/hirek/12", "https://storage/x.svg"] {
            assert_shaped(
                &format!(r#"<strong><a href="{kept}">a</a></strong>"#),
                &format!(r#"<a href="{kept}"><strong>a</strong></a>"#),
                &[(Rule::MarkReordered, 1)],
            );
        }
    }

    #[test]
    fn a_split_that_outgrows_the_budget_refuses_the_body() {
        let pieces = "<strong>a</strong>b".repeat(20);
        let line = format!("<u>{pieces}</u>");
        assert!(within(&line, 1000).is_ok());
        let refused = within(&line, 100).expect_err("41 marks of 7 bytes and more");
        assert!(matches!(
            refused,
            NormaliseError::SanitiseRefused(SanitizeError::OutputTooLarge { limit: 100, .. })
        ));
    }

    #[test]
    fn the_places_of_the_marks_are_the_editor_s_and_nothing_else_is_a_mark() {
        let order = ["a", "span", "strong", "em", "s", "u", "sub"];
        for (at, name) in order.iter().enumerate() {
            assert_eq!(slot(name), Some(at), "{name}");
        }
        assert_eq!(slot("sup"), slot("sub"));
        assert_eq!(slot("sub"), Some(SLOTS - 1));
        for name in ["br", "p", "b", "font", "img"] {
            assert_eq!(slot(name), None, "{name}");
        }
    }

    /// A line of nested marks, spaces, breaks and text.
    fn line() -> impl Strategy<Value = String> {
        let leaf = prop::sample::select(vec![
            "a", "b c", " ", "  ", "\n", "&nbsp;", "<br>", "", " d ", "é",
        ])
        .prop_map(str::to_owned);
        let piece = leaf.prop_recursive(5, 48, 4, |inner| {
            (
                prop::sample::select(vec![
                    ("<strong>", "</strong>"),
                    ("<em>", "</em>"),
                    ("<s>", "</s>"),
                    ("<u>", "</u>"),
                    ("<sub>", "</sub>"),
                    ("<sup>", "</sup>"),
                    ("<span>", "</span>"),
                    (r#"<span style="color: #ff0000">"#, "</span>"),
                    (
                        r#"<span style="color: #0000ff; font-size: 2em">"#,
                        "</span>",
                    ),
                    (r#"<a href="/a">"#, "</a>"),
                    (r#"<a href="/b">"#, "</a>"),
                    ("", ""),
                ]),
                prop::collection::vec(inner, 0..4),
            )
                .prop_map(|((open, close), inner)| format!("{open}{}{close}", inner.concat()))
        });
        prop::collection::vec(piece, 0..5).prop_map(|pieces| pieces.concat())
    }

    proptest! {
        /// The text of a line stays, the result settles at once, and a
        /// change is always counted.
        #[test]
        fn a_line_keeps_its_text_settles_and_counts_its_changes(line in line()) {
            let before = dom::serialise(&dom::parse(&line));
            let (output, report) = shaped(&line);
            prop_assert_eq!(html_to_search_text(&output), html_to_search_text(&before));
            prop_assert_eq!(output != before, report.has_hits());
            let (again, report) = shaped(&output);
            prop_assert_eq!(&again, &output);
            prop_assert!(!report.has_hits(), "{:?}", report);
        }

        /// U+00A0 is text: no rule writes or removes one.
        #[test]
        fn the_number_of_no_break_spaces_stays(line in line()) {
            let count = |html: &str| html.matches("&nbsp;").count();
            prop_assert_eq!(count(&shaped(&line).0), count(&line));
        }
    }
}
