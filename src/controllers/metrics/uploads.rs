//! The upload metrics (ADR 0023 §9, PLT-24): how many uploads ended how, the
//! bytes received and stored, and how long the image optimiser took.
//!
//! Every upload endpoint records into them: it takes the handle from
//! `MediaUploads` (`crate::controllers::admin::media`), calls
//! [`UploadMetrics::start`] before it reads the request, and ends the
//! [`UploadRecord`] with what came of it. A create that brings its record's
//! image (`crate::controllers::admin::posts::create`) starts it later, once
//! the fields are accepted and before it reads the file: a create that is
//! refused or cut off before that is no upload and counts under no outcome.
//!
//! The one label of each family comes from this code, never from the request,
//! and every series exists from the start, so a rate or an alert needs no
//! first upload.

use std::time::Duration;

use prometheus_client::{
    metrics::{counter::Counter, family::Family, histogram::Histogram},
    registry::{Registry, Unit},
};

use crate::{domain::http_metrics::LATENCY_BUCKETS_SECONDS, models::media::UploadError};

/// How an upload request ended: the `outcome` label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UploadOutcome {
    /// The file was stored.
    Stored,
    /// The file or the request broke a rule.
    Refused,
    /// The folder already had the name, and the editor was asked.
    Conflict,
    /// The volume is at its free-space reserve.
    NoSpace,
    /// backend3 or the volume failed.
    Failed,
    /// The client closed the connection first: while it sent the body
    /// ([`UploadError::Disconnected`]), or later, when the request is dropped
    /// ([`UploadRecord`]).
    Abandoned,
}

impl UploadOutcome {
    /// Every outcome.
    pub const ALL: [Self; 6] = [
        Self::Stored,
        Self::Refused,
        Self::Conflict,
        Self::NoSpace,
        Self::Failed,
        Self::Abandoned,
    ];

    /// The label value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stored => "stored",
            Self::Refused => "refused",
            Self::Conflict => "conflict",
            Self::NoSpace => "no_space",
            Self::Failed => "failed",
            Self::Abandoned => "abandoned",
        }
    }
}

impl From<&UploadError> for UploadOutcome {
    fn from(error: &UploadError) -> Self {
        match error {
            UploadError::Refused(_) | UploadError::BodyTooLarge | UploadError::InvalidBody(_) => {
                Self::Refused
            }
            UploadError::Disconnected(_) => Self::Abandoned,
            UploadError::InsufficientSpace { .. } => Self::NoSpace,
            UploadError::Storage { .. } | UploadError::Optimiser(_) | UploadError::Random(_) => {
                Self::Failed
            }
        }
    }
}

/// One label: its name and its value.
type Label = [(&'static str, &'static str); 1];

/// The upload families. Clones share the same series.
#[derive(Debug, Clone)]
pub struct UploadMetrics {
    /// `media_uploads_total{outcome}`.
    uploads: Family<Label, Counter>,
    /// `media_upload_bytes_total{stage}`.
    bytes: Family<Label, Counter>,
    /// `media_image_optimisation_seconds`.
    optimisation: Histogram,
}

impl UploadMetrics {
    /// Registers the upload families on `registry` and returns their handle.
    ///
    /// - `registry`: the application's registry, still being built in
    ///   `App::after_context`.
    #[must_use]
    pub fn register(registry: &mut Registry) -> Self {
        let metrics = Self {
            uploads: Family::default(),
            bytes: Family::default(),
            optimisation: Histogram::new(LATENCY_BUCKETS_SECONDS),
        };
        for outcome in UploadOutcome::ALL {
            let _ = metrics
                .uploads
                .get_or_create(&[("outcome", outcome.as_str())]);
        }
        for stage in ["received", "stored"] {
            let _ = metrics.bytes.get_or_create(&[("stage", stage)]);
        }
        registry.register(
            "media_uploads",
            "Upload requests, by outcome: stored, refused, conflict (the name exists), \
             no_space, failed or abandoned (the client closed the connection)",
            metrics.uploads.clone(),
        );
        registry.register_with_unit(
            "media_upload",
            "Bytes of the stored uploads, by stage: received from the client or stored on the \
             volume after the image optimisation",
            Unit::Bytes,
            metrics.bytes.clone(),
        );
        registry.register_with_unit(
            "media_image_optimisation",
            "Time the optimiser took for an uploaded image, without the wait for its turn",
            Unit::Seconds,
            metrics.optimisation.clone(),
        );
        metrics
    }

