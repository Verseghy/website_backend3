//! Loco's `compression` middleware with one exception: an answer that carries
//! [`SkipCompression`] keeps its body as it is.
//!
//! The middleware compresses an answer when it is sent. That suits the API,
//! whose answers are small and differ from one request to the next. The files
//! of the admin build never change, so the build compresses them once
//! (`admin/scripts/precompress.mjs`) and `src/controllers/admin_ui.rs` picks
//! the copy that the client accepts (ADR 0055).
//!
//! tower-http leaves an answer with a `Content-Encoding` alone, so a
//! compressed copy is safe from it anyway. The marker is for the rest: a
//! font, which is compressed already, and the plain file for a client that
//! accepts neither copy, but `zstd` or `deflate`. No header says "do not
//! compress", and Loco's middleware takes no setting but `enable`, so
//! `App::middlewares` puts [`Compression`] in its place.

use axum::{
    Router as AxumRouter,
    http::{Extensions, HeaderMap, StatusCode, Version},
};
use loco_rs::{
    Result,
    app::AppContext,
    controller::middleware::{
        Config as MiddlewaresConfig, MiddlewareLayer, compression::Compression as LocoCompression,
    },
};
use tower_http::compression::{
    CompressionLayer,
    predicate::{DefaultPredicate, Predicate as _},
};

/// A response extension: the handler has settled the body's encoding, and
/// [`Compression`] does not touch it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkipCompression;

/// Loco's `compression` middleware, which respects [`SkipCompression`]. It
/// has the same name, setting and place in the stack.
#[derive(Debug, Clone)]
pub struct Compression(LocoCompression);

impl Compression {
    /// Reads the switch that Loco's own middleware reads.
    ///
    /// - `middlewares`: the `server.middlewares` section. Without a
    ///   `compression` key the middleware is off, as in Loco (loco-rs 1.4.0
    ///   `default_middleware_stack`).
    #[must_use]
    pub fn new(middlewares: &MiddlewaresConfig) -> Self {
        Self(
            middlewares
                .compression
                .clone()
                .unwrap_or(LocoCompression { enable: false }),
        )
    }
}

impl MiddlewareLayer for Compression {
    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn is_enabled(&self) -> bool {
        self.0.is_enabled()
    }

    fn config(&self) -> serde_json::Result<serde_json::Value> {
        self.0.config()
    }

    fn apply(&self, app: AxumRouter<AppContext>) -> Result<AxumRouter<AppContext>> {
        // `DefaultPredicate` is what Loco's `CompressionLayer::new()` uses.
        let compress_when = DefaultPredicate::new().and(may_compress);
        Ok(app.layer(CompressionLayer::new().compress_when(compress_when)))
    }
}

/// Whether the answer with these parts may be compressed here, in the form of
/// a tower-http predicate. Only the extensions count.
fn may_compress(_: StatusCode, _: Version, _: &HeaderMap, extensions: &Extensions) -> bool {
    extensions.get::<SkipCompression>().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_locos() {
        let off = Compression::new(&MiddlewaresConfig::default());
        assert!(!off.is_enabled());
        for enable in [true, false] {
            let layer = Compression::new(&MiddlewaresConfig {
                compression: Some(LocoCompression { enable }),
                ..MiddlewaresConfig::default()
            });
            assert_eq!(layer.name(), "compression");
            assert_eq!(layer.is_enabled(), enable);
            assert_eq!(
                layer.config().expect("JSON"),
                serde_json::json!({ "enable": enable })
            );
        }
    }

    #[test]
    fn only_the_marker_stops_compression() {
        let mut extensions = Extensions::new();
        let allowed = |extensions: &Extensions| {
            may_compress(
                StatusCode::OK,
                Version::HTTP_11,
                &HeaderMap::new(),
                extensions,
            )
        };
        assert!(allowed(&extensions));
        extensions.insert(SkipCompression);
        assert!(!allowed(&extensions));
    }
}
