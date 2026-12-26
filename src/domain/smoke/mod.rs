//! The rules of `smoke_public_api`, the task that checks a running backend3
//! from outside through its public API (cutover.md §5.2, §7 G8;
//! data-migration.md §10 V14; parity PLT-27, PLT-28).
//!
//! The request tests of CI hold `/api/v1` to its specification on fixtures.
//! They cannot say whether the server that runs, over the data that the
//! import wrote, answers every address that the site will ask for. This
//! suite can: it sends `GET` requests to one base address and holds the
//! answers to the OpenAPI document of its own binary and to each other. The
//! nightly rehearsal runs it on staging after the import, and gate G8 of the
//! cut-over runs it on production.
//!
//! What is here is everything that needs no socket and no clock:
//!
//! - [`checks`]: the fixed names of the checks ([`checks::Check`]).
//! - [`options`]: the task's arguments and the base address.
//! - [`route`]: the operations that the suite knows, and the one type of an
//!   address that it can ask for ([`route::Target`]).
//! - [`contract`]: the OpenAPI document of this binary, and the server's.
//! - [`schema`]: an answer against the schemas of the document.
//! - [`headers`]: the headers of an answer.
//! - [`posts`]: paging a post list to its end, and the set of posts that the
//!   other checks compare with.
//! - [`calendar`]: which canteen weeks and which months are asked for.
//! - [`site`]: the rules of the menu and of a canteen week.
//! - [`content`]: the addresses of files, and the markup of a body.
//! - [`report`]: what was found, and how it is printed and written.
//!
//! The I/O is `tasks::smoke_public_api`: the HTTP client, the walk over the
//! API and the report files.
//!
//! **No value of an answer leaves the run.** The output goes into the
//! rehearsal's private record, and the site's data stays where it is
//! (cutover.md §5.1). So a [`report::Problem`] can hold only fixed texts, status codes,
//! counts, ids of posts, route templates and places inside our own OpenAPI
//! document, and the types that hold more ([`route::Target`],
//! [`posts::PostRow`]) have no `Display` and a `Debug` that leaves it out.
//!
//! **What this suite does not cover.** It sees one side only. Whether a media
//! address equals the legacy row's, whether the served order is the source's
//! and whether an event kept its wall time are checks of the import, which
//! has the source beside the target (data-migration.md §10, public-api.md
//! §16.4).

pub mod calendar;
pub mod checks;
pub mod content;
pub mod contract;
pub mod headers;
pub mod options;
pub mod posts;
pub mod report;
pub mod route;
pub mod schema;
pub mod site;

/// The name of the task, for its registration, its lock and its messages.
pub const TASK_NAME: &str = "smoke_public_api";
