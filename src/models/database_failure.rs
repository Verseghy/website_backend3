//! What a failed database statement was, read from the error that Sea-ORM,
//! its driver or Loco returned: the facts of
//! [`crate::domain::database_failure::DatabaseFailure`], and nothing else
//! (ADR 0023 §9, "Logs"). A model module without an entity (ADR 0008
//! rule 5), because every caller that turns an error into a log line shares
//! it, as `unique_index` reads one index's refusal for every entity.
//!
//! **Why not the error itself.** The driver's error for a statement that
//! PostgreSQL refused holds the server's whole report, and its `Debug` form
//! prints all of it: the `DETAIL` of a CHECK or NOT NULL violation quotes
//! the refused row ("Failing row contains (...)"), that of a unique or
//! foreign key violation its key. So [`of_error`] takes from the report only
//! the SQLSTATE and the names of the constraint, the table and the column,
//! which describe the schema, and from the other errors only their kind.
//! The server's message, detail and hint, and the text of the ORM's and the
//! driver's own errors, which can quote a value that did not convert, are
//! never read.
//!
//! **Where it looks.** An error reaches a handler wrapped: a `DbErr` inside
//! a `ModelError`, inside a `loco_rs::Error`, or boxed inside a model's own
//! error type, whose `source()` chain [`in_chain`] follows. Several of these
//! wrappers are `#[error(transparent)]`, which hands on the inner error's
//! `source()` instead of the inner error: the chain of a `DbErr` therefore
//! ends at its `RuntimeErr`, which names no source. So every link is checked
//! for each type that can hold the server's report (`loco_rs::Error`,
//! `ModelError`, `DbErr`, `RuntimeErr`, the driver's error and the report
//! itself, which the driver boxes as its `DatabaseError` trait object), and
//! a wrapper that skips one still leaves another to find.
//!
//! **Through Sea-ORM's names.** The driver's error types are reached as
//! Sea-ORM re-exports them (`sea_orm::SqlxError`, `SqlxPostgresError`), and
//! the report's fields through the methods of the driver's `DatabaseError`
//! trait object, as `unique_index` does, so this module never names the
//! driver crate, which `tests/architecture.rs` keeps to the legacy import.

use std::error::Error as StdError;

use loco_rs::{Error, model::ModelError};
use sea_orm::{ConnAcquireErr, DbErr, RuntimeErr, SqlxError, SqlxPostgresError};

use crate::domain::database_failure::{DatabaseFailure, FailureKind};

/// The failure that a report of the server describes, read from the
/// driver's `DatabaseError` trait object (an expression of type
/// `&dyn DatabaseError`).
///
/// A macro and not a function: a function would have to name the trait,
/// and so the driver crate (above).
macro_rules! reported_by {
    ($report:expr) => {{
        let report = $report;
        // The Postgres driver names the column of a NOT NULL violation,
        // which has no constraint name; the trait object has no method for
        // it, so its concrete type is read.
        let column = report
            .try_downcast_ref::<SqlxPostgresError>()
            .and_then(SqlxPostgresError::column);
        DatabaseFailure::reported(
            report.code().as_deref(),
            report.constraint(),
            report.table(),
            column,
        )
    }};
}

/// The database failure inside `error`, or `None` when it holds none.
///
/// - `error`: an error that a handler, the admin route table's guard or an
///   extractor is about to turn into an answer.
///
/// Every error that holds one is one that Loco answers with its `500`
/// (loco-rs 1.4.0 `impl IntoResponse for Error`): `Error::DB`,
/// `Error::Sqlx`, `Error::Any` and `Error::Model` with a `DbErr` or a boxed
/// error, also behind `Error::WithBacktrace`.
#[must_use]
pub fn of_error(error: &Error) -> Option<DatabaseFailure> {
    in_chain(error)
}

