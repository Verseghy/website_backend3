# 0049. YouTube Mix lists dropped from links

- Status: Accepted (2026-11-15)
- Decision questions: none: records the maintainer's answer of 2026-11-15 to item D164 of the third decision register (research: DECISIONS R38), on what the editor does with a YouTube link that names a Mix. It amends two parts of [ADR 0043](0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md): the lone-URL list of §2 and the notice of §4.

## Context

[ADR 0043](0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md) §2 has the lone-URL paste rule and the insert dialog accept `youtu.be/<id>`, and `/watch?v=<id>`, `/shorts/<id>` and `/playlist?list=<id>` on four hosts. Its §3 keeps every `list` of `[A-Za-z0-9_-]+`. Neither mentions a Mix, so `editor-images-embeds` built the editor to keep a Mix list like any other.

| Fact | Value | Source |
|---|---|---|
| What a Mix is | "A YouTube Mix is a nonstop playlist tailored to you." | YouTube Help, "YouTube Mix" (read 2026-11-15) |
| A Mix link | `/watch?v=<id>&list=RD<id>&start_radio=1&rv=<id>`, or with `pp` instead of `rv`. `v` names one video, and the list id is `RD` and that video's id. | research: youtube-embed §4, §5.3, page links of one watch page |
| The `RD` prefix | No YouTube source documents it. The Archive Team wiki lists about twenty forms that start with `RD`. Nearly all are mixes; one, `RDCLAK5uy_…`, is a "Compilation" that YouTube's music channel uses. | research: third decision register D164; Archive Team wiki, "YouTube/Technical details" (read 2026-12-07) |
| A Mix in the embedded player | Not tested. | research: youtube-embed §5.3, §11 item 3 |
| A Mix in YouTube's embed code | Never seen. None of the 19 legacy YouTube iframes has a `list`. | research: third decision register D164; research: gap-06 §4.5 |
| What is stored | Nothing yet. The first screen that mounts the editor comes with `site-rich-text-input` (wave 20), and production holds no body before the cut-over import. | research: third decision register D164 |

The maintainer answered on 2026-11-15, with the recommended option (research: DECISIONS R38). The register's question, the answer, and the rules that the register gave as the answer's consequence (research: third decision register D164; "[…]" marks an omission):

- **D164**, "YouTube Help calls a Mix "a nonstop playlist tailored to you". In the links the research saw, a Mix's list id is `RD` plus a video id. The editor keeps a Mix list as given, like any other list, although nobody has tested a Mix in the embedded player. Should Mix lists stay as built? Should the editor drop them from pasted and typed links, so that only the video is embedded? Or should they be dropped everywhere, with the server refusing them?": "Drop Mix lists from links; embed only the video". Its consequence: "[…] It changes the link branch of youtube-input.ts, which reads youtu.be links and the watch, shorts and `/playlist` links on the four link hosts. That branch drops a `list` that starts with `RD`, and D134's notice also reports that drop. […] A `/playlist?list=RD…` link has no video left, so it is refused with the existing `editor.youtube.list_type` message […]. ADR 0043 §2 accepts every `/playlist?list=<id>` link (D130). So a short amending ADR quotes this answer (ADR 0001 §6) and adds the Mix drop to the notice triggers of §4. editor.md §4.3 row 9 records the rule. Embed addresses, embed code and stored iframes keep any list, so every stored body stays a fixed point. A Mix in YouTube's embed code (never seen) is still kept. content-v1 (editor.md §3), policy.json, the server and POLICY_VERSION (content-v2) do not change. The `RD` check rests on the Mix links of one watch page."

## Decision

### 1. A link loses its Mix list

