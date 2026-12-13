use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior, params};

pub const MAX_BODY_BYTES: usize = 1 << 20;
/// Schema version this build reads and writes; keep in sync with `schema.sql`.
pub const SCHEMA_VERSION: i64 = 1;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const REQUIRED_TABLES: [&str; 1] = ["articles"];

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
        SCHEMA_VERSION => (),
        _ => bail!("unsupported SQLite schema version {version}"),
    }
    transaction.commit()?;
    Ok(connection)
}

pub fn check_readiness(path: &Path) -> Result<()> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    // Probes should fail fast instead of waiting out the usual busy timeout.
    connection.busy_timeout(Duration::from_millis(100))?;
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    ensure!(
        version == SCHEMA_VERSION,
        "unsupported SQLite schema version {version}"
    );
    // Bound the probe so a large database cannot stall the readiness endpoint.
    for table in REQUIRED_TABLES {
        connection
            .query_row(
                &format!("SELECT 1 FROM {table} WHERE rowid > 0 LIMIT 1"),
                [],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
    }
    Ok(())
}

pub fn create_draft(connection: &Connection, slug: &str, title: &str, body: &str) -> Result<()> {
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
    let title = title.trim();
    ensure!(
        !title.is_empty() && title.chars().count() <= 200,
        "title must have 1–200 characters"
    );
    ensure!(
        !body.trim().is_empty() && body.len() <= MAX_BODY_BYTES,
        "body must have 1 byte–1 MiB of UTF-8 text"
    );
    let rows = connection.execute(
        "INSERT INTO articles (slug, title, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (slug) DO NOTHING",
        params![slug, title, body],
    )?;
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
