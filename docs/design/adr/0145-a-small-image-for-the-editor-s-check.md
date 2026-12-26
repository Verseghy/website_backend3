# 0145. A small image for the editor's check

- Status: Accepted (2026-12-26)
- Decision questions: the form in which staging gets the program that checks whether the body editor keeps every stored body. The maintainer answered it on 2026-12-26 as item D434 of the third decision register (research: DECISIONS R93 (D434)); the question, the answer and its consequence are in the Context. What goes beyond that answer (sections 2 to 5) is written down as built. It amends [ADR 0022](0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md) §1, §3 and §4, one bullet of [ADR 0012](0012-delivery-review-commits-and-licensing.md) §4 and one limit in [ADR 0038](0038-licence-notices-of-the-bundled-admin-packages.md) §1.

## Context

The check has two parts ([editor.md](../editor.md) §13.4, "As built"). `backend3-cli task export_rich_text_bodies` writes the stored bodies into a file, and a Node.js program runs the body editor over that file. The backend3 image has the first part and no Node.js, so staging cannot run the second.

The register asked: "In which form should staging get the program that checks whether the editor keeps every imported text unchanged?" The maintainer answered on 2026-12-26: **"A small image of its own"**. The register gave this consequence: "The build that makes the backend3 image also makes a second, small image with Node.js and the one program file, for the same commit. The job needs no installation and no network. One more image has to be built and kept up to date, and it carries the licence texts of the packages inside."

| Fact | Source |
|---|---|
| The program is one file, `editor-corpus.mjs`, 11.4 MB, which runs without `node_modules`. It holds the code of 96 npm packages: the editor's, and jsdom with what it needs. | `admin/vite.editor-corpus.config.ts`, the licence notices of its build |
| jsdom is a development dependency of `admin/`, so the licence check, which read the production dependencies only, never judged it. | ADR 0022 §4 |
| Every UBI 9 image with Node.js brings npm. `nodejs-24-minimal` is 96 MB compressed, `nodejs-24` 244 MB. | the registry's manifests, 2026-12-26 |
| Image Updater takes only tags that match `^[0-9a-f]{40}$`. | ADR 0022, Context |
| The package `website_backend3` on ghcr.io is public: its tags and images can be read without an account. A new package starts private. | read without credentials on 2026-12-26; GitHub's documentation |

## Decision

### 1. The image

`Containerfile.editor-check` builds it in two stages from one base image, `ubi9/nodejs-24-minimal`, pinned by digest. The first stage runs `npm ci` and the program's own build, and then the program over an export of one body, so that a program that does not start fails the build. The second stage adds three files to the base: the program, its licence notices and the repository's `LICENSE`, all owned by root and in `/app`.

- The entrypoint is the program, and its one argument is the directory of the export. A CronJob sets `args` alone.
- It runs under `restricted-v2`: any UID with group 0, a read-only root file system, no capability and no network. It needs no writable directory: the report goes to stdout and one sentence to stderr.
- The labels are those of the `Containerfile`, with the commit in `vcs-ref` and `org.opencontainers.image.revision`.
- npm stays in it, because the base has it. Nothing starts it.

### 2. Its name

`ghcr.io/verseghy/website_backend3:editor-check-<commit>`: the package of the backend3 image, with another form of tag.

- The cluster pulls it as it pulls backend3, without a secret. A new package would be private until somebody changed that by hand.
- Image Updater does not match the tag, so it never takes the image for a backend3 image.
- A manifest can make the tag from the backend3 image's own, so nobody sets it by hand and no second updater rule is needed. With kustomize 5.7.1, a `replacements` entry that takes the source's part 1 with the delimiter `:` and puts it in the target's part 2 with the delimiter `-` turns `website_backend3:editor-check-TAG` into `website_backend3:editor-check-<commit>`. **The kustomization that does this must have no `images` entry for `website_backend3` itself**: kustomize matches such an entry by the name without the tag, gives the job's image the server's tag first, and the replacement then makes a tag that does not exist. An entry in a base that does not hold the job is fine.

