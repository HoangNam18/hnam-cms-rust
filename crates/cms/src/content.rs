use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior, params};

pub const MAX_BODY_BYTES: usize = 1 << 20;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

pub struct ArticleSummary {
    pub slug: String,
    pub title: String,
    pub published_at: i64,
}

pub struct Article {
    pub summary: ArticleSummary,
    pub body: String,
}

fn open(path: &Path, flags: OpenFlags) -> Result<Connection> {
    // Use a literal file path, including when a CLI path is spelled ":memory:".
    let path = std::path::absolute(path).context("resolve SQLite path")?;
    let connection = Connection::open_with_flags(path, flags).context("open SQLite database")?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    Ok(connection)
}

pub fn open_for_write(path: &Path) -> Result<Connection> {
    let mut connection = open(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    match version {
        0 => transaction.execute_batch(include_str!("schema.sql"))?,
        1 => (),
        _ => bail!("unsupported SQLite schema version {version}"),
    }
    transaction.commit()?;
    Ok(connection)
}

pub fn validate_slug(slug: &str) -> Result<()> {
    ensure!(
        slug.len() <= 120
            && slug.split('-').all(|word| {
                !word.is_empty()
                    && word
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
            }),
        "slug must have 1–120 lowercase ASCII letters or digits, with hyphens between words"
    );
    Ok(())
}

pub fn validate_title(title: &str) -> Result<()> {
    let title = title.trim();
    ensure!(
        !title.is_empty() && title.chars().count() <= 200,
        "title must have 1–200 characters"
    );
    Ok(())
}

pub fn validate_body(body: &str) -> Result<()> {
    ensure!(
        !body.trim().is_empty() && body.len() <= MAX_BODY_BYTES,
        "body must have 1 byte–1 MiB of UTF-8 text"
    );
    Ok(())
}

pub fn create_draft(
    connection: &Connection,
    slug: &str,
    title: &str,
    body: &str,
    published: bool,
) -> Result<()> {
    validate_slug(slug)?;
    validate_title(title)?;
    validate_body(body)?;
    let title = title.trim();
    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    let columns = if published {
        "slug, title, body, published_at"
    } else {
        "slug, title, body"
    };
    let values = if published {
        params![slug, title, body, now]
    } else {
        params![slug, title, body]
    };
    let sql = format!(
        "INSERT INTO articles ({columns}) VALUES ({}) ON CONFLICT (slug) DO NOTHING",
        (0..(if published { 4 } else { 3 }))
            .map(|_| "?")
            .collect::<Vec<_>>()
            .join(", ")
    );
    let rows = connection.execute(&sql, values)?;
    ensure!(rows == 1, "slug already in use");
    Ok(())
}

pub fn publish(connection: &Connection, slug: &str) -> Result<()> {
    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    let rows = connection.execute(
        "UPDATE articles SET published_at = COALESCE(published_at, ?1) WHERE slug = ?2",
        params![now, slug],
    )?;
    ensure!(rows == 1, "article not found");
    Ok(())
}

fn summary(row: &Row<'_>) -> rusqlite::Result<ArticleSummary> {
    Ok(ArticleSummary {
        slug: row.get(0)?,
        title: row.get(1)?,
        published_at: row.get(2)?,
    })
}

pub fn list_published(path: &Path) -> Result<Vec<ArticleSummary>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut query = connection.prepare(
        "SELECT slug, title, published_at FROM articles
         WHERE published_at IS NOT NULL ORDER BY published_at DESC, slug",
    )?;
    Ok(query
        .query_map([], summary)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Slugs already stored in the database at `path`, read without creating or
/// modifying the file. A missing database yields an empty set.
pub fn existing_slugs(path: &Path) -> Result<BTreeSet<String>> {
    if !path.exists() {
        return Ok(BTreeSet::new());
    }
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut query = connection.prepare("SELECT slug FROM articles ORDER BY slug")?;
    Ok(query
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn get_published(path: &Path, slug: &str) -> Result<Option<Article>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    Ok(connection
        .query_row(
            "SELECT slug, title, published_at, body FROM articles
         WHERE slug = ?1 AND published_at IS NOT NULL",
            [slug],
            |row| {
                Ok(Article {
                    summary: summary(row)?,
                    body: row.get(3)?,
                })
            },
        )
        .optional()?)
}
