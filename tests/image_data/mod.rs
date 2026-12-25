//! The image carries the repository's `data/` directory at `/app/data/`, and
//! the committed resolution file there is valid (ADR 0045; data-migration.md
//! §4.1, §8.2; research: DECISIONS R9, D12).
//!
//! The import's `resolutions` argument defaults to
//! `/app/data/import/resolutions.toml`, and the nightly rehearsal and the
//! cut-over run with that default, so the image must ship the file. Only
//! Pipelines-as-Code builds the image, after a merge (ADR 0022 §1): a PR
//! whose runtime stage stopped copying `data/` would pass every GitHub
//! Actions job and break the first import after it. These tests read the
//! `Containerfile` instead, the way `scripts/ci/check-toolchain.sh` checks
//! its static rules:
//!
//! - the runtime stage copies `/src/data/` from the rust stage to
//!   `/app/data/`, the rust stage works in `/src` and copies the whole build
//!   context there, and `.containerignore` keeps `data/` in the context;
//! - the default `resolutions` path is the committed
//!   `data/import/resolutions.toml` under `/app/`;
//! - the committed file passes the importer's own validation and its size
//!   limit, so a broken list fails the PR, not the nightly;
//! - `data/import/` and `data/seed/release1/` hold only the files that their
//!   READMEs allow;
//! - the committed release-1 seed passes the `seed_release1` task's own
//!   validation, and its pictures are the reviewed ones (ADR 0142);
//! - data-migration.md §8.2 documents exactly the sections and fields of the
//!   schema (`domain::import_mysql::resolutions::Section`).
//!
//! The Containerfile check is a function, [`check_runtime_copies_data`],
//! with tests of its own on changed copies of the file, so it is known to
//! fail when the line goes.
//!
//! One more check reads the Containerfile for the same reason: the runtime
//! stage sets the allocator threshold ([`check_mmap_threshold`]) that the
//! memory bound of password hashing rests on
//! (`backend3::domain::hashing_limits`).
//!
//! The admin's compressed copies (ADR 0055) are checked in the image build
//! itself, by `admin/scripts/check-precompressed.mjs`. Here,
//! [`check_admin_copies`] makes sure that the admin stage runs it on the
//! files that the image gets.

use std::{collections::BTreeSet, fs};

use backend3::domain::{
    hashing_limits::ARGON2ID_MEMORY_KIB,
    import_mysql::{
        options::DEFAULT_RESOLUTIONS,
        resolutions::{self, MAX_FILE_BYTES, Section},
    },
    release1_seed::{self, DEFAULT_SEED_DIR, MAX_PICTURE_BYTES, MAX_SEED_BYTES, SEED_FILE},
};

use crate::support::repository_root;

/// The instruction that ships `data/`, as [`instructions`] normalises it.
const COPY_DATA: &str = "COPY --from=rust /src/data/ /app/data/";

/// The text of a file of the repository.
fn read(relative: &str) -> String {
    fs::read_to_string(repository_root().join(relative))
        .unwrap_or_else(|error| panic!("{relative}: {error}"))
}

/// The instructions of a Containerfile: comment lines and blank lines
/// dropped, continuation lines (`\` at the end) joined, and runs of white
/// space reduced to one space.
fn instructions(containerfile: &str) -> Vec<String> {
    let mut instructions = Vec::new();
    let mut current = String::new();
    for line in containerfile.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || (trimmed.is_empty() && current.is_empty()) {
            continue;
        }
        let (part, continues) = match trimmed.strip_suffix('\\') {
            Some(part) => (part, true),
            None => (trimmed, false),
        };
        current.push(' ');
        current.push_str(part);
        if !continues {
            let instruction = current.split_whitespace().collect::<Vec<_>>().join(" ");
            if !instruction.is_empty() {
                instructions.push(instruction);
            }
            current.clear();
        }
    }
    instructions
}

