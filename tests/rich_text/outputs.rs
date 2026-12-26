//! What the sanitiser made of the generated inputs of P1, written to files
//! for the test of the live sink chain (editor.md §13.6, P6).
//!
//! That test needs a browser, so it is one of the admin's
//! (`admin/e2e/sink-chain.spec.ts`), and it must see what this commit's
//! sanitiser writes for fresh inputs, not a committed copy of some older
//! outputs. So the two properties of P1 (`properties.rs`) hand every case to
//! [`record`], which does nothing unless [`DIRECTORY_VARIABLE`] names a
//! directory. With it, each generator gets two files there:
//!
//! - `<generator>.jsonl`: one line per case, `{"input": …, "output": …}`,
//!   the input beside the output so that a failure can be understood;
//! - `<generator>.count.json`: how many cases were asked for, how many lines
//!   the other file has, and proptest's seed. The reader
//!   (`admin/e2e/sanitised-outputs.ts`) refuses files whose counts do not
//!   agree, so a run that was stopped, or one whose property failed and was
//!   shrunk, is never taken for a whole one.
//!
//! The number of cases and the seed are proptest's own `PROPTEST_CASES` and
//! `PROPTEST_RNG_SEED`; the same two give the same files.
//! `scripts/ci/sanitiser-outputs.sh` sets them and runs the two properties.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use proptest::test_runner::RngSeed;
use serde_json::{Value, json};

use super::properties::config;

/// The environment variable that names the directory. Nothing is written
/// without it.
const DIRECTORY_VARIABLE: &str = "RICH_TEXT_OUTPUTS_DIR";

/// The writers of this process, by generator; `None` for one that is not
/// asked for. Tests of one binary may run in threads of one process, so two
/// generators can write at the same time.
static WRITERS: Mutex<BTreeMap<&'static str, Option<Outputs>>> = Mutex::new(BTreeMap::new());

/// Writes one case of a generator down, if [`DIRECTORY_VARIABLE`] asks for
/// it. The first case of a process replaces what an earlier run left.
///
/// - `generator`: names the files, so only one property may use each name.
/// - `input`: the generated HTML.
/// - `output`: what the sanitiser made of it.
///
/// # Panics
///
/// When a file cannot be written: the run was asked for its outputs, so it
/// must not pass without them.
pub(super) fn record(generator: &'static str, input: &str, output: &str) {
    // A property that failed in another thread has not left a writer half
    // changed, and its own report says more than a poisoned lock would.
    let mut writers = WRITERS.lock().unwrap_or_else(PoisonError::into_inner);
    let writer = writers.entry(generator).or_insert_with(|| {
        let directory = directory()?;
        let config = config();
        let outputs = Outputs::create(&directory, generator, config.cases, config.rng_seed);
        Some(outputs.unwrap_or_else(|error| {
            panic!("{DIRECTORY_VARIABLE}={}: {error}", directory.display())
        }))
    });
    if let Some(outputs) = writer {
        outputs
            .write(input, output)
            .unwrap_or_else(|error| panic!("{}: {error}", outputs.count_path.display()));
    }
}

/// The directory that [`DIRECTORY_VARIABLE`] names; an empty value is none.
fn directory() -> Option<PathBuf> {
    #[allow(
        clippy::disallowed_methods,
        reason = "a setting of the test run, not of the application (ADR 0008)"
    )]
    let value = std::env::var_os(DIRECTORY_VARIABLE);
    value
        .filter(|value: &OsString| !value.is_empty())
        .map(PathBuf::from)
}

/// The two files of one generator.
struct Outputs {
    generator: &'static str,
    cases: u32,
    seed: Option<String>,
    file: File,
    count_path: PathBuf,
    lines: u32,
}