/// The first database failure in `error` and its `source()` chain, or
/// `None` when no link holds one.
///
/// - `error`: any error, for example the boxed error of an `Error::Any` or
///   of a `ModelError::Any`.
#[must_use]
pub fn in_chain(error: &(dyn StdError + 'static)) -> Option<DatabaseFailure> {
    let mut link = Some(error);
    while let Some(error) = link {
        if let Some(failure) = at(error) {
            return Some(failure);
        }
        link = error.source();
    }
    None
}

/// The database failure that the link `error` itself holds, without its
/// sources.
///
/// - `error`: one link of a `source()` chain.
fn at(error: &(dyn StdError + 'static)) -> Option<DatabaseFailure> {
    if let Some(error) = error.downcast_ref::<Error>() {
        // Loco's error: its transparent variants hand on the inner error's
        // sources, so the inner error is read here.
        return match error {
            Error::DB(error) => Some(of_db_err(error)),
            Error::Model(error) => of_model_error(error),
            Error::Sqlx(error) => Some(of_driver_error(error)),
            Error::WithBacktrace { inner, .. } => of_error(inner),
            Error::Any(error) => in_chain(error.as_ref()),
            _ => None,
        };
    }
    if let Some(error) = error.downcast_ref::<ModelError>() {
        return of_model_error(error);
    }
    if let Some(error) = error.downcast_ref::<DbErr>() {
        return Some(of_db_err(error));
    }
    if let Some(error) = error.downcast_ref::<RuntimeErr>() {
        return Some(of_runtime_error(error, FailureKind::Orm));
    }
    if let Some(error) = error.downcast_ref::<ConnAcquireErr>() {
        return Some(of_acquire_error(*error));
    }
    if let Some(error) = error.downcast_ref::<SqlxError>() {
        return Some(of_driver_error(error));
    }
    // The report on its own: a wrapper that is transparent around a driver
    // error hands on the report, the driver error's source, in its place.
    // The driver boxes it as its own trait object, whose type is taken from
    // the variant that holds it, so that this module need not name the
    // driver crate (above).
    if let Some(report) = held_by(error, SqlxError::Database) {
        return Some(reported_by!(report.as_ref()));
    }
    // The Postgres driver's report, should a wrapper hold it unboxed.
    error.downcast_ref::<SqlxPostgresError>().map(|report| {
        DatabaseFailure::reported(
            Some(report.code()),
            report.constraint(),
            report.table(),
            report.column(),
        )
    })
}

/// `error` as the value that `variant` holds, when it is one.
///
/// - `error`: one link of a `source()` chain.
/// - `variant`: a tuple variant of the driver's error, whose field has the
///   type looked for; only its type is used, so that the caller need not
///   name that type.
fn held_by<'e, T: StdError + 'static>(
    error: &'e (dyn StdError + 'static),
    _variant: fn(T) -> SqlxError,
) -> Option<&'e T> {
    error.downcast_ref::<T>()
}

/// The database failure of a model error: its `DbErr`, or the one in its
/// boxed error's chain.
///
/// - `error`: what a model method returned.
fn of_model_error(error: &ModelError) -> Option<DatabaseFailure> {
    match error {
        ModelError::DbErr(error) => Some(of_db_err(error)),
        ModelError::Any(error) => in_chain(error.as_ref()),
        _ => None,
    }
}

/// The failure that a `DbErr` describes.
///
/// - `error`: what Sea-ORM returned.
#[must_use]
pub fn of_db_err(error: &DbErr) -> DatabaseFailure {
    match error {
        DbErr::ConnectionAcquire(error) => of_acquire_error(*error),
        // A connection that failed while it was opened or used.
        DbErr::Conn(error) => of_runtime_error(error, FailureKind::Connection),
        // A statement: with `RETURNING` it fails as a query, without as an
        // execution (sea-orm 2.0.4 `driver/sqlx_common.rs`).
        DbErr::Exec(error) | DbErr::Query(error) => of_runtime_error(error, FailureKind::Orm),
        DbErr::TryIntoErr { .. } | DbErr::ConvertFromU64(_) | DbErr::Type(_) | DbErr::Json(_) => {
            DatabaseFailure::unreported(FailureKind::Decode)
        }
        DbErr::RecordNotFound(_) => DatabaseFailure::unreported(FailureKind::RecordNotFound),
        DbErr::RecordNotInserted => DatabaseFailure::unreported(FailureKind::RecordNotInserted),
        DbErr::RecordNotUpdated => DatabaseFailure::unreported(FailureKind::RecordNotUpdated),
        // `Custom`, `AttrNotSet`, `UnpackInsertId`, `UpdateGetPrimaryKey`,
        // `Migration`, the key and RBAC errors, a poisoned mutex, and any
        // variant a later Sea-ORM adds (`DbErr` is `#[non_exhaustive]`).
        _ => DatabaseFailure::unreported(FailureKind::Orm),
    }
}

