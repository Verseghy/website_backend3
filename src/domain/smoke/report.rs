//! What a run found, and how it is said: on stdout, in `summary.json` for a
//! script and in `summary.md` for the record.
//!
//! **Every check has one of three outcomes**, and only a run whose every
//! check passed is a pass:
//!
//! - `passed`: the check ran to its end and found nothing.
//! - `failed`: it found a problem.
//! - `not_run`: it found nothing, but could not look at everything, because
//!   what it needs was not there. The reason is said. That is also the state
//!   of a check that the run never came to, so a check that is forgotten or
//!   that a defect of the suite skips can never look like a pass.
//!
//! **No value of an answer can be said.** A [`Problem`] is built of fixed
//! texts, status codes, counts and places of this binary's own document, and
//! a finding adds a route template and ids of posts (`super`, "No value of
//! an answer leaves the run").

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Write as _},
};

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Map, Value, json};

use super::{TASK_NAME, checks::Check, options::ServerAddress, route::Endpoint};

/// The layout of `summary.json`; a change that a reader must know of adds 1.
pub const REPORT_FORMAT: u32 = 1;

/// The report file for scripts.
pub const SUMMARY_FILE: &str = "summary.json";

/// The report file for people.
pub const MARKDOWN_FILE: &str = "summary.md";

/// How the last line of a run that passed starts. No other run prints it.
pub const PASSED: &str = "PASSED: ";

/// How the last line of every other run that asked the server starts.
pub const FAILED: &str = "FAILED: ";

/// What a run prints when another run of the task holds its lock, and what
/// its error then says (ADR 0143).
pub const SKIPPED: &str = "SKIPPED: nothing was checked, because another run of \
                           smoke_public_api holds the task lock; run the task again once that \
                           run has ended\n";

/// How many ids of posts a finding lists. It counts the others.
pub const LISTED_POSTS: usize = 20;

/// Why a request got no answer that could be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fault {
    /// No connection: a wrong name, a closed port, no route.
    NoConnection,
    /// The certificate has expired or is not valid yet.
    CertificateTime,
    /// No trusted authority signed the certificate.
    CertificateIssuer,
    /// The certificate is for another host.
    CertificateName,
    /// The certificate was refused for another reason.
    Certificate,
    /// The TLS handshake failed for another reason.
    Tls,
    /// The connection ended before the answer did.
    ConnectionLost,
    /// The answer took longer than one request may.
    Timeout,
    /// The body is larger than any answer of the public API.
    TooLarge,
    /// The time for the whole run is over.
    RunTime,
}

impl Fault {
    /// What happened, for the output.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::NoConnection => {
                "no connection to the server; check the host and the port of `base_url`"
            }
            Self::CertificateTime => "the server's certificate has expired or is not valid yet",
            Self::CertificateIssuer => {
                "the server's certificate is not signed by a public authority, or the server \
                 does not send the certificates in between"
            }
            Self::CertificateName => "the server's certificate is for another host",
            Self::Certificate => "the server's certificate is not accepted",
            Self::Tls => "the TLS handshake failed",
            Self::ConnectionLost => "the connection was lost before the whole answer came",
            Self::Timeout => "no whole answer in the time that one request may take",
            Self::TooLarge => "the answer is larger than the suite reads",
            Self::RunTime => "the time for the whole run was over",
        }
    }
}