/// The stages of a Containerfile: each `FROM ... AS <name>` with the
/// instructions that follow it, up to the next `FROM`.
fn stages(containerfile: &str) -> Vec<(String, Vec<String>)> {
    let mut stages: Vec<(String, Vec<String>)> = Vec::new();
    for instruction in instructions(containerfile) {
        let words: Vec<&str> = instruction.split(' ').collect();
        if words[0].eq_ignore_ascii_case("FROM") {
            let name = match words.as_slice() {
                [.., keyword, name] if keyword.eq_ignore_ascii_case("AS") => (*name).to_owned(),
                _ => String::new(),
            };
            stages.push((name, Vec::new()));
        } else if let Some((_, body)) = stages.last_mut() {
            body.push(instruction);
        }
    }
    stages
}

/// Checks that `containerfile` ships `data/` at `/app/data/`: its last
/// stage is `runtime` and holds [`COPY_DATA`], and its `rust` stage works in
/// `/src` and copies the whole build context there (`COPY . .`), so that
/// `/src/data/` exists.
///
/// - `containerfile`: the text of a Containerfile.
///
/// Returns what is missing.
fn check_runtime_copies_data(containerfile: &str) -> Result<(), String> {
    let stages = stages(containerfile);
    let Some((last, runtime)) = stages.last() else {
        return Err("the Containerfile has no stage".to_owned());
    };
    if last != "runtime" {
        return Err(format!(
            "the last stage is {last:?}, not runtime, the stage that is the image"
        ));
    }
    if !runtime.iter().any(|instruction| instruction == COPY_DATA) {
        return Err(format!(
            "the runtime stage does not copy data/: it needs `{COPY_DATA}`, so that the image \
             holds {DEFAULT_RESOLUTIONS}, the default of the import's resolutions argument"
        ));
    }
    let Some((_, rust)) = stages.iter().find(|(name, _)| name == "rust") else {
        return Err("the Containerfile has no rust stage".to_owned());
    };
    let workdir = rust
        .iter()
        .rposition(|instruction| instruction == "WORKDIR /src");
    let copy_all = rust
        .iter()
        .position(|instruction| instruction == "COPY . .");
    match (workdir, copy_all) {
        (Some(workdir), Some(copy_all)) if workdir < copy_all => Ok(()),
        _ => Err(
            "the rust stage does not copy the build context into /src (`WORKDIR /src`, then \
             `COPY . .`), so /src/data/ is not there to copy"
                .to_owned(),
        ),
    }
}

#[test]
fn the_runtime_stage_copies_data_into_the_image() {
    check_runtime_copies_data(&read("Containerfile")).unwrap_or_else(|problem| panic!("{problem}"));
}

#[test]
fn the_check_fails_when_the_runtime_stage_stops_copying_data() {
    let containerfile = read("Containerfile");
    let line = format!("{COPY_DATA}\n");
    assert!(
        containerfile.contains(&line),
        "the Containerfile has no {COPY_DATA:?} line"
    );

    let without = containerfile.replace(&line, "");
    assert_eq!(
        check_runtime_copies_data(&without),
        Err(format!(
            "the runtime stage does not copy data/: it needs `{COPY_DATA}`, so that the image \
             holds /app/data/import/resolutions.toml, the default of the import's resolutions \
             argument"
        ))
    );

    // The same line in another stage does not put data/ into the image.
    let in_rust_stage = without.replace("WORKDIR /src\n", &format!("WORKDIR /src\n{line}"));
    assert!(check_runtime_copies_data(&in_rust_stage).is_err());

    // Another destination, or a part of data/ only, is not the line either.
    for changed in [
        "COPY --from=rust /src/data/import/ /app/data/import/\n",
        "COPY --from=rust /src/data/ /app/\n",
    ] {
        assert!(
            check_runtime_copies_data(&containerfile.replace(&line, changed)).is_err(),
            "{changed}"
        );
    }

    // A continuation line and extra spaces are still the line.
    let split = containerfile.replace(&line, "COPY   --from=rust \\\n    /src/data/ /app/data/\n");
    assert_eq!(check_runtime_copies_data(&split), Ok(()));

    // Without the build context in /src there is no /src/data/ to copy.
    let no_context = containerfile.replace("COPY . .\n", "COPY src/ src/\n");
    assert!(check_runtime_copies_data(&no_context).is_err());

    // A runtime stage that is not the last one is not the image.
    let later = format!("{containerfile}\nFROM scratch AS extra\n");
    assert!(check_runtime_copies_data(&later).is_err());
}

