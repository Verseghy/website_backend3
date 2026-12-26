// @vitest-environment node
/**
 * Tests of `local/mutation-gc-time` (`admin/CLAUDE.md`, "A button that sends a
 * request"), run by Vitest through ESLint's RuleTester with
 * typescript-eslint's parser, the one that the config uses for the admin's
 * sources.
 */
import { RuleTester } from "eslint"
import tseslint from "typescript-eslint"
import { describe, it } from "vitest"

import rule from "./mutation-gc-time.mjs"

// RuleTester uses the test framework's globals when they exist; Vitest's are
// not global in this project, so hand them over explicitly.
RuleTester.describe = describe
RuleTester.it = it
RuleTester.itOnly = it.only

const ruleTester = new RuleTester({
  languageOptions: {
    parser: /** @type {import("eslint").Linter.Parser} */ (tseslint.parser),
    parserOptions: { ecmaFeatures: { jsx: true } },
  },
})

const HOOK = 'import { useMutation } from "@tanstack/react-query";'
const TIME = 'import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time";'

/**
 * A case that the rule reports once.
 *
 * @param {string} code - the code.
 * @param {string} messageId - the message.
 * @returns {{ code: string, errors: { messageId: string }[] }} the case.
 */
function reported(code, messageId) {
  return { code, errors: [{ messageId }] }
}

ruleTester.run("mutation-gc-time", rule, {
  valid: [
    `${HOOK} ${TIME} useMutation({ mutationFn, gcTime: MUTATION_GC_TIME })`,
    `${HOOK} ${TIME} useMutation<boolean, Error>({ ...shared, "gcTime": MUTATION_GC_TIME })`,
    // From beside it, under other names, and imported after the hook's use.
    'import { useMutation as useSend } from "@tanstack/react-query"; import { MUTATION_GC_TIME as TIME } from "./mutation-gc-time"; function A() { useSend({ gcTime: TIME }) }',
    `${HOOK} useMutation({ gcTime: MUTATION_GC_TIME }); ${TIME}`,
    // A query is forgotten with its request.
    'import { useQueries, useQuery } from "@tanstack/react-query"; useQuery({ queryKey, gcTime: 0 }); useQueries({ queries: [{ gcTime: 0 }] }); useQuery({ queryKey })',
    // Types send nothing.
    'import type * as query from "@tanstack/react-query"; import type { useMutation } from "@tanstack/react-query"; type A = ReturnType<typeof useMutation>',
    `${HOOK} type A = ReturnType<typeof useMutation>`,
    'export type { useMutation } from "@tanstack/react-query"; export { type useMutation as B } from "@tanstack/react-query"',
    // Re-exports without the hook.
    'export { useQuery } from "@tanstack/react-query"; export * from "./labels"',
    // Another hook of the same name.
    'import { useMutation } from "./own"; useMutation({ gcTime: 0 })',
  ],
  invalid: [
    reported(`${HOOK} useMutation({ mutationFn })`, "missing"),
    reported(`${HOOK} useMutation()`, "missing"),
    // Options that are not written out in the call.
    reported(`${HOOK} useMutation(options)`, "missing"),
    reported(
      'import { useMutation as useSend } from "@tanstack/react-query"; useSend({ mutationFn })',
      "missing"
    ),
    // The time of a query inside does not count.
    reported(
      `${HOOK} ${TIME} useMutation({ mutationFn: () => read({ gcTime: MUTATION_GC_TIME }) })`,
      "missing"
    ),
    // A later spread can replace it.
    reported(
      `${HOOK} ${TIME} useMutation({ gcTime: MUTATION_GC_TIME, ...options })`,
      "missing"
    ),
    // A computed name may be another one.
    reported(
      `${HOOK} ${TIME} useMutation({ [gcTime]: MUTATION_GC_TIME })`,
      "missing"
    ),
    // Any other time.
    reported(`${HOOK} useMutation({ mutationFn, gcTime: 0 })`, "other"),
    reported(`${HOOK} useMutation({ gcTime: 1_000 })`, "other"),
    reported(
      `${HOOK} ${TIME} useMutation({ gcTime: MUTATION_GC_TIME, gcTime: 0 })`,
      "other"
    ),
    reported(
      `${HOOK} ${TIME} useMutation({ gcTime: MUTATION_GC_TIME * 2 })`,
      "other"
    ),
    // Not the shared one, though it has its name.
    reported(
      `${HOOK} const MUTATION_GC_TIME = 0; useMutation({ gcTime: MUTATION_GC_TIME })`,
      "other"
    ),
    reported(
      `${HOOK} import { MUTATION_GC_TIME } from "./own"; useMutation({ gcTime: MUTATION_GC_TIME })`,
      "other"
    ),
    reported(
      `${HOOK} ${TIME} function A(MUTATION_GC_TIME) { useMutation({ gcTime: MUTATION_GC_TIME }) }`,
      "other"
    ),
    reported(`${HOOK} useMutation({ gcTime: MUTATION_GC_TIME })`, "other"),
    // Uses whose options cannot be read.
    reported(`${HOOK} const send = useMutation`, "hidden"),
    reported(`${HOOK} export { useMutation }`, "hidden"),
    reported(
      'export { useMutation as useSend } from "@tanstack/react-query"',
      "hidden"
    ),
    reported('import * as query from "@tanstack/react-query"', "namespace"),
    reported('export * from "@tanstack/react-query"', "namespace"),
  ],
})
