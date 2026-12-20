use std::{fs, io::ErrorKind, path::Path};

use anyhow::{Context, Result, bail, ensure};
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

pub(crate) fn backup(source: &Path, output: &Path) -> Result<()> {
    let destination = std::path::absolute(output)?;
    let parent = destination
        .parent()
        .context("backup needs a named destination")?;
    match fs::symlink_metadata(&destination) {
        Ok(_) => bail!(
            "backup destination already exists: {}",
            destination.display()
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
    }
    let stage = tempfile::Builder::new()
        .prefix(".hnam-backup-")
        .tempfile_in(parent)?;
    let path = stage.path().to_str().context("backup path must be UTF-8")?;
    let db = open_read_only(source)?;
    db.execute("VACUUM INTO ?1", [path])
        .context("create SQLite backup")?;
    let snapshot = open_read_only(stage.path())?;
    let integrity: String =
        snapshot.pragma_query_value(None, "integrity_check", |row| row.get(0))?;
    ensure!(
        integrity == "ok",
        "backup integrity check failed: {integrity}"
    );
    drop(snapshot);
    stage.as_file().sync_all()?;
    // Publish the checked snapshot without replacing a concurrently created file.
    stage.persist_noclobber(destination)?;
    Ok(())
}
