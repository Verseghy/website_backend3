/**
 * ESLint rule `local/mutation-gc-time`: every `useMutation` of react-query has
 * `gcTime: MUTATION_GC_TIME` (`admin/CLAUDE.md`, "A button that sends a
 * request"; `src/resources/mutation-gc-time.ts`).
 *
 * `gcTime` says how long react-query keeps a request that nothing on the page
 * follows any more. With 0 it looks after one without an answer again and
 * again without a pause, and without a `gcTime` it keeps the answer for five
 * minutes after its screen is gone.
 *
 * The rule reports:
 *
 * - a call whose options, written out in the call, lack the shared time, or
 *   have a spread after it that could replace it;
 * - a call with any other `gcTime`, a number of the same length included;
 * - a use of the hook in any other way (`const send = useMutation`, a
 *   re-export), where the options cannot be read, and a namespace import or
 *   `export *` of react-query, which hides it.
 *
 * A query's `gcTime` is another matter, and the rule leaves it alone: a query
 * that nothing shows is forgotten with its request, so 0 is right for one whose
 * answer must not be kept (`media/MediaReferences.tsx`). So are ra-core's own
 * hooks (`useCreate`, `useUpdate`), which call `useMutation` in a file of
 * theirs.
 *
 * Types send nothing, so type-only imports and exports are allowed. The ESLint
 * config exempts tests.
 *
 * @type {import("eslint").Rule.RuleModule}
 */

/** The package of the hook. */
const REACT_QUERY = "@tanstack/react-query"

/** The hook that sends a request which changes something. */
const HOOK = "useMutation"

/** The shared time, and the module that exports it. */
const SHARED_TIME = "MUTATION_GC_TIME"
const SHARED_TIME_SOURCE = /(?:^|\/)mutation-gc-time$/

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
 * Whether a member of an object literal is its `gcTime`.
 *
 * @param {any} member - the property or spread.
 * @returns {boolean} `false` for a spread or a computed name.
 */
function isGcTime(member) {
  return (
    member.type === "Property" &&
    !member.computed &&
    (member.key.name ?? member.key.value) === "gcTime"
  )
}

/** @type {import("eslint").Rule.RuleModule} */
const rule = {
  meta: {
    type: "problem",
    docs: {
      description:
        'Allow only mutations with the shared gcTime (admin/CLAUDE.md, "A button that sends a request")',
    },
    schema: [],
    messages: {
      missing:
        "Set gcTime to MUTATION_GC_TIME in the options of this useMutation, after any spread: without it react-query keeps the answer for five minutes after its screen is gone (src/resources/mutation-gc-time.ts).",
      other:
        "The gcTime of a useMutation must be MUTATION_GC_TIME of src/resources/mutation-gc-time.ts: with 0 react-query looks after a request without an answer again and again without a pause.",
      hidden:
        "Here the options of useMutation cannot be checked; call it directly, with gcTime: MUTATION_GC_TIME (src/resources/mutation-gc-time.ts).",
      namespace:
        "A namespace import or a re-export of all of react-query hides its useMutation; name the members you need.",
    },
  },
  create(context) {
    /**
     * Whether a value is the shared time, by where its name comes from.
     *
     * @param {any} value - the value node of a `gcTime`.
     * @returns {boolean} `false` for anything but the imported constant.
     */
    function isSharedTime(value) {
      const definition = context.sourceCode
        .getScope(value)
        .references.find(({ identifier }) => identifier === value)
        ?.resolved?.defs.at(0)
      if (definition?.type !== "ImportBinding") {
        return false
      }
      const { node, parent } = /** @type {any} */ (definition)
      return (
        node.imported?.name === SHARED_TIME &&
        SHARED_TIME_SOURCE.test(String(parent.source.value))
      )
    }

    /**
     * Checks one use of the hook.
     *
     * @param {any} identifier - the identifier that names it.
     */
    function checkUse(identifier) {
      const { parent } = identifier
      if (parent.type === "TSTypeQuery") {
        return
      }
      if (parent.type !== "CallExpression" || parent.callee !== identifier) {
        context.report({ node: identifier, messageId: "hidden" })
        return
      }
      const [options] = parent.arguments
      const members =
        options?.type === "ObjectExpression" ? options.properties : []
      // What stands last wins, a spread included.
      const last = members.findLast(
        (/** @type {any} */ member) =>
          isGcTime(member) || member.type === "SpreadElement"
      )
      if (last === undefined || !isGcTime(last)) {
        context.report({ node: identifier, messageId: "missing" })
      } else if (!isSharedTime(last.value)) {
        context.report({ node: last, messageId: "other" })
      }
    }

    return {
      ImportDeclaration(node) {
        if (node.source.value !== REACT_QUERY || isTypeOnly(node)) {
          return
        }
        for (const specifier of node.specifiers) {
          if (specifier.type === "ImportNamespaceSpecifier") {
            context.report({ node: specifier, messageId: "namespace" })
          }
          const { imported } = /** @type {any} */ (specifier)
          if (imported?.name !== HOOK || isTypeOnly(specifier)) {
            continue
          }
          for (const variable of context.sourceCode.getDeclaredVariables(
            specifier
          )) {
            for (const { identifier } of variable.references) {
              checkUse(identifier)
            }
          }
        }
      },
      // `export { useMutation } from`: an importer of this file is not checked.
      ExportNamedDeclaration(node) {
        if (node.source?.value !== REACT_QUERY || isTypeOnly(node)) {
          return
        }
        for (const specifier of node.specifiers) {
          const { local } = /** @type {any} */ (specifier)
          if (local.name === HOOK && !isTypeOnly(specifier)) {
            context.report({ node: specifier, messageId: "hidden" })
          }
        }
      },
      ExportAllDeclaration(node) {
        if (node.source.value === REACT_QUERY && !isTypeOnly(node)) {
          context.report({ node, messageId: "namespace" })
        }
      },
    }
  },
}

export default rule
