# 0048. Shared form controls under app.form in the message file

- Status: Accepted (2026-12-08)
- Decision questions: none: records the maintainer's answer of 2026-12-08 to item D179 of the third decision register (research: DECISIONS R41), on where the strings that every resource form shares live in `admin/src/i18n/hu.ts`. It amends [ADR 0030](0030-app-and-kit-namespaces-in-the-hungarian-message-file.md) §2 and §3.

## Context

[ADR 0030](0030-app-and-kit-namespaces-in-the-hungarian-message-file.md) §2 lists every namespace of `admin/src/i18n/hu.ts`, and its §3 closes `app.*`: it takes only the shell around the screens, "which is the title, the footer, the about page, the update prompt and the data provider's notice". A string that fits no row "needs a namespace that the table lacks. An amending ADR adds it first".

The label forms (the `labels-forms` slice) are the first resource forms. They bring strings that every later resource form shares, and that fit no row:

| String | Shown by | Why no row fits |
|---|---|---|
| „Mentés és vissza”, „Mentés és szerkesztés”, „Mentés és új” | the save toolbar under every resource form (parity SHR-06), `admin/src/resources/SaveToolbar.tsx` | They belong to no resource and no custom screen. The toolbar is backend3's own component, so `kit.*` does not take them, and `ra-language-english` has no key for them. |
| „Szín kiválasztása” | the label that screen readers read for the colour picker, `admin/src/resources/ColorInput.tsx` | Labels, posts and events all have a colour, so a `resources.<resource>` key would repeat the string for each. |

ADR 0030 §3 does not allow the slice's code before a maintainer answers, so the slice's pull request waited for the answer and lands together with this ADR ([ADR 0001](0001-record-architecture-decisions.md) §6).

The maintainer answered on 2026-12-08, with the recommended option (research: DECISIONS R41). The register's question and the answer:

- **D179**, "The label forms bring four Hungarian strings that every later form shares: „Mentés és vissza”, „Mentés és szerkesztés”, „Mentés és új” and the colour picker's label „Szín kiválasztása”. ADR 0030 has no place for them. Should they go under `app.form.*`, as built, or under a new top-level `form.*`?": "`app.form.*` (as built, accept ADR 0048)".

## Decision

1. The `app.*` row of ADR 0030 §2 also holds `app.form.*`: the strings of the controls that backend3's resource forms share and that no single resource or screen owns. Today these are `app.form.save_and_back`, `app.form.save_and_edit`, `app.form.save_and_new` and `app.form.pick_color`.
2. The list in ADR 0030 §3 of what `app.*` takes gains these controls. The existing rows still come first: a field's label, helper text or placeholder stays in `resources.*`, and an editor string in `editor.*`.

Everything else in ADR 0030 holds as written. `app` is already in the namespace list of `key-usage.test.ts`, so the checks of ADR 0030 §4 cover the new keys unchanged.

## Consequences

- Positive: each shared form string exists once, and a later resource form adds none. No new top-level namespace is needed.
- Negative: `app.*` is no longer only the shell around the screens.
- Follow-up work: none. The four keys, ADR 0030's Status line, the rows of both ADRs in the two indexes, and the descriptions of `app.*` in `hu.ts`, `admin/CLAUDE.md` and the root `CLAUDE.md` land in the PR that adds this ADR.
- What must be true in code and tests: `hu.ts` has no top-level key outside ADR 0030 §2's table, which `key-usage.test.ts` checks.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| A new top-level namespace `form.*` | third decision register D179 | Not chosen by the maintainer. It would keep `app.*` to the shell, but add a top-level namespace for four keys. |
| The same strings under each resource, such as `resources.labels.save_and_new` | not offered; considered while writing this ADR | ADR 0021 §2 gives `resources.*` the resource names and field strings only, and every resource would repeat the strings. |

## References

- research: DECISIONS R41 (D179), the answer of 2026-12-08
- research: third decision register D179 (the question, its context and the options)
- Amended: [ADR 0030](0030-app-and-kit-namespaces-in-the-hungarian-message-file.md) §2, §3
- Related: [ADR 0021](0021-hungarian-only-admin-ui.md) §2, [ADR 0001](0001-record-architecture-decisions.md) §6; [parity.md](../parity.md) SHR-06, LBL-02
