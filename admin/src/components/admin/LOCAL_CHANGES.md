# Local changes to shadcn-admin-kit

The files in this directory, plus `src/lib/utils.ts`, `src/lib/field.type.ts`
and `src/lib/i18nProvider.ts`, are copied from the shadcn-admin-kit registry,
version 2.0.0 (`https://marmelab.com/shadcn-admin-kit/r/v2.0.0/admin.json`,
built from tag v2.0.0, commit `11983abe4afc60a3904991820526aafe4d0588d3`), by
shadcn CLI 4.22.1. They are MIT-licensed; see `LICENSE` here and the
repository's `THIRD_PARTY.md`.

Copy-and-own is the kit's model (ADR 0012 §4). backend3 changed the files
below; every other file is byte-for-byte what the CLI installed. A kit update
re-adds the block and re-applies these changes.

| File | Change | Why |
|---|---|---|
| `app-sidebar.tsx` | The brand reads `app.title` instead of the hard-coded "Acme Inc."; the logo link, the dashboard link and the dashboard item's active match go through `useBasename()` | ADR 0021 §3; ra-core's `LinkBase` adds no basename, so `to="/"` left `/admin` (ADR 0004 §3, `src/router.tsx`) |
| `authentication.tsx` | The sign-in link goes through `useBasename()` | same basename reason |
| `list.tsx`, `create.tsx`, `edit.tsx`, `show.tsx` | The breadcrumb's dashboard link goes through `useBasename()`; the English children of `<Translate>` are removed | basename reason; every key exists in `hu.ts`, so the English fallback text is dead and would break the "No literals" check (ADR 0021 §7) |
| `list.tsx`, `edit.tsx`, `show.tsx`, `bulk-actions-toolbar.tsx` | The default page actions and bulk actions render backend3's access wrappers of `src/auth/access-buttons.tsx` instead of the kit's buttons: `CanAccessCreateButton` in the list's actions and its empty page, where `ResourceAccessGate` also hides the invitation to create one; `CanAccessDeleteButton` on the edit page; `CanAccessEditButton` on the show page; `CanAccessBulkDeleteButton` in `BulkActionsToolbarChildren` | ADR 0007 §7: no kit button asks `canAccess`, so a page would offer an action that the server answers `403`; the wrappers render a button only when the access map of `/auth/me` (and a record-level rule, for a record) allows it. The lint rule `local/no-ungated-buttons` fails an import of the kit's four buttons anywhere but the wrappers' module, so a kit update that brings them back fails `npm run lint` |
| `autocomplete-input.tsx` | The search placeholder uses `ra.action.search`; the empty-result text uses `kit.autocomplete.no_match` | ADR 0021 §3 |
| `breadcrumb.tsx` | The drawer trigger's `aria-label` uses `kit.breadcrumb.show_path`; the English children of `<Translate>` are removed | ADR 0021 §3 |
| `bulk-actions-toolbar.tsx`, `cancel-button.tsx`, `list-pagination.tsx`, `user-menu.tsx` | The English children of `<Translate>` are removed | ADR 0021 §7 |
| `columns-button.tsx` | The clear button's `aria-label` uses `ra.action.clear_input_value`; "Reset" uses `ra.action.reset` | ADR 0021 §3 |
| `data-table.tsx` | "No results found." uses `kit.data_table.empty` | ADR 0021 §3 |
| `data-table.tsx`, `bulk-actions-toolbar.tsx` | The checkboxes of the header and the rows have an `aria-label`, `ra.action.select_all` and `ra.action.select_row`, and so has the button that clears the selection, `ra.action.unselect` | The kit gives the three no name, so a screen reader would announce them without one |
| `delete-button.tsx` | A new optional `mutationMode` prop; the button calls `useDeleteController`, which takes it, instead of `useDeleteWithUndoController` | The kit's button could only delete in the `undoable` mode, whose request can go out under the next user's session (`admin/CLAUDE.md`, "One sign-out"). `CanAccessDeleteButton` passes `pessimistic`, so `npm run typecheck` fails on a kit update that drops the prop |
| `filter-form.tsx` | `FilterForm` renders backend3's `src/resources/ListFilterForm.tsx` instead of ra-core's `FilterLiveForm`, which it wraps | `FilterLiveForm` can send the value of a removed filter again, lead back to a list that was just left, or undo a click on the list and be undone by one. `src/resources/ResourceList.test.tsx` covers it |
| `form.tsx` | `useFormField` reads the field's error from `formState.errors` instead of calling `getFieldState(name, formState)` | `getFieldState` also reads `validatingFields`, after which react-hook-form 7.91 reports each validation to the whole form. ra-core 5.15 gives every input an async validator, and a filter form is reset as it opens, so the input registered again, and reported, while it rendered: React logged "Cannot update a component while rendering a different component", which fails the unit tests (`src/test/setup.ts`). `LabelList.test.tsx` covers it |
| `notification.tsx` | The close button of a notification uses `ra.action.close`, and the region of the notifications `kit.notification.label` | ADR 0021 §3: sonner's own names for both are English |
| `bulk-actions-toolbar.tsx`, `notification.tsx` | The toolbar's card passes `useClearedBar()` of `src/components/notification-clearance/` as its `ref`, and the `Toaster` takes its `offset` and `mobileOffset` from `useNoticeOffsets()` of the same module: while the toolbar is shown, the notices at the bottom stand that far above it | Both are at the bottom centre, and sonner draws its notices over every other element and keeps one open while the pointer is on it, so a notice would stand over the toolbar's buttons for as long as it is open. With the offsets, every list with tick boxes keeps its toolbar in reach without a change of its own; while no toolbar is shown, the offsets are sonner's own |
| `search-input.tsx` | The input has an `aria-label`, `ra.action.search` | The kit gives the input only a placeholder, which is not a label |
| `search-input.tsx` | The input always keeps the space of its clear button, unless `disableClearable` is set | The kit added the space with the first character, which moved the filter buttons beside the box by 32 px |
| `theme-mode-toggle.tsx` | The screen-reader label and the three choices use `ra.action.toggle_theme` and `kit.theme.*` | ADR 0021 §3 |
| `error.tsx` | A chunk-load error shows the update prompt (`src/update-prompt/`) instead of the generic error; the development-only block of links to the kit's documentation, StackOverflow and the paid Enterprise Edition is removed | ADR 0004 §5; the links are untranslated vendor help that editors never need |
| `login-page.tsx` | The demo side panel (the "Acme Inc" logo, the testimonial) and the demo credentials hint are removed; the heading, labels and button use `ra.auth.*` | ADR 0021 §3. backend3 no longer renders this page: `src/App.tsx` passes its own Hungarian sign-in screen (`src/auth/SignInPage.tsx`, ADR 0006 §4) as `loginPage`. The file stays because `admin.tsx` imports it as the default |
| `ready.tsx` | The text uses `kit.ready.*`; the links to the kit's documentation, demo and repository are removed | ADR 0021 §3 |
| `layout.tsx` | The column element is a `<div>` instead of `<main>`; `<main>` now wraps only the page content (with the error boundary), and a new optional `footer` prop renders after it. A new optional `userMenu` prop replaces the header's `<UserMenu />` (the default), and `null` renders none | A `<footer>` inside `<main>` is a generic element, not the contentinfo landmark (HTML-AAM), so backend3's page footer (`src/layout/AppFooter.tsx`, with the AGPL-3.0 §13 source link, ADR 0012 §4) needs a place outside `<main>`. The user menu goes through the slot because its „Kijelentkezés” must end the session on the server (ADR 0006 §2): the kit's `UserMenu` calls `logout()` with no arguments, the call ra-core also makes by itself, so `src/layout/AppLayout.tsx` passes backend3's own `src/layout/AppUserMenu.tsx` instead, and the kit's `user-menu.tsx` stays unchanged |

Configuration, not code, also matters: `src/App.tsx` passes
`disableTelemetry` to `<Admin>`, because `admin.tsx` otherwise loads a
tracking image from marmelab's server in production builds, which the admin
CSP (`img-src 'self'`, ADR 0023 §6) forbids.
