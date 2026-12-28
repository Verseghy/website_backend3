# Third-party code in this repository

website_backend3 is licensed `AGPL-3.0-only` (see [LICENSE](LICENSE)). A few
paths hold source that was copied in from other projects. They keep their own
licence, and their licence file sits next to them. This file indexes every
such path, as [ADR 0012](docs/design/adr/0012-delivery-review-commits-and-licensing.md)
section 4 requires. A PR that adds or re-syncs vendored code updates this file
in the same PR.

Dependencies that cargo or npm fetch are not vendored, so they are not indexed
here. CI checks their licences instead: `cargo-deny` against `deny.toml`, and
the `Admin licenses` job against `admin/license-policy.json`
([ADR 0022](docs/design/adr/0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md)
section 4). The licences beyond ADR 0022's table are allowed for named crates
and packages only, under the rule of
[ADR 0027](docs/design/adr/0027-per-package-licence-exceptions-and-the-loco-advisory-ignores.md),
and each entry in those two files states its reason. The one exception to not
listing dependencies here is a notice that a dependency's licence requires in
the documentation of the binaries built with it: those notices are listed in
the next section.

The npm packages that the admin bundle contains are listed with their licence
texts in a file that travels with the bundle: every admin build writes
`admin/dist/licenses.txt`, every image carries it, and backend3 serves it at
`/admin/licenses.txt`. Vite's `build.license` option writes it, and
`admin/scripts/licence-notices.mjs` adds the packages that reach the bundle
through a stylesheet `@import` or as a copied asset, then the licence files
of the copied code below `admin/src/` that the bundle holds. The plugin finds
a licence file in the directory of bundled code or in a parent of it, so each
licence file of the table below stays next to the code it covers, or next to
other copied code that every build bundles; the admin's build test checks
every row
([ADR 0038](docs/design/adr/0038-licence-notices-of-the-bundled-admin-packages.md)).

The npm packages in the program of the editor's check are listed the same way
in `/app/licenses.txt` of its own small image, which `Containerfile.editor-check`
builds: the build of the program (`admin/vite.editor-corpus.config.ts`) writes
the file with the same option and plugin. `admin/scripts/editor-corpus/licences/`
keeps two texts for it that no package ships: the licence of saxes, from the
project's repository at that version, and a notice for the Public Suffix List
(MPL-2.0), from which tldts makes its data. The licences of Node.js and of the
base image are in the image's `/usr/share/licenses/`
([ADR 0145](docs/design/adr/0145-a-small-image-for-the-editor-s-check.md)).

The crates compiled into the backend3 binary are listed with their licence
texts in a directory that travels with the binary: every image carries
`/app/licenses/`, which the Containerfile's rust stage writes after the
release build with `scripts/crate-notices.sh`. It holds `crates.html`, which
cargo-about renders from `Cargo.lock` with `about.toml` and the template
`about.hbs`, the `NOTICE` files of those crates, the Rust standard library's
`COPYRIGHT-library.html` from the toolchain, and a `README.txt` that lists
them and states the notice below. The same script runs on every pull request
and fails on a gap, such as a crate whose own licence file would give way to
the standard text of its licence, or a clarified licence file that changed.
Nothing of it is served over HTTP
([ADR 0042](docs/design/adr/0042-licence-notices-of-the-crates-linked-into-the-backend3-binary.md)).

## Notices that dependencies require

- **The Independent JPEG Group.** backend3 decodes and re-encodes JPEG
  uploads with MozJPEG, which the `mozjpeg-sys` crate compiles into the
  backend3 binary ([docs/design/image-encoders.md](docs/design/image-encoders.md)).
  Its IJG licence asks that the documentation of a binary state it:
  this software is based in part on the work of the Independent JPEG Group.
  The image states it in `/app/licenses/README.txt` and `crates.html`.

## Vendored code