/// The failure of a pool that gave no connection.
///
/// - `error`: why it gave none.
fn of_acquire_error(error: ConnAcquireErr) -> DatabaseFailure {
    DatabaseFailure::unreported(match error {
        ConnAcquireErr::Timeout => FailureKind::ConnectionTimeout,
        ConnAcquireErr::ConnectionClosed => FailureKind::ConnectionClosed,
    })
}

/// The failure of a statement or a connection, from the driver's error
/// inside it.
///
/// - `error`: the runtime error of a `DbErr::Conn`, `Exec` or `Query`.
/// - `internal`: the kind of an error that Sea-ORM made itself, with no
///   driver error inside.
fn of_runtime_error(error: &RuntimeErr, internal: FailureKind) -> DatabaseFailure {
    match error {
        RuntimeErr::SqlxError(error) => of_driver_error(error),
        RuntimeErr::Internal(_) => DatabaseFailure::unreported(internal),
    }
}

/// The failure that the driver's error describes: the report's facts for an
/// error that the server reported, the kind otherwise.
///
/// - `error`: the driver's error.
fn of_driver_error(error: &SqlxError) -> DatabaseFailure {
    if let Some(report) = error.as_database_error() {
        return reported_by!(report);
    }
    DatabaseFailure::unreported(match error {
        SqlxError::PoolTimedOut => FailureKind::ConnectionTimeout,
        SqlxError::PoolClosed => FailureKind::ConnectionClosed,
        SqlxError::Io(_)
        | SqlxError::Tls(_)
        | SqlxError::Protocol(_)
        | SqlxError::WorkerCrashed
        | SqlxError::Configuration(_)
        | SqlxError::BeginFailed => FailureKind::Connection,
        SqlxError::RowNotFound => FailureKind::RecordNotFound,
        SqlxError::ColumnDecode { .. }
        | SqlxError::Decode(_)
        | SqlxError::ColumnNotFound(_)
        | SqlxError::ColumnIndexOutOfBounds { .. }
        | SqlxError::TypeNotFound { .. } => FailureKind::Decode,
        SqlxError::Encode(_) => FailureKind::Encode,
        // `InvalidArgument`, `AnyDriverError`, `InvalidSavePointStatement`,
        // and any variant a later driver adds (`#[non_exhaustive]`).
        _ => FailureKind::Driver,
    })
}

#[cfg(test)]
mod tests {
    use std::{io, sync::Arc};

    use super::*;

    /// A model's own error type, holding the `ModelError` it wraps.
    #[derive(Debug, thiserror::Error)]
    enum Wrapper {
        #[error("the entry could not be written: {0}")]
        Entry(#[from] ModelError),
    }

    /// A wrapper that hands on its inner error's sources only.
    #[derive(Debug, thiserror::Error)]
    #[error(transparent)]
    struct Transparent(ModelError);

    /// A `DbErr` of a statement whose driver error is `error`.
    fn statement(error: SqlxError) -> DbErr {
        DbErr::Exec(RuntimeErr::SqlxError(Arc::new(error)))
    }

    // An error that the server reported needs a server to make it; those
    // cases are in `tests/models/database_failure.rs`, which breaks a
    // constraint for real.

    #[test]
    fn every_kind_of_orm_error_is_read_without_its_text() {
        for (error, kind) in [
            (
                DbErr::ConnectionAcquire(ConnAcquireErr::Timeout),
                FailureKind::ConnectionTimeout,
            ),
            (
                DbErr::ConnectionAcquire(ConnAcquireErr::ConnectionClosed),
                FailureKind::ConnectionClosed,
            ),
            (
                DbErr::Conn(RuntimeErr::Internal("Titkos".to_owned())),
                FailureKind::Connection,
            ),
            (
                DbErr::Exec(RuntimeErr::Internal("Titkos".to_owned())),
                FailureKind::Orm,
            ),
            (
                DbErr::Query(RuntimeErr::Internal("Titkos".to_owned())),
                FailureKind::Orm,
            ),
            (DbErr::Type("Titkos".to_owned()), FailureKind::Decode),
            (DbErr::Json("Titkos".to_owned()), FailureKind::Decode),
            (DbErr::ConvertFromU64("i32"), FailureKind::Decode),
            (
                DbErr::RecordNotFound("Titkos".to_owned()),
                FailureKind::RecordNotFound,
            ),
            (DbErr::RecordNotInserted, FailureKind::RecordNotInserted),
            (DbErr::RecordNotUpdated, FailureKind::RecordNotUpdated),
            (DbErr::Custom("Titkos".to_owned()), FailureKind::Orm),
            (DbErr::AttrNotSet("Titkos".to_owned()), FailureKind::Orm),
            (DbErr::UnpackInsertId, FailureKind::Orm),
        ] {
            let failure = of_db_err(&error);
            assert_eq!(failure, DatabaseFailure::unreported(kind), "{error}");
            assert!(!failure.to_string().contains("Titkos"), "{failure}");
        }
    }

