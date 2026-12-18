/**
 * Changes one row of the E2E database (`config/e2e.yaml`), for a state that a
 * test needs and no admin route makes. It needs `psql` on the PATH.
 */
import { execFile } from "node:child_process"
import { promisify } from "node:util"

/**
 * Runs an `UPDATE` of exactly one row.
 *
 * @param sql - the statement, from the test's own values only.
 * @throws {Error} when `psql` is missing or did not update one row.
 */
export async function updateOneRow(sql: string): Promise<void> {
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
  if (stdout.trim() !== "UPDATE 1") {
    throw new Error(`not one row: ${stdout.trim()} of ${sql}`)
  }
}
