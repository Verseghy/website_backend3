/**
 * The authors that `LOCO_ENV=e2e cargo loco db seed` creates in the E2E
 * database: `SEED_AUTHORS` of `src/domain/seed.rs`, which the author list's
 * tests (`authors.spec.ts`) sort and search. Each line is an author's name,
 * description and stored image (a file name in `authors_images/`).
 *
 * Every author is an invented club. Two share a description, so a sort by it
 * has a tie that only the id breaks, and one has an image.
 * `tests/seed/mod.rs` fails when these lines differ from the Rust constant,
 * so keep each author on its own line, as written.
 */
export const SEED_AUTHORS: readonly (readonly [
  name: string,
  description: string | null,
  image: string | null,
])[] = [
  ["Zsák szakkör", null, null],
  ["Csiga szakkör", "Kitalált diákok", null],
  ["Ábra szakkör", null, "0123456789abcdef0123456789abcdef.png"],
  ["Cukor szakkör", "Kitalált diákok", null],
  ["Őz szakkör", "Kitalált öregdiákok", null],
  ["Olló szakkör", null, null],
]