Nothing in this repository reads the package's tags but `scripts/ci/check-tekton.sh`.

### 3. Its build

`.tekton/push.yaml` has a second task, `trigger-editor-check-build`, with `runAfter` the first. The backend3 image waits for nothing and is pushed before the small build starts. If the small build fails, the run fails and its check on the commit names the task, and the backend3 image stays where it is. If the backend3 build fails, the small one is skipped, because without its server the program has nothing to check.

| Layer | backend3 | editor check |
|---|---|---|
| `spec.build.spec.timeout` | `30m0s` | `15m0s` |
| `oc wait --timeout` | `40m` | `25m` |
| task `timeout` | `45m0s` | `30m0s` |
| `timeouts.pipeline` | `1h30m0s`: both tasks and 15 minutes | |

The offsets are those of ADR 0022 §1. The 15 minutes are an assumption: the hub has not built this image yet. On 2026-12-26 two builds without a cache took 4m05s and 2m24s on a loaded development machine with 16 CPUs and 4 GB for the build, `npm ci` about half of the first; the hub also pulls the base image and pushes, with 4 CPUs. After three successful builds, the value follows ADR 0022's rule for measured builds. The run holds the repository's only build slot, so every push to master now holds it for the small build too.

### 4. The licence texts

The build writes `/app/licenses.txt` from what the program holds, the way ADR 0038 does it for the admin: Vite's `build.license`, completed by the plugin of `admin/scripts/licence-notices.mjs`. The list of packages is never kept by hand. The plugin learned three things for this, in both builds:

- **Further files of a package**: a `NOTICE` file, a second licence file, a list of third-party licences, and the licence file of a part that comes from somebody else, when that part is in the bundle. Today these are three files in the program, two of undici and `THIRD_PARTY_LICENSES.md` of `@tiptap/pm`, and two in the admin, that one and `LICENSE-MPL` of dompurify.
- **A text that a package does not ship.** saxes 6.0.0 names its licence, ISC, but its npm package has no licence file. The repository keeps the text of the project's own repository at that version (`admin/scripts/editor-corpus/licences/`), and the build fails when the bundled version is another one.
- **A part whose package does not name its licence.** tldts holds data made from the Public Suffix List. The list is under MPL-2.0, which the policy allows, and tldts names MIT alone. The repository keeps a notice for that one file, with the list's own header and the address of its source, as MPL-2.0 §3.2 asks. The build fails when the program no longer holds the file.

Two limits stay. Nothing finds a part of the last kind by itself; the Public Suffix List was found by reading. And, as in ADR 0038, a copyright line that stands only in a comment of a source file is not listed: the bundler removes ordinary comments, though this program is not minified.

The licences of Node.js and of the base image's packages come with the base, in `/usr/share/licenses/`, and the image's own licence is `/app/LICENSE`. The licence file of Node.js there also has the texts for two parts that their packages do not name: llhttp in undici (MIT) and the table in tr46, which is made from Unicode's data (Unicode-3.0).

`npm run licenses` now judges the packages of this program as well as the production dependencies. ADR 0027 §3 holds for them unchanged: a licence outside `allow` needs an exception that names the package, and the maintainer decides it. Four packages that jsdom brings are under such licences: `lru-cache` (BlueOak-1.0.0), `mdn-data` (CC0-1.0), and `@csstools/color-helpers` and `@csstools/css-syntax-patches-for-csstree` (both MIT-0). The maintainer accepted all four on 2026-12-26 (research: DECISIONS R94 (D439)), and each has its own entry with its reason. The texts of their licences are in `/app/licenses.txt`.

### 5. What this amends

