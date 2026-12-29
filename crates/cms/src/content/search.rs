use std::path::Path;

use anyhow::Result;
use rusqlite::OpenFlags;

use super::{ArticleSummary, open, summary};

fn like_pattern(term: &str) -> String {
    let mut pattern = String::with_capacity(term.len() + 2);
    pattern.push('%');
    for ch in term.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern.push('%');
    pattern
}

pub fn search_published(path: &Path, term: &str) -> Result<Vec<ArticleSummary>> {
    if term.contains('\0') {
        return Ok(Vec::new());
    }
    let pattern = like_pattern(term);
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let columns = super::translation_projection(&connection)?;
    let mut query = connection.prepare(&include_str!("../search.sql").replacen(
        "a.published_at",
        &format!("a.published_at, {columns}"),
        1,
    ))?;
    Ok(query
        .query_map([pattern], summary)?
        .collect::<rusqlite::Result<_>>()?)
}
