//! The walk over the public API: which requests are sent, in which order, and
//! which check each answer belongs to.
//!
//! **One mistake, one failed check.** Each request is sent for one check,
//! which owns everything that can be wrong with that answer alone: no
//! answer, a wrong status, a body that is no JSON or breaks the schema. The
//! rules that hold for every answer (the addresses of files, the markup of
//! the bodies) are checks of their own, and look at every good answer.
//!
//! **A failure stops nothing but what depends on it.** The run always goes
//! on to the next check. A check that needs what a failed one did not bring
//! says what it could not look at, and is then neither passed nor failed.
//! Only when the server cannot be reached at all, stops answering, or the
//! time for the run is over, the remaining checks are left out, each with
//! that reason.
//!
//! [`run`] takes everything that it needs as an argument, so the tests run
//! the whole suite against a server of their own.

mod posts;
mod protocol;
mod site;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::client::{Answer, ApiClient, Limits};
use crate::domain::{
    base_url::BaseUrl,
    clock::Clock,
    smoke::{
        checks::Check,
        content::{address_problem, body_problems, contents},
        contract::{Contract, Judgement},
        posts::Census,
        report::{Fault, Ledger, Problem, RunReport},
        route::{Endpoint, Route, Target},
    },
};

/// Why every other check is left out when the first request finds nobody.
const UNREACHABLE: &str = "the server could not be reached";

/// Runs every check against the server of `client`.
///
/// - `client`: the client of this run.
/// - `contract`: the OpenAPI document that the answers are held to, this
///   binary's own.
/// - `media_base`: what every address of a file must start with.
/// - `clock`: the app clock, for the current canteen week and the times of
///   the report.
/// - `limits`: the limits that `client` was built with, which the output
///   names.
///
/// It never fails: whatever goes wrong is in the report.
pub async fn run(
    client: ApiClient,
    contract: &Contract,
    media_base: &BaseUrl,
    clock: &dyn Clock,
    limits: Limits,
) -> RunReport {
    let started_at = clock.now();
    let mut suite = Suite {
        client,
        contract,
        media_base,
        clock,
        tries: limits.busy_retries + 1,
        ledger: Ledger::default(),
        asked: BTreeSet::new(),
        samples: BTreeMap::new(),
        census: Census::default(),
        census_is_whole: false,
        addresses: 0,
        bodies: 0,
    };
    suite.walk().await;
    RunReport {
        server: suite.client.server().clone(),
        contract_version: contract.version().to_owned(),
        started_at,
        finished_at: clock.now(),
        requests: suite.client.requests(),
        busy_retries: suite.client.busy_retries(),
        ledger: suite.ledger,
    }
}

/// The state of one run.
struct Suite<'a> {
    client: ApiClient,
    contract: &'a Contract,
    media_base: &'a BaseUrl,
    clock: &'a dyn Clock,
    /// How often a request is sent at most, for the text about a busy server.
    tries: u32,
    ledger: Ledger,
    /// The operations that a check has asked for.
    asked: BTreeSet<Route>,
    /// An address of each endpoint that gave a good answer, for the check of
    /// the headers.
    samples: BTreeMap<Endpoint, Target>,
    /// The published posts, from the home list and the archive.
    census: Census,
    /// Whether at least one of the two was read to its end.
    census_is_whole: bool,
    /// How many addresses of files were looked at.
    addresses: u64,
    /// How many HTML bodies were.
    bodies: u64,
}

/// `number` as the counts of the report have it.
fn number(number: usize) -> u64 {
    u64::try_from(number).unwrap_or(u64::MAX)
}

