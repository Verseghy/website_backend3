/**
 * What the server's sanitiser made of the generated inputs of P1 (editor.md
 * §13.6), as the Rust property tests wrote it down
 * (`tests/rich_text/outputs.rs`, run by `scripts/ci/sanitiser-outputs.sh`),
 * for the test of the live sink chain (`sink-chain.spec.ts`).
 *
 * Each generator has two files: `<name>.jsonl` with one line of JSON per case,
 * the input beside the output, and `<name>.count.json`, which says how many
 * cases were asked for and how many lines were written. A test over a file that
 * lost its end would pass on what is left, so everything here refuses a file
 * whose counts do not agree, and says what to do.
 */
import { readdir, readFile } from "node:fs/promises"
import { join } from "node:path"

/** The variable that names the directory, for the Rust tests and for these. */
export const OUTPUTS_VARIABLE = "RICH_TEXT_OUTPUTS_DIR"

/** The generators whose cases must be there: those of P1. */
export const GENERATORS = ["soup", "foreign-soup"] as const

/** One case of a property test. */
export interface GeneratedCase {
  /** The generated HTML. */
  readonly input: string
  /** What the sanitiser made of it, which is what the server stores. */
  readonly output: string
}

/** All cases of one generator. */
export interface GeneratedCases {
  /** The generator's name. */
  readonly generator: string
  /** The seed that gives the same cases again, `null` for a random one. */
  readonly seed: string | null
  /** The cases, in the order in which they were generated. */
  readonly cases: readonly GeneratedCase[]
}

/** The side file of one generator, as `tests/rich_text/outputs.rs` writes it. */
interface Count {
  readonly generator: string
  readonly cases: number
  readonly lines: number
  readonly seed: string | null
}

/** Whether a value read from JSON is an object, to read its members. */
const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value)

/**
 * Reads a file of the directory.
 *
 * @param path - the file.
 * @returns its text. It throws with what to do when there is no such file.
 */
async function read(path: string): Promise<string> {
  try {
    return await readFile(path, "utf8")
  } catch (error) {
    throw new Error(
      `${path} cannot be read: write the outputs with scripts/ci/sanitiser-outputs.sh first.`,
      { cause: error }
    )
  }
}

/**
 * Reads and checks a side file.
 *
 * @param path - the file.
 * @param generator - the generator that it must be of.
 */
async function readCount(path: string, generator: string): Promise<Count> {
  const text = await read(path)
  let count: unknown
  try {
    count = JSON.parse(text)
  } catch (error) {
    throw new Error(`${path} is not whole.`, { cause: error })
  }
  if (
    !isRecord(count) ||
    count.generator !== generator ||
    !Number.isSafeInteger(count.cases) ||
    !Number.isSafeInteger(count.lines) ||
    (count.seed !== null && typeof count.seed !== "string")
  ) {
    throw new Error(`${path} does not hold the count of ${generator}.`)
  }
  return count as unknown as Count
}

/**
 * Reads the cases of one generator.
 *
 * @param directory - where the Rust tests wrote them.
 * @param generator - the generator's name.
 * @returns the cases. It throws when there are none, when a line cannot be
 *   read, and when the lines are not as many as the side file says or as were
 *   asked for: the run was stopped, a property failed in it, or the file was
 *   cut off on its way.
 */
export async function readCases(
  directory: string,
  generator: string
): Promise<GeneratedCases> {
  const path = join(directory, `${generator}.jsonl`)
  const count = await readCount(
    join(directory, `${generator}.count.json`),
    generator
  )
  const text = await read(path)
  // Every line ends with a line feed, the last one too, so the piece after
  // the last line feed is empty in a whole file.
  const lines = text.split("\n")
  if (lines.pop() !== "") {
    throw new Error(`${path} is cut off in the middle of a line.`)
  }
  if (
    count.cases < 1 ||
    lines.length !== count.lines ||
    count.lines !== count.cases
  ) {
    throw new Error(
      `${path} has ${String(lines.length)} cases; the tests wrote ${String(count.lines)} of the ${String(count.cases)} that were asked for. Write the outputs again, with a run that passes.`
    )
  }
  return {
    generator,
    seed: count.seed,
    cases: lines.map((line, index) => {
      let read: unknown
      try {
        read = JSON.parse(line)
      } catch (error) {
        throw new Error(`${path}:${String(index + 1)} is not JSON.`, {
          cause: error,
        })
      }
      if (
        !isRecord(read) ||
        typeof read.input !== "string" ||
        typeof read.output !== "string"
      ) {
        throw new Error(`${path}:${String(index + 1)} is not a case.`)
      }
      return { input: read.input, output: read.output }
    }),
  }
}

/**
 * Reads the cases of every generator of P1.
 *
 * @param directory - where the Rust tests wrote them.
 * @returns the cases of each. It throws as {@link readCases} does, and on a
 *   file of a generator that this module does not know, which would otherwise
 *   be written and never tested.
 */
export async function readOutputs(
  directory: string
): Promise<readonly GeneratedCases[]> {
  const known = new Set(
    GENERATORS.flatMap((name) => [`${name}.jsonl`, `${name}.count.json`])
  )
  const all = await Promise.all(
    GENERATORS.map((generator) => readCases(directory, generator))
  )
  const unknown = (await readdir(directory)).filter((name) => !known.has(name))
  if (unknown.length > 0) {
    throw new Error(
      `${directory} holds ${unknown.join(", ")}, which no test reads: add the generator to GENERATORS of e2e/sanitised-outputs.ts, or write into an empty directory.`
    )
  }
  return all
}
