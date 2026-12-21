/**
 * Changes one row of the E2E database (`config/e2e.yaml`), for a state that a
 * test needs and no admin route makes. It needs `psql` on the PATH.
 */
import { execFile } from "node:child_process"
import { promisify } from "node:util"

/**
 * Runs a statement that changes exactly one row.
 *
 * @param sql - the statement, from the test's own values only.
 * @param tag - the command tag that `psql` prints for one changed row.
 * @throws {Error} when `psql` is missing or the statement did not change one
 *   row.
 */
async function changeOneRow(
  sql: string,
  tag: "UPDATE 1" | "INSERT 0 1"
): Promise<void> {
  const { stdout } = await promisify(execFile)(
    "psql",
    [
      "postgres://loco:loco@localhost:5432/backend3_e2e",
      "--no-psqlrc",
      "--command",
      sql,
    ],
    // Only the PATH: a PGHOSTADDR of the shell would win over the URL's host.
    { env: { PATH: process.env.PATH } }
  ).catch((cause: unknown) => {
    throw new Error(
      "psql could not write backend3_e2e: this test needs the PostgreSQL client and the compose database on localhost:5432",
      { cause }
    )
  })
  if (stdout.trim() !== tag) {
    throw new Error(`not one row: ${stdout.trim()} of ${sql}`)
  }
}

/**
 * Runs an `UPDATE` of exactly one row.
 *
 * @param sql - the statement, from the test's own values only.
 * @throws {Error} when `psql` is missing or did not update one row.
 */
export async function updateOneRow(sql: string): Promise<void> {
  await changeOneRow(sql, "UPDATE 1")
}

/**
 * Runs an `INSERT` of exactly one row.
 *
 * @param sql - the statement, from the test's own values only.
 * @throws {Error} when `psql` is missing or did not insert one row.
 */
export async function insertOneRow(sql: string): Promise<void> {
  await changeOneRow(sql, "INSERT 0 1")
}
