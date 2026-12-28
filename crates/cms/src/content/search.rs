use std::path::Path;

use anyhow::Result;
use rusqlite::OpenFlags;

use super::{ArticleSummary, open, summary};

pub fn search_published(path: &Path, term: &str) -> Result<Vec<ArticleSummary>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let columns = super::translation_projection(&connection)?;
    let mut query = connection.prepare(&include_str!("../search.sql").replacen(
        "a.published_at",
        &format!("a.published_at, {columns}"),
        1,
    ))?;
    Ok(query
        .query_map([term], summary)?
        .collect::<rusqlite::Result<_>>()?)
}
