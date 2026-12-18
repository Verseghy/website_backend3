/**
 * The colleagues that `LOCO_ENV=e2e cargo loco db seed` creates in the E2E
 * database: `SEED_COLLEAGUES` of `src/domain/seed.rs`, which the colleague
 * list's tests (`colleagues.spec.ts`) sort and search. Each line is a
 * colleague's name, jobs, whether it has the one seed image, and its category
 * as the server sends it.
 *
 * Every name is invented. Two start with the exact `Dr. ` that the name order
 * leaves out (ADR 0020 §4) and one with `dr. `, which it keeps.
 * `tests/seed/mod.rs` fails when these lines differ from the Rust constants,
 * so keep each on its own line, as written.
 */
import type { ColleagueCategory } from "../src/bindings/ColleagueCategory.ts"

/** The stored image value of the one colleague with an image. */
export const SEED_COLLEAGUE_IMAGE = "00112233445566778899aabbccddeeff.png"

/** The colleagues, in the order the seed writes them, so their ids grow. */
export const SEED_COLLEAGUES: readonly (readonly [
  name: string,
  jobs: string | null,
  hasImage: boolean,
  category: ColleagueCategory,
])[] = [
  ["Zúgó Próba", "Portás", false, "maintenance"],
  ["Dr. Csiga Próba", "Igazgató", true, "management"],
  ["Őz Próba", "Óraadó tanár", false, "lecturers"],
  ["dr. Olló Próba", "Igazgatóhelyettes", false, "management"],
  ["Ábra Próba", null, false, "administration"],
  ["Dr. Zsák Próba", "Matematikatanár", false, "teachers"],
  ["Cukor Próba", "Fizikatanár", false, "teachers"],
]