/// One problem, in terms that hold no value of an answer.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Problem {
    /// A rule that an answer breaks.
    Rule(&'static str),
    /// A rule that the item with this number breaks, counted from 1.
    Numbered(&'static str, u64),
    /// No readable answer.
    Fault(Fault),
    /// A redirect, with its status. The suite never follows one.
    Redirect(u16),
    /// Another status than the documented one.
    Status {
        /// The documented status.
        expected: u16,
        /// The status of the answer.
        found: u16,
    },
    /// `503 server_busy`, for every one of this many tries.
    Busy(u32),
    /// A status that the document does not declare for the operation.
    NotDeclared(u16),
    /// The body of an answer with this status breaks the document's schema.
    Schema {
        /// The status of the answer.
        status: u16,
        /// The place in the schema.
        place: String,
    },
    /// The server has another contract version.
    Version {
        /// This binary's.
        own: String,
        /// The server's, when it can be read.
        served: Option<String>,
    },
    /// Two numbers that must be equal.
    Counts {
        /// What was counted.
        what: &'static str,
        /// The number to be.
        expected: u64,
        /// The number that is.
        found: u64,
    },
    /// An operation of the document that the suite has no check for.
    NoSmokeTest(String),
    /// A page with one of the site's fixed slugs does not answer `200`.
    SitePage {
        /// The slug, from `SITE_LINKED_SLUGS`.
        slug: &'static str,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rule(text) => formatter.write_str(text),
            Self::Numbered(text, number) => write!(formatter, "{text} (number {number})"),
            Self::Fault(fault) => formatter.write_str(fault.text()),
            Self::Redirect(status) => write!(
                formatter,
                "answered {status}, a redirect, which the suite does not follow"
            ),
            Self::Status { expected, found } => {
                write!(formatter, "answered {found} instead of {expected}")
            }
            Self::Busy(tries) => {
                write!(
                    formatter,
                    "answered 503 `server_busy` {tries} times in a row"
                )
            }
            Self::NotDeclared(status) => {
                write!(
                    formatter,
                    "answered {status}, which the document does not declare"
                )
            }
            Self::Schema { status, place } => write!(
                formatter,
                "the body of the {status} breaks the document's schema at {place}"
            ),
            Self::Version { own, served } => write!(
                formatter,
                "the server has contract version {}, this binary {own}; run the suite of the \
                 image that the server runs",
                served.as_deref().unwrap_or("(none that can be read)")
            ),
            Self::Counts {
                what,
                expected,
                found,
            } => write!(formatter, "{what}: {found} instead of {expected}"),
            Self::NoSmokeTest(operation) => write!(formatter, "no smoke test for {operation}"),
            Self::SitePage { slug } => write!(
                formatter,
                "the page `{slug}`, which the site's templates link to, does not answer 200"
            ),
        }
    }
}

/// How often one problem was found, and at which posts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Tally {
    times: u64,
    posts: BTreeSet<i64>,
}

/// What a check found and counted.
#[derive(Debug, Clone, Default)]
struct Record {
    problems: BTreeMap<(Option<Endpoint>, Problem), Tally>,
    counts: Vec<(&'static str, u64)>,
    /// What the check could not look at, and why.
    left_out: BTreeSet<(Option<Endpoint>, &'static str)>,
    finished: bool,
}

/// How a check ended (the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Everything was looked at, and nothing was wrong.
    Passed,
    /// Something was wrong.
    Failed,
    /// Nothing was wrong in what was looked at, which was not everything.
    NotRun,
}

impl Outcome {
    /// The word in `summary.json`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::NotRun => "not_run",
        }
    }
}

/// The findings of a run, by check.
#[derive(Debug, Clone, Default)]
pub struct Ledger(BTreeMap<Check, Record>);

impl Ledger {
    /// The record of `check`.
    fn record(&mut self, check: Check) -> &mut Record {
        self.0.entry(check).or_default()
    }

    /// Notes a problem. The same one at the same endpoint is counted, not
    /// repeated.
    ///
    /// - `check`: the check that found it.
    /// - `endpoint`: what was asked, `None` for a problem of several answers.
    /// - `problem`: the problem.
    /// - `posts`: the ids of the posts that it is about.
    pub fn fail(
        &mut self,
        check: Check,
        endpoint: Option<Endpoint>,
        problem: Problem,
        posts: impl IntoIterator<Item = i64>,
    ) {
        let tally = self
            .record(check)
            .problems
            .entry((endpoint, problem))
            .or_default();
        tally.times += 1;
        tally.posts.extend(posts);
    }

