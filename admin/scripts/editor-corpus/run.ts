/**
 * One run of the check over an export: reads the rows, checks every body and
 * writes the report.
 *
 * **What it writes.** The report goes to stdout as one JSON document
 * ({@link Report}); one closing sentence, or the reason why there is no
 * report, goes to stderr. Both name records by table and id and checks by
 * name. The bodies are private, drafts and trashed records among them, so no
 * part of one is written, not even the name of a lost element: the record's
 * id is enough to look at it in the admin.
 *
 * A sentence before the closing one says when the editor's thread did not end
 * by itself after the last body ({@link BodyChecker.finish}). It changes
 * neither the report nor the exit code: nothing has broken by then, and nobody
 * can wait for the end of an interval. But what the thread had left to do was
 * not seen, so {@link PASSED} then does not say that nothing would have broken
 * later.
 *
 * **Exit codes.** Node.js itself ends with 1 to 14 (a syntax error, a bad
 * option, an uncaught exception), so the codes stand apart from those:
 *
 * | Code | Meaning |
 * |---|---|
 * | {@link PASSED} | every body passed, and there was at least one |
 * | {@link BODY_FAILED} | the export was read to its end, and a body fails |
 * | {@link NOT_JUDGED} | no result: a wrong argument, an export that is missing, empty, cut off or broken, or an error of the program |
 */
import { join } from "node:path"

import { POLICY_VERSION } from "@/rich-text/policy"

import type { BodyChecker, Check, Verdict } from "./body-checker"
import { CHECKS, EditorStartError, FINISH_TIME_LIMIT_MS } from "./body-checker"
import { className } from "./class-name"
import type { ExportedRow, Resource } from "./export-file"
import { BODIES_FILE, ExportError, readExport } from "./export-file"

/** Every body passed. */
export const PASSED = 0
/** At least one body fails a check. */
export const BODY_FAILED = 20
/** The run has no result. */
export const NOT_JUDGED = 21

/** How the program is called. */
export const USAGE =
  "Usage: editor-corpus <directory>, the directory that `backend3-cli task export_rich_text_bodies dir:<directory>` wrote."

/** One record whose body fails. */
export interface Failure {
  readonly resource: Resource
  readonly id: number
  readonly checks: readonly Check[]
  /** The class of the exception, for a body over which the editor broke. */
  readonly exception?: string
}

/** The part of {@link BodyChecker} that a run uses. */
export type Checker = Pick<BodyChecker, "check" | "finish" | "close">

/** What a run writes to stdout. */
export interface Report {
  /** The policy that this build of the editor follows. */
  readonly policy: string
  /** The rows of the export by table, those without a body included. */
  readonly rows: Record<Resource, number>
  /** How many bodies were checked. */
  checked: number
  /** How many of them are the empty body. */
  empty: number
  /** How many rows have no body, so nothing to check. */
  without_body: number
  /**
   * How many of the checked bodies were stored under another policy than
   * `policy`. No failure: they are checked all the same.
   */
  other_policy: number
  /** How many bodies fail each check. */
  readonly checks: Record<Check, number>
  /** The records that fail, in the order of the export. */
  readonly failures: Failure[]
  /** The longest time that one body took, in milliseconds. */
  slowest_ms: number
}

/** What came of checking an export to its end. */
interface Result {
  readonly report: Report
  /** Whether the editor's thread was still running after its time. */
  readonly stillRunning: boolean
}

/** Where a run writes. */
export interface Output {
  /** Writes to stdout. */
  readonly out: (text: string) => void
  /** Writes to stderr. */
  readonly err: (text: string) => void
}

/**
 * Checks every body of an export.
 *
 * @param file - the export's file.
 * @param checker - checks one body.
 * @returns the report, and what came of the thread.
 * @throws {ExportError} when the file is not a whole export.
 * @throws {EditorStartError} when the editor does not start.
 */
