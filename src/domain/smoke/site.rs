//! The rules of the menu, of a canteen week and of a month's events that the
//! schemas of the OpenAPI document cannot say.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use serde_json::Value;

use crate::domain::{
    calendar_month::CalendarMonth,
    canteen::current::CurrentWeeks,
    menu::{is_external_link, is_internal_link},
    v1_params::IsoWeek,
};

/// What the menu holds.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Menu {
    /// How many items it has, on both levels.
    pub items: u64,
    /// The slugs that its page links name, each with the number of the first
    /// item that links it.
    pub slugs: BTreeMap<String, u64>,
    /// What is wrong, each with the number of the item, counted from 1 in the
    /// order in which the site shows the menu.
    pub problems: Vec<(&'static str, u64)>,
}

/// Reads the menu (public-api.md §6.8).
///
/// - `body`: the body of the answer.
#[must_use]
pub fn menu(body: &Value) -> Menu {
    let mut menu = Menu::default();
    let children = |item: &Value| {
        let children = item.get("children").and_then(Value::as_array);
        children.cloned().unwrap_or_default()
    };
    for root in body.as_array().into_iter().flatten() {
        menu.take(root);
        for child in children(root) {
            menu.take(&child);
            if !children(&child).is_empty() {
                menu.problems
                    .push(("the menu is deeper than two levels", menu.items));
            }
        }
    }
    menu
}

impl Menu {
    /// Counts one item and checks that it has what its type links by.
    ///
    /// The links are read by the two rules of `domain::menu`, by which the
    /// admin saves them, the import takes them and the public menu shows them.
    /// A second writing of the rules here would fail a site that is right, or
    /// pass a link that no browser follows as the menu means it.
    fn take(&mut self, item: &Value) {
        self.items += 1;
        let text = |name: &str| item.get(name).and_then(Value::as_str);
        let (slug, link) = (text("slug"), text("link"));
        let fits = match text("type") {
            Some("page_link") => {
                if let Some(slug) = slug {
                    self.slugs.entry(slug.to_owned()).or_insert(self.items);
                }
                slug.is_some() && link.is_none()
            }
            Some("internal_link") => slug.is_none() && link.is_some_and(is_internal_link),
            Some("external_link") => slug.is_none() && link.is_some_and(is_external_link),
            _ => false,
        };
        if !fits {
            self.problems.push((
                "a menu item has not the `slug` or `link` of its `type`",
                self.items,
            ));
        }
    }
}

/// The days of one canteen week, and what is wrong with them
/// (public-api.md §7.8).
///
/// - `week`: the week that was asked for.
/// - `days`: the list of days in the answer.
///
/// Returns how many days there are, and the problems.
#[must_use]
pub fn canteen_days(week: IsoWeek, days: &Value) -> (u64, Vec<&'static str>) {
    let dates: Vec<NaiveDate> = days
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|day| day.get("date")?.as_str()?.parse().ok())
        .collect();
    let mut problems = Vec::new();
    if dates.windows(2).any(|pair| pair[0] > pair[1]) {
        problems.push("the days of a week are not in their order");
    }
    if dates.iter().collect::<BTreeSet<_>>().len() < dates.len() {
        problems.push("a week has two days of one date");
    }
    if dates
        .iter()
        .any(|date| *date < week.monday() || week.sunday() < *date)
    {
        problems.push("a day is outside the week that was asked for");
    }
    let count = days.as_array().map_or(0, Vec::len);
    (u64::try_from(count).unwrap_or(u64::MAX), problems)
}

