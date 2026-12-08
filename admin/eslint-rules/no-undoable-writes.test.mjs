// @vitest-environment node
/**
 * Tests of `local/no-undoable-writes` (`admin/CLAUDE.md`, "One sign-out"),
 * run by Vitest through ESLint's RuleTester with typescript-eslint's parser,
 * the one that the config uses for the admin's sources.
 */
import { RuleTester } from "eslint"
import tseslint from "typescript-eslint"
import { describe, it } from "vitest"

import rule from "./no-undoable-writes.mjs"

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

const KIT = 'import { Edit } from "@/components/admin";'
const CORE = 'import { useDeleteController } from "ra-core";'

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

ruleTester.run("no-undoable-writes", rule, {
  valid: [
    `${KIT} const a = <Edit {...props} mutationMode="pessimistic">x</Edit>`,
    `${KIT} const a = <Edit mutationMode={"pessimistic"} />`,
    `${CORE} useDeleteController({ ...props, mutationMode: "pessimistic" })`,
    // Types write nothing.
    `${KIT} type A = React.ComponentProps<typeof Edit>`,
    'import type { EditBase } from "ra-core"; type A = typeof EditBase',
    'export type { EditBase } from "ra-core"; export { type Edit } from "@/components/admin"',
    'import type * as core from "ra-core"; export type * from "ra-core"',
    // A re-export of something that is no writer.
    'export { useUpdate } from "ra-core"; export * from "./labels"',
    'type A = Omit<EditProps, "mutationMode">',
    // Their default is pessimistic.
    'import { CreateBase, useUpdate } from "ra-core"; const a = <CreateBase />; useUpdate("labels")',
    // Reading a mode sets none.
    "const { mutationMode } = props",
    // A component of the same name that is not a writer.
    'import { Edit } from "lucide-react"; const a = <Edit />',
    "function Edit() {} const a = <Edit />",
  ],
  invalid: [
    // Each default, from each source.
    reported(`${KIT} const a = <Edit />`, "missing"),
    reported(
      'import { DeleteButton } from "@/components/admin/delete-button"; const a = <DeleteButton />',
      "missing"
    ),
    reported(
      'import { BulkDeleteButton as B } from "../components/admin"; const a = <B />',
      "missing"
    ),
    reported(
      'import { EditBase } from "ra-core"; const a = <EditBase id={1} />',
      "missing"
    ),
    reported(`${CORE} useDeleteController({ record })`, "missing"),
    reported(`${CORE} useDeleteController()`, "missing"),
    reported(`${CORE} useDeleteController(props)`, "missing"),
    // A later spread can replace the mode.
    reported(
      `${KIT} const a = <Edit mutationMode="pessimistic" {...props} />`,
      "missing"
    ),
    reported(
      `${CORE} useDeleteController({ mutationMode: "pessimistic", ...props })`,
      "missing"
    ),
    // Uses whose mode cannot be read.
    reported(`${KIT} const a = <Resource edit={Edit} />`, "hidden"),
    reported(`${KIT} export { Edit }`, "hidden"),
    reported('export { Edit as Page } from "@/components/admin"', "hidden"),
    reported('import * as core from "ra-core"', "namespace"),
    reported('export * from "@/components/admin"', "namespace"),
    // Writers that ignore the mode.
    reported(
      'import { EditGuesser } from "@/components/admin"; const a = <EditGuesser mutationMode="pessimistic" />',
      "undoableOnly"
    ),
    reported(
      'import { useDeleteWithUndoController } from "ra-core"; useDeleteWithUndoController({ mutationMode: "pessimistic" })',
      "undoableOnly"
    ),
    // Any other mode, whoever gets it.
    reported(`${KIT} const a = <Edit mutationMode="undoable" />`, "mode"),
    reported(`${KIT} const a = <Edit mutationMode={mode} />`, "mode"),
    reported(
      'import { useUpdate } from "ra-core"; useUpdate("labels", {}, { mutationMode: "optimistic" })',
      "mode"
    ),
    reported(
      'const a = <CanAccessDeleteButton mutationOptions={{ "mutationMode": "undoable" }} />',
      "mode"
    ),
    reported("save({ mutationMode })", "mode"),
  ],
})
