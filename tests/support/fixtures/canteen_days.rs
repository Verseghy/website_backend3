//! The canteen fixtures of public-api.md §17.1 (parity CAN-05; §6.6, §7.8):
//! canteen days with their dishes, each fixture in weeks of its own.
//!
//! | Fixture | Rows | ISO weeks |
//! |---|---|---|
//! | `New-year week` | days on 2025-12-22, 2025-12-29, 2025-12-31, 2026-01-02 and 2026-01-05 | 2025-W52, 2026-W01 (two calendar years), 2026-W02 |
//! | `Long year` | days on 2026-12-28, 2026-12-31 and 2027-01-01, then 2027-01-04 and 2027-01-08 | 2026-W53 (two calendar years), 2027-W01 |
//! | `Day without dishes` | a day without a dish, 2026-03-04 | 2026-W10 |
//! | `Day with one dish` | a day with only a main dish, 2026-03-10 | 2026-W11 |
//! | `Same course twice` | a day whose slots hold a main dish, the soup and a second main dish of a lower id, 2026-03-17 | 2026-W12 |
//! | `Trashed dish` | a day whose dessert is in the trash, still linked, 2026-03-24 | 2026-W13 |
//! | `Trashed day` | a day in the trash, 2026-03-31, and a live day of its week, 2026-04-02 | 2026-W14 |
//! | `Weekend row` | a Friday, 2026-10-16, and a Saturday, 2026-10-17 | 2026-W42 |
//!
//! The rows are written with SQL on the fixtures' transaction, never through
//! the admin, as `tests/support/fixtures.rs` asks: the `Trashed dish`
//! fixture is a shape that the admin refuses (a dish in the trash still
//! linked to a live day, §17.1), and `Day without dishes` and
//! `Day with one dish` are legacy shapes that the single-day form refuses
//! (parity CAN-02, data-migration.md D7). A day's date is the instant of
//! its Budapest midnight, converted by `CalendarDate::to_midnight` as the
//! admin's save converts it (ADR 0010), and its dishes are linked at the
//! slot positions given here (`canteen_day_dishes.position`, ADR 0018 §4.1).
//!
//! **Twins.** Every live day and every live dish has its soft-deleted twin
//! (`FixtureWriter::twin`), and each twin day is linked to the twins of its
//! day's dishes, at the same positions: a trashed copy of the whole day on
//! the same date, which the partial unique index of the live days allows. A
//! public answer must list the live day and never the twin. The rows that
//! are in the trash on purpose, the `Trashed dish` fixture's dessert and the
//! `Trashed day` fixture's day, are no public rows and have no twin.
//!
//! Ids are the fixture's own: each fixture's days and dishes take their ids
//! from the hundreds of its number in the table above (101 onward for the
//! `New-year week`, 201 onward for the `Long year`, ...), so that the
//! fixtures load together. Every value is invented (public-api.md §16.2);
//! the dish names are common Hungarian dishes.

use backend3::dtos::shared::CalendarDate;
use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement};

use super::{FixtureWriter, LoadFuture, twin_id};

/// The stored course of a soup (`dishes.course`, ADR 0018 §4.1).
pub const SOUP: i16 = 0;

/// The stored course of a main dish.
pub const MAIN: i16 = 1;

/// The stored course of a dessert.
pub const DESSERT: i16 = 2;

/// A dish that a fixture writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dish {
    /// The dish's id.
    pub id: i64,
    /// Its name.
    pub name: &'static str,
    /// Its stored course: [`SOUP`], [`MAIN`] or [`DESSERT`].
    pub course: i16,
}

/// A canteen day that a fixture writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Day {
    /// The day's id.
    pub id: i64,
    /// Its calendar day, `YYYY-MM-DD`.
    pub date: &'static str,
    /// Its dishes, as `(dish, slot position)`, in no particular order.
    pub dishes: &'static [(Dish, i16)],
}

/// Shorthand for the constants below.
const fn dish(id: i64, name: &'static str, course: i16) -> Dish {
    Dish { id, name, course }
}

// `New-year week`.