- **The rule.** On a `youtu.be`, `/watch` or `/shorts` link, the editor drops a `list` that starts with `RD` (upper case, as YouTube's ids are case-sensitive) and embeds the video alone: `/watch?v=71ya_JC_IbM&list=RD71ya_JC_IbM&start_radio=1…` is stored as `/embed/71ya_JC_IbM`. The link's start time is kept. Any other list is kept, as before.
- **A link to a whole Mix.** `/playlist?list=RD…` names no video, so it is refused with the existing message `editor.youtube.list_type`: the pasted link stays text, and the dialog's insert button stays off.
- **Embed addresses keep every list.** `/embed/…` addresses are read as before, whether they come from a stored body, from pasted HTML, from embed code or as a lone URL. A stored body with a Mix list, which an API write can still make, therefore loads and saves unchanged.
- **Nothing else changes.** content-v1, `embed_src` in `url_rules.rs`, the Rust policy, `policy.json` and `POLICY_VERSION` (`"content-v2"`) stay as they are, and the server keeps accepting every `list` of `[A-Za-z0-9_-]+`.

### 2. The notice reports it

The dropped-options notice of ADR 0043 §4 (D134) also shows when a link lost its Mix list, once per paste or insert, with its text unchanged.

### 3. What this amends

| Amended text of ADR 0043 | Change |
|---|---|
| §2, Lone URLs (D130): "The paste rule and the insert dialog accept exactly this list: `youtu.be/<id>`; `/watch?v=<id>`, `/shorts/<id>` and `/playlist?list=<id>` on …" | The same links, but a `/playlist` link whose list starts with `RD` is refused, and the others lose such a list (section 1). |
| §4, Dropped options and the notice (D134): "When `controls=0`, `end`, `autoplay=1`, `loop` or `playlist` was dropped, the editor shows one Hungarian notice per paste or insert" | Also when a link's Mix list was dropped (section 2). |

Everything else in ADR 0043 holds, "Padlet keys and `list` values keep `[A-Za-z0-9_-]+`" (§3) included.

## Consequences

**Positive**

- A pasted Mix link gives the video it names, in the single-video shape that the tests and the playback check of ADR 0043 §5 cover.
- A list that YouTube calls "tailored to you" does not reach a school page through a link, and staff are told that something was dropped.
- Every stored body stays a fixed point, and no policy version changes.

**Negative**

- A Mix in embed code or in an `/embed/` address is still kept, although none has been seen.
- Staff cannot embed a whole Mix from a link.
- The prefix is undocumented, so every list that starts with `RD` counts as a Mix, a `RDCLAK5uy_…` compilation of YouTube's included. Its `/playlist` link is refused, although the wiki lists it as a fully functional compilation, not as a mix.
- The notice's examples are the player's controls and autoplay; it does not name the Mix.

**Follow-up work**

- None. The rule lands in the PR that adds this ADR, before `site-rich-text-input`.

**What must be true in code and tests**

- `youtube-watch-url-mix.txt` is stored as `https://www.youtube-nocookie.com/embed/71ya_JC_IbM`, with the notice, through the paste rule and the insert dialog; `tests/fixtures/e1/embed-youtube-watch-url-mix.html` holds the stored bytes.
- A `list=RD…` is dropped on every link form and link host, and a link to a whole Mix is refused with `editor.youtube.list_type`.
- An embed address with a `list=RD…` reads back to the same address, as a lone URL, as an iframe's `src` and as embed code.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Keep Mix lists as given (as built) | third decision register D164 | Puts an untested player, with a list that YouTube calls "tailored to you", into every body stored with one from wave 20 on, and dropping Mix lists from links later would not reach those bodies. |
| Drop Mix lists everywhere, and the server refuses them | third decision register D164 | Needs a policy change, a `POLICY_VERSION` bump and server work, for a shape that nobody has seen in embed code. |

## References

- research: DECISIONS R38 (D164), the answer of 2026-11-15; research: DECISIONS R28 (D130, D134)
- research: third decision register D164 (the question, its context and the options)
- research: youtube-embed §4, §5.3, §10.1 item 5, §11 item 3; research: gap-06 §4.5
- YouTube Help, "YouTube Mix", <https://support.google.com/youtube/answer/9011078>, read 2026-11-15
- Archive Team wiki, "YouTube/Technical details", <https://wiki.archiveteam.org/index.php/YouTube/Technical_details>, read 2026-12-07
- [ADR 0043](0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), [ADR 0001](0001-record-architecture-decisions.md) §6, [editor.md](../editor.md) §3.6, §4.3 row 9
