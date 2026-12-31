// @vitest-environment node
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"

import { afterEach, describe, expect, it } from "vitest"

import { parseArgs, runLicenseCheck } from "./check-licenses.mjs"
import {
  evaluateLicenses,
  packageName,
  satisfies,
  validatePolicy,
} from "./license-policy.mjs"

/** @type {import("./license-policy.mjs").LicensePolicy} */
const POLICY = {
  allow: [
    { license: "MIT", reason: "r" },
    { license: "MPL-2.0", reason: "r" },
    { license: "Apache-2.0", reason: "r" },
  ],
  exceptions: [{ package: "@fonts/inter", license: "OFL-1.1", reason: "r" }],
}

/**
 * @param {Record<string, string | string[] | undefined>} licenses - id to licence.
 * @returns {Record<string, import("./license-policy.mjs").InstalledPackage>} a fake tree.
 */
const tree = (licenses) =>
  Object.fromEntries(
    Object.entries(licenses).map(([id, value]) => [id, { licenses: value }])
  )

describe("packageName", () => {
  it("strips the version of plain and scoped ids", () => {
    expect(packageName("react@19.3.1")).toBe("react")
    expect(packageName("@base-ui/react@1.10.0")).toBe("@base-ui/react")
  })
})

describe("evaluateLicenses", () => {
  it("passes allowed licences", () => {
    const result = evaluateLicenses(
      tree({ "a@1.0.0": "MIT", "b@2.0.0": "MPL-2.0" }),
      POLICY
    )
    expect(result.violations).toEqual([])
    expect(result.checked).toBe(2)
  })

  it("fails a licence that is not allowed", () => {
    const result = evaluateLicenses(
      tree({ "gpl@1.0.0": "GPL-2.0-only" }),
      POLICY
    )
    expect(result.violations).toEqual([
      expect.objectContaining({
        id: "gpl@1.0.0",
        license: "GPL-2.0-only",
        problem: expect.stringMatching(/not allowed/),
      }),
    ])
  })

  it("never lets a longer id through on a prefix (the --onlyAllow substring trap)", () => {
    const result = evaluateLicenses(
      tree({ "x@1.0.0": "MPL-2.0-no-copyleft-exception" }),
      POLICY
    )
    expect(result.violations).toHaveLength(1)
  })

  it("requires both sides of AND", () => {
    expect(
      evaluateLicenses(tree({ "x@1.0.0": "(MIT AND GPL-2.0-only)" }), POLICY)
        .violations
    ).toHaveLength(1)
    expect(
      evaluateLicenses(tree({ "x@1.0.0": "(MIT AND Apache-2.0)" }), POLICY)
        .violations
    ).toEqual([])
  })

  it("accepts OR when either side is allowed", () => {
    expect(
      evaluateLicenses(tree({ "x@1.0.0": "(GPL-3.0-only OR MIT)" }), POLICY)
        .violations
    ).toEqual([])
    expect(
      evaluateLicenses(tree({ "x@1.0.0": "(MIT OR CC0-1.0)" }), POLICY)
        .violations
    ).toEqual([])
  })

  it("accepts an or-later licence whose base version is allowed", () => {
    expect(
      evaluateLicenses(tree({ "x@1.0.0": "Apache-2.0+" }), POLICY).violations
    ).toEqual([])
  })

  it("rejects a licence exception (WITH), none of which is on the list", () => {
    expect(
      evaluateLicenses(
        tree({ "x@1.0.0": "Apache-2.0 WITH LLVM-exception" }),
        POLICY
      ).violations
    ).toHaveLength(1)
  })

  it.each([
    ["missing", undefined, /no licence found/],
    ["UNKNOWN", "UNKNOWN", /no licence found/],
    ["UNLICENSED", "UNLICENSED", /UNLICENSED/],
    ["guessed", "MIT*", /guessed/],
    ["not SPDX", "BSD", /not a valid SPDX expression/],
    ["custom text", "Custom: LICENSE.txt", /not a valid SPDX expression/],
  ])("fails a %s licence with advice", (_label, license, problem) => {
    const [violation] = evaluateLicenses(
      tree({ "x@1.0.0": license }),
      POLICY
    ).violations
    expect(violation.problem).toMatch(problem)
  })

  it("applies an exception only to its own package", () => {
    const result = evaluateLicenses(
      tree({ "@fonts/inter@5.0.0": "OFL-1.1", "other@1.0.0": "OFL-1.1" }),
      POLICY
    )
    expect(result.violations.map((violation) => violation.id)).toEqual([
      "other@1.0.0",
    ])
  })

  it("tells the operator to add an exception for the failing package, not to widen allow (ADR 0027)", () => {
    const [violation] = evaluateLicenses(
      tree({ "@scope/other@1.0.0": "OFL-1.1" }),
      POLICY
    ).violations
    expect(violation.problem).toBe(
      'licence not allowed by admin/license-policy.json. Replace the dependency, or add an `exceptions` entry for "@scope/other" with the licence it is used under, in a PR that states why that licence may be combined with AGPL-3.0-only (ADR 0022 §4, ADR 0027). `allow` takes only the licences of ADR 0022 §4\'s allow-list, and no entry can admit a licence exception (WITH).'
    )
  })

  it("judges every entry of a legacy licences array", () => {
    expect(
      evaluateLicenses(tree({ "x@1.0.0": ["MIT", "GPL-2.0-only"] }), POLICY)
        .violations
    ).toHaveLength(1)
    expect(
      evaluateLicenses(tree({ "x@1.0.0": ["MIT", "Apache-2.0"] }), POLICY)
        .violations
    ).toEqual([])
  })

  it("reports policy entries that no package uses", () => {
    const result = evaluateLicenses(
      tree({ "a@1.0.0": "(MIT OR MPL-2.0)" }),
      POLICY
    )
    // MIT satisfied the OR first, so MPL-2.0 was not relied on.
    expect(result.unusedAllow).toEqual(["MPL-2.0", "Apache-2.0"])
    expect(result.unusedExceptions).toEqual(["@fonts/inter:OFL-1.1"])
  })
})