/// A soup of the `New-year week`.
pub const GOULASH_SOUP: Dish = dish(101, "Gulyásleves", SOUP);
/// A main dish of the `New-year week`.
pub const FRIED_CHICKEN: Dish = dish(102, "Rántott csirkemell", MAIN);
/// A dessert of the `New-year week`.
pub const SOMLOI: Dish = dish(103, "Somlói galuska", DESSERT);
/// A soup of the `New-year week`.
pub const TOMATO_SOUP: Dish = dish(104, "Paradicsomleves", SOUP);
/// A main dish of the `New-year week`.
pub const STUFFED_CABBAGE: Dish = dish(105, "Töltött káposzta", MAIN);
/// A dessert of the `New-year week`.
pub const BEIGLI: Dish = dish(106, "Bejgli", DESSERT);

/// The `New-year week`'s Monday of 2025-W52.
pub const NEW_YEAR_W52_MONDAY: Day = Day {
    id: 101,
    date: "2025-12-22",
    dishes: &[(GOULASH_SOUP, 0), (FRIED_CHICKEN, 1), (SOMLOI, 2)],
};
/// The Monday of 2026-W01, still in December 2025.
pub const NEW_YEAR_W01_MONDAY: Day = Day {
    id: 102,
    date: "2025-12-29",
    dishes: &[(TOMATO_SOUP, 0), (STUFFED_CABBAGE, 1)],
};
/// The Wednesday of 2026-W01, the last day of 2025.
pub const NEW_YEAR_W01_WEDNESDAY: Day = Day {
    id: 103,
    date: "2025-12-31",
    dishes: &[(GOULASH_SOUP, 0), (STUFFED_CABBAGE, 1), (BEIGLI, 2)],
};
/// The Friday of 2026-W01, in January 2026.
pub const NEW_YEAR_W01_FRIDAY: Day = Day {
    id: 104,
    date: "2026-01-02",
    dishes: &[(TOMATO_SOUP, 0), (FRIED_CHICKEN, 1)],
};
/// The Monday of 2026-W02.
pub const NEW_YEAR_W02_MONDAY: Day = Day {
    id: 105,
    date: "2026-01-05",
    dishes: &[(GOULASH_SOUP, 0), (FRIED_CHICKEN, 1)],
};

/// The `New-year week`'s days, by date.
pub const NEW_YEAR_DAYS: [Day; 5] = [
    NEW_YEAR_W52_MONDAY,
    NEW_YEAR_W01_MONDAY,
    NEW_YEAR_W01_WEDNESDAY,
    NEW_YEAR_W01_FRIDAY,
    NEW_YEAR_W02_MONDAY,
];

// `Long year`.

/// A soup of the `Long year`.
pub const PEA_SOUP: Dish = dish(201, "Zöldborsóleves", SOUP);
/// A main dish of the `Long year`.
pub const LENTILS: Dish = dish(202, "Lencsefőzelék", MAIN);
/// A dessert of the `Long year`.
pub const APPLE_PIE: Dish = dish(203, "Almás pite", DESSERT);

/// The Monday of 2026-W53.
pub const LONG_YEAR_W53_MONDAY: Day = Day {
    id: 201,
    date: "2026-12-28",
    dishes: &[(PEA_SOUP, 0), (LENTILS, 1)],
};
/// The Thursday of 2026-W53, the last day of 2026.
pub const LONG_YEAR_W53_THURSDAY: Day = Day {
    id: 202,
    date: "2026-12-31",
    dishes: &[(PEA_SOUP, 0), (LENTILS, 1), (APPLE_PIE, 2)],
};
/// The Friday of 2026-W53, the first day of 2027.
pub const LONG_YEAR_W53_FRIDAY: Day = Day {
    id: 203,
    date: "2027-01-01",
    dishes: &[(PEA_SOUP, 0), (APPLE_PIE, 1)],
};
/// The Monday of 2027-W01.
pub const LONG_YEAR_W01_MONDAY: Day = Day {
    id: 204,
    date: "2027-01-04",
    dishes: &[(PEA_SOUP, 0), (LENTILS, 1)],
};
/// The Friday of 2027-W01.
pub const LONG_YEAR_W01_FRIDAY: Day = Day {
    id: 205,
    date: "2027-01-08",
    dishes: &[(LENTILS, 0), (APPLE_PIE, 1)],
};

