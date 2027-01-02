use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, MutexGuard};

mod cleanup_cache;
mod activity;
mod agent_audit;
mod agent_library;
mod contexts;
mod dictionary;
mod agent_history;
mod insights;
mod library_usage;
mod pricing;
mod schema;
mod snippets;
mod sub_apps;
mod transcriptions;
mod validation;
pub(crate) mod word_counts;

pub use cleanup_cache::*;
pub(crate) use activity::*;
pub use agent_audit::*;
pub use agent_library::*;
pub use contexts::*;
pub use dictionary::*;
pub use agent_history::*;
pub use insights::*;
pub use library_usage::*;
pub use pricing::*;
pub use schema::*;
pub use snippets::*;
pub use sub_apps::*;
pub use transcriptions::*;
pub use validation::*;

pub type Db = Arc<Mutex<Connection>>;

fn lock_conn(db: &Db) -> Result<MutexGuard<'_, Connection>> {
    db.lock()
        .map_err(|_| anyhow::anyhow!("Database lock was poisoned"))
}

pub(crate) fn query_all<T>(
    conn: &Connection,
    sql: &str,
    parameters: impl rusqlite::Params,
    map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    conn.prepare(sql)?
        .query_map(parameters, map)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

pub(crate) fn row_exists(conn: &Connection, query: &str, parameters: impl rusqlite::Params) -> Result<bool> {
    Ok(conn.query_row(&format!("SELECT EXISTS({query})"), parameters, |row| row.get(0))?)
}

/// `query_row` and `execute` that reuse the compiled statement. For statements
/// that run once per row; compiling one costs more than running it.
pub(crate) trait CachedStatements {
    fn query_row_cached<T>(&self, sql: &str, parameters: impl rusqlite::Params, map: impl FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>) -> rusqlite::Result<T>;
    fn execute_cached(&self, sql: &str, parameters: impl rusqlite::Params) -> rusqlite::Result<usize>;
}

impl CachedStatements for Connection {
    fn query_row_cached<T>(&self, sql: &str, parameters: impl rusqlite::Params, map: impl FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>) -> rusqlite::Result<T> {
        self.prepare_cached(sql)?.query_row(parameters, map)
    }

    fn execute_cached(&self, sql: &str, parameters: impl rusqlite::Params) -> rusqlite::Result<usize> {
        self.prepare_cached(sql)?.execute(parameters)
    }
}

/// Keeps every statement of a row-by-row batch compiled until the batch ends.
/// The default cache is smaller than the set of statements one row can need,
/// and without stable plans SQLite recompiles most of them for each new value.
pub(crate) struct StatementReuse<'a>(&'a Connection);

impl<'a> StatementReuse<'a> {
    const BATCH: usize = 256;
    /// rusqlite's default.
    const DEFAULT: usize = 16;

    fn keep_plans(conn: &Connection, keep: bool) {
        if let Err(err) = conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_ENABLE_QPSG, keep) {
            log::warn!("db: could not change statement plan reuse: {err}");
        }
    }

    pub(crate) fn new(conn: &'a Connection) -> Self {
        conn.set_prepared_statement_cache_capacity(Self::BATCH);
        Self::keep_plans(conn, true);
        Self(conn)
    }
}

impl Drop for StatementReuse<'_> {
    fn drop(&mut self) {
        Self::keep_plans(self.0, false);
        self.0.set_prepared_statement_cache_capacity(Self::DEFAULT);
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CreatedRecordMeta {
    pub id: i64,
    pub created_at: String,
}

#[cfg(test)]
mod autolearn_context_tests;
#[cfg(test)]
mod tests;
