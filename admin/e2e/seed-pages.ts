/**
 * The pages that `LOCO_ENV=e2e cargo loco db seed` creates in the E2E
 * database: `SEED_PAGES` of `src/domain/seed.rs`, which the page list's tests
 * (`pages.spec.ts`) list, sort, search and filter. Each line is a page's
 * title, the slug that the server makes from it, its internal note, and
 * whether it is published.
 *
 * Every title and note is invented. Two titles give the same slug, so the
 * second one has a number. `tests/seed/mod.rs` fails when these lines differ
 * from the Rust constants, so keep each on its own line, as written.
 */

/** The pages, in the order the seed writes them, so their ids grow. */
export const SEED_PAGES: readonly (readonly [
  title: string,
  slug: string,
  internalNote: string | null,
  published: boolean,
])[] = [
  ["Őszi próbaoldal", "oszi-probaoldal", null, true],
  ["Csengős próbaoldal", "csengos-probaoldal", "Kitalált jegyzet", true],
  ["Őszi próbaoldal?", "oszi-probaoldal-1", null, false],
  ["Cukros próbaoldal", "cukros-probaoldal", null, true],
]
