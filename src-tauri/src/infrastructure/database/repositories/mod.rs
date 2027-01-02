mod activity;
mod automation;
mod belongings;
mod configs;
mod destinations;
mod host_trust;
mod library;
mod logs;
mod monitoring;
mod notes;
mod releases;
mod servers;
mod vpns;

pub use activity::{SqliteHistory, SqliteTransfers};
pub use automation::{SqliteLeftWork, SqliteOnConnect, SqliteSyncPairs, SqliteTunnels};
pub use belongings::SqliteBelongings;
pub use configs::SqliteConfigs;
pub use destinations::SqliteDestinations;
pub use host_trust::SqliteHostTrust;
pub use library::{SqliteSettings, SqliteSnippets, SqliteWorkspace};
pub use logs::SqliteLogSets;
pub use monitoring::SqliteMonitoring;
pub use notes::SqliteNotes;
pub use releases::{SqliteLogins, SqliteRanchers, SqliteReleases};
pub use servers::{SqliteGroups, SqliteServers, SqliteTags};
pub use vpns::SqliteVpns;

use super::db_error;
use crate::error::{AppError, AppResult};
use sqlx::{ColumnIndex, Decode, Row, Sqlite, Type, sqlite::SqliteRow};

/// Reads a column, mapping driver errors.
fn get<'r, T>(row: &'r SqliteRow, column: &'static str) -> AppResult<T>
where
    T: Decode<'r, Sqlite> + Type<Sqlite>,
    &'static str: ColumnIndex<SqliteRow>,
{
    row.try_get(column).map_err(db_error)
}

/// Reads text through a parser. A value the parser refuses means the row is damaged.
fn parse<T>(
    row: &SqliteRow,
    column: &'static str,
    parser: impl Fn(&str) -> Option<T>,
) -> AppResult<T> {
    parser(get(row, column)?).ok_or_else(|| damaged(column))
}

fn parse_optional<T>(
    row: &SqliteRow,
    column: &'static str,
    parser: impl Fn(&str) -> Option<T>,
) -> AppResult<Option<T>> {
    match get::<Option<&str>>(row, column)? {
        Some(text) => parser(text).map(Some).ok_or_else(|| damaged(column)),
        None => Ok(None),
    }
}

fn damaged(column: &str) -> AppError {
    db_error(sqlx::Error::Protocol(format!(
        "unexpected value in column {column}"
    )))
}

fn require_change(result: &sqlx::sqlite::SqliteQueryResult, what: &str) -> AppResult<()> {
    if result.rows_affected() == 0 {
        Err(AppError::not_found(what))
    } else {
        Ok(())
    }
}
