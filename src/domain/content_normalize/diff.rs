//! The readable diff that `content_normalize` writes into its report for
//! every body it rewrites or would rewrite (editor.md §8.3: "The dry run
//! shows each diff first"; data-migration.md §7.2: "both sides
//! pretty-printed one element per line, then a unified diff").
//!
//! A stored body is one long line of HTML, so a diff of its text lines would
//! show the whole body as changed. [`display_lines`] cuts it before every
//! `<`, so each tag starts a line of its own, and writes a line feed inside
//! a text as `\n` and a backslash as `\\`, so that one display line is one
//! line of the file and the cut loses nothing ([`join_display_lines`] puts
//! the body back together). It writes every other control character as an
//! escape too (`\r`, `\t`, and `\u{1b}` for an ESC), because the operator
//! reads the diff with `cat` or `less` after copying it out of the pod, and a
//! stored body is text that a write outside the write service may have put
//! there: an escape sequence in it must not reach the terminal, as the lines
//! on stdout never let one through either. Only the diff is escaped; the
//! replaced bytes beside it stay byte for byte. [`unified_diff`] then
//! compares the two sides line by line and writes the hunks of `diff -u`,
//! with [`CONTEXT_LINES`] lines of context.
//!
//! **Cost.** The lines that both sides share at their start and at their end
//! are matched first, in linear time: a policy change or a normaliser rule
//! usually touches a few places of a body. What lies between them is matched
//! with the longest common subsequence, whose table has one cell per pair of
//! lines, so it is used only while that product stays within
//! [`MAX_TABLE_CELLS`]; a larger middle is shown as removed and then added
//! as a whole. The diff is a reading aid for the operator, never input to a
//! program, so the coarser form is only longer, never wrong: every line of
//! both sides is in it, in order.
//!
//! Like everything under `src/domain/`, the module is pure (ADR 0008).

use std::fmt::Write as _;

/// How many unchanged lines a hunk shows before and after a change, as
/// `diff -u` does by default.
pub const CONTEXT_LINES: usize = 3;

/// The most cells that the table of the longest common subsequence may
/// have: 4 Mi cells of 4 bytes, 16 MiB, beside a backend3 pod that serves
/// requests. Past it, the changed middle of the two sides is shown as
/// removed and added as a whole (the module documentation).
pub const MAX_TABLE_CELLS: usize = 4 * 1024 * 1024;