/// Checks that the last stage of `containerfile`, the image, sets
/// `MALLOC_MMAP_THRESHOLD_` to at most the size of an Argon2id block, so that
/// glibc gives the block back to the system when a hash is done.
///
/// - `containerfile`: the text of a Containerfile.
///
/// Returns what is wrong.
fn check_mmap_threshold(containerfile: &str) -> Result<(), String> {
    let stages = stages(containerfile);
    let set = stages
        .last()
        .into_iter()
        .flat_map(|(_, image)| image)
        .filter_map(|instruction| instruction.strip_prefix("ENV "))
        .flat_map(|variables| variables.split(' '))
        .filter_map(|variable| variable.strip_prefix("MALLOC_MMAP_THRESHOLD_="))
        .next_back();
    let largest = ARGON2ID_MEMORY_KIB * 1024;
    match set.map(str::parse::<usize>) {
        Some(Ok(bytes)) if (1..=largest).contains(&bytes) => Ok(()),
        _ => Err(format!(
            "the image sets MALLOC_MMAP_THRESHOLD_ to {set:?}; password hashing keeps to its \
             memory bound only with a number of bytes from 1 to {largest} \
             (src/domain/hashing_limits.rs)"
        )),
    }
}

#[test]
fn the_image_gives_the_memory_of_a_password_hash_back() {
    let containerfile = read("Containerfile");
    check_mmap_threshold(&containerfile).unwrap_or_else(|problem| panic!("{problem}"));

    let line = "ENV MALLOC_MMAP_THRESHOLD_=1048576\n";
    assert!(containerfile.contains(line), "no {line:?}");
    for (changed, passes) in [
        ("", false),
        // Above Argon2id's 19 MiB, and no number of bytes.
        ("ENV MALLOC_MMAP_THRESHOLD_=19922945\n", false),
        ("ENV MALLOC_MMAP_THRESHOLD_=0\n", false),
        ("ENV MALLOC_MMAP_THRESHOLD_=1M\n", false),
        // Another stage is not the image.
        (
            "ENV MALLOC_MMAP_THRESHOLD_=1048576\nFROM scratch AS extra\n",
            false,
        ),
        ("ENV MALLOC_MMAP_THRESHOLD_=19922944\n", true),
        ("ENV A=b \\\n    MALLOC_MMAP_THRESHOLD_=1048576\n", true),
    ] {
        let checked = check_mmap_threshold(&containerfile.replace(line, changed));
        assert_eq!(checked.is_ok(), passes, "{changed:?}: {checked:?}");
    }
}

/// The instruction that ships the built admin, as [`instructions`]
/// normalises it.
const COPY_ADMIN: &str =
    "COPY --from=admin --chown=0:0 /opt/app-root/src/admin/dist/ /app/admin/dist/";

/// Checks that the admin's files reach the image with their compressed
/// copies: the admin stage runs `check-precompressed.mjs` after the build, in
/// the same instruction, and the image takes the whole `dist/` from there.
///
/// - `containerfile`: the text of a Containerfile.
///
/// Returns what is missing.
fn check_admin_copies(containerfile: &str) -> Result<(), String> {
    let stages = stages(containerfile);
    let checked = stages
        .iter()
        .filter(|(name, _)| name == "admin")
        .flat_map(|(_, admin)| admin)
        .filter_map(|instruction| instruction.split_once("npm run build && "))
        .any(|(_, after)| {
            after
                .split(" && ")
                .any(|command| command == "node scripts/check-precompressed.mjs dist")
        });
    if !checked {
        return Err(
            "the admin stage does not run `node scripts/check-precompressed.mjs dist` after \
             `npm run build`"
                .to_owned(),
        );
    }
    let copied = stages
        .last()
        .is_some_and(|(_, image)| image.iter().any(|instruction| instruction == COPY_ADMIN));
    if !copied {
        return Err(format!("the image does not get all of dist/: {COPY_ADMIN}"));
    }
    Ok(())
}