/// The `Long year`'s days, by date.
pub const LONG_YEAR_DAYS: [Day; 5] = [
    LONG_YEAR_W53_MONDAY,
    LONG_YEAR_W53_THURSDAY,
    LONG_YEAR_W53_FRIDAY,
    LONG_YEAR_W01_MONDAY,
    LONG_YEAR_W01_FRIDAY,
];

// `Day without dishes`.

/// The day without dishes, a Wednesday of 2026-W10.
pub const DAY_WITHOUT_DISHES: Day = Day {
    id: 301,
    date: "2026-03-04",
    dishes: &[],
};

// `Day with one dish`.

/// The one dish of the `Day with one dish`, a main dish.
pub const PAPRIKA_POTATOES: Dish = dish(401, "Paprikás krumpli", MAIN);

/// The day with one dish, a Tuesday of 2026-W11.
pub const DAY_WITH_ONE_DISH: Day = Day {
    id: 401,
    date: "2026-03-10",
    dishes: &[(PAPRIKA_POTATOES, 0)],
};

// `Same course twice`.

/// The soup of the `Same course twice`, in its middle slot.
pub const BEAN_GOULASH: Dish = dish(501, "Babgulyás", SOUP);
/// The main dish with the lower id, in the last slot.
pub const PORK_STEW: Dish = dish(502, "Sertéspörkölt", MAIN);
/// The main dish with the higher id, in the first slot.
pub const LAYERED_POTATOES: Dish = dish(503, "Rakott krumpli", MAIN);

/// The day of the `Same course twice`, a Tuesday of 2026-W12: a main dish,
/// the soup, and a second main dish whose id is lower than the first's.
pub const SAME_COURSE_TWICE: Day = Day {
    id: 501,
    date: "2026-03-17",
    dishes: &[(LAYERED_POTATOES, 0), (BEAN_GOULASH, 1), (PORK_STEW, 2)],
};

// `Trashed dish`.

/// The live soup of the `Trashed dish` day.
pub const BROTH: Dish = dish(601, "Húsleves", SOUP);
/// The live main dish of the `Trashed dish` day.
pub const SPAGHETTI: Dish = dish(602, "Bolognai spagetti", MAIN);
/// The dessert in the trash, still linked to the day.
pub const TRASHED_DESSERT: Dish = dish(603, "Gesztenyepüré", DESSERT);

/// The day of the `Trashed dish`, a Tuesday of 2026-W13.
pub const DAY_WITH_TRASHED_DISH: Day = Day {
    id: 601,
    date: "2026-03-24",
    dishes: &[(BROTH, 0), (SPAGHETTI, 1), (TRASHED_DESSERT, 2)],
};

/// When the `Trashed dish` fixture's dessert went to the trash.
pub const TRASHED_DISH_DELETED_AT: &str = "2026-03-20T08:00:00Z";

// `Trashed day`.

/// The soup of both days of the `Trashed day`.
pub const CAULIFLOWER_SOUP: Dish = dish(701, "Karfiolleves", SOUP);
/// The main dish of both days of the `Trashed day`.
pub const CHICKEN_PAPRIKASH: Dish = dish(702, "Csirkepaprikás", MAIN);

/// The day in the trash, a Tuesday of 2026-W14.
pub const TRASHED_DAY: Day = Day {
    id: 701,
    date: "2026-03-31",
    dishes: &[(CAULIFLOWER_SOUP, 0), (CHICKEN_PAPRIKASH, 1)],
};
/// The live day of the same week, its Thursday.
pub const TRASHED_DAY_WEEK_THURSDAY: Day = Day {
    id: 702,
    date: "2026-04-02",
    dishes: &[(CAULIFLOWER_SOUP, 0), (CHICKEN_PAPRIKASH, 1)],
};

/// When the `Trashed day` fixture's day went to the trash.
pub const TRASHED_DAY_DELETED_AT: &str = "2026-03-27T09:00:00Z";

// `Weekend row`.

