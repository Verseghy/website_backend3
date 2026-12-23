# 0120. The preview of a body as built: DOMPurify, stylesheet, links

- Status: Accepted (2026-12-23)
- Decision questions: Q1 to Q3 (end of the Context), on three places where the preview of [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §9 is built differently from the text of that section. The change that builds the preview was built as proposed here while the questions were open. The maintainer answered all three on 2026-12-23, each with the recommended option, as items D372 to D374 of the third decision register (research: DECISIONS R85 (D372 to D374)); each answer stands under its question. It amends the first and the fourth bullet of ADR 0013 §9.

## Context

| Fact | Source |
|---|---|
| "An „Előnézet” tab renders the stored HTML through one site's exact pipeline: frontend2 (DOMPurify 3.4.14 and its compiled SCSS) by default, or „Élő oldal (Angular)”". | ADR 0013 §9, fourth bullet |
| "`vfg-content.css` is scoped to `.vfg-content`, which is put on the ProseMirror root and on the preview surface." The file is a port of the site's rules for the editor: it undoes the admin's own styles, switches the phone sizes with an attribute, and has rules for paragraphs that only the editor's document holds. So the first and the fourth bullet name two different stylesheets for the preview. | ADR 0013 §9, first bullet; [editor.md](../editor.md) §11.5 |
| The geometry check compares the editor with the frontend2 replica, "`sanitize.ts` plus the compiled SCSS", within 1 px. | editor.md §13.7 |
| The preview's frame has `sandbox="allow-same-origin"`, without `allow-popups`. The site opens every link in a new tab. | ADR 0013 §8; website_frontend2@8108c88:src/utils/sanitize.ts |
| DOMPurify 3.5.1 was published on 2026-12-02. It was the newest release that had been out for more than two weeks, with no open advisory, when the preview was built. | npm, read 2026-12-22 |

**DOMPurify 3.4.14 and 3.5.1 compared.** The two releases allow the same attributes. Their lists of elements differ in four names, `enterkeyhint`, `exportparts`, `inputmode` and `part`, which 3.4.14 allows as SVG elements and 3.5.1 does not; content-v1 has none of them. Both give the same bytes for each of the 201 golden bodies in `tests/fixtures/e1/`.

**Links in the frame, measured** in the built admin on 2026-12-22 with Playwright 1.66.0. A plain click on a link of the preview opens nothing in Chromium, Firefox and WebKit. A middle click, and a click with Ctrl or Shift, is the browser's own command: Chromium and Firefox then open the address in a new tab outside the sandbox, without an opener, so the admin is not reached. A root-relative address, such as `/pages/x`, opens on the admin's host and not on the site's, because the frame has the admin's base address.

The change that builds the preview asked the maintainer:

- **Q1, DOMPurify.** "The preview cleans a body with DOMPurify 3.5.1, pinned exactly, instead of the 3.4.14 that ADR 0013 §9 names. Later versions come with the admin's ordinary dependency updates, as long as every golden body comes out with the site's own changes and no other. Keep it?"
  - Answered on 2026-12-23: "Keep 3.5.1, as built" (research: DECISIONS R85 (D372)).
- **Q2, the stylesheet.** "The preview has website_frontend2's own compiled stylesheet, as the fourth bullet of ADR 0013 §9 says, and not `vfg-content.css`, which its first bullet puts on the preview surface. Keep it?"
  - Answered on 2026-12-23: "The website's own stylesheet, as built" (research: DECISIONS R85 (D373)).
- **Q3, links.** "Links in the preview look as on the site but have no address, so nothing opens them, a middle click included. Keep it?"
  - Answered on 2026-12-23: "Links open nothing, as built" (research: DECISIONS R85 (D374)).

## Decision

### 1. DOMPurify (Q1)

The admin pins one exact version of `dompurify`, 3.5.1 at first, and updates it like its other dependencies. The version does not have to be the one that website_frontend2 locks. What has to hold is that the preview shows a content-v1 body as the site does: every golden body comes out of the preview's sanitizer with the changes that the site makes (`target` and `rel` of a link, the image's host, the three attributes that DOMPurify takes off an embed) and with no other.

### 2. The stylesheet (Q2)

The preview's frame has `admin/src/rich-text/preview/frontend2/site.css`, the site's own SCSS, compiled. `vfg-content.css` is put on the ProseMirror root only. A change of the site's look goes into both files.

### 3. Links (Q3)

After the site's own steps, the preview takes the address off every link of the page (`href` and `xlink:href`, on any element). An `a` that had one gets `role="link"` and `aria-disabled="true"`, so a screen reader still names it as a link. The rule is part of the document around the page (`previewDocument`), not of one site's renderer, so it holds for the Angular option too.

### 4. What this amends

| Amended text of ADR 0013 §9 | Change |
|---|---|
| First bullet: "which is put on the ProseMirror root and on the preview surface" | "which is put on the ProseMirror root". |
| Fourth bullet: "through one site's exact pipeline: frontend2 (DOMPurify 3.4.14 and its compiled SCSS) by default" | The version is the admin's own (§1), and the links have no address (§3). |

Everything else in ADR 0013 holds.

## Consequences

- Positive: the admin can take a DOMPurify release without a new ADR.
- Positive: the geometry check compares the editor's port with the site's own stylesheet. With the port in the frame it would compare the port with itself.
- Positive: the preview does what its own note says, „a hivatkozások nem nyílnak meg”, for every kind of click.
- Negative: the site's rules are in the repository twice, as the port and as the compiled copy.
- Negative: nobody can check in the preview where a link leads. The form of the editor's link button shows the address.
- Negative: for markup outside content-v1, such as the four names above, the preview can differ from the site. The server's sanitiser refuses such markup at the save.
- Follow-up work: the Angular option and the revision view (editor.md §12) come with their own slices.
- What must be true in code and tests:
  - every golden body comes out with the site's changes and no other (`admin/src/rich-text/preview/frontend2/sanitize.test.ts`);
  - no element of the frame's document has an `href` (`admin/src/rich-text/preview/preview-document.test.ts`);
  - a plain click, a middle click and a click with Ctrl or Shift on every link and button of a hostile body open nothing and reach no other host, in Chromium, Firefox and WebKit (`admin/e2e/body-preview-engines.spec.ts`).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Pin DOMPurify to the version that website_frontend2 locks | ADR 0013 §9 | It would tie the admin's dependency to another repository's updates, and it changes nothing for content-v1. |
| `vfg-content.css` on the preview surface | ADR 0013 §9, first bullet | The geometry check would compare the port with itself, and the preview would hide every place where the port differs from the site. |
| Keep the addresses, and say that only a plain click opens nothing | not offered; considered while writing this ADR | A root-relative link would open the admin's host instead of the site's, and the three browsers would differ. |
| `allow-popups` in the sandbox, so that links open as on the site | not offered; considered while writing this ADR | It loosens the isolation of ADR 0013 §8 for a body that the server has not sanitised yet, and a root-relative link would still open the wrong host. |

## References

- Amends: [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §9, its first and fourth bullets
- Related: ADR 0013 §8; [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §6; [editor.md](../editor.md) §11.5, §12.1, §12.2, §13.7
- website_frontend2@8108c88:src/utils/sanitize.ts, src/components/PageRenderer.module.scss
- dompurify@3.4.14 and dompurify@3.5.1: dist/purify.es.mjs (the lists of allowed elements and attributes)
- `admin/src/rich-text/preview/preview-document.ts`, `admin/src/rich-text/preview/frontend2/sanitize.ts`, `admin/src/rich-text/preview/frontend2/site.css`