#[test]
fn the_image_gets_the_compressed_copies_of_the_admin() {
    let containerfile = read("Containerfile");
    check_admin_copies(&containerfile).unwrap_or_else(|problem| panic!("{problem}"));

    let script = "admin/scripts/check-precompressed.mjs";
    assert!(repository_root().join(script).is_file(), "{script}");

    for (line, changed) in [
        (" && node scripts/check-precompressed.mjs dist \\\n", ""),
        (
            "check-precompressed.mjs dist",
            "check-precompressed.mjs src",
        ),
        (
            "admin/dist/ /app/admin/dist/",
            "admin/dist/*.html /app/admin/dist/",
        ),
    ] {
        assert!(containerfile.contains(line), "no {line:?}");
        let checked = check_admin_copies(&containerfile.replace(line, changed));
        assert!(checked.is_err(), "{changed:?}");
    }
}

/// Whether the glob `pattern` matches all of `name`, one path segment, as
/// the build context's ignore files read a segment (Go's
/// `filepath.Match`): `*` is any run of characters, `?` any one character,
/// `[...]` one character of a class (ranges `a-z`, negated by a leading `^`
/// or `!`), and `\` makes the next character literal.
///
/// - `pattern`: one segment of a `.containerignore` pattern.
/// - `name`: the segment it is matched against.
///
/// A class that never closes cannot be read, and counts as a match, so the
/// check errs on the side of refusing a pattern.
fn segment_matches(pattern: &[char], name: &[char]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some(('*', rest)) => (0..=name.len()).any(|skip| segment_matches(rest, &name[skip..])),
        Some(('?', rest)) => !name.is_empty() && segment_matches(rest, &name[1..]),
        Some(('[', rest)) => {
            let Some((&first, after)) = name.split_first() else {
                return false;
            };
            match class_matches(rest, first) {
                Some((matched, after_class)) => matched && segment_matches(after_class, after),
                None => true,
            }
        }
        Some(('\\', rest)) => match rest.split_first() {
            Some((literal, rest)) => {
                name.first() == Some(literal) && segment_matches(rest, &name[1..])
            }
            None => true,
        },
        Some((literal, rest)) => name.first() == Some(literal) && segment_matches(rest, &name[1..]),
    }
}

/// Reads the character class that starts `class` (just after its `[`):
/// whether `character` is in it, and the pattern after its `]`, or `None`
/// when it never closes. A `]` right after the `[` (or after the negation)
/// is a member, as in Go's `filepath.Match`.
fn class_matches(class: &[char], character: char) -> Option<(bool, &[char])> {
    let (negated, mut rest) = match class.split_first() {
        Some(('^' | '!', rest)) => (true, rest),
        _ => (false, class),
    };
    let mut matched = false;
    let mut first = true;
    loop {
        let (&start, after) = rest.split_first()?;
        if start == ']' && !first {
            return Some((matched != negated, after));
        }
        first = false;
        let (start, after) = match (start, after.split_first()) {
            ('\\', Some((&escaped, after))) => (escaped, after),
            _ => (start, after),
        };
        let (end, after) = match after {
            ['-', end, after @ ..] if *end != ']' => match (end, after.split_first()) {
                ('\\', Some((&escaped, after))) => (escaped, after),
                _ => (*end, after),
            },
            _ => (start, after),
        };
        matched |= (start..=end).contains(&character);
        rest = after;
    }
}