/// One line of a diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLine<'a> {
    /// A line that both sides have.
    Same(&'a str),
    /// A line of the first side only.
    Removed(&'a str),
    /// A line of the second side only.
    Added(&'a str),
}

/// The display lines of `html`: a new line before every `<` that does not
/// start the body, with each line feed written as `\n`, each backslash as
/// `\\`, a carriage return as `\r`, a tab as `\t` and every other control
/// character (`char::is_control`: C0, DEL and C1) as `\u{<hex>}`, such as
/// `\u{1b}` (the module documentation).
///
/// - `html`: a body, any text.
///
/// The empty body has no line.
#[must_use]
pub fn display_lines(html: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for character in html.chars() {
        if character == '<' && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        match character {
            '\\' => line.push_str("\\\\"),
            '\n' => line.push_str("\\n"),
            '\r' => line.push_str("\\r"),
            '\t' => line.push_str("\\t"),
            other if other.is_control() => {
                let _ = write!(line, "\\u{{{:x}}}", u32::from(other));
            }
            other => line.push(other),
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// The body that [`display_lines`] cut into `lines`: the lines joined, with
/// `\n`, `\r`, `\t`, `\u{<hex>}` and `\\` read back. The inverse of
/// [`display_lines`]; it shows that the cut loses nothing.
///
/// - `lines`: display lines, as [`display_lines`] writes them. What it never
///   writes is read leniently: a `\` before another character gives that
///   character, a lone `\` at the end stays, and a `\u{` without a closing
///   `}` or a valid character stays as it stands.
#[must_use]
pub fn join_display_lines(lines: &[String]) -> String {
    let mut html = String::new();
    for line in lines {
        let mut characters = line.chars().peekable();
        while let Some(character) = characters.next() {
            if character != '\\' {
                html.push(character);
                continue;
            }
            match characters.next() {
                Some('n') => html.push('\n'),
                Some('r') => html.push('\r'),
                Some('t') => html.push('\t'),
                Some('u') if characters.peek() == Some(&'{') => {
                    characters.next();
                    let mut hex = String::new();
                    let mut closed = false;
                    for digit in characters.by_ref() {
                        if digit == '}' {
                            closed = true;
                            break;
                        }
                        hex.push(digit);
                    }
                    let decoded = closed
                        .then(|| u32::from_str_radix(&hex, 16).ok())
                        .flatten()
                        .and_then(char::from_u32);
                    if let Some(decoded) = decoded {
                        html.push(decoded);
                    } else {
                        html.push_str("\\u{");
                        html.push_str(&hex);
                        if closed {
                            html.push('}');
                        }
                    }
                }
                Some(other) => html.push(other),
                // Never written by `display_lines`; kept as it is.
                None => html.push('\\'),
            }
        }
    }
    html
}

/// The lines of `before` and `after` matched up: every line of `before` as
/// [`DiffLine::Same`] or [`DiffLine::Removed`] and every line of `after` as
/// [`DiffLine::Same`] or [`DiffLine::Added`], each side in its order, with a
/// removal in front of the addition that replaces it.
///
/// - `before`, `after`: the two sides, as lines.
///
/// The common start and end are matched first; the middle is matched with
/// the longest common subsequence while its table stays within
/// [`MAX_TABLE_CELLS`], and is otherwise removed and added whole (the
/// module documentation, "Cost").
#[must_use]
pub fn diff_lines<'a>(before: &'a [String], after: &'a [String]) -> Vec<DiffLine<'a>> {
    let prefix = before
        .iter()
        .zip(after)
        .take_while(|(left, right)| left == right)
        .count();
    let suffix = before[prefix..]
        .iter()
        .rev()
        .zip(after[prefix..].iter().rev())
        .take_while(|(left, right)| left == right)
        .count();
    let old = &before[prefix..before.len() - suffix];
    let new = &after[prefix..after.len() - suffix];
    let mut lines: Vec<DiffLine<'a>> = before[..prefix]
        .iter()
        .map(|line| DiffLine::Same(line))
        .collect();
    let cells = (old.len() + 1).saturating_mul(new.len() + 1);
    if old.is_empty() || new.is_empty() || cells > MAX_TABLE_CELLS {
        lines.extend(old.iter().map(|line| DiffLine::Removed(line)));
        lines.extend(new.iter().map(|line| DiffLine::Added(line)));
    } else {
        lines.extend(common_subsequence(old, new));
    }
    lines.extend(
        before[before.len() - suffix..]
            .iter()
            .map(|line| DiffLine::Same(line)),
    );
    lines
}

/// The lines of `old` and `new` matched along their longest common
/// subsequence, for [`diff_lines`]: a table of the lengths of the longest
/// common subsequence of every pair of suffixes, then one walk from the
/// start that keeps a shared line, and otherwise takes the removal first
/// when that keeps the longer rest.
///
/// - `old`, `new`: the two middles; the caller has checked that the table,
///   `(old.len() + 1) * (new.len() + 1)` cells, is within
///   [`MAX_TABLE_CELLS`].
fn common_subsequence<'a>(old: &'a [String], new: &'a [String]) -> Vec<DiffLine<'a>> {
    let width = new.len() + 1;
    // `table[i * width + j]`: the length of the longest common subsequence
    // of `old[i..]` and `new[j..]`. A line count fits `u32`: the caller's
    // bound keeps both below 4 Mi.
    let mut table = vec![0_u32; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            table[i * width + j] = if old[i] == new[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let mut lines = Vec::with_capacity(old.len() + new.len());
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            lines.push(DiffLine::Same(&old[i]));
            i += 1;
            j += 1;
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            lines.push(DiffLine::Removed(&old[i]));
            i += 1;
        } else {
            lines.push(DiffLine::Added(&new[j]));
            j += 1;
        }
    }
    lines.extend(old[i..].iter().map(|line| DiffLine::Removed(line)));
    lines.extend(new[j..].iter().map(|line| DiffLine::Added(line)));
    lines
}

/// A unified diff of the display lines ([`display_lines`]) of `before` and
/// `after`, as `diff -u` writes one: the two header lines, then a hunk with
/// [`CONTEXT_LINES`] lines of context around each run of changes, hunks
/// whose context would meet joined into one. Every line ends with a line
/// feed. Two equal bodies give the headers alone.
///
/// - `before_label`, `after_label`: what the header lines name, such as
///   `posts/12 stored` and `posts/12 normalised`.
/// - `before`, `after`: the stored body and the one that replaces it.
#[must_use]
pub fn unified_diff(before_label: &str, after_label: &str, before: &str, after: &str) -> String {
    let old = display_lines(before);
    let new = display_lines(after);
    let lines = diff_lines(&old, &new);
    let mut out = format!("--- {before_label}\n+++ {after_label}\n");
    for hunk in hunks(&lines) {
        let shown = &lines[hunk.start..hunk.end];
        let old_count = shown
            .iter()
            .filter(|line| !matches!(line, DiffLine::Added(_)))
            .count();
        let new_count = shown
            .iter()
            .filter(|line| !matches!(line, DiffLine::Removed(_)))
            .count();
        // `diff -u` names the line before an empty range: `-4,0`.
        let first = |start: usize, count: usize| if count == 0 { start } else { start + 1 };
        let _ = writeln!(
            out,
            "@@ -{},{old_count} +{},{new_count} @@",
            first(hunk.old_start, old_count),
            first(hunk.new_start, new_count),
        );
        for line in shown {
            let (mark, text) = match line {
                DiffLine::Same(text) => (' ', text),
                DiffLine::Removed(text) => ('-', text),
                DiffLine::Added(text) => ('+', text),
            };
            let _ = writeln!(out, "{mark}{text}");
        }
    }
    out
}

/// One hunk of [`unified_diff`]: the range of the matched lines it shows,
/// and how many lines of each side come before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hunk {
    /// The first matched line it shows.
    start: usize,
    /// One past the last.
    end: usize,
    /// The lines of the first side before `start`.
    old_start: usize,
    /// The lines of the second side before `start`.
    new_start: usize,
}

/// The hunks of `lines`: each run of changes with up to [`CONTEXT_LINES`]
/// shared lines on each side, joined where two of them meet or overlap.
///
/// - `lines`: the matched lines of [`diff_lines`].
fn hunks(lines: &[DiffLine<'_>]) -> Vec<Hunk> {
    let changed: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !matches!(line, DiffLine::Same(_)))
        .map(|(index, _)| index)
        .collect();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for index in changed {
        let start = index.saturating_sub(CONTEXT_LINES);
        let end = (index + 1 + CONTEXT_LINES).min(lines.len());
        match ranges.last_mut() {
            Some(last) if start <= last.1 => last.1 = end,
            _ => ranges.push((start, end)),
        }
    }
    ranges
        .into_iter()
        .map(|(start, end)| {
            let before = &lines[..start];
            Hunk {
                start,
                end,
                old_start: before
                    .iter()
                    .filter(|line| !matches!(line, DiffLine::Added(_)))
                    .count(),
                new_start: before
                    .iter()
                    .filter(|line| !matches!(line, DiffLine::Removed(_)))
                    .count(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// The lines of `text`, one per character, for small diffs.
    fn chars(text: &str) -> Vec<String> {
        text.chars().map(String::from).collect()
    }

    /// The two sides that `lines` matched: the first and the second.
    fn sides(lines: &[DiffLine<'_>]) -> (Vec<String>, Vec<String>) {
        let mut old = Vec::new();
        let mut new = Vec::new();
        for line in lines {
            match line {
                DiffLine::Same(text) => {
                    old.push((*text).to_owned());
                    new.push((*text).to_owned());
                }
                DiffLine::Removed(text) => old.push((*text).to_owned()),
                DiffLine::Added(text) => new.push((*text).to_owned()),
            }
        }
        (old, new)
    }

    /// The length of the longest common subsequence of `a` and `b`, by the
    /// textbook recursion: the reference for small inputs.
    fn lcs_length(a: &[String], b: &[String]) -> usize {
        match (a.split_first(), b.split_first()) {
            (Some((x, a_rest)), Some((y, b_rest))) => {
                if x == y {
                    1 + lcs_length(a_rest, b_rest)
                } else {
                    lcs_length(a_rest, b).max(lcs_length(a, b_rest))
                }
            }
            _ => 0,
        }
    }

    /// Applies the hunks of a unified diff to `before`'s display lines, as
    /// `patch` would, and returns the second side's display lines.
    fn apply(before: &[String], diff: &str) -> Vec<String> {
        let mut result = Vec::new();
        let mut next = 0;
        let mut lines = diff.lines().skip(2).peekable();
        while let Some(header) = lines.next() {
            let ranges = header
                .strip_prefix("@@ -")
                .and_then(|rest| rest.strip_suffix(" @@"))
                .expect("a hunk header");
            let (old, _) = ranges.split_once(" +").expect("two ranges");
            let (start, count) = old.split_once(',').expect("start and count");
            let (start, count): (usize, usize) =
                (start.parse().expect("start"), count.parse().expect("count"));
            let from = if count == 0 { start } else { start - 1 };
            result.extend_from_slice(&before[next..from]);
            next = from;
            while let Some(line) = lines.next_if(|line| !line.starts_with("@@ ")) {
                let (mark, text) = line.split_at(1);
                match mark {
                    " " => {
                        assert_eq!(before[next], text, "context line {next}");
                        result.push(text.to_owned());
                        next += 1;
                    }
                    "-" => {
                        assert_eq!(before[next], text, "removed line {next}");
                        next += 1;
                    }
                    "+" => result.push(text.to_owned()),
                    _ => panic!("{line:?}"),
                }
            }
        }
        result.extend_from_slice(&before[next..]);
        result
    }

    #[test]
    fn a_body_is_cut_before_every_tag_and_its_line_feeds_are_written_out() {
        assert_eq!(
            display_lines("<p>Első\nsor \\ <strong>vastag</strong></p>"),
            ["<p>Első\\nsor \\\\ ", "<strong>vastag", "</strong>", "</p>"]
        );
        assert_eq!(display_lines("szöveg <br>után"), ["szöveg ", "<br>után"]);
        assert_eq!(display_lines("<<"), ["<", "<"]);
        assert_eq!(display_lines(""), Vec::<String>::new());
    }

    #[test]
    fn joining_the_lines_gives_the_body_back() {
        for body in [
            "",
            "<p>a\nb</p>",
            "x\\n<y>",
            "\\",
            "<p>\\\n</p>",
            "<p>\u{1b}[2J\r\n\t\u{7f}\u{9b}</p>",
            "\\u{1b}",
            "<p>\\u{zz}</p>",
        ] {
            assert_eq!(join_display_lines(&display_lines(body)), body, "{body:?}");
        }
    }

    #[test]
    fn control_characters_are_written_as_escapes_and_nothing_else_is() {
        assert_eq!(
            display_lines("<p>a\u{1b}[31mb\r\tc\u{7f}\u{0}\u{9b}é</p>"),
            ["<p>a\\u{1b}[31mb\\r\\tc\\u{7f}\\u{0}\\u{9b}é", "</p>"]
        );
        // The body's own text that looks like an escape keeps its backslash
        // escaped, so it reads back as text.
        assert_eq!(display_lines("\\u{1b}"), ["\\\\u{1b}"]);
        // What `display_lines` never writes is read leniently.
        let lenient = |line: &str| join_display_lines(&[line.to_owned()]);
        assert_eq!(lenient("\\u{1b"), "\\u{1b");
        assert_eq!(lenient("\\u{d800}"), "\\u{d800}");
        assert_eq!(lenient("\\q"), "q");
        assert_eq!(lenient("a\\"), "a\\");
        // The diff of a body with an ESC holds no control character but the
        // line feeds that end its lines.
        let diff = unified_diff("a", "b", "<p>x\u{1b}[2J</p>", "<p>y</p>");
        assert!(
            !diff
                .chars()
                .any(|character| character.is_control() && character != '\n'),
            "{diff:?}"
        );
        assert!(diff.contains("-<p>x\\u{1b}[2J\n"), "{diff}");
    }

    #[test]
    fn equal_sides_are_all_the_same_and_give_no_hunk() {
        let lines = display_lines("<p>a</p><p>b</p>");
        let diff = diff_lines(&lines, &lines);
        assert!(diff.iter().all(|line| matches!(line, DiffLine::Same(_))));
        assert_eq!(diff.len(), lines.len());
        assert_eq!(
            unified_diff("a", "b", "<p>a</p>", "<p>a</p>"),
            "--- a\n+++ b\n"
        );
    }

    #[test]
    fn a_change_in_the_middle_is_a_hunk_with_three_lines_of_context() {
        let before = "<p>1</p><p>2</p><p>3</p><p>4</p><p>5</p>";
        let after = "<p>1</p><p>2</p><p>3</p><p>negy</p><p>5</p>";
        assert_eq!(
            unified_diff("posts/1 stored", "posts/1 normalised", before, after),
            concat!(
                "--- posts/1 stored\n",
                "+++ posts/1 normalised\n",
                "@@ -4,7 +4,7 @@\n",
                " </p>\n",
                " <p>3\n",
                " </p>\n",
                "-<p>4\n",
                "+<p>negy\n",
                " </p>\n",
                " <p>5\n",
                " </p>\n",
            )
        );
    }

    #[test]
    fn a_removed_iframe_names_the_line_before_an_empty_range() {
        let diff = unified_diff(
            "a",
            "b",
            r#"<p>x</p><iframe src="https://example.org/"></iframe>"#,
            "<p>x</p>",
        );
        assert_eq!(
            diff,
            concat!(
                "--- a\n+++ b\n",
                "@@ -1,4 +1,2 @@\n",
                " <p>x\n",
                " </p>\n",
                "-<iframe src=\"https://example.org/\">\n",
                "-</iframe>\n",
            )
        );
        assert_eq!(
            unified_diff("a", "b", "", "<p>új</p>"),
            "--- a\n+++ b\n@@ -0,0 +1,2 @@\n+<p>új\n+</p>\n"
        );
    }

    #[test]
    fn changes_far_apart_are_two_hunks_and_close_ones_one() {
        let lines = |count: usize, changed: &[usize]| -> String {
            (0..count)
                .map(|line| {
                    if changed.contains(&line) {
                        format!("<x{line}>")
                    } else {
                        format!("<p{line}>")
                    }
                })
                .collect()
        };
        let before = lines(20, &[]);
        let far = unified_diff("a", "b", &before, &lines(20, &[2, 15]));
        assert_eq!(far.matches("@@ -").count(), 2, "{far}");
        let near = unified_diff("a", "b", &before, &lines(20, &[2, 8]));
        assert_eq!(near.matches("@@ -").count(), 1, "{near}");
    }

    #[test]
    fn a_middle_past_the_table_bound_is_removed_and_added_whole() {
        // 2049 by 2049 lines: just over 4 Mi cells.
        let old: Vec<String> = (0..2048).map(|line| format!("<a{line}>")).collect();
        let new: Vec<String> = (0..2048).map(|line| format!("<b{line}>")).collect();
        assert!((old.len() + 1) * (new.len() + 1) > MAX_TABLE_CELLS);
        let diff = diff_lines(&old, &new);
        assert!(
            diff[..2048]
                .iter()
                .all(|line| matches!(line, DiffLine::Removed(_)))
        );
        assert!(
            diff[2048..]
                .iter()
                .all(|line| matches!(line, DiffLine::Added(_)))
        );
        assert_eq!(sides(&diff), (old, new));
    }

    #[test]
    fn the_common_start_and_end_are_shared_lines() {
        let old = chars("abcXYdef");
        let new = chars("abcZdef");
        let diff = diff_lines(&old, &new);
        assert_eq!(
            diff,
            [
                DiffLine::Same("a"),
                DiffLine::Same("b"),
                DiffLine::Same("c"),
                DiffLine::Removed("X"),
                DiffLine::Removed("Y"),
                DiffLine::Added("Z"),
                DiffLine::Same("d"),
                DiffLine::Same("e"),
                DiffLine::Same("f"),
            ]
        );
    }

    proptest! {
        #[test]
        fn the_cut_loses_nothing(
            body in "[<>a\\\\\n\r\t\u{0}\u{1b}\u{7f}\u{85}\u{9b} p/é{}u]{0,60}",
        ) {
            prop_assert_eq!(join_display_lines(&display_lines(&body)), body.clone());
            for line in display_lines(&body) {
                prop_assert!(!line.chars().any(char::is_control), "{:?}", line);
                prop_assert!(!line.is_empty());
            }
        }

        #[test]
        fn any_text_reads_back_and_its_diff_lines_hold_no_control_character(
            before in "\\PC{0,30}|[\\x00-\\x1f\\x7f<>a\\\\]{0,30}",
            after in "\\PC{0,30}|[\\x00-\\x1f\\x7f<>a\\\\]{0,30}",
        ) {
            prop_assert_eq!(join_display_lines(&display_lines(&before)), before.clone());
            let diff = unified_diff("a", "b", &before, &after);
            for line in diff.lines() {
                prop_assert!(!line.chars().any(char::is_control), "{:?}", line);
            }
            let patched = apply(&display_lines(&before), &diff);
            prop_assert_eq!(join_display_lines(&patched), after);
        }

        #[test]
        fn the_matched_lines_are_both_sides_in_order(
            old in proptest::collection::vec("[abc]", 0..12),
            new in proptest::collection::vec("[abc]", 0..12),
        ) {
            let diff = diff_lines(&old, &new);
            prop_assert_eq!(sides(&diff), (old.clone(), new.clone()));
            let shared = diff.iter().filter(|line| matches!(line, DiffLine::Same(_))).count();
            prop_assert_eq!(shared, lcs_length(&old, &new));
        }

        #[test]
        fn the_unified_diff_turns_the_first_side_into_the_second(
            before in "(<p>|</p>|<br>|a|b|\n){0,24}",
            after in "(<p>|</p>|<br>|a|b|\n){0,24}",
        ) {
            let diff = unified_diff("a", "b", &before, &after);
            prop_assert!(diff.starts_with("--- a\n+++ b\n"));
            prop_assert!(diff.ends_with('\n'));
            let patched = apply(&display_lines(&before), &diff);
            prop_assert_eq!(join_display_lines(&patched), after);
        }
    }
}