    /// Starts the record of one upload request.
    #[must_use]
    pub fn start(&self) -> UploadRecord {
        UploadRecord {
            metrics: self.clone(),
            outcome: UploadOutcome::Abandoned,
        }
    }
}

/// One upload request in progress. Dropping it counts the request: as
/// [`UploadOutcome::Abandoned`] unless it was ended, because a request whose
/// connection closes after the body has arrived is dropped where it stands.
#[derive(Debug)]
pub struct UploadRecord {
    /// The families.
    metrics: UploadMetrics,
    /// How the request ended.
    outcome: UploadOutcome,
}

impl UploadRecord {
    /// Ends the record of an upload that was not stored.
    ///
    /// - `outcome`: how it ended.
    pub fn end(mut self, outcome: UploadOutcome) {
        self.outcome = outcome;
    }

    /// Ends the record of a stored upload.
    ///
    /// - `received_bytes`: how many bytes the client sent.
    /// - `stored_bytes`: how many are on the volume.
    /// - `optimise_time`: how long the optimiser took; `None` for a file that
    ///   is no image.
    pub fn stored(
        mut self,
        received_bytes: u64,
        stored_bytes: u64,
        optimise_time: Option<Duration>,
    ) {
        self.outcome = UploadOutcome::Stored;
        for (stage, bytes) in [("received", received_bytes), ("stored", stored_bytes)] {
            self.metrics
                .bytes
                .get_or_create(&[("stage", stage)])
                .inc_by(bytes);
        }
        if let Some(time) = optimise_time {
            self.metrics.optimisation.observe(time.as_secs_f64());
        }
    }
}

impl Drop for UploadRecord {
    fn drop(&mut self) {
        self.metrics
            .uploads
            .get_or_create(&[("outcome", self.outcome.as_str())])
            .inc();
    }
}

#[cfg(test)]
mod tests {
    use prometheus_client::encoding::text::encode;

    use super::*;

    /// Whether the exposition of `registry` has the line `line`.
    fn exposes(registry: &Registry, line: &str) -> bool {
        let mut text = String::new();
        encode(&mut text, registry).expect("encodes");
        text.lines().any(|found| found == line)
    }

    #[test]
    fn every_outcome_is_counted_once_and_starts_at_zero() {
        let mut registry = Registry::default();
        let metrics = UploadMetrics::register(&mut registry);
        for outcome in UploadOutcome::ALL {
            let series = format!(r#"media_uploads_total{{outcome="{}"}}"#, outcome.as_str());
            assert!(exposes(&registry, &format!("{series} 0")), "{series}");
            let record = metrics.start();
            if outcome == UploadOutcome::Abandoned {
                drop(record);
            } else {
                record.end(outcome);
            }
            assert!(exposes(&registry, &format!("{series} 1")), "{series}");
        }
        assert!(exposes(
            &registry,
            r#"media_upload_bytes_total{stage="stored"} 0"#
        ));
    }

    #[test]
    fn a_stored_upload_adds_its_bytes_and_its_optimisation() {
        let mut registry = Registry::default();
        let metrics = UploadMetrics::register(&mut registry);
        metrics
            .start()
            .stored(100, 60, Some(Duration::from_millis(250)));
        metrics.start().stored(10, 10, None);
        for line in [
            r#"media_uploads_total{outcome="stored"} 2"#,
            r#"media_uploads_total{outcome="abandoned"} 0"#,
            r#"media_upload_bytes_total{stage="received"} 110"#,
            r#"media_upload_bytes_total{stage="stored"} 70"#,
            "media_image_optimisation_seconds_count 1",
            "media_image_optimisation_seconds_sum 0.25",
        ] {
            assert!(exposes(&registry, line), "{line}");
        }
    }

    #[test]
    fn an_upload_error_has_its_outcome() {
        for (error, outcome) in [
            (UploadError::BodyTooLarge, UploadOutcome::Refused),
            (
                UploadError::InvalidBody("x".to_owned()),
                UploadOutcome::Refused,
            ),
            (
                UploadError::InsufficientSpace {
                    available: 1,
                    needed: 2,
                    min_free: 3,
                },
                UploadOutcome::NoSpace,
            ),
            (
                UploadError::Disconnected("x".to_owned()),
                UploadOutcome::Abandoned,
            ),
            (UploadError::Random("x".to_owned()), UploadOutcome::Failed),
        ] {
            assert_eq!(UploadOutcome::from(&error), outcome, "{error}");
        }
    }
}
