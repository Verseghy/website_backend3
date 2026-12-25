# data/seed/release1

What the public site has in its code today and backend3 serves from the
cut-over on: the partner banners with their pictures, the site settings and
one Diáktoll issue
([ADR 0019](../../../docs/design/adr/0019-scope-parity-tracking-retired-features-release-1-additions.md)
§5). The `seed_release1` task writes them once, right after the legacy import
([ADR 0142](../../../docs/design/adr/0142-the-release-1-seed-as-the-last-step-of-the-import.md);
[data-migration.md](../../../docs/design/data-migration.md) §13 item 7). The
image ships this directory as `/app/data/seed/release1/`, the default of the
task's `seed` argument.

## What may be committed here

Exactly these files, which `tests/image_data/` checks:

| File | What it is |
|---|---|
| `README.md` | this file |
| `seed.toml` | the values, with the SHA-256 of each picture. `src/domain/release1_seed.rs` has its form and its rules. |
| `hatartalanul.jpg` | the picture of the first banner |
| `ntp.png` | the picture of the second banner |
| `bazisintezmeny_logo.png` | the picture of the third banner |

Every value and every picture is what the public site shows. They come from
`Verseghy/website_frontend` at commit
`33bcfab4a28f2a7043fa4232def2d3a882770e20`, where the pictures are in
`apps/frontend/src/assets/banners/`, except the title and the date of the
Diáktoll issue, which the site does not show. An agent prepared the files, and
the maintainer reviewed them on 2026-12-25 (research: DECISIONS R9 (D17), R91
(D420, D421)).

The three pictures are byte copies of that commit's. They are other
organisations' marks and not under this repository's licence: `THIRD_PARTY.md`
lists them (research: DECISIONS R9 (D18)).

## What never goes into it

Nothing that the public site does not show: no name, address or number of a
person beyond the contact details that the site's footer shows today, the
address for feedback about the site included, and nothing from the legacy
database. The issue's PDF is not here either. The media library has it from
the old site, and the task refuses to run when it does not.

## When it changes

Change the files only before the cut-over, when the site's own values change:
the new values in `seed.toml`, and the new commit here, there and in
`THIRD_PARTY.md`. After the cut-over the editors change the content in the
admin. A changed file is another seed then, and the task refuses it over the
rows of the first (ADR 0142 §2).

**A changed picture gets a new file name**: in this directory and in the table
above, in `seed.toml` with its SHA-256, and in `THIRD_PARTY.md`. The database is
made anew before each run, but the uploads volume is not: staging's copy keeps
the pictures of earlier nights, and production's volume keeps those of a window
that was rolled back. The task never replaces a file, so it would refuse other
bytes under the old name there, every night, until somebody removed the old
file by hand.
