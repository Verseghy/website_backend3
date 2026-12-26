//! The headers of an answer of the public API (public-api.md §2.1, §8, §9).
//!
//! Every rule gives fixed texts, so that no value of a header reaches the
//! output.

use core::time::Duration;

/// The header lines of one answer that the suite reads, each with every value
/// that was sent, so that a header sent twice is seen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServedHeaders {
    /// `Content-Type`.
    pub content_type: Vec<String>,
    /// `Access-Control-Allow-Origin`.
    pub cors: Vec<String>,
    /// `Cache-Control`.
    pub cache_control: Vec<String>,
    /// `ETag`.
    pub etag: Vec<String>,
    /// `Retry-After`.
    pub retry_after: Vec<String>,
}

/// The one value of a header, `None` when it was sent not at all or twice.
fn single(values: &[String]) -> Option<&str> {
    match values {
        [value] => Some(value),
        _ => None,
    }
}

impl ServedHeaders {
    /// Whether the body is declared as JSON.
    #[must_use]
    pub fn is_json(&self) -> bool {
        single(&self.content_type).is_some_and(|value| {
            let essence = value.split(';').next().unwrap_or_default().trim();
            essence.eq_ignore_ascii_case("application/json")
        })
    }

    /// The entity tag, when it is one weak tag: `W/"` and at least one
    /// character that RFC 9110 §8.8.3 allows, then the closing quote.
    #[must_use]
    pub fn weak_etag(&self) -> Option<&str> {
        single(&self.etag).filter(|tag| {
            tag.strip_prefix("W/\"")
                .and_then(|rest| rest.strip_suffix('"'))
                .is_some_and(|opaque| {
                    !opaque.is_empty() && opaque.bytes().all(|b| matches!(b, 0x21 | 0x23..=0x7e))
                })
        })
    }

    /// The CORS rule, which holds for every answer of the public API.
    fn cors_problem(&self) -> Option<&'static str> {
        (single(&self.cors) != Some("*"))
            .then_some("it has not exactly one `Access-Control-Allow-Origin: *`")
    }

    /// What is wrong with the headers of a `200`.
    #[must_use]
    pub fn good_answer_problems(&self) -> Vec<&'static str> {
        self.cors_problem()
            .into_iter()
            .chain(
                (single(&self.cache_control) != Some("no-cache"))
                    .then_some("it has not exactly one `Cache-Control: no-cache`"),
            )
            .chain(
                self.weak_etag()
                    .is_none()
                    .then_some("it has not exactly one weak `ETag`"),
            )
            .collect()
    }

    /// What is wrong with the headers of an error.
    #[must_use]
    pub fn error_problems(&self) -> Vec<&'static str> {
        self.cors_problem()
            .into_iter()
            .chain(
                (single(&self.cache_control) != Some("no-store"))
                    .then_some("it has not exactly one `Cache-Control: no-store`"),
            )
            .chain((!self.etag.is_empty()).then_some("an error has an `ETag`"))
            .collect()
    }

    /// How long a busy server asks to wait before the same request again.
    ///
    /// - `default`: the wait without a readable `Retry-After`, one number of
    ///   seconds as backend3 sends it.
    /// - `most`: the longest wait, whatever the server asks for.
    #[must_use]
    pub fn wait(&self, default: Duration, most: Duration) -> Duration {
        single(&self.retry_after)
            .and_then(|value| value.trim().parse().ok())
            .map_or(default, Duration::from_secs)
            .min(most)
    }
}

