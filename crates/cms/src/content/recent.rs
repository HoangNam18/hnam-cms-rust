use std::path::Path;

use anyhow::Result;
use rusqlite::OpenFlags;

use super::{ArticleSummary, open, summary};

pub fn recent_published(path: &Path) -> Result<Vec<ArticleSummary>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let columns = super::translation_projection(&connection)?;
    let mut query = connection.prepare(&include_str!("../recent.sql").replacen(
        "a.published_at",
        &format!("a.published_at, {columns}"),
        1,
    ))?;
    Ok(query
        .query_map([], summary)?
        .collect::<rusqlite::Result<_>>()?)
}