impl Suite<'_> {
    /// Every check, in an order in which each finds what it needs.
    async fn walk(&mut self) {
        if !self.readiness().await {
            for check in Check::ALL {
                if check != Check::Readiness {
                    self.ledger.leave_out(check, None, UNREACHABLE);
                }
            }
            return;
        }
        self.contract().await;
        self.post_lists().await;
        self.posts().await;
        self.authors().await;
        self.labels().await;
        self.search().await;
        self.site_pages().await;
        self.menu().await;
        self.canteen().await;
        self.events().await;
        self.plain_lists().await;
        self.caching().await;
        self.errors().await;
        // They judge what the checks before them saw.
        self.cross_checks();
        self.operations();
    }

    /// Notes a problem of one answer.
    fn fail(&mut self, check: Check, target: &Target, problem: Problem) {
        self.ledger
            .fail(check, Some(target.endpoint()), problem, target.post());
    }

    /// Notes a rule that the list at `endpoint` breaks for some posts;
    /// nothing when there are none.
    fn fail_posts(&mut self, check: Check, endpoint: Route, rule: &'static str, posts: Vec<i64>) {
        if !posts.is_empty() {
            let endpoint = Some(Endpoint::Route(endpoint));
            self.ledger
                .fail(check, endpoint, Problem::Rule(rule), posts);
        }
    }

    /// Whether `check` can start: not when the client has given up, which is
    /// noted as the reason.
    fn starts(&mut self, check: Check) -> bool {
        match self.client.given_up() {
            Some(reason) => {
                self.ledger.leave_out(check, None, reason);
                false
            }
            None => true,
        }
    }

    /// Ends `check`, which has done all it could. When the client gave up on
    /// the way, it has not seen everything.
    fn ends(&mut self, check: Check) {
        if self.starts(check) {
            self.ledger.finish(check);
        }
    }

    /// Asks for `target` for `check`. Gives the answer when there is one to
    /// judge: no fault, no redirect, and no server that stays busy. Each of
    /// those is noted.
    async fn answer(&mut self, check: Check, target: &Target) -> Option<Answer> {
        if let Endpoint::Route(route) = target.endpoint() {
            self.asked.insert(route);
        }
        let problem = match self.client.get(target, None).await {
            Err(fault) => Problem::Fault(fault),
            Ok(answer) if answer.busy => Problem::Busy(self.tries),
            Ok(answer) if (300..400).contains(&answer.status) => Problem::Redirect(answer.status),
            Ok(answer) => return Some(answer),
        };
        self.fail(check, target, problem);
        None
    }

    /// Asks for `target` for `check` and gives the body of its `200`.
    ///
    /// Everything that is wrong with the answer is noted. A body that breaks
    /// the schema is still given, so that the check can say what else is
    /// wrong.
    async fn ask(&mut self, check: Check, target: &Target) -> Option<Value> {
        let answer = self.answer(check, target).await?;
        if answer.status != 200 {
            self.fail(
                check,
                target,
                Problem::Status {
                    expected: 200,
                    found: answer.status,
                },
            );
        }
        let body = self.judged(check, target, &answer)?;
        if answer.status != 200 {
            return None;
        }
        self.samples
            .entry(target.endpoint())
            .or_insert_with(|| target.clone());
        self.look_through(target, &body);
        Some(body)
    }

    /// The JSON body of `answer`, held to the document. What is wrong with
    /// it is noted, and a body that is no JSON gives nothing.
    fn judged(&mut self, check: Check, target: &Target, answer: &Answer) -> Option<Value> {
        if !answer.headers.is_json() {
            let rule = "the answer is not declared as `application/json`";
            self.fail(check, target, Problem::Rule(rule));
        }
        let Some(body) = answer.json() else {
            self.fail(check, target, Problem::Rule("the body is not JSON"));
            return None;
        };
        let route = match target.endpoint() {
            Endpoint::Route(route) => route,
            // Not in the document, but it answers the error of every route: that
            // of an unknown page has the same schema.
            Endpoint::Unknown => Route::Page,
            Endpoint::Readiness | Endpoint::Document => return Some(body),
        };
        let status = answer.status;
        match self.contract.judge(route.template(), status, Some(&body)) {
            Judgement::Kept => {}
            Judgement::NotDeclared => self.fail(check, target, Problem::NotDeclared(status)),
            Judgement::Broken(places) => {
                for place in places {
                    self.fail(check, target, Problem::Schema { status, place });
                }
            }
        }
        Some(body)
    }

    /// Looks at every address of a file and every HTML body in a good answer,
    /// for the two checks that hold for all of them.
    fn look_through(&mut self, target: &Target, body: &Value) {
        let found = contents(body);
        self.addresses += number(found.addresses.len());
        self.bodies += number(found.bodies.len());
        for address in found.addresses {
            if let Some(rule) = address_problem(self.media_base, address) {
                self.fail(Check::MediaAddresses, target, Problem::Rule(rule));
            }
        }
        for html in found.bodies {
            let problems = body_problems(html);
            for rule in problems.markup {
                self.fail(Check::HtmlBodies, target, Problem::Rule(rule));
            }
            for rule in problems.pictures {
                self.fail(Check::MediaAddresses, target, Problem::Rule(rule));
            }
        }
    }

    /// Ends the two checks that [`Self::look_through`] feeds. Without any
    /// address or body they have checked nothing.
    fn cross_checks(&mut self) {
        for (check, what, seen) in [
            (Check::MediaAddresses, "addresses", self.addresses),
            (Check::HtmlBodies, "bodies", self.bodies),
        ] {
            self.ledger.count(check, what, seen);
            if seen == 0 {
                self.ledger
                    .leave_out(check, None, "no good answer had anything to look at");
            }
            self.ends(check);
        }
    }

    /// `/_readiness`: gives whether the server can be reached at all.
    async fn readiness(&mut self) -> bool {
        let check = Check::Readiness;
        let target = Target::plain(Endpoint::Readiness);
        let problem = match self.client.get(&target, None).await {
            Ok(answer) if answer.status == 200 => {
                self.ledger.finish(check);
                return true;
            }
            Ok(answer) => Problem::Status {
                expected: 200,
                found: answer.status,
            },
            Err(fault) => Problem::Fault(fault),
        };
        let unreachable = matches!(
            problem,
            Problem::Fault(
                Fault::NoConnection
                    | Fault::Tls
                    | Fault::Certificate
                    | Fault::CertificateIssuer
                    | Fault::CertificateName
                    | Fault::CertificateTime
            )
        );
        self.fail(check, &target, problem);
        !unreachable
    }
}
