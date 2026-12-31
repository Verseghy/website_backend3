// ESLint configuration of the admin (`npm run lint`, the `Admin lint` CI job,
// ADR 0022 §3). It starts from the shadcn Vite template's config and adds
// backend3's rules.
import js from "@eslint/js"
import globals from "globals"
import reactHooks from "eslint-plugin-react-hooks"
import reactRefresh from "eslint-plugin-react-refresh"
import tseslint from "typescript-eslint"
import { defineConfig, globalIgnores } from "eslint/config"

import mutationGcTime from "./eslint-rules/mutation-gc-time.mjs"
import noUiLiterals from "./eslint-rules/no-ui-literals.mjs"
import noUndoableWrites from "./eslint-rules/no-undoable-writes.mjs"
import noUngatedButtons from "./eslint-rules/no-ungated-buttons.mjs"

// backend3's own rules, under one plugin object: flat config refuses one
// plugin name bound to two different objects for the same file.
const local = {
  rules: {
    "mutation-gc-time": mutationGcTime,
    "no-ui-literals": noUiLiterals,
    "no-undoable-writes": noUndoableWrites,
    "no-ungated-buttons": noUngatedButtons,
  },
}

export default defineConfig([
  globalIgnores([
    "dist",
    "dist-ssr",
    "coverage",
    "playwright-report",
    "test-results",
    // ts-rs output: generated, committed and never edited (ADR 0005).
    "src/bindings",
  ]),
  {
    files: ["**/*.{ts,tsx}"],
    extends: [
      js.configs.recommended,
      tseslint.configs.recommended,
      reactHooks.configs.flat.recommended,
      reactRefresh.configs.vite,
    ],
    languageOptions: {
      globals: globals.browser,
    },
    rules: {
      "react-refresh/only-export-components": "off",
    },
  },
  {
    // Vendored code copied by the shadcn CLI (shadcn-admin-kit and shadcn/ui,
    // listed in THIRD_PARTY.md). It is linted with the rule set upstream lints
    // it with (shadcn-admin-kit v2.0.0 eslint.config.js: react-hooks 5's two
    // classic rules and `_`-prefixed unused names) instead of being rewritten,
    // so a kit re-sync stays a reviewable diff. Upstream code uses `any`
    // deliberately. The "No literals" rule below still applies to it
    // (ADR 0021 §3: kit strings are translated in place).
    files: [
      "src/components/admin/**/*.{ts,tsx}",
      "src/components/ui/**/*.{ts,tsx}",
      "src/hooks/use-mobile.ts",
      "src/lib/utils.ts",
      "src/lib/field.type.ts",
      "src/lib/i18nProvider.ts",
    ],
    linterOptions: { reportUnusedDisableDirectives: "off" },
    rules: {
      "@typescript-eslint/no-explicit-any": "off",
      "@typescript-eslint/no-unused-vars": [
        "error",
        {
          varsIgnorePattern: "^_",
          argsIgnorePattern: "^_",
          ignoreRestSiblings: true,
        },
      ],
      "react-hooks/immutability": "off",
      "react-hooks/refs": "off",
      "react-hooks/set-state-in-effect": "off",
      "react-hooks/use-memo": "off",
      "react-hooks/incompatible-library": "off",
      "react-hooks/preserve-manual-memoization": "off",
      "react-hooks/purity": "off",
      "react-hooks/static-components": "off",
    },
  },
  {
    // Node-side files: configs, the licence check, the lint rule, E2E tests.
    files: [
      "*.{js,ts}",
      "scripts/**/*.mjs",
      "eslint-rules/**/*.mjs",
      "e2e/**/*.ts",
    ],
    extends: [js.configs.recommended],
    languageOptions: {
      globals: globals.node,
    },
  },
  {
    // The editor's round trip over the stored bodies: a Node.js program that
    // runs the editor's modules, so it has the globals of both. The rules are
    // those of the TypeScript above.
    files: ["scripts/editor-corpus/**/*.ts"],
    languageOptions: {
      globals: { ...globals.node, ...globals.browser },
    },
  },
  {
    // The development-only clipboard recorder (src/recorder/) is reached
    // only through the dynamic import that main.tsx guards with
    // __CLIPBOARD_RECORDER__, which the image build drops (admin/CLAUDE.md).
    // A static import from any other application module would ship its code
    // in every build. Tests may import it; vite.config.ts is not under src/.
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/main.tsx", "src/recorder/**", "src/**/*.test.{ts,tsx}"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          patterns: [
            {
              group: [
                "@/recorder",
                "@/recorder/*",
                "**/recorder",
                "**/recorder/*",
              ],
              message:
                "src/recorder/ is development-only: only main.tsx may load it, through its guarded dynamic import.",
            },
          ],
        },
      ],
    },
  },
  {
    // The image build type-checks a copy of admin/ alone (Containerfile),
    // and `npm run typecheck` in a full checkout does not see the
    // difference: a test that imports one of the repository's fixtures
    // passes every check of a PR and breaks the image. A test reads such a
    // file when it runs, with readFileSync or import.meta.glob.
    files: ["src/**/*.test.{ts,tsx}"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          patterns: [
            {
              group: ["**/tests/**"],
              message:
                "The image build has no tests/ beside admin/: read the file when the test runs (readFileSync or import.meta.glob).",
            },
          ],
        },
      ],
    },
  },
  {
    // ADR 0021 §7 "No literals": every UI string comes from src/i18n/hu.ts.
    files: ["src/**/*.tsx"],
    ignores: ["src/i18n/**", "src/**/*.test.tsx", "src/test/**"],
    plugins: { local },
    rules: {
      "local/no-ui-literals": "error",
    },
  },
  {
    // ADR 0007 §7: no kit button asks canAccess, so the create, edit,
    // delete and bulk-delete buttons come from the access wrappers of
    // src/auth/access-buttons.tsx, the only module that may import the
    // kit's own. The kit's pages are checked too (LOCAL_CHANGES.md), so a
    // kit update that brings the ungated buttons back fails here. Tests may
    // render the kit's buttons.
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/auth/access-buttons.tsx", "src/**/*.test.{ts,tsx}"],
    plugins: { local },
    rules: {
      "local/no-ungated-buttons": "error",
    },
  },
  {
    // admin/CLAUDE.md, "One sign-out": an undoable write could be sent under
    // the next user's session. The kit's components pass their caller's
    // mode on, so the rule checks the callers.
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/components/admin/**", "src/**/*.test.{ts,tsx}"],
    plugins: { local },
    rules: {
      "local/no-undoable-writes": "error",
    },
  },
  {
    // admin/CLAUDE.md, "A button that sends a request": react-query looks
    // after a request without an answer again and again without a pause when
    // its gcTime is 0, and keeps the answer for five minutes without one.
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/**/*.test.{ts,tsx}"],
    plugins: { local },
    rules: {
      "local/mutation-gc-time": "error",
    },
  },
  {
    // admin/CLAUDE.md, "An answer from before a write": the rule lives in the
    // one client that src/data-provider/admin-query-client.ts makes. A plain
    // QueryClient does not keep it, and neither does a write that puts its
    // answer into the cache while an older read is on its way, nor ra-core's
    // way to read the own account again, which may share an older request. A
    // syntax rule sees each only as the admin writes it: the call as a member
    // of the client, and `refetch` taken out of the hook's answer at once.
    // Tests may fill a cache by hand.
    files: ["src/**/*.{ts,tsx}"],
    ignores: [
      "src/data-provider/admin-query-client.ts",
      "src/auth/use-own-identity.ts",
      "src/test/**",
      "src/**/*.test.{ts,tsx}",
    ],
    rules: {
      "no-restricted-syntax": [
        "error",
        {
          selector:
            "CallExpression[callee.property.name=/^setQuer(y|ies)Data$/]",
          message:
            "Use replaceCached of src/data-provider/admin-query-client.ts, which also gives up the read that would put the old data back.",
        },
        {
          selector: "NewExpression[callee.name='QueryClient']",
          message:
            "Use createAdminQueryClient of src/data-provider/admin-query-client.ts: a plain QueryClient keeps an answer that was asked before a write.",
        },
        {
          selector:
            "VariableDeclarator[init.callee.name='useGetIdentity'] > ObjectPattern > Property[key.name='refetch']",
          message:
            "Use readAgain of useOwnIdentity (src/auth/use-own-identity.ts): ra-core's refetch may share a request that was sent before the write.",
        },
      ],
    },
  },
  {
    // admin/CLAUDE.md, "The admin gate": every E2E file takes `test` from
    // e2e/fixtures.ts, whose fixtures remove the request handlers before the
    // context closes; Playwright's own `test` would leave a handler in flight
    // to fail a passed test. Types and `expect` may still come from there.
    // Playwright's `test` is also the default export of both packages
    // (@playwright/test re-exports playwright/test), so the default import
    // and the path of the package behind it are refused as well.
    files: ["e2e/**/*.ts"],
    ignores: ["e2e/fixtures.ts"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          paths: ["@playwright/test", "playwright/test"].map((name) => ({
            name,
            importNames: ["test", "default"],
            message:
              "Import `test` (or `unguardedTest`) from ./fixtures.ts, which removes request handlers before the context closes.",
          })),
        },
      ],
    },
  },
  {
    // admin/CLAUDE.md, "The admin gate": an E2E test finds the notices
    // (sonner's toasts) through e2e/sonner-notices.ts, reads one by closing it
    // with its closeNotice, and undoes a delete with its undoDelete, which
    // reach „Bezárás” and „Visszavonás” with the keyboard. A pointer click
    // on „Bezárás” waited, in CI, until the test's time ran out for a button
    // that moved under the pointer (that module's documentation says why). So,
    // anywhere else under e2e/:
    // - sonner's selector is refused, in a string or a template literal;
    // - so is a getByText whose literal (a string, a template or a regular
    //   expression) holds the text of a delete's, a restore's or a permanent
    //   delete's notice: it leaves the notice open, where it answers for the
    //   next one of the same text;
    // - so is a click (click, dblclick, tap) whose own chain names
    //   „Visszavonás” in a literal;
    // - and so is one whose own chain names
    //   „Bezárás” in a literal, such as
    //   noticeWith(page, text).getByRole("button", { name: "Bezárás" }).click(),
    //   unless the chain goes through a dialog: a locator named `dialog` or
    //   getByRole("dialog"), whose „Bezárás” holds still (media, reset-link,
    //   temporary-password).
    // A syntax rule sees one expression only, so a click on a locator that an
    // earlier statement found (const close = ...; await close.click()), or
    // whose name comes from a constant, passes it; review keeps those out.
    files: ["e2e/**/*.ts"],
    ignores: ["e2e/sonner-notices.ts"],
    rules: {
      "no-restricted-syntax": [
        "error",
        ...[
          "Literal[value=/data-sonner-toast/]",
          "TemplateElement[value.raw=/data-sonner-toast/]",
          // `raw`, as only that holds the text of a regular expression, whose
          // dot has a backslash before it.
          ...["Literal[raw=", "TemplateElement[value.raw="].map(
            (text) =>
              `CallExpression[callee.property.name='getByText']:has(${text}/lomtárba került|([Vv]isszaállítva|[Vv]églegesen törölve)\\\\*[.:]/])`
          ),
          "CallExpression[callee.property.name=/^(click|dblclick|tap)$/]:has(Literal[raw=/Visszavonás/])",
          "CallExpression[callee.property.name=/^(click|dblclick|tap)$/]:has(Literal[raw=/Bezárás/]):not(:has(Identifier[name='dialog'])):not(:has(Literal[value='dialog']))",
        ].map((selector) => ({
          selector,
          message:
            "Find a notice with notices or noticeWith of ./sonner-notices.ts, read it by closing it with closeNotice or closeShownNotice there, and undo a delete with undoDelete or undoShownDelete, never with a pointer click on a notice's „Bezárás” or „Visszavonás”; a dialog's „Bezárás” is clicked through a locator named dialog or getByRole(\"dialog\").",
        })),
      ],
    },
  },
])
