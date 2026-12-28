mod pool;
mod repositories;

pub use pool::Database;
pub use repositories::*;

use crate::error::{AppError, ErrorCode};

const SQLITE_BUSY: &str = "5";

/// Maps driver errors to stable codes. The driver's text goes to the log only.
pub(crate) fn db_error(error: sqlx::Error) -> AppError {
    if let sqlx::Error::Database(database) = &error {
        if database.code().as_deref() == Some(SQLITE_BUSY) {
            return AppError::new(ErrorCode::DbBusy, "The database is busy. Try again.");
        }
        if database.is_unique_violation() {
            return AppError::new(ErrorCode::Conflict, "This name is already used.");
        }
        if database.is_foreign_key_violation() {
            return AppError::new(
                ErrorCode::NotFound,
                "Something this refers to no longer exists.",
            );
        }
    }
    tracing::error!(%error, "database operation failed");
    AppError::new(
        ErrorCode::DbFailed,
        "Nex Remote couldn't read or save its data.",
    )
}