/// What is wrong with the answer to a request that named the current `ETag`.
///
/// - `status`: the status, which must be `304`.
/// - `headers`: the headers.
/// - `empty`: whether the body has no byte.
/// - `etag`: the tag that the request named.
#[must_use]
pub fn revalidation_problems(
    status: u16,
    headers: &ServedHeaders,
    empty: bool,
    etag: &str,
) -> Vec<&'static str> {
    if status != 304 {
        return vec!["an unchanged answer is not `304` for its own `ETag`"];
    }
    headers
        .cors_problem()
        .into_iter()
        .chain((!empty).then_some("the `304` has a body"))
        .chain(
            (single(&headers.etag) != Some(etag))
                .then_some("the `304` has not the `ETag` that was asked for"),
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn one(value: &str) -> Vec<String> {
        vec![value.to_owned()]
    }

    /// The headers of a good answer.
    fn good() -> ServedHeaders {
        ServedHeaders {
            content_type: one("application/json"),
            cors: one("*"),
            cache_control: one("no-cache"),
            etag: one("W/\"0a1b\""),
            retry_after: Vec::new(),
        }
    }

    #[test]
    fn a_good_answer_and_an_error_have_their_documented_headers() {
        assert_eq!(good().good_answer_problems(), [""; 0]);
        let error = ServedHeaders {
            cache_control: one("no-store"),
            etag: Vec::new(),
            ..good()
        };
        assert_eq!(error.error_problems(), [""; 0]);
        // Each kind's headers are wrong for the other.
        assert_eq!(good().error_problems().len(), 2);
        assert_eq!(error.good_answer_problems().len(), 2);
        assert_eq!(ServedHeaders::default().good_answer_problems().len(), 3);
    }

    #[test]
    fn a_header_that_is_sent_twice_is_wrong() {
        let twice = ServedHeaders {
            cors: vec!["*".to_owned(); 2],
            ..good()
        };
        assert_eq!(twice.good_answer_problems().len(), 1);
        assert_eq!(twice.error_problems().len(), 3);
    }

    #[test]
    fn only_a_weak_tag_with_something_in_it_is_an_etag() {
        for (tag, taken) in [
            ("W/\"a\"", true),
            ("\"a\"", false),
            ("W/\"\"", false),
            ("W/\"", false),
            ("W/\"a b\"", false),
            ("w/\"a\"", false),
        ] {
            let headers = ServedHeaders {
                etag: one(tag),
                ..good()
            };
            assert_eq!(headers.weak_etag().is_some(), taken, "{tag}");
        }
    }

    #[test]
    fn json_is_told_by_the_media_type_alone() {
        for (value, json) in [
            ("application/json", true),
            ("Application/JSON; charset=utf-8", true),
            ("text/html", false),
            ("application/jsonp", false),
            ("", false),
        ] {
            let headers = ServedHeaders {
                content_type: one(value),
                ..ServedHeaders::default()
            };
            assert_eq!(headers.is_json(), json, "{value}");
        }
        assert!(!ServedHeaders::default().is_json());
    }

    #[test]
    fn a_revalidation_is_a_304_without_a_body_and_with_the_same_tag() {
        let tag = "W/\"0a1b\"";
        assert_eq!(revalidation_problems(304, &good(), true, tag), [""; 0]);
        assert_eq!(revalidation_problems(200, &good(), false, tag).len(), 1);
        assert_eq!(
            revalidation_problems(304, &good(), false, "W/\"other\"").len(),
            2
        );
        assert_eq!(
            revalidation_problems(304, &ServedHeaders::default(), true, tag).len(),
            2
        );
    }

    proptest! {
        #[test]
        fn a_wait_is_never_longer_than_the_longest(value in "\\PC{0,12}|[0-9]{1,25}") {
            let headers = ServedHeaders { retry_after: vec![value], ..good() };
            let most = Duration::from_secs(10);
            prop_assert!(headers.wait(Duration::from_secs(1), most) <= most);
        }

        #[test]
        fn a_wait_in_seconds_is_kept(seconds in 0_u64..=10) {
            let headers = ServedHeaders { retry_after: vec![seconds.to_string()], ..good() };
            let wait = headers.wait(Duration::from_secs(3), Duration::from_secs(10));
            prop_assert_eq!(wait, Duration::from_secs(seconds));
        }
    }
}
