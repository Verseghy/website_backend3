/**
 * ESLint rule `local/no-undoable-writes`: every write is `pessimistic`
 * (`admin/CLAUDE.md`, "One sign-out").
 *
 * ra-core sends an undoable write only when its notification closes, which
 * after a sign-out can be under the next user's session. `undoable` is the
 * default of ra-core's edit, update and delete controllers, and so of the
 * kit's edit page and delete buttons ({@link WRITERS}, as of ra-core 5.15.6
 * and shadcn-admin-kit 2.0.0).
 *
 * The rule reports:
 *
 * - a writer that is rendered or called without the mode, or with a spread
 *   after it that could replace it;
 * - a writer used in any other way (`edit={Edit}`, a re-export), where the
 *   mode cannot be read, and a namespace import or `export *` of ra-core or
 *   the kit, which hides them;
 * - every use of a writer that has no other mode ({@link UNDOABLE_ONLY});
 * - any other `mutationMode`, a variable included, also on the hooks whose
 *   default is `pessimistic` (`useUpdate`, `useDelete`). Those may leave the
 *   mode out.
 *
 * Types write nothing, so type-only imports and exports are allowed.
 *
 * The ESLint config exempts tests and the kit's directory, whose components
 * pass their caller's mode on.
 *
 * @type {import("eslint").Rule.RuleModule}
 */

/** What writes in the `undoable` mode unless told otherwise. */
const WRITERS = new Set([
  // ra-core
  "EditBase",
  "EditController",
  "useBulkDeleteController",
  "useBulkUpdateController",
  "useDeleteController",
  "useDeleteWithConfirmController",
  "useDeleteWithUndoController",
  "useEditController",
  "useUpdateController",
  // the kit
  "BulkDeleteButton",
  "DeleteButton",
  "Edit",
  "EditGuesser",
])

/** The {@link WRITERS} that ignore a `mutationMode`. */
const UNDOABLE_ONLY = new Set(["EditGuesser", "useDeleteWithUndoController"])

/** ra-core, or the kit's index or one of its files. */
const WRITER_SOURCE = /^ra-core$|(?:^|\/)components\/admin(?:\/|$)/

/**
 * Whether an import or export is of types only, as typescript-eslint marks
 * it; ESTree's own types do not know the marks.
 *
 * @param {any} node - an import or export declaration or specifier.
 * @returns {boolean} `true` for `import type`, `export type` and
 *   `{ type X }`.
 */
function isTypeOnly(node) {
  return node.importKind === "type" || node.exportKind === "type"
}

/**
 * Whether the value of a `mutationMode` is the text `pessimistic`.
 *
 * @param {any} value - the value node of a JSX attribute or a property.
 * @returns {boolean} `false` for anything that is not written out.
 */
function isPessimistic(value) {
  const node =
    value?.type === "JSXExpressionContainer" ? value.expression : value
  return node?.type === "Literal" && node.value === "pessimistic"
}

/**
 * The name of a JSX attribute or an object's property.
 *
 * @param {any} member - the attribute, property or spread.
 * @returns {unknown} the name; `undefined` for a spread or a computed name.
 */
function memberName(member) {
  if (member.type === "JSXAttribute") {
    return member.name.name
  }
  return member.type === "Property" && !member.computed
    ? (member.key.name ?? member.key.value)
    : undefined
}

/**
 * Whether a writer gets a `mutationMode` that nothing after it replaces. Its
 * value is checked on its own.
 *
 * @param {readonly any[]} members - the JSX attributes, or the properties of
 *   the call's argument, in order.
 * @returns {boolean} `true` when the last `mutationMode` follows every
 *   spread.
 */
function setsMode(members) {
  const last = members.findLastIndex(
    (member) =>
      memberName(member) === "mutationMode" || /Spread/.test(member.type)
  )
  return last !== -1 && memberName(members[last]) === "mutationMode"
}

