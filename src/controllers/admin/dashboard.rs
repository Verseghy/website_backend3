//! `GET /api/admin/dashboard`, the figures of the admin's landing page,
//! „Irányítópult” (ADR 0019 §6; parity NEW-12, NAV-02).
//!
//! Every signed-in account may call it, because every account lands there. The
//! answer has one optional member per section, and this handler asks
//! `crate::domain::dashboard::Section` which of them the account may see: a
//! section that it may not see is neither read nor named. That is the one
//! check of a permission outside the route table's guard beside the records of
//! another resource (recipe 10 of the project skill), and ADR 0019 §6 is its
//! reason: "One admin endpoint returns the dashboard, with each section
//! filtered by the viewer's permissions."
//!
//! The figures come from `crate::models::dashboard`, through the process's
//! cache. The months and the days that they count end, or begin, with today in
//! Budapest by the app clock (ADR 0010 point 7), which is read once for the
//! whole answer, so that no two sections are about different days. It writes
//! nothing.

use loco_rs::prelude::*;

use super::session::AdminSession;
use crate::{
    app::clock,
    controllers::error::HandlerResult,
    domain::{
        authz::Requirement,
        dashboard::{
            Section, StatisticsWindow,
            days::{CoverageDays, EditPeriods, ReadPeriods},
        },
    },
    dtos::admin::dashboard::DashboardResponse,
    models::dashboard,
};

/// What the dashboard asks of the account: to be signed in. Each section asks
/// for its own permissions ([`Section::requires`]).
pub const READ: Requirement = Requirement::AnyActiveUser;

/// `GET /api/admin/dashboard`: the sections that the account may see.
///
/// - `ctx`: the application context; the handler takes the clock, the database
///   and the cache from it.
/// - `session`: the account's session, whose roles and extra grants decide the
///   sections.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or when the app clock is
/// missing or gives an instant outside the calendar that the admin API writes.
#[debug_handler]
pub async fn show(State(ctx): State<AppContext>, session: AdminSession) -> HandlerResult {
    let shown = |section: Section| section.is_shown_to(&session.grants);
    let now = clock(&ctx)?.now();
    let waiting_drafts = if shown(Section::WaitingDrafts) {
        Some(dashboard::waiting_drafts(&ctx.db, &ctx.cache).await?.into())
    } else {
        None
    };
    let canteen_coverage = if shown(Section::CanteenCoverage) {
        let days = CoverageDays::at(now).map_err(Error::wrap)?;
        let coverage = dashboard::canteen_coverage(&ctx.db, &ctx.cache, days).await?;
        Some(coverage.try_into().map_err(Error::wrap)?)
    } else {
        None
    };
    let post_statistics = if shown(Section::PostStatistics) {
        let window = StatisticsWindow::at(now).map_err(Error::wrap)?;
        let statistics = dashboard::post_statistics(&ctx.db, &ctx.cache, &window).await?;
        Some(statistics.try_into().map_err(Error::wrap)?)
    } else {
        None
    };
    let most_read_posts = if shown(Section::MostReadPosts) {
        let periods = ReadPeriods::at(now).map_err(Error::wrap)?;
        let posts = dashboard::most_read_posts(&ctx.db, &ctx.cache, periods).await?;
        Some(posts.into())
    } else {
        None
    };
    let most_read_pages = if shown(Section::MostReadPages) {
        let periods = ReadPeriods::at(now).map_err(Error::wrap)?;
        let pages = dashboard::most_read_pages(&ctx.db, &ctx.cache, periods).await?;
        Some(pages.into())
    } else {
        None
    };
    let edits_per_user = if shown(Section::EditsPerUser) {
        let periods = EditPeriods::at(now).map_err(Error::wrap)?;
        let edits = dashboard::edits_per_user(&ctx.db, &ctx.cache, periods).await?;
        Some(edits.into())
    } else {
        None
    };
    let media_storage = if shown(Section::MediaStorage) {
        Some(dashboard::media_storage(&ctx.db, &ctx.cache).await?.into())
    } else {
        None
    };
    Ok(format::json(DashboardResponse {
        waiting_drafts,
        canteen_coverage,
        post_statistics,
        most_read_posts,
        most_read_pages,
        edits_per_user,
        media_storage,
    })?)
}
