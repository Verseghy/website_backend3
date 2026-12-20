/**
 * The canteen days that `LOCO_ENV=e2e cargo loco db seed` creates in the E2E
 * database: `SEED_CANTEEN_DAYS` of `src/domain/seed.rs`, which the canteen
 * day list's tests (`canteen-days.spec.ts`) list and sort. The week view's
 * tests (`canteen-weeks.spec.ts`) read three weeks of them: 2026-W53 holds no
 * seeded day, 2027-W01 only 2027-01-04, and 2026-W43 the Saturday 2026-10-24
 * with exactly its soup and main dish; a day added in one of those weeks
 * changes what they expect. Each line is a
 * day's date and day of the week as the admin API sends them (ADR 0010), and
 * its dishes in the order of the day's slots, each a name and the course as
 * the API spells it (`DishCourse`); the list shows them by course.
 *
 * Every dish is invented. The dates are in neither the date order nor its
 * reverse, some in summer time and some in winter time; one day is a
 * Saturday, one has only two dishes, and one has two main dishes with a soup
 * between them, the later of which an earlier day created: its id is the
 * lower, so only the slot order shows them as the list must.
 * `tests/seed/mod.rs` fails when these lines differ from the Rust
 * constants, so keep each on its own line, as written.
 */
import type { CalendarDate } from "../src/bindings/CalendarDate.ts"
import type { DishCourse } from "../src/bindings/DishCourse.ts"
import type { Weekday } from "../src/bindings/Weekday.ts"

/** The canteen days, in the order the seed writes them, so their ids grow. */
// Prettier would split each day over several lines, which the Rust check
// reads one line at a time.
// prettier-ignore
export const SEED_CANTEEN_DAYS: readonly (readonly [
  date: CalendarDate,
  weekday: Weekday,
  dishes: readonly (readonly [name: string, course: DishCourse])[],
])[] = [
  ["2026-09-01", "tuesday", [["Gulyásleves", "soup"], ["Lencsefőzelék", "main_dish"], ["Palacsinta", "dessert"]]],
  ["2026-12-14", "monday", [["Rakott krumpli", "main_dish"], ["Zöldborsóleves", "soup"], ["Lencsefőzelék", "main_dish"]]],
  ["2027-01-04", "monday", [["Paprikás csirke", "main_dish"], ["Gulyásleves", "soup"], ["Somlói galuska", "dessert"]]],
  ["2026-10-24", "saturday", [["Húsleves", "soup"], ["Túrós csusza", "main_dish"]]],
  ["2026-03-30", "monday", [["Bableves", "soup"], ["Mákos tészta", "main_dish"], ["Gyümölcsjoghurt", "dessert"]]],
]
