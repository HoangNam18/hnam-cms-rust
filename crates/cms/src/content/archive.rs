use std::path::Path;

use anyhow::Result;
use rusqlite::OpenFlags;

use super::{ArticleSummary, open, summary};

/// Return public articles in the half-open UTC interval.
pub fn list_published_between(path: &Path, start: i64, end: i64) -> Result<Vec<ArticleSummary>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let columns = super::translation_projection(&connection)?;
    let mut query = connection.prepare(&format!(
        "SELECT a.slug, r.title, a.published_at, {columns}
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         WHERE a.published_revision_id IS NOT NULL AND a.published_at >= ?1 AND a.published_at < ?2
         ORDER BY a.published_at DESC, a.slug",
    ))?;
    Ok(query
        .query_map([start, end], summary)?
        .collect::<rusqlite::Result<_>>()?)
}
