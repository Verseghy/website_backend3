# 0048. Shared form controls under app.form in the message file

- Status: Proposed (2026-12-07)
- Decision questions: none: proposes an amendment of [ADR 0030](0030-app-and-kit-namespaces-in-the-hungarian-message-file.md) §2 and §3. No maintainer has answered it yet.

## Context

[ADR 0030](0030-app-and-kit-namespaces-in-the-hungarian-message-file.md) §2 lists every namespace of `admin/src/i18n/hu.ts`, and its §3 closes `app.*`: it takes only the shell around the screens, "which is the title, the footer, the about page, the update prompt and the data provider's notice". A string that fits no row "needs a namespace that the table lacks. An amending ADR adds it first".

The label forms (the `labels-forms` slice) are the first resource forms. They bring strings that every later resource form shares, and that fit no row:

| String | Shown by | Why no row fits |
|---|---|---|
| „Mentés és vissza”, „Mentés és szerkesztés”, „Mentés és új” | the save toolbar under every resource form (parity SHR-06), `admin/src/resources/SaveToolbar.tsx` | They belong to no resource and no custom screen. The toolbar is backend3's own component, so `kit.*` does not take them, and `ra-language-english` has no key for them. |
| „Szín kiválasztása” | the label that screen readers read for the colour picker, `admin/src/resources/ColorInput.tsx` | Labels, posts and events all have a colour, so a `resources.<resource>` key would repeat the string for each. |

ADR 0030 §3 does not allow the slice's code before a maintainer answers, so the slice's pull request waits for the answer ([ADR 0001](0001-record-architecture-decisions.md) §6).

## Decision

This is the proposal. It takes effect only when a maintainer accepts it.

1. The `app.*` row of ADR 0030 §2 also holds `app.form.*`: the strings of the controls that backend3's resource forms share and that no single resource or screen owns. Today these are `app.form.save_and_back`, `app.form.save_and_edit`, `app.form.save_and_new` and `app.form.pick_color`.
2. The list in ADR 0030 §3 of what `app.*` takes gains these controls. The existing rows still come first: a field's label, helper text or placeholder stays in `resources.*`, and an editor string in `editor.*`.

Everything else in ADR 0030 holds as written. `app` is already in the namespace list of `key-usage.test.ts`, so the checks of ADR 0030 §4 cover the new keys unchanged.

## Consequences

- Positive: each shared form string exists once, and a later resource form adds none. No new top-level namespace is needed.
- Negative: `app.*` is no longer only the shell around the screens.
- Follow-up work, when a maintainer accepts this ADR and before the slice merges: quote the answer here and set the Status line to Accepted; set ADR 0030's Status line to `Amended by 0048`; update the rows of both ADRs in the two indexes; drop "Proposed" from the comments of `hu.ts` and from `admin/CLAUDE.md`; and name the form controls where the root `CLAUDE.md` describes `app.*`. Another answer moves the four keys, and this ADR then records that answer.
- What must be true in code and tests: `hu.ts` has no top-level key outside ADR 0030 §2's table, which `key-usage.test.ts` checks.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| A new top-level namespace `form.*` | not offered yet; considered while writing this ADR | It keeps `app.*` to the shell, but adds a namespace for four keys. It stays open to the maintainer: the change is a rename of the four keys and an entry in `NAMESPACES` of `key-usage.test.ts`. |
| The same strings under each resource, such as `resources.labels.save_and_new` | not offered yet; considered while writing this ADR | ADR 0021 §2 gives `resources.*` the resource names and field strings only, and every resource would repeat the strings. |

## References

- Amends, once accepted: [ADR 0030](0030-app-and-kit-namespaces-in-the-hungarian-message-file.md) §2, §3
- Related: [ADR 0021](0021-hungarian-only-admin-ui.md) §2, [ADR 0001](0001-record-architecture-decisions.md) §6; [parity.md](../parity.md) SHR-06, LBL-02
