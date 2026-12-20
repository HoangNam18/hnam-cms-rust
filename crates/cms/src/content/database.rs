use std::path::Path;

use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;

use super::{SCHEMA_VERSION, open_read_only};

#[derive(Serialize)]
pub(crate) struct DatabaseStatus {
    user_version: i64,
    expected_version: i64,
    journal_mode: String,
    article_count: i64,
    revision_count: i64,
    pending_migrations: i64,
}

impl std::fmt::Display for DatabaseStatus {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "Schema version: {} (expected {})\nJournal mode: {}\nArticles: {}\nRevisions: {}\nPending migrations: {}",
            self.user_version,
            self.expected_version,
            self.journal_mode,
            self.article_count,
            self.revision_count,
            self.pending_migrations,
        )
    }
}

pub(crate) fn status(path: &Path) -> Result<DatabaseStatus> {
    let mut db = open_read_only(path)?;
    let tx = db.transaction()?;
    let user_version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(DatabaseStatus {
        user_version,
        expected_version: SCHEMA_VERSION,
        journal_mode: tx.pragma_query_value(None, "journal_mode", |row| row.get(0))?,
        article_count: count(&tx, "articles")?,
        revision_count: count(&tx, "article_revisions")?,
        pending_migrations: (SCHEMA_VERSION - user_version).max(0),
    })
}

fn count(db: &Connection, table: &str) -> Result<i64> {
    let exists: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
        [table],
        |row| row.get(0),
    )?;
    if exists {
        return Ok(
            db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })?,
        );
    }
    Ok(0)
}
