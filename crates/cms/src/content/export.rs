use std::{path::Path, time::Duration};

use anyhow::{Result, ensure};
use rusqlite::{Connection, OpenFlags};

pub fn export_json(path: &Path) -> Result<String> {
    let mut connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    let tx = connection.transaction()?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    ensure!(
        version == 6,
        "export-json requires SQLite schema version 6, found {version}"
    );
    Ok(tx.query_row(include_str!("../export.sql"), [], |row| row.get(0))?)
}