/// Whether a `.containerignore` pattern can leave `data/`, or a file below
/// it, out of the build context: its first path segment matches `data`.
///
/// - `pattern`: one line of `.containerignore`, without comments.
///
/// A re-include (`!`) is refused too, since `data/` needs none, and a
/// pattern that starts with `**` matches every path.
fn covers_data(pattern: &str) -> bool {
    let mut path = pattern.trim_start_matches('!').trim_start_matches('/');
    while let Some(rest) = path.strip_prefix("./") {
        path = rest.trim_start_matches('/');
    }
    let first: Vec<char> = path.split('/').next().unwrap_or_default().chars().collect();
    let data: Vec<char> = "data".chars().collect();
    segment_matches(&first, &data)
}

#[test]
fn the_build_context_keeps_data() {
    // .containerignore lists paths that never reach the builder; none of
    // them may cover data/ or a file under it.
    let ignored: Vec<String> = read(".containerignore")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect();
    assert!(!ignored.is_empty(), ".containerignore lists nothing");
    for pattern in &ignored {
        assert!(
            !covers_data(pattern),
            ".containerignore pattern {pattern:?} can leave data/ out of the image"
        );
    }
}

#[test]
fn the_build_context_check_refuses_every_pattern_that_matches_data() {
    for pattern in [
        "data",
        "data/",
        "/data",
        "./data",
        "data/import/",
        "data/import/resolutions.toml",
        "data*",
        "d*",
        "d*/",
        "*",
        "*/",
        "**",
        "**/resolutions.toml",
        "*/import",
        "?ata",
        "????",
        "d?t?",
        "[d]ata",
        "[a-e]ata",
        "[^x]ata",
        "[!x]ata",
        "da[s-u]a",
        "d\\ata",
        "!data/import/",
        "[data",
    ] {
        assert!(covers_data(pattern), "{pattern:?} covers data/");
    }
    for pattern in [
        "target/",
        "admin/dist/",
        ".env.*",
        "config/*.local.yaml",
        "dat",
        "datas",
        "data.bak",
        "?",
        "???",
        "?????",
        "[^d]ata",
        "[a-c]ata",
        "da[^t]a",
        "x*",
        "*x",
        "d\\*",
        "docs/data",
    ] {
        assert!(!covers_data(pattern), "{pattern:?} does not cover data/");
    }
}

#[test]
fn the_default_resolutions_path_is_the_committed_file_in_the_image() {
    let in_repository = DEFAULT_RESOLUTIONS
        .strip_prefix("/app/")
        .expect("the default lies under /app/, where the image keeps data/");
    assert_eq!(in_repository, "data/import/resolutions.toml");
    assert!(
        repository_root().join(in_repository).is_file(),
        "{in_repository} is not committed"
    );
}

#[test]
fn the_committed_resolution_file_is_valid() {
    let path = repository_root().join("data/import/resolutions.toml");
    let length = fs::metadata(&path).expect("the resolution file").len();
    assert!(
        length <= MAX_FILE_BYTES,
        "the resolution file has {length} bytes, more than the task reads"
    );
    let text = fs::read_to_string(&path).expect("the resolution file is UTF-8");
    resolutions::parse(&text).unwrap_or_else(|errors| {
        panic!("data/import/resolutions.toml is not a valid resolution file: {errors}")
    });
}