async function reportOn(
  file: string,
  checker: Pick<Checker, "check" | "finish">
): Promise<Result> {
  const report: Report = {
    policy: POLICY_VERSION,
    rows: { posts: 0, pages: 0 },
    checked: 0,
    empty: 0,
    without_body: 0,
    other_policy: 0,
    checks: { ...noFailures() },
    failures: [],
    slowest_ms: 0,
  }
  let last: Pick<ExportedRow, "resource" | "id"> | null = null
  // What the last body fails after its verdict, over something that the editor
  // had left for later.
  const countLate = (late: Verdict | null) => {
    if (late !== null && last !== null) {
      addFailure(report, last, late)
    }
  }
  for await (const { resource, id, policy, body } of readExport(file)) {
    report.rows[resource] += 1
    if (body === null) {
      report.without_body += 1
      continue
    }
    const start = performance.now()
    const { before, verdict } = await checker.check(body)
    report.slowest_ms = Math.max(
      report.slowest_ms,
      Math.round(performance.now() - start)
    )
    countLate(before)
    report.checked += 1
    report.empty += body === "" ? 1 : 0
    report.other_policy += policy === POLICY_VERSION ? 0 : 1
    last = { resource, id }
    if (verdict.failed.length > 0) {
      addFailure(report, last, verdict)
    }
  }
  const { before, stillRunning } = await checker.finish()
  countLate(before)
  return { report, stillRunning }
}

/**
 * Adds what a record fails to the report: to its entry, when the last one is
 * its own already, and otherwise as a new one.
 *
 * @param report - the report so far.
 * @param record - the record.
 * @param verdict - what it fails.
 */
function addFailure(
  report: Report,
  { resource, id }: Pick<ExportedRow, "resource" | "id">,
  { failed, exception }: Verdict
): void {
  const entry = report.failures.at(-1)
  const own = entry?.resource === resource && entry.id === id ? entry : null
  const added = failed.filter((check) => !own?.checks.includes(check))
  for (const check of added) {
    report.checks[check] += 1
  }
  if (own !== null) {
    report.failures.pop()
  }
  report.failures.push({
    resource,
    id,
    checks: [...(own?.checks ?? []), ...added],
    ...(exception === null ? {} : { exception }),
    // The first exception is the one that the checks met.
    ...(own?.exception === undefined ? {} : { exception: own.exception }),
  })
}

/** Zero for each check, so that the report names a check that no body fails. */
function noFailures(): Record<Check, number> {
  return Object.fromEntries(CHECKS.map((check) => [check, 0])) as Record<
    Check,
    number
  >
}

/**
 * Runs the check.
 *
 * @param args - the command line's arguments: the export's directory.
 * @param checker - checks one body; closed at the end.
 * @param output - where the report and the closing sentence go.
 * @returns the exit code.
 */
export async function run(
  args: readonly string[],
  checker: Checker,
  { out, err }: Output
): Promise<number> {
  const [directory, ...more] = args
  if (!directory || directory.startsWith("-") || more.length > 0) {
    err(`editor-corpus: expected one argument. ${USAGE}\n`)
    return NOT_JUDGED
  }
  let result: Result
  try {
    result = await reportOn(join(directory, BODIES_FILE), checker)
  } catch (error) {
    // Only these two classes write messages that hold nothing of a body.
    const reason =
      error instanceof ExportError || error instanceof EditorStartError
        ? error.message
        : `the program failed (${className(error)})`
    err(`editor-corpus: no result: ${reason}.\n`)
    return NOT_JUDGED
  } finally {
    await checker.close()
  }
  const { report, stillRunning } = result
  if (report.checked === 0) {
    err(
      "editor-corpus: no result: the export holds no body, so nothing was checked.\n"
    )
    return NOT_JUDGED
  }
  out(`${JSON.stringify(report, null, 2)}\n`)
  if (stillRunning) {
    err(
      `editor-corpus: the editor's thread was still running ${FINISH_TIME_LIMIT_MS / 1000} seconds after the last body and was ended, so what it had left to do was not seen; no body fails for that.\n`
    )
  }
  const failed = report.failures.length
  err(
    failed === 0
      ? `editor-corpus: the editor returns all ${report.checked} bodies unchanged.\n`
      : `editor-corpus: ${failed} of ${report.checked} bodies fail; the report names them.\n`
  )
  return failed === 0 ? PASSED : BODY_FAILED
}
