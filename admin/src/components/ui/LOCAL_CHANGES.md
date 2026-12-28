# Local changes to the shadcn/ui primitives

The files in this directory, plus `src/hooks/use-mobile.ts`, are shadcn/ui
primitives in the `base-vega` style, installed by shadcn CLI 4.22.1 on
2026-10-24 as registry dependencies of the shadcn-admin-kit 2.0.0 block (the
`shadcn-ui/ui` default branch was at commit
`e55b60b1014cccfb9ac62f97e0d20b5b649f4a54` then). They are MIT-licensed; see
`LICENSE` here and the repository's `THIRD_PARTY.md`.

backend3 changed the files below; every other file is byte-for-byte what the
CLI installed. Each change of the table routes a hard-coded English string
through `src/i18n/hu.ts` (ADR 0021 §3, the "No literals" check of §7), using
ra-core's `useTranslate` or `<Translate>`.

| File | Strings now translated |
|---|---|
| `breadcrumb.tsx` | `aria-label` "breadcrumb" (`kit.breadcrumb.label`), screen-reader "More" (`kit.breadcrumb.more`) |
| `dialog.tsx` | both "Close" labels (`ra.action.close`) |
| `pagination.tsx` | `aria-label` "pagination" (`kit.pagination.label`), "Go to previous/next page" (`ra.navigation.previous`, `ra.navigation.next`), the default "Previous"/"Next" texts (`kit.pagination.previous`, `kit.pagination.next`), screen-reader "More pages" (`kit.pagination.more`) |
| `sheet.tsx` | screen-reader "Close" (`ra.action.close`) |
| `sidebar.tsx` | the mobile sheet's title and description (`kit.sidebar.title`, `kit.sidebar.description`), "Toggle Sidebar" on the trigger and the rail (`kit.sidebar.toggle`) |

Some files have a change of behaviour too:

- `sidebar.tsx` leaves a key alone whose default something else has prevented:
  its shortcut, Ctrl+B or Cmd+B, is also the body editor's bold, and one key
  press did both (`src/components/site-rich-text/SiteRichTextInput.test.tsx`).
- `dialog.tsx`: a dialog is never higher than the window, and what does not fit
  scrolls. The kit's `DialogContent` had no greatest height, so the title and
  the buttons of a long dialog stood outside a low window, where nothing
  scrolled. Its children and its close button now stand in an element of their
  own, `data-slot="dialog-scroll"`, which has the padding and the gaps that the
  popup had, and `useDialogScroll()` of `src/components/dialog-scroll/` for its
  `ref` and the popup's `initialFocus`. The popup itself does not scroll: that
  would cut off what a dialog draws outside its own edges, as the in-place
  sign-in does (`src/auth/SessionExpiryDialog.tsx`)
  (`src/components/dialog-scroll/dialog-scroll.browser.test.tsx`).
- `command.tsx`: `CommandDialog`, which no screen uses, takes the padding away
  from that element, not from the popup.
- `popover.tsx`: a popover is never higher than its place in the window and
  scrolls, as the kit's select and menu do (`max-h-(--available-height)`). Its
  popup has `watchScrollArea` of `src/components/dialog-scroll/` as a `ref`,
  so that no list scrolls inside a popup that scrolls
  (`src/resources/pickers.browser.test.tsx`).