    #[test]
    fn every_kind_of_driver_error_is_read_without_its_text() {
        for (error, kind) in [
            (SqlxError::PoolTimedOut, FailureKind::ConnectionTimeout),
            (SqlxError::PoolClosed, FailureKind::ConnectionClosed),
            (
                SqlxError::Io(io::Error::other("Titkos")),
                FailureKind::Connection,
            ),
            (
                SqlxError::Protocol("Titkos".to_owned()),
                FailureKind::Connection,
            ),
            (SqlxError::WorkerCrashed, FailureKind::Connection),
            (SqlxError::BeginFailed, FailureKind::Connection),
            (SqlxError::RowNotFound, FailureKind::RecordNotFound),
            (
                SqlxError::ColumnDecode {
                    index: "\"name\"".to_owned(),
                    source: "Titkos".into(),
                },
                FailureKind::Decode,
            ),
            (SqlxError::Decode("Titkos".into()), FailureKind::Decode),
            (
                SqlxError::ColumnNotFound("Titkos".to_owned()),
                FailureKind::Decode,
            ),
            (SqlxError::Encode("Titkos".into()), FailureKind::Encode),
            (
                SqlxError::InvalidArgument("Titkos".to_owned()),
                FailureKind::Driver,
            ),
        ] {
            let expected = Some(DatabaseFailure::unreported(kind));
            let text = error.to_string();
            let db_err = statement(error);
            assert_eq!(Some(of_db_err(&db_err)), expected, "{text}");
            assert_eq!(of_error(&Error::DB(db_err)), expected, "{text}");
        }
    }

    #[test]
    fn a_failure_is_found_through_every_wrapper_loco_and_the_models_use() {
        let pool = || DbErr::ConnectionAcquire(ConnAcquireErr::Timeout);
        let expected = Some(DatabaseFailure::unreported(FailureKind::ConnectionTimeout));

        for (case, error) in [
            ("DB", Error::DB(pool())),
            ("Model", Error::Model(ModelError::DbErr(pool()))),
            (
                "Model::Any",
                Error::Model(ModelError::Any(Box::new(pool()))),
            ),
            ("Any", Error::Any(Box::new(pool()))),
            (
                "Any around a model's error",
                Error::wrap(Wrapper::Entry(ModelError::DbErr(pool()))),
            ),
            (
                "WithBacktrace",
                Error::WithBacktrace {
                    inner: Box::new(Error::DB(pool())),
                    backtrace: Box::new(std::backtrace::Backtrace::disabled()),
                },
            ),
            ("Sqlx", Error::Sqlx(SqlxError::PoolTimedOut)),
        ] {
            assert_eq!(of_error(&error), expected, "{case}");
        }
        // A transparent wrapper skips the `DbErr`, and the chain ends at
        // its `RuntimeErr`, which is read in its place.
        let hidden = Transparent(ModelError::DbErr(statement(SqlxError::PoolTimedOut)));
        assert_eq!(in_chain(&hidden), expected);
        assert_eq!(
            in_chain(&RuntimeErr::Internal("Titkos".to_owned())),
            Some(DatabaseFailure::unreported(FailureKind::Orm))
        );
        assert_eq!(
            in_chain(&ConnAcquireErr::ConnectionClosed),
            Some(DatabaseFailure::unreported(FailureKind::ConnectionClosed))
        );
    }

    #[test]
    fn an_error_without_a_database_failure_has_none() {
        for error in [
            Error::NotFound,
            Error::InternalServerError,
            Error::Unauthorized("Titkos".to_owned()),
            Error::BadRequest("Titkos".to_owned()),
            Error::string("Titkos"),
            Error::Model(ModelError::EntityNotFound),
            Error::Model(ModelError::EntityAlreadyExists),
            Error::Model(ModelError::Message("Titkos".to_owned())),
            Error::Model(ModelError::Any(Box::new(io::Error::other("Titkos")))),
            Error::IO(io::Error::other("Titkos")),
            Error::wrap(io::Error::other("Titkos")),
        ] {
            assert_eq!(of_error(&error), None, "{error:?}");
        }
    }
}