/// Fails unless `directory` holds exactly the files `allowed` and its
/// `README.md` lists each of them in its table.
///
/// - `directory`: a directory of the repository.
/// - `allowed`: the names of its files, `README.md` included.
fn assert_holds_only(directory: &str, allowed: &BTreeSet<String>) {
    let listed: BTreeSet<String> = fs::read_dir(repository_root().join(directory))
        .expect(directory)
        .map(|entry| {
            entry
                .expect("an entry of the directory")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(
        &listed, allowed,
        "{directory}/ holds other files than README.md allows; change the README (and this \
         test) first if a new file belongs there"
    );
    let readme = read(&format!("{directory}/README.md"));
    let rows = readme.lines().filter(|line| line.starts_with("| `"));
    assert_eq!(rows.count(), allowed.len(), "{directory}/README.md");
    for file in allowed {
        assert!(
            readme.contains(&format!("| `{file}` |")),
            "{directory}/README.md does not list {file}"
        );
    }
}

#[test]
fn data_import_holds_only_the_files_its_readme_allows() {
    let allowed = BTreeSet::from(["README.md".to_owned(), "resolutions.toml".to_owned()]);
    assert_holds_only("data/import", &allowed);
}

#[test]
fn the_committed_release_1_seed_is_valid_and_its_pictures_are_the_reviewed_ones() {
    let in_repository = DEFAULT_SEED_DIR
        .strip_prefix("/app/")
        .expect("the default lies under /app/, where the image keeps data/");
    assert_eq!(in_repository, "data/seed/release1");
    let directory = repository_root().join(in_repository);
    let length = |file: &str| fs::metadata(directory.join(file)).expect(file).len();

    // The task's own reading of the file, so that a seed that it would refuse
    // fails the PR and not the cut-over.
    assert!(length(SEED_FILE) <= MAX_SEED_BYTES, "{SEED_FILE}");
    let text = read(&format!("{in_repository}/{SEED_FILE}"));
    let seed = release1_seed::parse(&text).unwrap_or_else(|error| panic!("{SEED_FILE}: {error}"));
    let mut files = BTreeSet::from(["README.md".to_owned(), SEED_FILE.to_owned()]);
    for banner in &seed.banners {
        let name = banner.picture.name.as_str();
        assert!(length(name) <= MAX_PICTURE_BYTES, "{name}");
        let bytes = fs::read(directory.join(name)).expect(name);
        banner
            .picture
            .check_bytes(&bytes)
            .unwrap_or_else(|error| panic!("{error}"));
        files.insert(name.to_owned());
    }
    assert_holds_only(in_repository, &files);

    // The pinned commit, which both files name, and the marks' rows.
    let commit = "33bcfab4a28f2a7043fa4232def2d3a882770e20";
    let third_party = read("THIRD_PARTY.md");
    for (file, text) in [
        ("README.md", read(&format!("{in_repository}/README.md"))),
        (SEED_FILE, text),
        ("THIRD_PARTY.md", third_party.clone()),
    ] {
        assert!(text.contains(commit), "{file} does not name {commit}");
    }
    for banner in &seed.banners {
        let path = format!("| `{in_repository}/{}` |", banner.picture.name.as_str());
        assert!(
            third_party.contains(&path),
            "THIRD_PARTY.md has no row {path}"
        );
    }
}

/// The rows of the schema table of data-migration.md §8.2: each section's
/// key, its defect id and its fields, in the table's order.
fn documented_schema() -> Vec<(String, String, Vec<String>)> {
    let document = read("docs/design/data-migration.md");
    let section = document
        .split_once("\n### 8.2 The resolution file\n")
        .expect("section 8.2")
        .1;
    let section = section
        .split_once("\n## ")
        .map_or(section, |(body, _)| body);
    section
        .lines()
        .filter_map(|line| line.strip_prefix("| `[["))
        .map(|row| {
            let (key, rest) = row.split_once("]]`").expect("a section key");
            let cells: Vec<&str> = rest.split('|').map(str::trim).collect();
            let fields = cells[2]
                .split('`')
                .skip(1)
                .step_by(2)
                .map(str::to_owned)
                .collect();
            (key.to_owned(), cells[1].to_owned(), fields)
        })
        .collect()
}

#[test]
fn the_design_documents_every_section_and_field_of_the_schema() {
    let documented = documented_schema();
    let built: Vec<(String, String, Vec<String>)> = Section::ALL
        .iter()
        .map(|section| {
            (
                section.key().to_owned(),
                section.defect().to_owned(),
                section
                    .fields()
                    .iter()
                    .map(|field| (*field).to_owned())
                    .collect(),
            )
        })
        .collect();
    assert!(!documented.is_empty(), "no schema row found in section 8.2");
    assert_eq!(documented, built);
}