/// The soup of both days of the `Weekend row`.
pub const FRANKFURTER_SOUP: Dish = dish(801, "Frankfurti leves", SOUP);
/// The Friday's main dish.
pub const LECSO: Dish = dish(802, "Lecsó", MAIN);
/// The Saturday's main dish.
pub const CURD_PASTA: Dish = dish(803, "Túrós csusza", MAIN);

/// The Friday of 2026-W42.
pub const WEEKEND_FRIDAY: Day = Day {
    id: 801,
    date: "2026-10-16",
    dishes: &[(FRANKFURTER_SOUP, 0), (LECSO, 1)],
};
/// The Saturday of 2026-W42, the weekend row.
pub const WEEKEND_SATURDAY: Day = Day {
    id: 802,
    date: "2026-10-17",
    dishes: &[(FRANKFURTER_SOUP, 0), (CURD_PASTA, 1)],
};

/// Runs `sql` with `values` on the fixtures' transaction.
async fn execute(
    writer: &FixtureWriter<'_>,
    sql: &str,
    values: Vec<sea_orm::Value>,
) -> Result<(), DbErr> {
    writer
        .db()
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            values,
        ))
        .await?;
    Ok(())
}

/// Writes each of `dishes` live, with its twin.
///
/// - `writer`: the fixtures' writer.
/// - `dishes`: the fixture's live dishes, each once.
async fn live_dishes(writer: &mut FixtureWriter<'_>, dishes: &[Dish]) -> Result<(), DbErr> {
    for dish in dishes {
        execute(
            writer,
            "INSERT INTO dishes (id, name, course) VALUES ($1, $2, $3)",
            vec![dish.id.into(), dish.name.into(), dish.course.into()],
        )
        .await?;
        writer.twin("dishes", dish.id).await?;
    }
    Ok(())
}

/// The stored instant of `day`'s Budapest midnight.
fn midnight(day: &Day) -> Result<chrono::DateTime<chrono::Utc>, DbErr> {
    let date: CalendarDate = day
        .date
        .parse()
        .map_err(|error| DbErr::Custom(format!("day {}: {error}", day.id)))?;
    date.to_midnight()
        .map_err(|error| DbErr::Custom(format!("day {}: {error}", day.id)))
}

/// Writes `day` with the links to its dishes, which are written already,
/// and, for a live day, its twin linked to the twins of its dishes.
///
/// - `writer`: the fixtures' writer.
/// - `day`: the day.
/// - `deleted_at`: `None` for a live day, or the instant of its delete,
///   RFC 3339, for a day in the trash, which gets no twin.
async fn day_with_dishes(
    writer: &mut FixtureWriter<'_>,
    day: &Day,
    deleted_at: Option<&str>,
) -> Result<(), DbErr> {
    execute(
        writer,
        "INSERT INTO canteen_days (id, date, deleted_at) VALUES ($1, $2, $3::timestamptz)",
        vec![
            day.id.into(),
            midnight(day)?.into(),
            deleted_at.map(str::to_owned).into(),
        ],
    )
    .await?;
    link(writer, day.id, day.dishes, |id| id).await?;
    if deleted_at.is_none() {
        let twin = writer.twin("canteen_days", day.id).await?;
        link(writer, twin, day.dishes, twin_id).await?;
    }
    Ok(())
}

/// Links the day `day_id` to `dishes` at their positions.
///
/// - `writer`: the fixtures' writer.
/// - `day_id`: the day's id.
/// - `dishes`: the dishes with their slot positions.
/// - `dish_id`: the id to link for a dish's own id: the dish itself, or its
///   twin for a twin day.
async fn link(
    writer: &FixtureWriter<'_>,
    day_id: i64,
    dishes: &[(Dish, i16)],
    dish_id: fn(i64) -> i64,
) -> Result<(), DbErr> {
    for (dish, position) in dishes {
        execute(
            writer,
            "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) \
             VALUES ($1, $2, $3)",
            vec![day_id.into(), dish_id(dish.id).into(), (*position).into()],
        )
        .await?;
    }
    Ok(())
}

/// Writes the `New-year week`.
///
/// - `writer`: the fixtures' writer.
pub fn load_new_year_week<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        live_dishes(
            writer,
            &[
                GOULASH_SOUP,
                FRIED_CHICKEN,
                SOMLOI,
                TOMATO_SOUP,
                STUFFED_CABBAGE,
                BEIGLI,
            ],
        )
        .await?;
        for day in &NEW_YEAR_DAYS {
            day_with_dishes(writer, day, None).await?;
        }
        Ok(())
    })
}