    /// Notes what a check could not look at.
    ///
    /// - `check`: the check.
    /// - `endpoint`: what could not be asked, `None` for all of the check.
    /// - `reason`: why.
    pub fn leave_out(&mut self, check: Check, endpoint: Option<Endpoint>, reason: &'static str) {
        self.record(check).left_out.insert((endpoint, reason));
    }

    /// Notes how many of something a check saw.
    ///
    /// - `check`: the check.
    /// - `what`: what was counted.
    /// - `number`: how many there were.
    pub fn count(&mut self, check: Check, what: &'static str, number: u64) {
        self.record(check).counts.push((what, number));
    }

    /// Notes that a check came to its end. Only then can it pass.
    ///
    /// - `check`: the check.
    pub fn finish(&mut self, check: Check) {
        self.record(check).finished = true;
    }

    /// How a check ended.
    ///
    /// - `check`: the check.
    #[must_use]
    pub fn outcome(&self, check: Check) -> Outcome {
        match self.0.get(&check) {
            Some(record) if !record.problems.is_empty() => Outcome::Failed,
            Some(record) if record.finished && record.left_out.is_empty() => Outcome::Passed,
            _ => Outcome::NotRun,
        }
    }
}

/// A finished run.
#[derive(Debug, Clone)]
pub struct RunReport {
    /// The server that was asked.
    pub server: ServerAddress,
    /// The contract version of this binary.
    pub contract_version: String,
    /// When the run started, by the app clock.
    pub started_at: DateTime<Utc>,
    /// When it ended.
    pub finished_at: DateTime<Utc>,
    /// How many requests were sent, every try counted.
    pub requests: u64,
    /// How many of them were tries after a `503 server_busy`.
    pub busy_retries: u64,
    /// The findings.
    pub ledger: Ledger,
}

/// One thing that a check says besides its outcome.
struct Line {
    endpoint: Option<Endpoint>,
    text: String,
}

impl fmt::Display for Line {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(endpoint) = self.endpoint {
            write!(formatter, "{endpoint}: ")?;
        }
        formatter.write_str(&self.text)
    }
}

impl Tally {
    /// The first posts of the finding, and how many more there are.
    fn listed(&self) -> (Vec<i64>, usize) {
        let posts: Vec<i64> = self.posts.iter().take(LISTED_POSTS).copied().collect();
        let more = self.posts.len() - posts.len();
        (posts, more)
    }

    /// The end of the finding's line: its posts, or how often it was found.
    fn suffix(&self) -> String {
        let (posts, more) = self.listed();
        if posts.is_empty() {
            return if self.times > 1 {
                format!(" ({} times)", self.times)
            } else {
                String::new()
            };
        }
        let list: Vec<String> = posts.iter().map(i64::to_string).collect();
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        let word = if self.posts.len() == 1 {
            "post"
        } else {
            "posts"
        };
        format!(" ({word} {}{more})", list.join(", "))
    }
}

impl RunReport {
    /// Whether every check passed.
    #[must_use]
    pub fn passed(&self) -> bool {
        Check::ALL
            .iter()
            .all(|check| self.ledger.outcome(*check) == Outcome::Passed)
    }

    /// How many checks ended in `outcome`.
    fn number(&self, outcome: Outcome) -> usize {
        Check::ALL
            .iter()
            .filter(|check| self.ledger.outcome(**check) == outcome)
            .count()
    }

    /// The verdict, without its word at the front and without a line end.
    #[must_use]
    pub fn verdict(&self) -> String {
        if self.passed() {
            return format!("all {} checks passed", Check::ALL.len());
        }
        format!(
            "{} checks failed, {} were not run in full, {} passed",
            self.number(Outcome::Failed),
            self.number(Outcome::NotRun),
            self.number(Outcome::Passed)
        )
    }

    /// The verdict's whole line, [`PASSED`] or [`FAILED`] at its front.
    #[must_use]
    pub fn verdict_line(&self) -> String {
        let word = if self.passed() { PASSED } else { FAILED };
        format!("{word}{}", self.verdict())
    }

