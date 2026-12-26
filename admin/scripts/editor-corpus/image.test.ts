// @vitest-environment node
/**
 * Tests of `Containerfile.editor-check` as text (ADR 0145). GitHub Actions
 * builds no image (ADR 0022 §1), so on a pull request nothing else sees that a
 * change of that file, or of the build that it runs, puts more into the image
 * than the program and its licence texts, or loses one of them. The pinned
 * base image is held by `scripts/ci/check-toolchain.sh`.
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import { describe, expect, it } from "vitest"

import config from "../../vite.editor-corpus.config"
import { LICENCE_NOTICES_FILE } from "../licence-notices.mjs"

const REPOSITORY = resolve(import.meta.dirname, "../../..")

/** One instruction: its keyword, and its arguments on one line. */
interface Instruction {
  readonly keyword: string
  readonly args: string
}

/**
 * The instructions of a container file, each on one line, without comments.
 *
 * @param name - the file's name at the repository root.
 */
function instructionsOf(name: string): Instruction[] {
  return readFileSync(resolve(REPOSITORY, name), "utf8")
    .split("\n")
    .filter((line) => !line.trimStart().startsWith("#"))
    .join("\n")
    .replaceAll("\\\n", " ")
    .split("\n")
    .filter((line) => line.trim() !== "")
    .map((line) => {
      const [keyword, ...rest] = line.trim().split(/\s+/)
      return { keyword, args: rest.join(" ") }
    })
}

/** The instructions of the last stage, its `FROM` first. */
function lastStage(instructions: readonly Instruction[]): Instruction[] {
  return instructions.slice(
    instructions.findLastIndex(({ keyword }) => keyword === "FROM")
  )
}

/** The arguments of every instruction with this keyword. */
function argsOf(instructions: readonly Instruction[], keyword: string) {
  return instructions
    .filter((instruction) => instruction.keyword === keyword)
    .map(({ args }) => args)
}

/** The labels, as a map. */
function labelsOf(instructions: readonly Instruction[]): Map<string, string> {
  const text = argsOf(lastStage(instructions), "LABEL").join(" ")
  return new Map(
    [...text.matchAll(/([\w.-]+)="([^"]*)"/g)].map(([, key, value]) => [
      key,
      value,
    ])
  )
}

const image = instructionsOf("Containerfile.editor-check")
const runtime = lastStage(image)

describe("Containerfile.editor-check", () => {
  it("takes one base image, UBI 9 with Node.js, for every stage", () => {
    const [base, ...stages] = argsOf(image, "FROM")
    expect(base).toMatch(
      /^registry\.access\.redhat\.com\/ubi9\/nodejs-\$\{NODE_VERSION\}-minimal@sha256:[0-9a-f]{64} AS node$/
    )
    expect(stages).toEqual(["node AS build", "node AS runtime"])
  })

  it("changes nothing in the base that the image is made from", () => {
    // The last stage starts from the first one, so whatever an instruction
    // adds or sets there is in the image too.
    const beforeBuild = image.slice(
      0,
      image.findIndex(({ args }) => args === "node AS build")
    )
    expect(beforeBuild.map(({ keyword }) => keyword)).toEqual([
      "ARG",
      "ARG",
      "FROM",
    ])
  })

  it("puts the program and the licence texts into the image, and no more", () => {
    // A RUN, an ADD or another COPY here would be something else in it.
    expect(runtime.map(({ keyword }) => keyword)).toEqual([
      "FROM",
      "ARG",
      "COPY",
      "COPY",
      "COPY",
      // After the files, or /app belongs to the base image's user.
      "WORKDIR",
      "LABEL",
      "USER",
      "ENTRYPOINT",
      "CMD",
    ])
    const built = `/opt/app-root/src/admin/${config.build?.outDir ?? ""}`
    expect(argsOf(runtime, "COPY")).toEqual([
      `--from=build --chown=0:0 ${built}/editor-corpus.mjs /app/editor-corpus.mjs`,
      `--from=build --chown=0:0 ${built}/${LICENCE_NOTICES_FILE} /app/${LICENCE_NOTICES_FILE}`,
      "--chown=0:0 LICENSE /app/LICENSE",
    ])
    expect(config.build?.license).toEqual({ fileName: LICENCE_NOTICES_FILE })
  })

  it("starts the program as a numeric user, with the arguments alone open", () => {
    expect(argsOf(runtime, "USER")).toEqual(["1001"])
    expect(argsOf(runtime, "ENTRYPOINT")).toEqual([
      '["/usr/bin/node", "/app/editor-corpus.mjs"]',
    ])
    expect(argsOf(runtime, "CMD")).toEqual(["[]"])
  })

  it("installs what the lockfile pins, before the sources", () => {
    const build = image.slice(
      image.findIndex(({ args }) => args === "node AS build"),
      image.findIndex(({ args }) => args === "node AS runtime")
    )
    const steps = build.map(({ keyword, args }) => `${keyword} ${args}`)
    const at = (start: string) =>
      steps.findIndex((step) => step.startsWith(start))
    expect(at("COPY --chown=1001:0 admin/package.json")).toBeGreaterThan(0)
    expect(at("RUN npm ci ")).toBeGreaterThan(at("COPY "))
    expect(at("COPY --chown=1001:0 admin/ ./")).toBeGreaterThan(
      at("RUN npm ci ")
    )
    expect(steps.some((step) => /npm (install|i|update)\b/.test(step))).toBe(
      false
    )
  })

  it("has the labels of the Containerfile, with the commit in them", () => {
    const labels = labelsOf(image)
    const server = labelsOf(instructionsOf("Containerfile"))
    expect([...labels.keys()]).toEqual([...server.keys()])
    expect(labels.get("vcs-ref")).toBe("${SOURCE_COMMIT}")
    expect(labels.get("org.opencontainers.image.revision")).toBe(
      "${SOURCE_COMMIT}"
    )
    // What tells the two images apart, and nothing else, differs.
    expect(
      [...labels]
        .filter(([key, value]) => server.get(key) !== value)
        .map(([key]) => key)
    ).toEqual([
      "name",
      "summary",
      "description",
      "io.k8s.display-name",
      "io.k8s.description",
      "org.opencontainers.image.title",
    ])
  })
})
