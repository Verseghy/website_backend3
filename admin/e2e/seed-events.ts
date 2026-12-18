/**
 * The events that `LOCO_ENV=e2e cargo loco db seed` creates in the E2E
 * database: `SEED_EVENTS` of `src/domain/seed.rs`, which the event list's
 * tests (`events.spec.ts`) list, sort and search. Each line is an event's
 * title, its description, its colour, and its start and end as the
 * Europe/Budapest wall times that the admin API sends (ADR 0010).
 *
 * Every title and description is invented. Two events start at the same
 * time, so only their ids order them. `tests/seed/mod.rs` fails when these
 * lines differ from the Rust constants, so keep each on its own line, as
 * written.
 */

/** The events, in the order the seed writes them, so their ids grow. */
// Prettier would split each event over several lines, which the Rust check
// reads one line at a time.
// prettier-ignore
export const SEED_EVENTS: readonly (readonly [
  title: string,
  description: string | null,
  color: string,
  startsAt: string,
  endsAt: string,
])[] = [
  ["Csillagászati próbaest", "Távcsöves bemutató az udvaron", "#1E88E5", "2026-10-24 19:00:00", "2026-10-24 21:30:00"],
  ["Zsákbamacska próbavásár", "Jótékonysági vásár az aulában", "#E53935", "2027-02-15 08:00:00", "2027-02-15 12:00:00"],
  ["Őszi próbatúra", "Háromnapos kirándulás", "#FDD835", "2026-10-24 19:00:00", "2026-10-26 18:00:00"],
  ["Cukrászati próbanap", null, "#43A047", "2026-12-01 00:00:00", "2026-12-01 23:59:00"],
  ["Ábra-próbaverseny", "Rajzverseny az aulában", "#8E24AA", "2026-07-01 08:00:00", "2026-07-01 12:00:00"],
  ["Zúgó próbakoncert", "A kórus téli koncertje", "#00897B", "2026-12-18 17:00:00", "2026-12-18 19:00:00"],
]