/** @type {import("eslint").Rule.RuleModule} */
const rule = {
  meta: {
    type: "problem",
    docs: {
      description:
        'Allow only pessimistic writes (admin/CLAUDE.md, "One sign-out")',
    },
    schema: [],
    messages: {
      missing:
        '"{{name}}" writes in the undoable mode by default, which can send the write under the next user\'s session; set mutationMode to "pessimistic", after any spread (admin/CLAUDE.md, "One sign-out").',
      hidden:
        '"{{name}}" writes in the undoable mode by default, and here its mode cannot be checked; render or call it directly with mutationMode "pessimistic" (admin/CLAUDE.md, "One sign-out").',
      undoableOnly:
        '"{{name}}" can only write in the undoable mode, which can send the write under the next user\'s session; use ResourceEdit or CanAccessDeleteButton, or a controller that takes a mutationMode (admin/CLAUDE.md, "One sign-out").',
      namespace:
        'A namespace import or a re-export of all of "{{source}}" hides which writes it makes; name the members you need.',
      mode: 'mutationMode must be the text "pessimistic": any other mode reports a write before the server has answered (admin/CLAUDE.md, "One sign-out").',
    },
  },
  create(context) {
    /**
     * Checks one use of a writer.
     *
     * @param {any} identifier - the identifier that names it.
     * @param {string} name - its exported name.
     */
    function checkUse(identifier, name) {
      const { parent } = identifier
      // A type, or the end of an element whose start is checked.
      if (
        parent.type === "TSTypeQuery" ||
        parent.type === "JSXClosingElement"
      ) {
        return
      }
      if (UNDOABLE_ONLY.has(name)) {
        context.report({
          node: identifier,
          messageId: "undoableOnly",
          data: { name },
        })
        return
      }
      let members
      if (parent.type === "JSXOpeningElement") {
        members = parent.attributes
      } else if (
        parent.type === "CallExpression" &&
        parent.callee === identifier
      ) {
        members = parent.arguments[0]?.properties ?? []
      }
      if (members === undefined) {
        context.report({
          node: identifier,
          messageId: "hidden",
          data: { name },
        })
      } else if (!setsMode(members)) {
        context.report({
          node: identifier,
          messageId: "missing",
          data: { name },
        })
      }
    }

    /**
     * Checks the value of a `mutationMode`.
     *
     * @param {any} node - a JSX attribute or an object's property.
     */
    function checkMode(node) {
      if (memberName(node) === "mutationMode" && !isPessimistic(node.value)) {
        context.report({ node, messageId: "mode" })
      }
    }

    return {
      ImportDeclaration(node) {
        const source = String(node.source.value)
        if (!WRITER_SOURCE.test(source) || isTypeOnly(node)) {
          return
        }
        for (const specifier of node.specifiers) {
          if (specifier.type === "ImportNamespaceSpecifier") {
            context.report({
              node: specifier,
              messageId: "namespace",
              data: { source },
            })
          }
          const name = /** @type {any} */ (specifier).imported?.name
          if (!WRITERS.has(name)) {
            continue
          }
          for (const variable of context.sourceCode.getDeclaredVariables(
            specifier
          )) {
            for (const reference of variable.references) {
              checkUse(reference.identifier, name)
            }
          }
        }
      },
      // `export { Edit } from`: an importer of this file is not checked.
      ExportNamedDeclaration(node) {
        if (
          !WRITER_SOURCE.test(String(node.source?.value)) ||
          isTypeOnly(node)
        ) {
          return
        }
        for (const specifier of node.specifiers) {
          const name = /** @type {any} */ (specifier.local).name
          if (WRITERS.has(name) && !isTypeOnly(specifier)) {
            checkUse(specifier.local, name)
          }
        }
      },
      ExportAllDeclaration(node) {
        const source = String(node.source.value)
        if (WRITER_SOURCE.test(source) && !isTypeOnly(node)) {
          context.report({ node, messageId: "namespace", data: { source } })
        }
      },
      JSXAttribute: checkMode,
      "ObjectExpression > Property": checkMode,
    }
  },
}

export default rule