/// What is wrong with the answer of `/api/v1/canteen/current`
/// (public-api.md §7.9).
///
/// - `body`: the body of the answer.
/// - `accepted`: the pairs of weeks that are right: the one at the time of
///   the request, and the one at the time of its answer, which differ when a
///   week ends in between.
#[must_use]
pub fn current_weeks(body: &Value, accepted: &[CurrentWeeks]) -> Vec<&'static str> {
    let weeks = body.get("weeks").and_then(Value::as_array);
    let numbers: Vec<(Option<i64>, Option<i64>)> = weeks
        .into_iter()
        .flatten()
        .map(|week| {
            let number = |name: &str| week.get(name).and_then(Value::as_i64);
            (number("isoYear"), number("isoWeek"))
        })
        .collect();
    let of = |day: NaiveDate| {
        IsoWeek::containing(day).map(|week| {
            (
                Some(i64::from(week.iso_year())),
                Some(i64::from(week.iso_week())),
            )
        })
    };
    let right = accepted.iter().any(|pair| {
        let expected = [of(pair.first_day()), of(pair.last_day())];
        numbers.iter().copied().map(Some).eq(expected)
    });
    if !right {
        return vec!["the two weeks are not the current and the next one"];
    }
    let mut problems = Vec::new();
    for week in weeks.into_iter().flatten() {
        let days = week.get("days").unwrap_or(&Value::Null);
        let monday = accepted
            .iter()
            .flat_map(|pair| [pair.first_day(), pair.last_day()])
            .filter_map(IsoWeek::containing)
            .find(|known| {
                week.get("isoWeek").and_then(Value::as_i64) == Some(i64::from(known.iso_week()))
            });
        if let Some(known) = monday {
            problems.extend(canteen_days(known, days).1);
        }
    }
    problems
}

