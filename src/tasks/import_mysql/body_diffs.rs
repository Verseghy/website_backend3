//! Writes the Diffs part of the run report (docs/design/data-migration.md
//! §7.2, §11.3): `posts.diff` and `pages.diff` in the run's `report`
//! directory, each while the bodies of its table are normalised.
//!
//! A diff is written as soon as its body is done and dropped then, so the run
//! never holds two. What a file holds and its bounds are
//! `domain::import_mysql::body_diffs`'. The files are created like the other
//! files of the report ([`super::report::create_new`]): never over another
//! one, and readable by the task's own user only, because they hold the text
//! of drafts. An error of this module names the file, never what is in it.
//!
//! Tested over real directories in `tests/tasks/import_body_checks.rs`.

use std::{
    fs::File,
    io::{BufWriter, Write as _},
    path::{Path, PathBuf},
};

use loco_rs::Result;
use sha2::{Digest as _, Sha256};

use super::report::{create_new, refuse};
use crate::domain::{
    import_mysql::{
        body_diffs::{BodyDiffsPart, bounded, file_name, preamble},
        resolutions::FileDigest,
    },
    rich_text::integrity::ContentEntity,
};

/// The file with the diffs of one table's bodies, open for the next one.
#[derive(Debug)]
pub struct BodyDiffs {
    /// Where the file is, for the messages.
    path: PathBuf,
    /// The open file.
    file: BufWriter<File>,
    /// The digest of what was written so far.
    sha256: Sha256,
    /// What the report will say of the file; its digest is set at the end.
    part: BodyDiffsPart,
}

impl BodyDiffs {
    /// Creates the file of `table` in `directory` with its first lines.
    ///
    /// - `directory`: the run's `report` directory.
    /// - `table`: the table of the bodies.
    ///
    /// # Errors
    ///
    /// The file exists already, or cannot be written.
    pub fn create(directory: &Path, table: ContentEntity) -> Result<Self> {
        let name = file_name(table);
        let path = directory.join(name);
        let mut diffs = Self {
            file: BufWriter::new(create_new(&path)?),
            path,
            sha256: Sha256::new(),
            part: BodyDiffsPart {
                file: name,
                bodies: 0,
                shortened: Vec::new(),
                bytes: 0,
                sha256: FileDigest([0; 32]),
            },
        };
        diffs.write(&preamble(table))?;
        Ok(diffs)
    }

    /// Adds the diff of one body, cut to its bounds.
    ///
    /// - `id`: the row's id, for the list of the shortened ones.
    /// - `diff`: the unified diff of its source and its target.
    ///
    /// # Errors
    ///
    /// The file cannot be written.
    pub fn add(&mut self, id: i64, diff: &str) -> Result<()> {
        let cut = bounded(diff);
        self.write(&cut.text)?;
        self.part.bodies += 1;
        if cut.shortened {
            self.part.shortened.push(id);
        }
        Ok(())
    }

    /// Syncs the file to disk and returns what the report says of it.
    ///
    /// # Errors
    ///
    /// The file cannot be written.
    pub fn finish(mut self) -> Result<BodyDiffsPart> {
        self.file
            .flush()
            .and_then(|()| self.file.get_ref().sync_all())
            .map_err(|error| refuse(&self.path, &error))?;
        self.part.sha256 = FileDigest(self.sha256.finalize().into());
        Ok(self.part)
    }

    /// Writes `text` and counts it.
    fn write(&mut self, text: &str) -> Result<()> {
        self.file
            .write_all(text.as_bytes())
            .map_err(|error| refuse(&self.path, &error))?;
        self.sha256.update(text.as_bytes());
        self.part.bytes += text.len();
        Ok(())
    }
}
