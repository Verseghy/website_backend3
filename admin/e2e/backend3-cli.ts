/**
 * Runs a task of the `backend3-cli` beside the server that the E2E tests run
 * against, as an operator or a `CronJob` does, for work that no admin route
 * starts.
 *
 * The command is the debug build that CI starts the server from
 * (`cargo build`, which `cargo loco start` runs too). It reads
 * `config/e2e.yaml` and the environment of the test run, and so the database
 * that the server runs on (`./database.ts`). That configuration runs a queued
 * job in the process that queues it, so the job is done when the task ends.
 */
import { execFile } from "node:child_process"
import { fileURLToPath } from "node:url"
import { promisify } from "node:util"

/** The repository, whose `config/` and `target/` the command uses. */
const REPOSITORY = fileURLToPath(new URL("../../", import.meta.url))

/**
 * Runs `backend3-cli task <name>`.
 *
 * @param name - the task's name.
 * @throws {Error} when the command is missing or the task fails.
 */
export async function runTask(name: string): Promise<void> {
  await promisify(execFile)(
    `${REPOSITORY}target/debug/backend3-cli`,
    ["task", name],
    { cwd: REPOSITORY, env: { ...process.env, LOCO_ENV: "e2e" } }
  ).catch((cause: unknown) => {
    throw new Error(
      `backend3-cli task ${name} did not succeed: this test needs the debug build (cargo build --locked) of the server under test, and its DATABASE_URL if that has one`,
      { cause }
    )
  })
}