/// The events of one month's grid, and what is wrong with them
/// (public-api.md §7.10).
///
/// - `month`: the month that was asked for.
/// - `body`: the body of the answer.
///
/// Returns the ids, because an event of two months is in both lists, and the
/// problems. The order is not checked: it is the order of the instants, which
/// the wall times of the answer do not give in the hour that comes twice in
/// autumn.
#[must_use]
pub fn month_events(month: CalendarMonth, body: &Value) -> (BTreeSet<i64>, Vec<&'static str>) {
    let mut ids = BTreeSet::new();
    let mut problems = BTreeSet::new();
    let grid = month.grid_days();
    let midnight = |day: NaiveDate| day.and_time(NaiveTime::MIN);
    for event in body.as_array().into_iter().flatten() {
        if let Some(id) = event.get("id").and_then(Value::as_i64)
            && !ids.insert(id)
        {
            problems.insert("an event is listed twice in one month");
        }
        let time = |name: &str| {
            let text = event.get(name)?.as_str()?;
            NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").ok()
        };
        if let (Some(from), Some(to)) = (time("dateFrom"), time("dateTo"))
            && (to < midnight(grid.start) || midnight(grid.end) <= from)
        {
            problems.insert("an event is outside the month that was asked for");
        }
    }
    (ids, problems.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    fn week_of(day: &str) -> IsoWeek {
        IsoWeek::containing(day.parse().expect("a day")).expect("a week")
    }

    #[test]
    fn a_menu_of_two_levels_gives_its_slugs() {
        let page = |slug: &str, children: Value| json!({ "type": "page_link", "slug": slug, "link": null, "children": children });
        let link = |kind: &str, link: &str| json!({ "type": kind, "slug": null, "link": link, "children": [] });
        let good = json!([
            page(
                "a",
                json!([page("b", json!([])), link("internal_link", "/hirek")])
            ),
            link("external_link", "https://example.org"),
            // The scheme in any case, as an editor may have typed it.
            link("external_link", "HTTPS://example.org/a"),
            page("a", json!([])),
        ]);
        let read = menu(&good);
        assert_eq!((read.items, read.problems.len()), (6, 0));
        assert_eq!(
            read.slugs,
            BTreeMap::from([("a".into(), 1), ("b".into(), 2)])
        );
        let deep = json!([page("a", json!([page("b", json!([page("c", json!([]))]))]))]);
        assert_eq!(
            menu(&deep).problems,
            [("the menu is deeper than two levels", 2)]
        );
        for wrong in [
            link("page_link", "/x"),
            link("internal_link", "//example.org"),
            link("internal_link", "/\\example.org"),
            link("internal_link", "/hi rek"),
            link("internal_link", "hirek"),
            link("external_link", "/hirek"),
            link("external_link", "https:///x"),
            link("external_link", "https://"),
            link("external_link", "https://example.org/a b"),
            link("other", "/hirek"),
            json!({ "type": "external_link", "slug": "a", "link": "https://example.org" }),
        ] {
            let read = menu(&json!([wrong]));
            assert_eq!(read.problems.len(), 1, "{wrong}");
        }
        assert_eq!(menu(&Value::Null), Menu::default());
    }

    #[test]
    fn a_week_has_each_date_once_in_order_and_inside_itself() {
        let week = week_of("2026-10-14");
        let days = |dates: &[&str]| -> Value {
            dates.iter().map(|date| json!({ "date": date })).collect()
        };
        assert_eq!(
            canteen_days(week, &days(&["2026-10-12", "2026-10-18"])),
            (2, vec![])
        );
        assert_eq!(canteen_days(week, &json!([])), (0, vec![]));
        for wrong in [
            days(&["2026-10-12", "2026-10-12"]),
            days(&["2026-10-13", "2026-10-12"]),
            days(&["2026-10-11"]),
            days(&["2026-10-19"]),
        ] {
            assert_eq!(canteen_days(week, &wrong).1.len(), 1, "{wrong}");
        }
    }

    #[test]
    fn the_current_weeks_are_those_of_now_or_of_a_moment_later() {
        let at = |text: &str| {
            CurrentWeeks::at(text.parse().expect("an instant")).expect("current weeks")
        };
        // Sunday 23:59:59 in Budapest, and a second later.
        let (before, after) = (at("2027-01-03T22:59:59Z"), at("2027-01-03T23:00:00Z"));
        let body = |weeks: [(i32, i32); 2], date: &str| {
            json!({ "weeks": weeks.map(|(year, week)| json!({
                "isoYear": year, "isoWeek": week, "days": [{ "date": date }],
            })) })
        };
        let old = json!({ "weeks": [
            { "isoYear": 2026, "isoWeek": 53, "days": [{ "date": "2027-01-01" }] },
            { "isoYear": 2027, "isoWeek": 1, "days": [] },
        ] });
        assert_eq!(current_weeks(&old, &[before, after]), [""; 0]);
        assert_eq!(current_weeks(&old, &[after]).len(), 1);
        let new = body([(2027, 1), (2027, 2)], "2027-01-05");
        // The day of week 1 is in the answer of week 2 too.
        assert_eq!(
            current_weeks(&new, &[before, after]),
            ["a day is outside the week that was asked for"]
        );
        assert_eq!(current_weeks(&json!({ "weeks": [] }), &[before]).len(), 1);
    }

    #[test]
    fn the_events_of_a_month_touch_its_grid() {
        let month = CalendarMonth::new(2026, 9).expect("a month");
        let event =
            |id: i64, from: &str, to: &str| json!({ "id": id, "dateFrom": from, "dateTo": to });
        // The grid of September 2026 runs from 31 August to 4 October.
        let good = json!([
            event(1, "2026-08-20 08:00:00", "2026-08-31 00:00:00"),
            event(2, "2026-10-04 23:59:59", "2026-10-05 10:00:00"),
        ]);
        assert_eq!(month_events(month, &good), (BTreeSet::from([1, 2]), vec![]));
        for wrong in [
            json!([event(1, "2026-08-20 08:00:00", "2026-08-30 23:59:59")]),
            json!([event(1, "2026-10-05 00:00:00", "2026-10-05 10:00:00")]),
            json!([good[0], good[0]]),
        ] {
            assert_eq!(month_events(month, &wrong).1.len(), 1, "{wrong}");
        }
    }

    proptest! {
        #[test]
        fn any_two_equal_dates_of_a_week_are_found(
            dates in prop::collection::btree_set(0_u64..7, 1..7),
            twice in any::<prop::sample::Index>(),
        ) {
            let week = week_of("2026-10-14");
            let day = |offset: &u64| {
                json!({ "date": (week.monday() + chrono::Days::new(*offset)).to_string() })
            };
            let mut days: Vec<Value> = dates.iter().map(day).collect();
            prop_assert!(canteen_days(week, &json!(days)).1.is_empty());
            let place = twice.index(days.len());
            days.insert(place, days[place].clone());
            prop_assert_eq!(
                canteen_days(week, &json!(days)).1,
                vec!["a week has two days of one date"]
            );
        }
    }
}
