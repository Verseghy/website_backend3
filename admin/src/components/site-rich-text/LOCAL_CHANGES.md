# Local changes to shadcn-admin-kit's rich-text input

The body editor of this directory (editor.md §4.5, parity POS-C02) is a fork
of shadcn-admin-kit's `src/components/rich-text-input/` block at version
2.0.0, built from tag v2.0.0, commit
`11983abe4afc60a3904991820526aafe4d0588d3`, the version of the kit that the
admin installs (`../admin/LOCAL_CHANGES.md`). That directory is the same,
byte for byte, at commit `c1503ddeb3df26e913e8014e5c4f64a72f31f31c`, which
editor.md §4.5 names. The kit is MIT-licensed; `LICENSE` here is a byte copy
of the kit's `LICENSE` at v2.0.0, and the repository's `THIRD_PARTY.md` has
the row for this directory.

Copy-and-own is the kit's model (ADR 0012 §4), and the fork is backend3's:
Prettier formats it and it follows `admin/CLAUDE.md`. Unlike
`src/components/admin/`, no file here is kept as the kit wrote it, because
the kit's input stores what content-v1 refuses (ADR 0013, "The kit's
input"). A kit update does not overwrite this directory; a fix in the kit's
block is read and applied here by hand.

## Forked files

| File | Kit file (under `src/components/rich-text-input/`) | Change | Why |
|---|---|---|---|
| `SiteRichTextInput.tsx` | `rich-text-input.tsx` | The input is ra-core's `useInput` with a `format` and a `parse` that keep the value as it is (`undefined` is "unchanged", `""` an empty body), around backend3's toolbar and editing surface (`EditingSurface.tsx`); the kit's `MinimalTiptapEditor` wrapper, its `class` names and its output modes are gone. It takes the stored body from its page (`stored`, read through `serve_content`) and the server's refusal (`refusal`), and has six validators. The first, `noPendingUploads`, refuses every save while an image is being uploaded. Each of the others refuses only a save that sends a body: the loss guard (`noLegacyLoss`, with the banner that names what a loaded body loses), the question before a save replaces a body that the server refused to serve (asked again at each reading of the body), the question before a loaded version's empty copy empties a body that holds something, the refusal of a loaded version's body while the stored body is read, and the refusal of a body with an image without an alternative text (`requireImageAlt`), which leads to the first such image. `UnreadRichTextGuard`, beside it, holds the field while the page has not read the body yet. A version without a body loads as the empty body. The empty editor shows a Hungarian hint, TipTap's stock `Placeholder`. Two tabs in the box hold the editor, which stays mounted, and the preview of the body that the form holds (`BodyPreview.tsx`); a refused save opens the editor's again. Every string is an `editor.*` key, or the label and help text that its page passes, such as `resources.posts.*` or `resources.pages.*` | editor.md §4.5 (the value, the load-time loss guard), §6 (P-fix: a body loaded and saved unchanged is not written), §12.1 (the preview), §12.4 (a revision's display copy), §4.3 row 14; ADR 0108 Q6 and the maintainer's answer to D325 (research: DECISIONS R69); parity POS-C03; ADR 0021 |
| `use-site-editor.ts` | `minimal-tiptap/hooks/use-minimal-tiptap.ts` | The editor has the site schema (`siteExtensions`) and the Placeholder, loads a body only through `loadDocument` and only when it differs from what it loaded or sent last, and never an earlier value of the form over a newer one that it has sent since, sends `toStoredHtml` of the document at once, or about every 150 ms while somebody types, never later than a blur, a click or a submit (and `undefined` once the document is the stored body's canonical form again and no save is under way), takes no change while the form is closed (`closed`, over `ClosedDocument` of `src/rich-text/extensions/`), canonicalises a body that the form holds as it loads it (over a refused stored body, such a body is a change even when empty), knows the canonical form of a stored body read again for a newer version, and measures the loss of every load. It makes the upload path of the image button and the file drops from its page's `uploadImage` (`createUploadFiles`), which refuses a dropped file at once for an account without `manage media`. The kit's `preserveWhitespace: "full"` reload on every difference from `getHTML()`, its `class` attributes and its `getHTML()` output are gone | ADR 0013, "The kit's input": the kit's reload turns source indentation into empty paragraphs, and its classes and spelling are not content-v1; editor.md §4.5, §6 |
| `use-throttle.ts` | `minimal-tiptap/hooks/use-throttle.ts` | Adds `flush` (the waiting call now, and whether one waited) and `cancel`, and drops a waiting call on unmount | A click on „Mentés” right after typing must save what was typed, and no form changes after its page has gone (editor.md §4.5) |
| `SiteToolbar.tsx` | `rich-text-input-toolbar.tsx` | The groups of editor.md §4.5 instead of the kit's sections: H2 to H4 (no H1, H5, H6 or paragraph menu), the six marks with sub- and superscript replacing each other, the colour, highlight and size menus of fixed values (`ValueMenu.tsx`), the four alignments, the two lists with their options (`ListOptions.tsx`), quote, rule and link, the media buttons (`MediaButtons.tsx`), the table menu (`TableMenu.tsx`) and clear formatting. Every button is closed where its command cannot run, the headings', the lists' and the alignments' exactly where they would change nothing (editor.md §4.3 row 15), and all while the input is read only. The input adds the two buttons of the surface's view as a last group (`view`), which stay open. Code, code blocks, base64 images and the free colour picker are gone | editor.md §4.3 (rows 1a, 3, 4), §4.5; content-v1 keeps none of what was removed (editor.md §3.2) |
| `toolbar-button.tsx` | `minimal-tiptap/components/toolbar-button.tsx` | The admin's `Button` with `aria-pressed` instead of the shadcn `Toggle`, which the admin does not have; the name is the Hungarian label, which the tooltip shows; a button that opens a menu or a popover renders through its trigger; a button renders again only when its look changes | ADR 0021; the name a screen reader reads equals what is seen; the toolbar renders for every letter, and its buttons took a large part of the letter's time (editor.md §14, R9) |
| `LinkPopover.tsx` | `minimal-tiptap/components/link/link-edit-popover.tsx` and `link-edit-block.tsx` | Hungarian texts (`editor.link.*`); no "open in new tab" switch; the address is checked with the server's `a[href]` rule before it is set, and the form says so when it is refused; the link at the cursor can be removed from the same form; a `tel:+…` link is set only here; an account with `manage media` picks a file of the media library for the address; selected text always becomes the link, never replaced; at either end of a link the form writes a new link beside it | ADR 0013 §2 ("Link": every stored link opens in a new tab); linkifyjs does not autolink a `tel:` address (`src/rich-text/extensions/site-link.ts`); editor.md §5.4 and parity FILE-02 (the library) |

## backend3's own files

These have no kit counterpart; they are listed so that a reader of the
fork knows which parts are not the kit's: `ValueMenu.tsx` (the menus of
fixed values), `ListOptions.tsx` (a list's marker and start), `MediaButtons.tsx`
(the image button and the YouTube and Padlet dialogs of
`src/rich-text/dialogs/`), `ImageDialog.tsx` (an image from the disk or from
the media library, which replaces the kit's base64 image dialog) with
`body-image.ts` (the check of a chosen file and the measured size),
`TableMenu.tsx` and `table-commands.ts` (the table menu and the cell
commands that TipTap lacks), `toolbar-values.ts` (the values those menus
offer, each checked against the policy), and the editing surface of editor.md
§11: `EditingSurface.tsx` (the 960 px page in its scrolling container and the
two buttons of its view), `editing-surface.css` (what the editor adds to
`src/rich-text/vfg-content.css`, the site's look) and `use-surface-room.ts`
(the sidebar's room, §4.5). `BodyPreview.tsx` is the „Előnézet” tab of §12,
with its two sites and two widths, over `src/rich-text/preview/`; the history
panel shares their names (`preview-sites.ts`) and buttons
(`PreviewChoices.tsx`).

## Not forked

The kit's `minimal-tiptap/` extensions (code-block-lowlight, colour, file
handler, horizontal rule, image, reset marks, selection, unset all marks),
its bubble menus, its image dialogs, its section components, its styles and
`rich-text-input.spec.tsx` are not copied: the site schema
(`src/rich-text/site-extensions.ts`) and backend3's own dialogs replace them.
The link form of the toolbar's link button (`LinkPopover.tsx`) takes the
place of the kit's link bubble, which editor.md §4.5 names among the parts
that the fork keeps; its "As built" says why.