describe("satisfies", () => {
  it("returns the licences relied on", () => {
    const allowed = (/** @type {string} */ id) => id === "MIT" || id === "ISC"
    expect(
      satisfies(
        {
          conjunction: "and",
          left: { license: "MIT" },
          right: { license: "ISC" },
        },
        allowed
      )
    ).toEqual(["MIT", "ISC"])
    expect(satisfies({ license: "GPL-3.0-only" }, allowed)).toBeNull()
  })
})

describe("validatePolicy", () => {
  it("accepts the committed policy, where every entry has a reason", () => {
    const committed = JSON.parse(
      readFileSync(
        resolve(import.meta.dirname, "../license-policy.json"),
        "utf8"
      )
    )
    expect(() => validatePolicy(committed)).not.toThrow()
  })

  it.each([
    ["a non-object", 42, /JSON object/],
    [
      "missing arrays",
      { allow: [] },
      /`allow` array and an `exceptions` array/,
    ],
    [
      "an entry without a reason",
      { allow: [{ license: "MIT" }], exceptions: [] },
      /allow\[0\] needs a non-empty "license" and a non-empty "reason"/,
    ],
    [
      "an exception without a package",
      { allow: [], exceptions: [{ license: "OFL-1.1", reason: "r" }] },
      /exceptions\[0\]/,
    ],
    [
      "an invalid id",
      { allow: [{ license: "BSD", reason: "r" }], exceptions: [] },
      /not an SPDX licence id/,
    ],
    [
      "an expression",
      { allow: [{ license: "MIT OR ISC", reason: "r" }], exceptions: [] },
      /one plain SPDX id/,
    ],
    [
      "an exception for a licence that allow admits for every package",
      {
        allow: [
          { license: "MIT", reason: "r" },
          { license: "0BSD", reason: "r" },
        ],
        exceptions: [
          { package: "@fonts/inter", license: "OFL-1.1", reason: "r" },
          { package: "tslib", license: "0BSD", reason: "r" },
        ],
      },
      /exceptions\[1\] scopes "0BSD" to tslib, but allow already admits "0BSD" for every package, so the exception has no effect\. Remove "0BSD" from allow to scope it, or remove the exception \(ADR 0027\)\./,
    ],
  ])("rejects %s", (_label, raw, message) => {
    expect(() => validatePolicy(raw)).toThrow(message)
  })
})