| Path | Upstream | Version or commit | SPDX | Licence file | Modified |
|---|---|---|---|---|---|
| `.claude/skills/loco/` (17 files) | `skills/loco/` of the [`loco-rs`](https://crates.io/crates/loco-rs/1.4.0) crate on crates.io ([source](https://github.com/loco-rs/loco)) | 1.4.0, the version locked in `Cargo.lock` (checksum `e3e843a8b7e1541611b48dbbc7da4b04681db1166bd2e2d80c774faa97bbfb60`) | `Apache-2.0` | `.claude/skills/loco/LICENSE`, a byte copy of the crate's `LICENSE` (the crate has no `NOTICE` file) | No. Kept verbatim; `scripts/sync-loco-skill.sh --check` and the `Loco skill` CI job enforce it ([ADR 0024](docs/design/adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md) section 3) |
| `admin/src/components/admin/` (86 files) | [shadcn-admin-kit](https://github.com/marmelab/shadcn-admin-kit) registry block `https://marmelab.com/shadcn-admin-kit/r/v2.0.0/admin.json` | v2.0.0, built from tag `v2.0.0` at commit `11983abe4afc60a3904991820526aafe4d0588d3` | `MIT` (Copyright (c) 2025 marmelab) | `admin/src/components/admin/LICENSE`, a byte copy of the kit's `LICENSE` at v2.0.0 | Yes, 19 files; each change is listed in `admin/src/components/admin/LOCAL_CHANGES.md` |
| `admin/src/lib/utils.ts`, `admin/src/lib/field.type.ts`, `admin/src/lib/i18nProvider.ts` | shadcn-admin-kit, the same registry block (the kit's `src/lib/` helpers) | v2.0.0, commit `11983abe4afc60a3904991820526aafe4d0588d3` | `MIT` (Copyright (c) 2025 marmelab) | `admin/src/components/admin/LICENSE` | No |
| `admin/src/layout/AppUserMenu.tsx` | shadcn-admin-kit, the same registry block: adapted from the kit's `src/components/admin/user-menu.tsx` | v2.0.0, commit `11983abe4afc60a3904991820526aafe4d0588d3` | `MIT` (Copyright (c) 2025 marmelab) | `admin/src/components/admin/LICENSE` | Yes. backend3's header user menu, which keeps the kit's markup, classes, `children` slot and `UserMenuContext`; the sign-out goes through `admin/src/auth/use-sign-out.ts` instead of a bare `logout()` (ADR 0006 §2), the label adds the e-mail address, the trigger has a Hungarian `aria-label`, and the avatar shows the initials (`admin/src/layout/initials.ts`) and has no image. backend3 owns the file (Prettier formats it); the kit's own `user-menu.tsx` stays unchanged |
| `admin/src/components/site-rich-text/` (the body editor's input, its toolbar, the toolbar button, the link form and the editor and throttle hooks) | shadcn-admin-kit, the `rich-text-input` block: adapted from the kit's `src/components/rich-text-input/` (`rich-text-input.tsx`, `rich-text-input-toolbar.tsx`, `minimal-tiptap/components/toolbar-button.tsx`, `minimal-tiptap/components/link/link-edit-popover.tsx` and `link-edit-block.tsx`, `minimal-tiptap/hooks/use-minimal-tiptap.ts` and `use-throttle.ts`) | v2.0.0, commit `11983abe4afc60a3904991820526aafe4d0588d3`; that directory is the same at commit `c1503ddeb3df26e913e8014e5c4f64a72f31f31c`, which editor.md §4.5 names | `MIT` (Copyright (c) 2025 marmelab) | `admin/src/components/site-rich-text/LICENSE`, a byte copy of the kit's `LICENSE` at v2.0.0 | Yes, every forked file: the site schema and the stored HTML instead of the kit's `getHTML()` and classes, the Hungarian toolbar of editor.md §4.5 and the loss guard; each change is listed in `admin/src/components/site-rich-text/LOCAL_CHANGES.md`, which also names the directory's files that are backend3's own. backend3 owns the fork (Prettier formats it) |
| `admin/AGENTS.md` | shadcn-admin-kit `rules/AGENTS.md` (the registry's `~/AGENTS.md` target, which the shadcn CLI resolves to the project directory) | v2.0.0, commit `11983abe4afc60a3904991820526aafe4d0588d3` | `MIT` (Copyright (c) 2025 marmelab) | `admin/src/components/admin/LICENSE` | No. Kept as the registry installs it; overrides go into `admin/CLAUDE.md` ([ADR 0024](docs/design/adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md) section 2) |
| `admin/src/components/ui/` (29 files) | [shadcn/ui](https://github.com/shadcn-ui/ui) primitives, style `base-vega`, installed from the shadcn registry as dependencies of the kit block | shadcn-ui/ui default branch at commit `e55b60b1014cccfb9ac62f97e0d20b5b649f4a54` (2026-10-24); the registry is not versioned | `MIT` (Copyright (c) 2023 shadcn) | `admin/src/components/ui/LICENSE`, a byte copy of shadcn-ui/ui's `LICENSE.md` | Yes, 7 files; each change is listed in `admin/src/components/ui/LOCAL_CHANGES.md` |
| `admin/src/hooks/use-mobile.ts` | shadcn/ui registry, style `base-vega` (a dependency of the sidebar primitive) | commit `e55b60b1014cccfb9ac62f97e0d20b5b649f4a54` (2026-10-24) | `MIT` (Copyright (c) 2023 shadcn) | `admin/src/components/ui/LICENSE` | No |
| `admin/src/index.css` | shadcn/ui `templates/vite-app/src/index.css`, plus the theme variables and imports the CLI writes for the `base-vega` style | commit `e55b60b1014cccfb9ac62f97e0d20b5b649f4a54` (2026-10-24) | `MIT` (Copyright (c) 2023 shadcn) | `admin/src/components/ui/LICENSE` | No |
| `admin/src/rich-text/vfg-content.css` (the content rules) | [website_frontend2](https://github.com/Verseghy/website_frontend2), `src/components/PageRenderer.module.scss` | commit `8108c88ee4bf2a9474e7d542a6a8a46b667ddca1` | `AGPL-3.0-only` | [`LICENSE`](LICENSE), this repository's own licence, whose text upstream's `LICENSE` holds too | Yes, on 2026-12-22, as the file's header says: scoped to `.vfg-content`, plain CSS with literal values, the phone sizes behind a marker instead of a viewport breakpoint, and without the elements that content-v1 does not store (editor.md §11) |
| `admin/src/rich-text/vfg-content.css` (the universal reset, the colour scheme and the values of the tokens) | website_frontend2, `src/scss/global.scss` | commit `8108c88ee4bf2a9474e7d542a6a8a46b667ddca1` | `AGPL-3.0-only` | [`LICENSE`](LICENSE), as above | Yes, on 2026-12-22: only the parts that reach into content |
| `admin/src/rich-text/vfg-content.css` (the rules of `sub` and `sup`) | [modern-normalize](https://github.com/sindresorhus/modern-normalize) (npm) | 3.0.1 | `MIT` (Copyright (c) Sindre Sorhus, Jonathan Neal, Nicolas Gallagher) | `admin/src/rich-text/LICENSE.modern-normalize`, a byte copy of the package's `license`; the file's comment holds the notice too | Yes: scoped to `.vfg-content`, and only the rules that reach content-v1 |
| `admin/src/rich-text/preview/frontend2/sanitize.ts` | website_frontend2, `src/utils/sanitize.ts` | commit `8108c88ee4bf2a9474e7d542a6a8a46b667ddca1` | `AGPL-3.0-only` | [`LICENSE`](LICENSE), as above | Yes, on 2026-12-22, as the file's header says: the browser's half only, the window and the image origin as arguments, the hook registered once (editor.md §12.1) |
| `admin/src/rich-text/preview/frontend2/site.css` (the page around a body, the column and the content rules) | website_frontend2, `src/scss/global.scss`, `src/pages/Post.module.scss` and `src/components/PageRenderer.module.scss`, compiled | commit `8108c88ee4bf2a9474e7d542a6a8a46b667ddca1` | `AGPL-3.0-only` | [`LICENSE`](LICENSE), as above | Yes, on 2026-12-22, as the file's header says: plain class names, and without the rules and tokens that no body uses (editor.md §12.1) |
| `admin/src/rich-text/preview/frontend2/site.css` (the first rules, for the document and the elements of content-v1) | modern-normalize (npm), as above | 3.0.1 | `MIT` (Copyright (c) Sindre Sorhus, Jonathan Neal, Nicolas Gallagher) | `admin/src/rich-text/LICENSE.modern-normalize`; the file's comment holds the notice too | Yes: only the rules that reach content-v1 |
| `admin/src/rich-text/preview/angular/process-custom-tags.ts` | [website_frontend](https://github.com/Verseghy/website_frontend), `apps/frontend/src/app/modules/shared/components/page-renderer/page-renderer.component.ts`, lines 24 to 63 | commit `f74c765cb29f50e96ece14e006daf57894734157` | `MPL-2.0` | `admin/src/rich-text/preview/angular/LICENSE`, a byte copy of website_frontend's `LICENSE` at that commit | Yes, on 2026-12-25, as the file's header says: the lines themselves are byte for byte, and a function around them stands in for the rest of their module (editor.md §12.1). See the note on website_frontend's licence below |
| `admin/src/rich-text/preview/angular/site.css` | website_frontend, `apps/frontend/src/styles.scss` and, below `apps/frontend/src/app/`, `app.component.scss`, `modules/posts/components/posts/posts.component.scss`, `modules/information/components/information/information.component.scss` and `modules/shared/components/page-renderer/page-renderer.component.scss`, compiled | commit `f74c765cb29f50e96ece14e006daf57894734157` | `MPL-2.0` | `admin/src/rich-text/preview/angular/LICENSE`, as above | Yes, on 2026-12-25, as the file's header says: compiled and scoped as the site's build does it, with named scopes, and without the rules of what stands around a body (editor.md §12.1) |
| `admin/src/i18n/hu.ts` (the inherited `ra.*` strings) | [ra-language-hungarian](https://github.com/phelion/ra-language-hungarian) | 1.4.0, commit `043a984f32c1d5ec7170033fb2f4d22bad1be86a` (its `index.js` equals the npm tarball's, whose integrity matches npm's `dist.integrity`) | `MIT` | `admin/src/i18n/LICENSE.ra-language-hungarian` | Yes. The inherited strings were reviewed one by one and adapted, and backend3's own keys were added ([ADR 0021](docs/design/adr/0021-hungarian-only-admin-ui.md)) |

Notes:

- **website_frontend's licence.** Its `LICENSE` holds the text of the Mozilla
  Public License 2.0, while the `license` field of its `package.json` says
  `MIT`. The licence file governs, so what is copied from it is recorded, and
  kept, as `MPL-2.0` ([editor.md](docs/design/editor.md) §13.1). MPL-2.0 holds
  file by file: a change to one of the two files above stays under it, and the
  rest of the admin is not affected. Its section 3.3 allows them in a work
  under this repository's licence, because no file of website_frontend has the
  "Incompatible With Secondary Licenses" notice of the licence's Exhibit B.
- **The ra-language-hungarian licence file.** Neither the 1.4.0 npm tarball
  nor the upstream repository ships a licence file; the README says the
  translation is MIT-licensed and `package.json` says `"license": "MIT"`. As
  ADR 0021 section 1 directs, `LICENSE.ra-language-hungarian` therefore holds
  the standard MIT text with the copyright holder named in the package's
  `author` field and the years of its npm publish history.
- **How the admin was installed.** shadcn CLI 4.22.1 (with `@shadcn/registry`
  0.2.0), Node.js 24, from the repository root with a throwaway `HOME`:
  `shadcn init --template vite --preset vega --name admin https://marmelab.com/shadcn-admin-kit/r/v2.0.0/admin.json`.
  The registry's `~/AGENTS.md` target resolved to `admin/AGENTS.md`; the root
  `AGENTS.md` and the home directory were left untouched
  ([ADR 0004](docs/design/adr/0004-admin-ui-lives-in-admin-and-ships-in-the-backend3-image.md),
  O57). `admin/CLAUDE.md` describes how to re-run the CLI safely.
- **The admin scaffold.** The Vite project files that the CLI copied from
  shadcn/ui's `templates/vite-app` at commit
  `e55b60b1014cccfb9ac62f97e0d20b5b649f4a54` (MIT, Copyright (c) 2023 shadcn,
  `admin/src/components/ui/LICENSE`) are configuration boilerplate:
  `admin/.prettierrc` (unchanged), `admin/components.json` (written by the
  CLI), and `admin/eslint.config.js`, `admin/index.html`, `admin/tsconfig.json`,
  `admin/tsconfig.app.json`, `admin/tsconfig.node.json`, `admin/vite.config.ts`,
  `admin/.gitignore`, `admin/.prettierignore` and `admin/package.json`
  (all changed for backend3). The template's `src/main.tsx`, `src/App.tsx` and
  `README.md` were replaced by backend3's own files.

## Test fixtures from third parties

Test inputs whose text a third party wrote, or a third-party service
generated, and which the project captured or copied (editor.md §13.1,
[ADR 0043](docs/design/adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md)
§6). None of them is built into the admin or the binary.
`admin/test/fixtures/youtube/README.md` and
`admin/test/fixtures/third_party/roosterjs/README.md` describe each file.

| Path | Source | Captured or copied | Licence | Licence file | Modified |
|---|---|---|---|---|---|
| `admin/test/fixtures/youtube/`: the 18 files `youtube-embed-dialog-*.html`, `youtube-embed-context-menu-*.html`, `youtube-share-link-*.txt`, `youtube-context-menu-url-*.txt`, `youtube-watch-url-playlist.txt` and `youtube-shorts-url.txt` | Output of YouTube (youtube.com): its Share > Embed code, share links, the player menu's copies and page links, the generator of the markup | 2026-10-25, desktop Chrome, signed out (research: youtube-embed §0) | Not under the repository licence; no licence is claimed for the generated markup (editor.md §13.1) | None | Yes, 12 files: each live `si` value replaced with an invented token (`invented_si-000N`); the others are verbatim |
| `admin/test/fixtures/youtube/youtube-dev-sample-autoplay-origin.html` | Google's [YouTube Embedded Players and Player Parameters](https://developers.google.com/youtube/player_parameters), the code sample of "Embed a player using an `<iframe>` tag" | 2026-10-25 (the page showed "Last updated 2026-10-15 UTC") | `Apache-2.0`, as the page states for its code samples | `admin/test/fixtures/youtube/LICENSE.apache-2.0`, the text of <https://www.apache.org/licenses/LICENSE-2.0.txt> | No |
| `admin/test/fixtures/youtube/youtube-documented-embed-listtype-playlist.txt` | the same page, "Loading a playlist": the `listType=playlist` embed address | 2026-10-25 | `Apache-2.0` | `admin/test/fixtures/youtube/LICENSE.apache-2.0` | No |
| `admin/test/fixtures/third_party/roosterjs/`: the 4 files `roosterjs-excel-online-*.html` and `roosterjs-word-online-*.html` | [roosterjs](https://github.com/microsoft/roosterjs), `packages/roosterjs-content-model-plugins/test/paste/e2e/cmPasteFromExcelOnlineTest.ts` and `cmPasteFromWacTest.ts`: the `rawHtml` clipboard strings of Excel and Word for the web (editor.md §13.1) | commit `fc2d5c290d57001d73215d71109993522a2a8f64` (2026-10-23) | `MIT` (Copyright (c) Microsoft Corporation) | `admin/test/fixtures/third_party/roosterjs/LICENSE`, a byte copy of roosterjs' `LICENSE` at that commit | Yes: each file is one string literal of the test file with its JavaScript escapes decoded; the markup and text are otherwise unchanged |

The other files of `admin/test/fixtures/youtube/` are the project's own,
under the repository licence: three rebuilt after the shapes that YouTube
Help prints (`youtube-help-*.html`), three constructed from the parameters
that the developer documentation describes, one Mix link built after the
shape of a link on a YouTube page, and one address typed by hand.
The paste fixtures of `admin/test/fixtures/paste/` are the project's own
too: synthetic documents shaped like Google Docs, Google Sheets,
LibreOffice, Safari and web-page clipboards, with invented text (its
README).

## Marks of other organisations

Pictures that the public site shows and that show the name or the mark of
another organisation. They are committed as data for the `seed_release1` task,
which stores them in the media library
([ADR 0142](docs/design/adr/0142-the-release-1-seed-as-the-last-step-of-the-import.md);
research: DECISIONS R9 (D18)). None of them is under this repository's
licence: each mark belongs to its owner, and the picture is here only so that
backend3 can show it where the site shows it today, as a link to the school's
page about that programme.

| Path | What it shows | Source | Licence | Modified |
|---|---|---|---|---|
| `data/seed/release1/hatartalanul.jpg` | the mark of the „Határtalanul” programme | [website_frontend](https://github.com/Verseghy/website_frontend), `apps/frontend/src/assets/banners/hatartalanul.jpg`, commit `33bcfab4a28f2a7043fa4232def2d3a882770e20` | Not under the repository licence; a mark of a third party | No |
| `data/seed/release1/ntp.png` | the mark of the Nemzeti Tehetség Program | the same directory and commit, `ntp.png` | Not under the repository licence; a mark of a third party | No |
| `data/seed/release1/bazisintezmeny_logo.png` | the mark of the Oktatási Hivatal's bázisintézmény title | the same directory and commit, `bazisintezmeny_logo.png` | Not under the repository licence; a mark of a third party | No |

## Generated starting points

`loco new` 1.2.0 (the [`loco`](https://crates.io/crates/loco/1.2.0) CLI crate,
`Apache-2.0`, whose `LICENSE` is byte-identical to `.claude/skills/loco/LICENSE`)
generated the first version of the Rust application from its `base_template/`:
`loco new --name backend3 --db postgres --bg queue-postgres --assets none`.
backend3 then removed what it does not use and rewrote the rest. These files
are generator output that backend3 owns and changes freely; they are listed so
the origin of the text that remains is clear.

| Path | From the template | Modified |
|---|---|---|
| `AGENTS.md` | `base_template/AGENTS.md`; its sections "Read this first", "The three rules that prevent most mistakes" and "More" keep Loco's text | Yes: extended for backend3 as [ADR 0024](docs/design/adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md) section 2 requires, and its gate replaced by CI's |
| `.cargo/config.toml` | `base_template/.cargo/config.toml.t` (the `loco` and `loco-tool` aliases) | Yes: comments added |
| `Cargo.toml`, `src/`, `migration/`, `config/`, `tests/` | `base_template/` (the app skeleton) | Yes: rewritten; the generated auth controller, users model, mailers, views, demo worker and fixtures were removed |
