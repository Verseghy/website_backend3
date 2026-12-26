/**
 * The reader of the sanitiser's outputs (`sanitised-outputs.ts`): that it
 * takes whole files as `tests/rich_text/outputs.rs` writes them, and refuses
 * every file that is not whole, because the test of the live sink chain would
 * pass on what is left of one. No browser and no backend3 is needed.
 */
import { mkdir, writeFile } from "node:fs/promises"
import { join } from "node:path"

import { expect, unguardedTest as test } from "./fixtures.ts"
import { GENERATORS, readOutputs } from "./sanitised-outputs.ts"

/** The files of a whole run of two cases, as the Rust tests write them. */
const WHOLE: Readonly<Record<string, string>> = Object.fromEntries(
  GENERATORS.flatMap((generator) => [
    [
      `${generator}.jsonl`,
      '{"input":"<b>x\\ny","output":"<strong>x\\ny</strong>"}\n{"input":"\u2028","output":""}\n',
    ],
    [
      `${generator}.count.json`,
      `{"cases":2,"generator":"${generator}","lines":2,"seed":"18446744073709551615"}\n`,
    ],
  ])
)

/**
 * Writes files into a new directory of the running test.
 *
 * @param files - the texts by name; `undefined` leaves a file out.
 * @returns the directory.
 */
async function directoryOf(
  files: Readonly<Record<string, string | undefined>>
): Promise<string> {
  const directory = test.info().outputPath("outputs")
  await mkdir(directory, { recursive: true })
  for (const [name, text] of Object.entries(files)) {
    if (text !== undefined) {
      await writeFile(join(directory, name), text)
    }
  }
  return directory
}

test("reads every generator's cases, in their order", async () => {
  const outputs = await readOutputs(await directoryOf(WHOLE))
  expect(outputs).toEqual(
    GENERATORS.map((generator) => ({
      generator,
      seed: "18446744073709551615",
      cases: [
        { input: "<b>x\ny", output: "<strong>x\ny</strong>" },
        { input: "\u2028", output: "" },
      ],
    }))
  )
})

const COUNT = '{"cases":2,"generator":"soup","lines":2,"seed":null}\n'

for (const [what, files, message] of [
  ["a directory without files", undefined, "soup.count.json cannot be read"],
  [
    "a missing file of cases",
    { "soup.jsonl": undefined },
    "soup.jsonl cannot be read",
  ],
  ["an empty file of cases", { "soup.jsonl": "" }, "has 0 cases"],
  [
    "a file that lost its last line",
    { "soup.jsonl": '{"input":"","output":""}\n' },
    "has 1 cases; the tests wrote 2 of the 2",
  ],
  [
    "a file that was cut off in a line",
    { "soup.jsonl": '{"input":"","output":""}\n{"input":"","out' },
    "cut off in the middle of a line",
  ],
  [
    "a file that was cut off before a line feed",
    { "soup.jsonl": '{"input":"","output":""}\n{"input":"","output":""}' },
    "cut off in the middle of a line",
  ],
  [
    "a line that is not JSON",
    { "soup.jsonl": '{"input":"","output":""}\nx\n' },
    "soup.jsonl:2 is not JSON",
  ],
  [
    "a line that is no case",
    { "soup.jsonl": '{"input":"","output":""}\n{"input":""}\n' },
    "soup.jsonl:2 is not a case",
  ],
  [
    "a run that was stopped",
    {
      "soup.jsonl": '{"input":"","output":""}\n',
      "soup.count.json": COUNT.replace('"lines":2', '"lines":1'),
    },
    "wrote 1 of the 2 that were asked for",
  ],
  [
    "a run of no cases",
    {
      "soup.jsonl": "",
      "soup.count.json": COUNT.replace(/2/g, "0"),
    },
    "wrote 0 of the 0 that were asked for",
  ],
  ["a cut-off count", { "soup.count.json": '{"cases":2,' }, "is not whole"],
  [
    "the count of another generator",
    { "soup.count.json": COUNT.replace("soup", "foreign-soup") },
    "does not hold the count of soup",
  ],
  [
    "a generator that no test reads",
    { "new.jsonl": "" },
    "holds new.jsonl, which no test reads",
  ],
] as const) {
  test(`refuses ${what}`, async () => {
    const directory = await directoryOf(
      files === undefined ? {} : { ...WHOLE, ...files }
    )
    await expect(readOutputs(directory)).rejects.toThrow(message)
  })
}
