# 0055. Compressed copies of the admin files written at build time

- Status: Proposed (2026-12-08)
- Decision questions: none: proposes an amendment of [ADR 0004](0004-admin-ui-lives-in-admin-and-ships-in-the-backend3-image.md) §3. No maintainer has answered it yet.

## Context

ADR 0004 §3 serves `admin/dist` from backend3 and says: "Compression comes from Loco's compression middleware. Precompressed `.br`/`.gz` files are not produced in release 1."

The middleware compresses each answer when it is sent. That suits the API, whose answers are small and differ from one request to the next. The files of `dist/` are the opposite: they change only with a new image, so the result is the same every time. The build can do that work once, and at a higher level:

| File (build of 2026-12-08) | Plain | gzip copy | Brotli copy |
|---|---|---|---|
| `assets/index-*.js` | 1,120,385 bytes | 357,949 | 294,517 |
| `assets/index-*.css` | 130,853 | 20,891 | 17,234 |
| `licenses.txt` ([ADR 0038](0038-licence-notices-of-the-bundled-admin-packages.md)) | 101,804 | 10,210 | 7,740 |

A pull request that contradicts an Accepted ADR waits for a maintainer's answer ([ADR 0001](0001-record-architecture-decisions.md) §6), so this slice's pull request does.

## Decision

This is the proposal. It takes effect only when a maintainer accepts it.

### 1. The build writes the copies

A Vite plugin, `admin/scripts/precompress.mjs`, writes two copies beside each text file of `dist/` (`.css`, `.html`, `.js`, `.json`, `.svg`, `.txt`): Brotli at level 11 (`.br`) and gzip at level 9 (`.gz`). It uses Node's zlib, so it adds no package. A copy has the modification time of its file, so `Last-Modified` does not depend on the encoding. `index.html` is included: it is a file like the others, and nothing in it is filled in when it is sent.

### 2. backend3 picks a file

`ServeDir` and `ServeFile` of tower-http choose the copy by `Accept-Encoding` (`precompressed_br`, `precompressed_gzip`). The routing table of ADR 0004 §3, with its statuses and `Cache-Control` values, stays as it is, and a missing file is a 404 whatever the client accepts. In addition:

| Case | Answer |
|---|---|
| The client accepts `br` or `gzip` | That copy, Brotli when both are equally welcome, with `Content-Encoding` and its `Content-Length` |
| It accepts neither, or gives `identity` a higher weight than both, or the file has no copy (a font) | The plain file |
| Every 200, 206 and 304 | `Vary: Accept-Encoding` |
| A `Range` request | The range of the plain file, as before. A compressed answer does not offer ranges, also as before. |
| A `Range` request with `If-Range` | The whole file. Such a request continues an interrupted download, and the shared `Last-Modified` does not tell which copy the client has a part of. |
| A request that names a copy (`/admin/assets/app.js.br`) | 404 |

### 3. No file of the build is compressed when it is sent

A client may accept only an encoding that the build does not write, such as `zstd`. So that the middleware does not compress the plain file for it, `App::middlewares` replaces Loco's `compression` with the same layer plus one condition: it leaves an answer alone that its handler has marked (`src/controllers/compression.rs`). API answers are compressed as before.

### 4. What this ADR would amend

| Amended text | Change |
|---|---|
| ADR 0004 §3, "Compression comes from Loco's compression middleware. Precompressed `.br`/`.gz` files are not produced in release 1." | Sections 1 to 3 |
| ADR 0004 §3, "So `/admin` responses get the same secure headers, request id, logging and compression as the API." | Compression no longer, for the files of `dist/` |

## Consequences

- Positive: a request for an admin file costs backend3 a file read, whatever the client accepts, and the script is smaller on the wire, because the build can afford the highest level.
- Negative: the image grows by about 0.7 MB, and the admin build takes some seconds longer. A client that accepts only `zstd` or `deflate` gets the plain file; browsers accept `gzip` and, over HTTPS, `br`.
- Follow-up work, when a maintainer accepts this ADR and before the slice merges: quote the answer here and set the Status line to Accepted; set ADR 0004's Status line to `Amended by 0055`; update the rows of both ADRs in the two indexes; and drop "Proposed" from `AGENTS.md` and `admin/README.md`. If the answer is no, the pull request is closed.
- What must be true in code and tests:
  - `tests/requests/admin_ui.rs` covers each row of section 2 with `br`, `gzip`, no encoding, unknown ones and `q=0`, and compares the decoded content with the file.
  - The image build runs `admin/scripts/check-precompressed.mjs`, which fails when a text file lacks a copy or a copy does not decode to it. `tests/image_data/` checks that the Containerfile runs it, since GitHub Actions builds no image.
  - `admin/e2e/compressed-files.spec.ts` compares every text file of the real build, and checks that Chromium starts the admin from the Brotli copies.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Keep compressing when a file is sent | ADR 0004 §3 | The same work again for an unchanging result, at a lower level. |
| Keep the compressed answers in memory | not offered; considered while writing this ADR | The work would come back with every start, memory would hold what the disk can, and it is more code than choosing a file. |
| Turn compression off for `/admin` | not offered; considered while writing this ADR | An editor on a slow line would download 1.25 MB instead of about 0.3 MB. |
| A `zstd` copy as well | not offered; considered while writing this ADR | `ServeDir` prefers it to Brotli, and it is the larger of the two at their highest levels. Every browser that accepts `zstd` accepts `br`. |

## References

- tower-http@0.6.11:src/services/fs/serve_dir/mod.rs (`precompressed_br`, `precompressed_gzip`), src/services/fs/serve_dir/open_file.rs, src/compression/future.rs (what the layer leaves alone)
- loco-rs@1.4.0:src/controller/middleware/compression.rs
- RFC 9110 §8.8.1 (validators and content codings), §13.1.5 (`If-Range`), §14.2 (a server may ignore `Range`)
- Related: [ADR 0004](0004-admin-ui-lives-in-admin-and-ships-in-the-backend3-image.md), [ADR 0022](0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md), [ADR 0038](0038-licence-notices-of-the-bundled-admin-packages.md)
