//! The checks of everything but the posts: the pages and the menu, the
//! canteen, the calendar, and the lists that answer without a parameter.

use std::collections::BTreeSet;

use chrono::NaiveDate;
use serde_json::Value;

use super::{Suite, number};
use crate::domain::{
    budapest,
    canteen::current::CurrentWeeks,
    import_mysql::pages::SITE_LINKED_SLUGS,
    smoke::{
        calendar,
        checks::Check,
        report::Problem,
        route::{Endpoint, Route, Target},
        site,
    },
};

/// Why the checks of the calendar cannot say what is current.
const NO_TODAY: &str = "this machine's clock gives no day in the school's time zone";

impl Suite<'_> {
    /// The pages that the site's templates link to by a fixed slug.
    pub(super) async fn site_pages(&mut self) {
        let check = Check::SitePages;
        if !self.starts(check) {
            return;
        }
        for slug in SITE_LINKED_SLUGS {
            let target = Target::with_values(Route::Page, &[slug]);
            let page = self.ask(check, &target).await;
            if page.is_none_or(|page| page.get("slug").and_then(Value::as_str) != Some(slug)) {
                self.fail(check, &target, Problem::SitePage { slug });
            }
        }
        self.ledger
            .count(check, "pages", number(SITE_LINKED_SLUGS.len()));
        self.ends(check);
    }

    /// The menu, and every page that it links to.
    pub(super) async fn menu(&mut self) {
        let check = Check::Menu;
        if !self.starts(check) {
            return;
        }
        let target = Target::plain(Endpoint::Route(Route::Menu));
        if let Some(body) = self.ask(check, &target).await {
            let menu = site::menu(&body);
            if menu.items == 0 {
                self.ledger.leave_out(check, None, "the menu is empty");
            }
            for (rule, item) in menu.problems {
                self.fail(check, &target, Problem::Numbered(rule, item));
            }
            for (slug, item) in &menu.slugs {
                if self.client.given_up().is_some() {
                    break;
                }
                let page = Target::with_values(Route::Page, &[slug]);
                if self.ask(check, &page).await.is_none() {
                    let rule = "the page that a menu item links to does not answer 200";
                    self.fail(check, &target, Problem::Numbered(rule, *item));
                }
            }
            self.ledger.count(check, "items", menu.items);
            self.ledger
                .count(check, "linked pages", number(menu.slugs.len()));
        }
        self.ends(check);
    }

    /// Today in the school's time zone; without it, why `check` left
    /// something out.
    fn today(&mut self, check: Check) -> Option<NaiveDate> {
        let today = budapest::today(self.clock.now()).ok();
        if today.is_none() {
            self.ledger.leave_out(check, None, NO_TODAY);
        }
        today
    }

    /// The current and the next canteen week, and every week from the oldest
    /// post on (`domain::smoke::calendar`).
    pub(super) async fn canteen(&mut self) {
        let check = Check::Canteen;
        if !self.starts(check) {
            return;
        }
        let Some(today) = self.today(check) else {
            return;
        };
        let current = Target::plain(Endpoint::Route(Route::CanteenCurrent));
        let before = self.clock.now();
        if let Some(body) = self.ask(check, &current).await {
            let accepted: Vec<CurrentWeeks> = [before, self.clock.now()]
                .into_iter()
                .filter_map(|now| CurrentWeeks::at(now).ok())
                .collect();
            for rule in site::current_weeks(&body, &accepted) {
                self.fail(check, &current, Problem::Rule(rule));
            }
        }
        let weeks = calendar::weeks(self.census.oldest_day(), today);
        let mut days = 0;
        for (place, week) in weeks.iter().enumerate() {
            if self.client.given_up().is_some() {
                break;
            }
            let target = Target::week(*week);
            if let Some(body) = self.ask(check, &target).await {
                let (count, problems) = site::canteen_days(*week, &body);
                days += count;
                for rule in problems {
                    self.fail(check, &target, Problem::Numbered(rule, number(place + 1)));
                }
            }
        }
        self.ledger.count(check, "weeks", number(weeks.len()));
        self.ledger.count(check, "days", days);
        if days == 0 {
            self.ledger.leave_out(check, None, "no week has a day");
        }
        self.ends(check);
    }

    /// The events of every month from the oldest post on.
    pub(super) async fn events(&mut self) {
        let check = Check::Events;
        if !self.starts(check) {
            return;
        }
        let Some(today) = self.today(check) else {
            return;
        };
        let months = calendar::months(self.census.oldest_day(), today);
        let mut events = BTreeSet::new();
        for (place, month) in months.iter().enumerate() {
            if self.client.given_up().is_some() {
                break;
            }
            let target = Target::month(Route::Events, *month);
            if let Some(body) = self.ask(check, &target).await {
                let (ids, problems) = site::month_events(*month, &body);
                events.extend(ids);
                for rule in problems {
                    self.fail(check, &target, Problem::Numbered(rule, number(place + 1)));
                }
            }
        }
        self.ledger.count(check, "months", number(months.len()));
        self.ledger.count(check, "events", number(events.len()));
        if events.is_empty() {
            self.ledger.leave_out(check, None, "no month has an event");
        }
        self.ends(check);
    }

    /// The answers without a parameter whose schema is all there is to
    /// check. Each may be empty: nothing makes an editor write a notice.
    pub(super) async fn plain_lists(&mut self) {
        for route in [
            Route::Colleagues,
            Route::Notices,
            Route::Banners,
            Route::Settings,
            Route::Diaktoll,
        ] {
            let check = route.check();
            if !self.starts(check) {
                continue;
            }
            let target = Target::plain(Endpoint::Route(route));
            if let Some(body) = self.ask(check, &target).await
                && let Some(items) = body.as_array()
            {
                self.ledger.count(check, "entries", number(items.len()));
            }
            self.ends(check);
        }
    }
}