/**
 * The committed policy itself, as ADR 0027 decides it: a licence beyond ADR
 * 0022 §4's table enters for named packages only, like deny.toml's crate
 * exceptions.
 */
describe("the committed license-policy.json (ADR 0027)", () => {
  // Read inside each test, never while the file is collected, so that a
  // syntax error in either file fails these tests with its message instead of
  // the whole test file. Not validated here: "accepts the committed policy"
  // above reports a malformed policy.
  /** @returns {import("./license-policy.mjs").LicensePolicy} the policy. */
  const readCommitted = () =>
    JSON.parse(
      readFileSync(
        resolve(import.meta.dirname, "../license-policy.json"),
        "utf8"
      )
    )

  // ADR 0022 §4's `[licenses] allow` row. The test below ties this copy to
  // deny.toml, so the ADR, deny.toml and the npm policy cannot drift apart.
  const ADR_0022_TABLE = [
    "MIT",
    "Apache-2.0",
    "ISC",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "Zlib",
    "BSL-1.0",
    "MPL-2.0",
    "Unicode-3.0",
  ]

  /**
   * The licence ids of deny.toml's `[licenses] allow` array. A small reader,
   * not a TOML parser: the admin has no TOML dependency, and this one array
   * of quoted ids is all it needs. Comments go first, so an id or a bracket
   * in a comment is never read. The Admin test job checks out the whole
   * repository, so `../../deny.toml` is there.
   *
   * @returns {string[]} the ids, in file order.
   * @throws {Error} when the table or the array is missing.
   */
  const readDenyTomlAllow = () => {
    const text = readFileSync(
      resolve(import.meta.dirname, "../../deny.toml"),
      "utf8"
    )
      .split("\n")
      .map((line) => line.replace(/#.*$/, ""))
      .join("\n")
    const table = /^\[licenses\][ \t]*$([\s\S]*?)(?=^\[|(?![\s\S]))/m.exec(text)
    if (table === null) {
      throw new Error("deny.toml has no [licenses] table.")
    }
    const array = /^allow\s*=\s*\[([^\]]*)\]/m.exec(table[1])
    if (array === null) {
      throw new Error("deny.toml's [licenses] table has no `allow = [...]`.")
    }
    return [...array[1].matchAll(/"([^"]*)"/g)].map((match) => match[1])
  }

  it("matches ADR 0022 §4's table with deny.toml's allow", () => {
    expect(readDenyTomlAllow()).toEqual(ADR_0022_TABLE)
  })

  it("allows for every package only licences of ADR 0022 §4's table", () => {
    const outside = readCommitted()
      .allow.map((entry) => entry.license)
      .filter((license) => !ADR_0022_TABLE.includes(license))
    expect(outside).toEqual([])
  })

  it("passes each licence beyond the table for its named packages and fails it for any other", () => {
    const committed = readCommitted()
    const result = evaluateLicenses(
      tree({
        // The packages ADR 0027 names, and those added later under its §3
        // rule, at the versions installed today.
        "tslib@2.8.1": "0BSD",
        "isexe@3.1.5": "BlueOak-1.0.0",
        "minimatch@11.0.31": "BlueOak-1.0.0",
        "@isaacs/nonrecursive-glob-match@1.1.14": "BlueOak-1.0.0",
        "@fontsource-variable/inter@5.3.2": "OFL-1.1",
        "@fontsource/roboto@5.3.1": "OFL-1.1",
        "caniuse-lite@1.0.30001819": "CC-BY-4.0",
        // The packages of the editor check's program (ADR 0145 §4).
        "lru-cache@11.5.3": "BlueOak-1.0.0",
        "mdn-data@2.27.1": "CC0-1.0",
        "@csstools/color-helpers@6.1.2": "MIT-0",
        "@csstools/css-syntax-patches-for-csstree@1.1.15": "MIT-0",
        // glob 15 is BlueOak-1.0.0 and already in the installed tree as a
        // development dependency; it must not reach production unreviewed.
        "glob@15.0.20": "BlueOak-1.0.0",
        "some-helper@1.0.0": "0BSD",
        "some-font@1.0.0": "OFL-1.1",
        "some-data@1.0.0": "CC-BY-4.0",
        "some-dedication@1.0.0": "CC0-1.0",
        "some-patch@1.0.0": "MIT-0",
      }),
      committed
    )
    expect(result.violations.map((violation) => violation.id)).toEqual([
      "glob@15.0.20",
      "some-helper@1.0.0",
      "some-font@1.0.0",
      "some-data@1.0.0",
      "some-dedication@1.0.0",
      "some-patch@1.0.0",
    ])
    // ADR 0027's case: a dependency update brings another BlueOak-1.0.0
    // package into production. The advice is the one-line exception PR.
    expect(result.violations[0].problem).toMatch(
      /add an `exceptions` entry for "glob" with the licence it is used under/
    )
    expect(result.violations[0].problem).toMatch(
      /`allow` takes only the licences of ADR 0022 §4's allow-list/
    )
  })
})

/**
 * The `license-checker-rseidelsohn` block of `overrides` (admin/CLAUDE.md,
 * Dependencies). It pins tar, glob and minimatch beneath the development-only
 * checker to releases that fix the `npm audit` advisories of its
 * `@npmcli/arborist` chain. tar 8 drops the Node.js stream API that pacote
 * extracts packages with, and the pins are safe only because the checker
 * reads the installed tree and never installs. So they must stay scoped to
 * the checker. Dependabot never edits `overrides`, and nothing but these
 * tests keeps that rule and the lockfile in step with the block.
 */
describe("the licence checker's overrides (admin/CLAUDE.md)", () => {
  const CHECKER = "license-checker-rseidelsohn"
  const PINNED = ["glob", "minimatch", "tar"]
  const EXACT = /^[0-9]+\.[0-9]+\.[0-9]+$/

  /**
   * @typedef {object} LockEntry
   * @property {string} [version] - the installed version.
   * @property {Record<string, string>} [dependencies] - required packages.
   * @property {Record<string, string>} [optionalDependencies] - optional ones.
   */

  // Read inside each test, like the policy above, so that a syntax error in
  // either file fails these tests with its message instead of the whole file.
  /**
   * @param {string} file - a file of the admin project, such as package.json.
   * @returns {any} its parsed JSON.
   */
  const readAdminJson = (file) =>
    JSON.parse(readFileSync(resolve(import.meta.dirname, "..", file), "utf8"))

  /**
   * Every key path in `overrides` that names one of the pinned packages, at
   * any depth. A key may carry a version range (`tar@7`), so the package
   * name is compared, not the key.
   *
   * @param {Record<string, unknown>} overrides - an `overrides` object.
   * @param {string[]} [prefix] - the keys above it.
   * @returns {string[]} the paths, keys joined with " > ".
   */
  const pinPaths = (overrides, prefix = []) =>
    Object.entries(overrides).flatMap(([key, value]) => [
      ...(PINNED.includes(packageName(key))
        ? [[...prefix, key].join(" > ")]
        : []),
      ...(typeof value === "object" && value !== null
        ? pinPaths(/** @type {Record<string, unknown>} */ (value), [
            ...prefix,
            key,
          ])
        : []),
    ])

  /**
   * The lockfile path of the copy of `name` that the package at `from`
   * loads, found the way Node.js looks a package up: in `from`'s own
   * `node_modules`, then in each enclosing `node_modules` up to the
   * project's.
   *
   * @param {Record<string, LockEntry>} packages - the lockfile's `packages`.
   * @param {string} from - the dependent's path, such as `node_modules/pacote`.
   * @param {string} name - the dependency's name.
   * @returns {string | undefined} the path, or undefined when none is installed.
   */
  const resolveCopy = (packages, from, name) => {
    let base = from
    for (;;) {
      const candidate = `${base === "" ? "" : `${base}/`}node_modules/${name}`
      if (candidate in packages) return candidate
      if (base === "") return undefined
      const cut = base.lastIndexOf("node_modules/")
      base = cut <= 0 ? "" : base.slice(0, cut - 1)
    }
  }

  /**
   * @typedef {object} Edge
   * @property {string} from - the dependent's lockfile path.
   * @property {string} name - the dependency's name.
   * @property {string | undefined} to - the copy it loads.
   * @property {boolean} optional - whether it is an optional dependency.
   */

  /**
   * Every dependency edge of the checker's installed tree: each package the
   * checker loads, directly or through others, with the copy that each of
   * its dependencies resolves to. These are the edges npm applies the
   * checker's `overrides` block to.
   *
   * @param {Record<string, LockEntry>} packages - the lockfile's `packages`.
   * @returns {Edge[]} the edges, breadth first from the checker.
   */
  const checkerEdges = (packages) => {
    const start = `node_modules/${CHECKER}`
    const seen = new Set([start])
    const queue = [start]
    /** @type {Edge[]} */
    const edges = []
    for (let from = queue.shift(); from !== undefined; from = queue.shift()) {
      const entry = packages[from]
      for (const [optional, dependencies] of /** @type {const} */ ([
        [false, entry.dependencies],
        [true, entry.optionalDependencies],
      ])) {
        for (const name of Object.keys(dependencies ?? {})) {
          const to = resolveCopy(packages, from, name)
          edges.push({ from, name, to, optional })
          if (to !== undefined && !seen.has(to)) {
            seen.add(to)
            queue.push(to)
          }
        }
      }
    }
    return edges
  }

  it("pins tar, glob and minimatch only inside the checker's block", () => {
    // A top-level key, or one in another package's block, would hand tar 8 to
    // an installer such as pacote outside the checker.
    const overrides = readAdminJson("package.json").overrides ?? {}
    expect(pinPaths(overrides).sort()).toEqual(
      PINNED.map((name) => `${CHECKER} > ${name}`)
    )
  })

  it("pins each of them to one exact version", () => {
    const block = readAdminJson("package.json").overrides[CHECKER]
    expect(Object.keys(block).sort()).toEqual(PINNED)
    for (const name of PINNED) {
      expect(block[name], name).toMatch(EXACT)
    }
  })

  it("installs the pinned version wherever the checker's tree loads one of them", () => {
    const block = readAdminJson("package.json").overrides[CHECKER]
    /** @type {Record<string, LockEntry>} */
    const packages = readAdminJson("package-lock.json").packages
    expect(packages[`node_modules/${CHECKER}`], CHECKER).toBeDefined()
    const edges = checkerEdges(packages)
    // A required dependency that resolves to no copy means this walk, not
    // the tree, is wrong; optional ones may be absent on this platform.
    expect(
      edges
        .filter((edge) => edge.to === undefined && !edge.optional)
        .map((edge) => `${edge.from} > ${edge.name}`)
    ).toEqual([])
    const pinnedEdges = edges.filter((edge) => PINNED.includes(edge.name))
    // The tree loads each of them (tar from pacote and node-gyp, glob from
    // cacache and @npmcli packages, minimatch from arborist and glob, among
    // others), so a walk that misses one fails here, not silently below.
    expect([...new Set(pinnedEdges.map((edge) => edge.name))].sort()).toEqual(
      PINNED
    )
    for (const edge of pinnedEdges) {
      const installed = edge.to === undefined ? undefined : packages[edge.to]
      expect(installed?.version, `${edge.from} > ${edge.name}`).toBe(
        block[edge.name]
      )
    }
  })
})

describe("runLicenseCheck", () => {
  /** @type {string[]} */
  const dirs = []
  afterEach(() => {
    for (const dir of dirs.splice(0))
      rmSync(dir, { recursive: true, force: true })
  })

  /**
   * @param {object} policy - the policy to write.
   * @returns {string} the path of a temporary policy file.
   */
  const writePolicy = (policy) => {
    const dir = mkdtempSync(join(tmpdir(), "admin-licenses-"))
    dirs.push(dir)
    const path = join(dir, "policy.json")
    writeFileSync(path, JSON.stringify(policy))
    return path
  }

  /**
   * @param {Record<string, string | undefined>} licenses - the fake tree.
   * @param {Record<string, string | undefined>} [editorCheck] - the fake
   *   packages of the editor's check.
   */
  const run = async (licenses, editorCheck = { "a@1.0.0": "MIT" }) => {
    /** @type {string[]} */
    const out = []
    /** @type {string[]} */
    const err = []
    const code = await runLicenseCheck({
      start: "/project",
      policyPath: writePolicy(POLICY),
      readTree: async () => tree(licenses),
      readEditorCheck: async () => tree(editorCheck),
      log: (line) => out.push(line),
      logError: (line) => err.push(line),
    })
    return { code, out, err }
  }

  it("exits 0 and says so when every package passes", async () => {
    const { code, out } = await run({
      "a@1.0.0": "MIT",
      "b@1.0.0": "MPL-2.0",
      "c@1.0.0": "Apache-2.0",
      "@fonts/inter@5.0.0": "OFL-1.1",
    })
    expect(code).toBe(0)
    expect(out).toContain(
      "Admin licenses: all 4 packages pass admin/license-policy.json."
    )
  })

  it("exits 1 and lists every violation, not only the first", async () => {
    const { code, err } = await run({
      "a@1.0.0": "GPL-2.0-only",
      "b@1.0.0": undefined,
    })
    expect(code).toBe(1)
    expect(err[0]).toBe("Admin licenses: 2 of 2 packages fail the policy:")
    expect(err).toHaveLength(3)
  })

  it("warns about unused policy entries without failing", async () => {
    const { code, out } = await run({ "a@1.0.0": "MIT" })
    expect(code).toBe(0)
    expect(
      out.some((line) =>
        line.includes('"MPL-2.0" is allowed but no package uses it')
      )
    ).toBe(true)
  })

  it("judges the packages of the editor's check too, each package once", async () => {
    const { code, err } = await run(
      { "a@1.0.0": "MIT" },
      { "a@1.0.0": "MIT", "dev-only@2.0.0": "GPL-2.0-only" }
    )
    expect(code).toBe(1)
    expect(err[0]).toBe("Admin licenses: 1 of 2 packages fail the policy:")
    expect(err[1]).toContain("dev-only@2.0.0 (GPL-2.0-only)")
  })

  it("fails when the editor's check names no package", async () => {
    const { code, err } = await run({ "a@1.0.0": "MIT" }, {})
    expect(code).toBe(1)
    expect(err[0]).toMatch(/editor's check .* name no package/)
  })

  it("fails when the tree is empty, which means npm ci did not run", async () => {
    const { code, err } = await run({})
    expect(code).toBe(1)
    expect(err[0]).toMatch(/Run `npm ci` in admin\/ first/)
  })
})

describe("parseArgs", () => {
  it("defaults to this admin project", () => {
    const { start, policyPath } = parseArgs([])
    expect(policyPath).toBe(resolve(start, "license-policy.json"))
  })

  it("takes --start and --policy", () => {
    expect(parseArgs(["--start", "/a", "--policy", "/b/p.json"])).toEqual({
      start: "/a",
      policyPath: "/b/p.json",
    })
  })

  it.each([[["--start"]], [["--start", "--policy"]], [["--frobnicate", "x"]]])(
    "rejects %j",
    (argv) => {
      expect(() => parseArgs(argv)).toThrow(/Usage: check-licenses.mjs/)
    }
  )
})