| Amended text | Change |
|---|---|
| ADR 0022 §1, the bullet on `.tekton/push.yaml` | It creates two BuildRuns, one after the other (sections 2 and 3). |
| ADR 0022 §1, "PipelineRun `timeouts.pipeline`: the task timeout + 15 min" | Both task timeouts + 15 min. |
| ADR 0022 §3, the `Toolchain` row, as ADR 0029 §3 and ADR 0042 give it | The Node.js major and the rules for base images hold for `Containerfile.editor-check` too. |
| ADR 0022 §4, "Development-only tools do not ship in the image and are not gated." | Those in the editor check's program ship in its image and are gated. The others are not. |
| ADR 0012 §4, "The admin CI job fails when a production npm dependency has a licence outside the npm allow-list" | Also for a package in the editor check's program. |
| ADR 0038 §1, "Like Vite, it reads licence files only, not an Apache-2.0 `NOTICE` file." | It adds the `NOTICE` files and the further licence files of the packages in the JavaScript, and the licence files of their parts. Those of a package that only a stylesheet imports, and of copied code, are still left out, and the test that fails if one arrives stays. |

## Consequences

- Positive:
  - the check runs on staging with no installation and no network, with the editor of exactly the commit that the server has;
  - a pull request shows a forbidden licence in the program before any image holds it.
- Negative:
  - every push to master holds the build slot for some minutes more, so the next commit's image comes later;
  - a second base image digest has to be bumped by hand, with the `Containerfile`'s;
  - when the small build fails, no image has that commit's tag, and a job that asks for it cannot start until a later commit is built;
  - the image has npm and microdnf, which the program does not need.
- Follow-up work: the job that runs the image is a change of the staging manifests, in another repository. No job runs it yet. Its limits are in editor.md §13.4.
- What must be true in code and tests:
  - `scripts/ci/check-tekton.sh` holds both tasks, their order, the text of their scripts and every timeout, and `scripts/tests/test-check-tekton.sh` breaks each rule for each of the two builds;
  - `scripts/ci/check-toolchain.sh` holds the base image and the Node.js major of both container files;
  - `admin/scripts/editor-corpus/image.test.ts` reads `Containerfile.editor-check` and fails when a stage that the image is made from would get another file or setting, another start or other labels;
  - `admin/scripts/editor-corpus/program.build.test.ts` compares the notices with the source map and the modules of the same build: every package listed with a text, and no licence or notice file beside a bundled module or above it lost, whatever its name; `admin/scripts/licence-notices.build.test.mjs` holds the same for the files at the top of the admin's packages.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Install the program on every run | D434, the other option | The job would need the internet and about 730 packages each night, and would fail when the package server does not answer. |
| Node.js inside the backend3 image | none | The server's image, which faces the internet, would carry a runtime that only a staging job uses. |
| A package of its own on ghcr.io | none | It starts private, and Image Updater or a person would have to keep a second tag in step. |
| Both builds side by side, in two tasks | none | The small build could land on the node of the large one and take the place that it needs. The slot would be free some minutes earlier. |
| Both builds in one script | none | Nothing would show which of the two failed, and one timeout would hold both. |
| `ubi-micro` with a copied `node` | none | Its libraries would have to be picked by hand, and with no package database a scanner sees neither Node.js nor OpenSSL. |
| `ubi-micro` with packages installed by `dnf --installroot` | none | The versions would not be pinned, and each build would push a new layer of some 60 MB. The pinned base is pulled once, and a commit adds about 2 MB. |

## References

- Amends: [ADR 0022](0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md) §1, §3 and §4; [ADR 0012](0012-delivery-review-commits-and-licensing.md) §4; [ADR 0038](0038-licence-notices-of-the-bundled-admin-packages.md) §1
- Related: [ADR 0027](0027-per-package-licence-exceptions-and-the-loco-advisory-ignores.md) §3 (exceptions per package); [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §8 (`restricted-v2`); [ADR 0137](0137-ammonia-updates-by-comparison-until-the-corpus-job-exists.md) (what waits for the check on staging); [editor.md](../editor.md) §13.4; [data-migration.md](../data-migration.md) §10 (V13)
- research: DECISIONS R93 (D434)