    /// The record of `check`, an empty one when the run never came to it.
    fn record(&self, check: Check) -> Record {
        self.ledger.0.get(&check).cloned().unwrap_or_default()
    }

    /// The problems of `check`, then what it left out.
    fn lines(&self, check: Check) -> Vec<Line> {
        let record = self.record(check);
        let mut lines: Vec<Line> = record
            .problems
            .iter()
            .map(|((endpoint, problem), tally)| Line {
                endpoint: *endpoint,
                text: format!("{problem}{}", tally.suffix()),
            })
            .collect();
        lines.extend(record.left_out.iter().map(|(endpoint, reason)| Line {
            endpoint: *endpoint,
            text: format!("not looked at: {reason}"),
        }));
        if lines.is_empty() && !record.finished {
            lines.push(Line {
                endpoint: None,
                text: "not looked at: the run ended before".to_owned(),
            });
        }
        lines
    }

    /// The counts of `check` as `3 posts, 1 pages`.
    fn counts(&self, check: Check) -> String {
        let counts: Vec<String> = self
            .record(check)
            .counts
            .iter()
            .map(|(what, number)| format!("{number} {what}"))
            .collect();
        counts.join(", ")
    }

    /// How long the run took, in whole seconds.
    fn seconds(&self) -> i64 {
        (self.finished_at - self.started_at).num_seconds()
    }