impl Outputs {
    /// Starts the files of `generator`, empty and with a count of 0 lines.
    ///
    /// - `directory`: where they go; it is created if it is missing.
    /// - `generator`: their name.
    /// - `cases`: how many cases the run asks for.
    /// - `seed`: proptest's seed. It is written as text, because a program
    ///   that reads JSON numbers as floating point would round a large one.
    fn create(
        directory: &Path,
        generator: &'static str,
        cases: u32,
        seed: RngSeed,
    ) -> io::Result<Self> {
        fs::create_dir_all(directory)?;
        let outputs = Self {
            generator,
            cases,
            seed: match seed {
                RngSeed::Fixed(seed) => Some(seed.to_string()),
                RngSeed::Random => None,
            },
            file: File::create(directory.join(format!("{generator}.jsonl")))?,
            count_path: directory.join(format!("{generator}.count.json")),
            lines: 0,
        };
        outputs.write_count()?;
        Ok(outputs)
    }

    /// Appends one case, and then counts it: the count is written after every
    /// line, so it is never ahead of the lines.
    fn write(&mut self, input: &str, output: &str) -> io::Result<()> {
        let line = json!({ "input": input, "output": output });
        self.file.write_all(format!("{line}\n").as_bytes())?;
        self.lines += 1;
        self.write_count()
    }

    fn write_count(&self) -> io::Result<()> {
        let count = json!({
            "generator": self.generator,
            "cases": self.cases,
            "lines": self.lines,
            "seed": self.seed,
        });
        fs::write(&self.count_path, format!("{count}\n"))
    }
}

/// The parsed lines and the parsed count of `soup` in `directory`.
fn read_soup(directory: &Path) -> (Vec<Value>, Value) {
    let parse = |text: &str| serde_json::from_str(text).expect("JSON");
    let lines = fs::read_to_string(directory.join("soup.jsonl")).expect("the cases");
    let count = fs::read_to_string(directory.join("soup.count.json")).expect("the count");
    (lines.lines().map(parse).collect(), parse(&count))
}

/// A path below Cargo's scratch directory (`target/tmp`) that nothing has
/// made yet; `label` tells the tests of one process apart.
fn unused_path(label: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("outputs-{label}-{}", std::process::id()))
}

#[test]
fn every_case_is_one_line_and_counted() {
    let root = unused_path("lines");
    let directory = root.join("made/for/it");
    let mut outputs =
        Outputs::create(&directory, "soup", 512, RngSeed::Fixed(u64::MAX)).expect("the files");
    assert_eq!(read_soup(&directory).1["lines"], 0);
    outputs
        .write("<b>a\nb", "<strong>a\nb</strong>")
        .expect("a line");
    outputs.write("\0\u{2028}\"", "").expect("a line");

    let (lines, count) = read_soup(&directory);
    assert_eq!(
        lines,
        [
            json!({ "input": "<b>a\nb", "output": "<strong>a\nb</strong>" }),
            json!({ "input": "\0\u{2028}\"", "output": "" }),
        ]
    );
    assert_eq!(
        count,
        json!({ "generator": "soup", "cases": 512, "lines": 2, "seed": "18446744073709551615" })
    );
    fs::remove_dir_all(root).expect("the directory is removed");
}

#[test]
fn a_new_run_replaces_the_files_of_the_last_one() {
    let directory = unused_path("again");
    for _ in 0..2 {
        let mut outputs =
            Outputs::create(&directory, "soup", 1, RngSeed::Random).expect("the files");
        outputs.write("x", "x").expect("a line");
    }
    let (lines, count) = read_soup(&directory);
    assert_eq!(lines.len(), 1);
    assert_eq!(count["lines"], 1);
    assert_eq!(count["seed"], Value::Null);
    fs::remove_dir_all(directory).expect("the directory is removed");
}

#[test]
fn a_directory_that_cannot_be_made_is_an_error() {
    // The parent is a file.
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml/outputs");
    assert!(Outputs::create(&directory, "soup", 1, RngSeed::Random).is_err());
}