/// Writes the `Long year`.
///
/// - `writer`: the fixtures' writer.
pub fn load_long_year<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        live_dishes(writer, &[PEA_SOUP, LENTILS, APPLE_PIE]).await?;
        for day in &LONG_YEAR_DAYS {
            day_with_dishes(writer, day, None).await?;
        }
        Ok(())
    })
}

/// Writes the `Day without dishes`.
///
/// - `writer`: the fixtures' writer.
pub fn load_day_without_dishes<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move { day_with_dishes(writer, &DAY_WITHOUT_DISHES, None).await })
}

/// Writes the `Day with one dish`.
///
/// - `writer`: the fixtures' writer.
pub fn load_day_with_one_dish<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        live_dishes(writer, &[PAPRIKA_POTATOES]).await?;
        day_with_dishes(writer, &DAY_WITH_ONE_DISH, None).await
    })
}

/// Writes the `Same course twice`.
///
/// - `writer`: the fixtures' writer.
pub fn load_same_course_twice<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        live_dishes(writer, &[BEAN_GOULASH, PORK_STEW, LAYERED_POTATOES]).await?;
        day_with_dishes(writer, &SAME_COURSE_TWICE, None).await
    })
}

/// Writes the `Trashed dish`: its dessert in the trash, linked to the live
/// day, a shape that the dish trash refuses (ADR 0011 §3) and only a write
/// like this one makes.
///
/// - `writer`: the fixtures' writer.
pub fn load_trashed_dish<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        live_dishes(writer, &[BROTH, SPAGHETTI]).await?;
        execute(
            writer,
            "INSERT INTO dishes (id, name, course, deleted_at) \
             VALUES ($1, $2, $3, $4::timestamptz)",
            vec![
                TRASHED_DESSERT.id.into(),
                TRASHED_DESSERT.name.into(),
                TRASHED_DESSERT.course.into(),
                TRASHED_DISH_DELETED_AT.into(),
            ],
        )
        .await?;
        // Not `day_with_dishes`: the twin day is linked to the twins of the
        // live dishes only, because the dessert, in the trash on purpose, is
        // no public row and has no twin.
        execute(
            writer,
            "INSERT INTO canteen_days (id, date) VALUES ($1, $2)",
            vec![
                DAY_WITH_TRASHED_DISH.id.into(),
                midnight(&DAY_WITH_TRASHED_DISH)?.into(),
            ],
        )
        .await?;
        link(
            writer,
            DAY_WITH_TRASHED_DISH.id,
            DAY_WITH_TRASHED_DISH.dishes,
            |id| id,
        )
        .await?;
        let twin = writer
            .twin("canteen_days", DAY_WITH_TRASHED_DISH.id)
            .await?;
        let live: Vec<(Dish, i16)> = DAY_WITH_TRASHED_DISH
            .dishes
            .iter()
            .copied()
            .filter(|(dish, _)| *dish != TRASHED_DESSERT)
            .collect();
        link(writer, twin, &live, twin_id).await
    })
}

/// Writes the `Trashed day`: the day in the trash, with its links, and the
/// live day of its week.
///
/// - `writer`: the fixtures' writer.
pub fn load_trashed_day<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        live_dishes(writer, &[CAULIFLOWER_SOUP, CHICKEN_PAPRIKASH]).await?;
        day_with_dishes(writer, &TRASHED_DAY, Some(TRASHED_DAY_DELETED_AT)).await?;
        day_with_dishes(writer, &TRASHED_DAY_WEEK_THURSDAY, None).await
    })
}

/// Writes the `Weekend row`.
///
/// - `writer`: the fixtures' writer.
pub fn load_weekend_row<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        live_dishes(writer, &[FRANKFURTER_SOUP, LECSO, CURD_PASTA]).await?;
        day_with_dishes(writer, &WEEKEND_FRIDAY, None).await?;
        day_with_dishes(writer, &WEEKEND_SATURDAY, None).await
    })
}