    /// The output on stdout: a line for each check, its problems below it,
    /// and the verdict as the last line.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = format!(
            "{TASK_NAME}: {}, judged by contract {}\n",
            self.server, self.contract_version
        );
        for check in Check::ALL {
            let word = match self.ledger.outcome(check) {
                Outcome::Passed => "passed ",
                Outcome::Failed => "FAILED ",
                Outcome::NotRun => "NOT RUN",
            };
            let counts = self.counts(check);
            let counts = if counts.is_empty() {
                counts
            } else {
                format!(": {counts}")
            };
            // Writing to a `String` never fails.
            let _ = writeln!(text, "  {word}  {check}{counts}");
            for line in self.lines(check) {
                let _ = writeln!(text, "             {line}");
            }
        }
        let _ = writeln!(
            text,
            "{} requests in {} s, {} of them repeated after a 503 `server_busy`",
            self.requests,
            self.seconds(),
            self.busy_retries
        );
        let _ = writeln!(text, "{}", self.verdict_line());
        text
    }

    /// `summary.json`.
    #[must_use]
    pub fn to_json(&self) -> String {
        let checks: Vec<Value> = Check::ALL
            .into_iter()
            .map(|check| {
                let record = self.record(check);
                let counts: Map<String, Value> = record
                    .counts
                    .iter()
                    .map(|(what, number)| ((*what).to_owned(), json!(number)))
                    .collect();
                let problems: Vec<Value> = record
                    .problems
                    .iter()
                    .map(|((endpoint, problem), tally)| {
                        let (posts, more) = tally.listed();
                        json!({
                            "route": endpoint.map(Endpoint::template),
                            "problem": problem.to_string(),
                            "times": tally.times,
                            "posts": posts,
                            "more_posts": more,
                        })
                    })
                    .collect();
                let left_out: Vec<Value> = record
                    .left_out
                    .iter()
                    .map(|(endpoint, reason)| {
                        json!({ "route": endpoint.map(Endpoint::template), "reason": reason })
                    })
                    .collect();
                json!({
                    "name": check.name(),
                    "outcome": self.ledger.outcome(check).name(),
                    "counts": counts,
                    "problems": problems,
                    "not_looked_at": left_out,
                })
            })
            .collect();
        let instant = |at: DateTime<Utc>| at.to_rfc3339_opts(SecondsFormat::Secs, true);
        let summary = json!({
            "report_format": REPORT_FORMAT,
            "task": TASK_NAME,
            "outcome": if self.passed() { Outcome::Passed } else { Outcome::Failed }.name(),
            "base_url": self.server.as_str(),
            "contract_version": self.contract_version,
            "started_at": instant(self.started_at),
            "finished_at": instant(self.finished_at),
            "duration_seconds": self.seconds(),
            "requests": self.requests,
            "busy_retries": self.busy_retries,
            "checks": checks,
        });
        format!("{summary:#}\n")
    }

    /// `summary.md`.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut text = format!(
            "# Smoke suite of the public API\n\n**{}**\n\n- Server: {}\n- Contract: {}\n\
             - Started: {}\n- Time: {} s\n- Requests: {}, of them {} repeated after a 503 \
             `server_busy`\n\n| Check | Outcome | Seen |\n|---|---|---|\n",
            self.verdict_line(),
            self.server,
            self.contract_version,
            self.started_at.to_rfc3339_opts(SecondsFormat::Secs, true),
            self.seconds(),
            self.requests,
            self.busy_retries,
        );
        for check in Check::ALL {
            let outcome = self.ledger.outcome(check).name().replace('_', " ");
            let _ = writeln!(text, "| `{check}` | {outcome} | {} |", self.counts(check));
        }
        for check in Check::ALL {
            let lines = self.lines(check);
            if !lines.is_empty() {
                let _ = writeln!(text, "\n## `{check}`\n");
                for line in lines {
                    let _ = writeln!(text, "- {line}");
                }
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::smoke::route::Route;

    /// A run in which every check ended without a problem.
    fn run() -> RunReport {
        let mut ledger = Ledger::default();
        for check in Check::ALL {
            ledger.finish(check);
        }
        let started_at: DateTime<Utc> = "2026-10-14T10:00:00Z".parse().expect("an instant");
        RunReport {
            server: ServerAddress::parse("https://api.example.org").expect("an address"),
            contract_version: "1.20.0".to_owned(),
            started_at,
            finished_at: started_at + chrono::TimeDelta::seconds(83),
            requests: 1900,
            busy_retries: 2,
            ledger,
        }
    }

    const POSTS: Option<Endpoint> = Some(Endpoint::Route(Route::Posts));

    #[test]
    fn a_run_passes_when_every_check_ended_without_a_problem() {
        let mut run = run();
        run.ledger.count(Check::Posts, "posts", 541);
        assert!(run.passed());
        let text = run.to_text();
        assert!(text.ends_with("\nPASSED: all 22 checks passed\n"), "{text}");
        assert!(text.contains("passed   posts: 541 posts\n"), "{text}");
        assert!(text.contains("1900 requests in 83 s, 2 of them"), "{text}");
        let json: Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(json["outcome"], "passed");
        assert_eq!(json["duration_seconds"], 83);
        assert_eq!(json["checks"].as_array().map(Vec::len), Some(22));
        assert_eq!(json["checks"][5]["counts"]["posts"], 541);
        assert!(
            run.to_markdown()
                .contains("| `posts` | passed | 541 posts |")
        );
    }

    #[test]
    fn a_check_that_did_not_end_or_left_something_out_is_no_pass() {
        // The run that never came to anything.
        let mut empty = run();
        empty.ledger = Ledger::default();
        assert!(!empty.passed());
        assert!(
            empty
                .to_text()
                .ends_with("FAILED: 0 checks failed, 22 were not run in full, 0 passed\n")
        );
        assert!(!empty.to_text().contains(PASSED));
        assert!(empty.to_text().contains("the run ended before"));
        // One that ended, but not with everything.
        let mut part = run();
        part.ledger
            .leave_out(Check::Caching, POSTS, "it gave no good answer");
        assert_eq!(part.ledger.outcome(Check::Caching), Outcome::NotRun);
        assert!(!part.passed());
        let json: Value = serde_json::from_str(&part.to_json()).expect("JSON");
        assert_eq!(json["outcome"], "failed");
        assert_eq!(json["checks"][20]["outcome"], "not_run");
        assert_eq!(
            json["checks"][20]["not_looked_at"][0]["route"],
            "/api/v1/posts"
        );
    }

    #[test]
    fn a_problem_fails_its_check_alone_and_is_said_once_with_its_posts() {
        let mut run = run();
        let twice = Problem::Rule("a post is listed twice");
        for id in 1..=25 {
            run.ledger
                .fail(Check::HomePaging, POSTS, twice.clone(), [id]);
        }
        run.ledger
            .fail(Check::Menu, None, Problem::Fault(Fault::Timeout), []);
        run.ledger
            .fail(Check::Menu, None, Problem::Fault(Fault::Timeout), []);
        for check in Check::ALL {
            let failed = [Check::HomePaging, Check::Menu].contains(&check);
            assert_eq!(run.ledger.outcome(check) == Outcome::Failed, failed);
        }
        let text = run.to_text();
        assert!(
            text.contains("GET /api/v1/posts: a post is listed twice (posts 1, 2, 3,"),
            "{text}"
        );
        assert!(text.contains("20 and 5 more)"), "{text}");
        assert!(text.contains("may take (2 times)"), "{text}");
        assert!(text.ends_with("FAILED: 2 checks failed, 0 were not run in full, 20 passed\n"));
        let json: Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(json["checks"][3]["problems"][0]["more_posts"], 5);
        assert!(run.to_markdown().contains("## `home_paging`"));
    }

    #[test]
    fn every_problem_has_a_text_of_its_own() {
        let faults = [
            Fault::NoConnection,
            Fault::CertificateTime,
            Fault::CertificateIssuer,
            Fault::CertificateName,
            Fault::Certificate,
            Fault::Tls,
            Fault::ConnectionLost,
            Fault::Timeout,
            Fault::TooLarge,
            Fault::RunTime,
        ];
        let mut problems: Vec<Problem> = faults.into_iter().map(Problem::Fault).collect();
        problems.extend([
            Problem::Rule("a rule"),
            Problem::Numbered("a rule", 3),
            Problem::Redirect(302),
            Problem::Status {
                expected: 200,
                found: 404,
            },
            Problem::Busy(4),
            Problem::NotDeclared(418),
            Problem::Schema {
                status: 200,
                place: "/items".to_owned(),
            },
            Problem::Version {
                own: "1.2.0".to_owned(),
                served: Some("1.3.0".to_owned()),
            },
            Problem::Version {
                own: "1.2.0".to_owned(),
                served: None,
            },
            Problem::Counts {
                what: "posts",
                expected: 2,
                found: 1,
            },
            Problem::NoSmokeTest("GET /x".to_owned()),
            Problem::SitePage { slug: "a" },
        ]);
        let texts: BTreeSet<String> = problems.iter().map(Problem::to_string).collect();
        assert_eq!(texts.len(), problems.len());
        assert!(texts.contains("no smoke test for GET /x"));
        assert!(texts.contains("answered 404 instead of 200"));
    }

    proptest! {
        #[test]
        fn a_run_passes_only_when_no_check_failed_or_left_something_out(
            states in prop::collection::vec(0_u8..4, Check::ALL.len()),
        ) {
            let mut run = run();
            run.ledger = Ledger::default();
            for (check, state) in Check::ALL.into_iter().zip(&states) {
                match state {
                    0 => run.ledger.finish(check),
                    1 => {
                        run.ledger.finish(check);
                        run.ledger.fail(check, None, Problem::Rule("a rule"), []);
                    }
                    2 => {
                        run.ledger.finish(check);
                        run.ledger.leave_out(check, None, "a reason");
                    }
                    _ => {}
                }
            }
            let good = states.iter().all(|state| *state == 0);
            prop_assert_eq!(run.passed(), good);
            prop_assert_eq!(run.to_text().contains(PASSED), good);
            prop_assert_eq!(run.to_text().contains(FAILED), !good);
        }
    }
}
