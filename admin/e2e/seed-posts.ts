/**
 * The posts that `LOCO_ENV=e2e cargo loco db seed` creates in the E2E
 * database: `SEED_POSTS` of `src/domain/seed.rs`, which the post list's tests
 * (`posts.spec.ts`) list, search and filter. Each line is a post's title, its
 * author, its day, and whether it is featured and published.
 *
 * Every title is invented. Two posts share a day, so that only the id orders
 * them, and one draft has none. `tests/seed/mod.rs` fails when these lines
 * differ from the Rust constants, so keep each on its own line, as written.
 */

/** The stored index image of every published post. */
export const SEED_POST_IMAGE = "index/fedcba9876543210fedcba9876543210.png"

/** The posts, in the order the seed writes them, so their ids grow. */
export const SEED_POSTS: readonly (readonly [
  title: string,
  author: string | null,
  date: string | null,
  featured: boolean,
  published: boolean,
])[] = [
  ["Keltezetlen próbahír", "Olló szakkör", null, false, false],
  ["Őszi próbahír", "Csiga szakkör", "2026-10-24", true, true],
  ["Téli próbahír", "Őz szakkör", "2026-12-01", false, true],
  ["Esős próbahír", "Csiga szakkör", "2026-10-24", false, true],
  ["Készülő próbahír", null, "2026-11-15", false, false],
]
