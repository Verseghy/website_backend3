//! The checks of the contract itself: the document, its operations, the
//! headers of a good answer, and the documented errors.

use serde_json::Value;

use super::Suite;
use crate::domain::{
    smoke::{
        checks::Check,
        contract::ContractDifference,
        headers::revalidation_problems,
        report::{Outcome, Problem},
        route::{Endpoint, Route, Target},
    },
    v1_params::MAX_ID,
};

/// One request that the API refuses: what is asked for, the documented
/// status and the documented `error` code.
type Refusal = (Target, u16, &'static str);

/// Every refusal that the suite asks for: for each operation with a
/// parameter an address that no record has and a value that the parameter
/// does not take (public-api.md §8), and an address without a route.
fn refusals() -> Vec<Refusal> {
    let wrong = |route, values: &[&str]| Target::with_values(route, values);
    let mut refusals = vec![
        (Target::plain(Endpoint::Unknown), 404, "not_found"),
        (
            wrong(Route::Page, &["smoke-no-such-page"]),
            404,
            "not_found",
        ),
        (
            wrong(Route::ArchiveMonth, &["2026", "13"]),
            400,
            "invalid_date",
        ),
        (wrong(Route::Events, &["2026", "13"]), 400, "invalid_date"),
        // 2025 has 52 ISO weeks.
        (
            wrong(Route::CanteenWeek, &["2025", "53"]),
            400,
            "invalid_week",
        ),
        (
            Target::plain(Endpoint::Route(Route::Search)),
            400,
            "invalid_query",
        ),
    ];
    let posts = Target::plain(Endpoint::Route(Route::Posts));
    for (name, value, code) in [
        ("limit", "0", "invalid_limit"),
        ("before", "!", "invalid_cursor"),
        ("featured", "yes", "invalid_query"),
    ] {
        refusals.push((posts.clone().query(name, value), 400, code));
    }
    for route in [
        Route::Post,
        Route::Author,
        Route::AuthorPosts,
        Route::Label,
        Route::LabelPosts,
    ] {
        // The largest id that the API takes: no record has it.
        refusals.push((wrong(route, &[&MAX_ID.to_string()]), 404, "not_found"));
        refusals.push((wrong(route, &["0"]), 400, "invalid_id"));
    }
    refusals
}

impl Suite<'_> {
    /// The served document is the one of this binary.
    pub(super) async fn contract(&mut self) {
        let check = Check::Contract;
        if !self.starts(check) {
            return;
        }
        let target = Target::plain(Endpoint::Document);
        if let Some(served) = self.ask(check, &target).await {
            match self.contract.compare(&served) {
                None => {}
                Some(ContractDifference::Version { own, served }) => {
                    self.fail(check, &target, Problem::Version { own, served });
                }
                Some(ContractDifference::Content) => {
                    let rule = "the server has the same contract version with another content; \
                                run the suite of the image that the server runs";
                    self.fail(check, &target, Problem::Rule(rule));
                }
            }
        }
        self.ends(check);
    }

    /// The suite and the document know the same operations, and every one was
    /// asked for. Runs last.
    pub(super) fn operations(&mut self) {
        let check = Check::Operations;
        let known = Route::ALL.map(Route::template);
        let mut unknown: Vec<String> = self
            .contract
            .templates()
            .iter()
            .filter(|template| !known.contains(&template.as_str()))
            .map(|template| format!("GET {template}"))
            .collect();
        unknown.extend(self.contract.other_operations().iter().cloned());
        for operation in unknown {
            self.ledger
                .fail(check, None, Problem::NoSmokeTest(operation), []);
        }
        for route in Route::ALL {
            let endpoint = Some(Endpoint::Route(route));
            if !self.contract.templates().contains(route.template()) {
                let rule = "the suite checks an operation that the document does not have";
                self.ledger.fail(check, endpoint, Problem::Rule(rule), []);
            } else if !self.asked.contains(&route) {
                if self.ledger.outcome(route.check()) == Outcome::Passed {
                    let rule = "no check asked for the operation";
                    self.ledger.fail(check, endpoint, Problem::Rule(rule), []);
                } else {
                    let reason = "its own check could not come to it";
                    self.ledger.leave_out(check, endpoint, reason);
                }
            }
        }
        let asked = super::number(self.asked.len());
        self.ledger.count(check, "operations asked for", asked);
        self.ledger.finish(check);
    }

    /// For one good answer of each endpoint: its headers, and `304` without a
    /// body when the client has it already (public-api.md §9).
    pub(super) async fn caching(&mut self) {
        let check = Check::Caching;
        if !self.starts(check) {
            return;
        }
        let endpoints = std::iter::once(Endpoint::Document).chain(Route::ALL.map(Endpoint::Route));
        let mut seen = 0;
        for endpoint in endpoints {
            let Some(target) = self.samples.get(&endpoint).cloned() else {
                let reason = "it gave no good answer before";
                self.ledger.leave_out(check, Some(endpoint), reason);
                continue;
            };
            let Some(answer) = self.answer(check, &target).await else {
                continue;
            };
            if answer.status != 200 {
                let problem = Problem::Status {
                    expected: 200,
                    found: answer.status,
                };
                self.fail(check, &target, problem);
                continue;
            }
            seen += 1;
            for rule in answer.headers.good_answer_problems() {
                self.fail(check, &target, Problem::Rule(rule));
            }
            let Some(etag) = answer.headers.weak_etag() else {
                continue;
            };
            match self.client.get(&target, Some(etag)).await {
                Err(fault) => self.fail(check, &target, Problem::Fault(fault)),
                Ok(again) => {
                    let empty = again.body.is_empty();
                    for rule in revalidation_problems(again.status, &again.headers, empty, etag) {
                        self.fail(check, &target, Problem::Rule(rule));
                    }
                }
            }
        }
        self.ledger.count(check, "endpoints", seen);
        self.ends(check);
    }

    /// The documented answers to addresses that no record has and to wrong
    /// parameters (public-api.md §8).
    pub(super) async fn errors(&mut self) {
        let check = Check::Errors;
        if !self.starts(check) {
            return;
        }
        let refusals = refusals();
        for (target, status, code) in &refusals {
            self.expect_error(check, target, *status, code).await;
        }
        self.ledger
            .count(check, "refusals", super::number(refusals.len()));
        self.ends(check);
    }

    /// Asks for `target`, which the API must refuse, for `check`.
    ///
    /// - `check`: the check that owns the answer.
    /// - `target`: what is asked for.
    /// - `status`: the documented status.
    /// - `code`: the documented `error` code.
    pub(super) async fn expect_error(
        &mut self,
        check: Check,
        target: &Target,
        status: u16,
        code: &str,
    ) {
        let Some(answer) = self.answer(check, target).await else {
            return;
        };
        if answer.status != status {
            let problem = Problem::Status {
                expected: status,
                found: answer.status,
            };
            // The body and the headers are another answer's.
            self.fail(check, target, problem);
            return;
        }
        for rule in answer.headers.error_problems() {
            self.fail(check, target, Problem::Rule(rule));
        }
        if let Some(body) = self.judged(check, target, &answer)
            && body.get("error").and_then(Value::as_str) != Some(code)
        {
            let rule = "an error has another `error` code than the documented one";
            self.fail(check, target, Problem::Rule(rule));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_operation_with_a_parameter_is_asked_for_a_refusal() {
        let refusals = refusals();
        let refused: BTreeSet<Endpoint> = refusals
            .iter()
            .map(|(target, _, _)| target.endpoint())
            .collect();
        for route in Route::ALL {
            let takes_one =
                route.template().contains('{') || matches!(route, Route::Posts | Route::Search);
            assert_eq!(
                refused.contains(&Endpoint::Route(route)),
                takes_one,
                "{route:?}"
            );
        }
        assert!(refused.contains(&Endpoint::Unknown));
        // Of a value that no record has and one that the parameter refuses,
        // each operation of a record gets both.
        let statuses = |route| -> BTreeSet<u16> {
            let of = |target: &Target| target.endpoint() == Endpoint::Route(route);
            refusals
                .iter()
                .filter(|(target, _, _)| of(target))
                .map(|(_, status, _)| *status)
                .collect()
        };
        assert_eq!(statuses(Route::LabelPosts), BTreeSet::from([400, 404]));
    }
}
