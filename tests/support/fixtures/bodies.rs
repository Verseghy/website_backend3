//! Rich-text bodies for the fixture rows, as the content write service
//! stores them: the sanitiser's output, the current policy and the integrity
//! tag of the row, under the public throwaway key of `config/test.yaml`
//! (`PUBLISHED_LOCAL_KEY`), so that the read path of the app under test
//! serves them verbatim (editor.md §8.2). The post and the page fixtures
//! store their bodies through [`tagged_body`].

use std::sync::Arc;

use backend3::{
    domain::rich_text::{
        SanitizePolicy, Sanitizer,
        integrity::{ContentIntegrity, MacKey, PUBLISHED_LOCAL_KEY},
    },
    models::content::StoredContent,
};
use sea_orm::DbErr;

/// `body` stored as the content write service stores it, for the row it
/// goes to: sanitised, with its search text, and tagged under the key of
/// `config/test.yaml`.
///
/// - `body`: a body that the sanitiser leaves as it is.
///
/// # Errors
///
/// A [`DbErr::Custom`] when the sanitiser refuses or changes `body`: the
/// fixture would then compare its answers with a body that is not stored.
pub(super) fn tagged_body(body: &str) -> Result<StoredContent, DbErr> {
    let fail = |what: String| DbErr::Custom(format!("the fixture body {body:?}: {what}"));
    let sanitizer = Sanitizer::new(SanitizePolicy::content_v1())
        .map_err(|error| fail(format!("no sanitiser: {error}")))?;
    let output = sanitizer
        .sanitize(body)
        .map_err(|error| fail(format!("refused: {error}")))?;
    if output.html.as_str() != body {
        return Err(fail(format!(
            "the sanitiser makes {:?} of it",
            output.html.as_str()
        )));
    }
    let key = MacKey::from_base64(PUBLISHED_LOCAL_KEY)
        .map_err(|error| fail(format!("the test key: {error}")))?;
    let ring = ContentIntegrity::new(vec![key])
        .map_err(|error| fail(format!("the test ring: {error}")))?;
    Ok(StoredContent::new(output.html, Arc::new(ring)))
}
