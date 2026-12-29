use std::{collections::BTreeSet, path::Path, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior};

use crate::{auth::ClientError, revisions::append_revision};

mod archive;
pub use archive::list_published_between;

pub const MAX_BODY_BYTES: usize = 1 << 20;
/// Schema version this build reads and writes; keep in sync with the latest migration.
pub const SCHEMA_VERSION: i64 = 6;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const REQUIRED_TABLES: [&str; 6] = [
    "articles",
    "article_revisions",
    "article_withdrawals",
    "users",
    "sessions",
    "publication_jobs",
];

mod search;
pub use search::search_published;

pub struct ArticleSummary {
    pub slug: String,
    pub title: String,
    pub published_at: i64,
}

mod recent;
pub use recent::recent_published;

pub struct Article {
    pub summary: ArticleSummary,
    pub body: String,
    pub blocks: Option<String>,
    pub meta_description: Option<String>,
}

mod export;
pub use export::export_json;
pub(crate) mod database;
pub(crate) mod features;
pub(crate) mod import;
pub(crate) mod locales;
pub(crate) mod review_notes;

fn open(path: &Path, flags: OpenFlags) -> Result<Connection> {
    // Use a literal file path, including when a CLI path is spelled ":memory:".
    let path = std::path::absolute(path).context("resolve SQLite path")?;
    let connection = Connection::open_with_flags(path, flags).context("open SQLite database")?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    Ok(connection)
}

pub(crate) fn checkpoint_after_shutdown(path: &Path) -> Result<()> {
    let db = open(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.busy_timeout(Duration::ZERO)?;
    // Read the journal mode to initialize the pager on this new connection.
    let mode: String = db.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
    if mode != "wal" {
        return Ok(());
    }
    let busy: i32 = db.query_row("PRAGMA main.wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
    ensure!(busy == 0, "database is busy; WAL retained");
    Ok(())
}

pub(crate) fn open_read_only(path: &Path) -> Result<Connection> {
    open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
}

pub fn open_for_write(path: &Path) -> Result<Connection> {
    let mut connection = open(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )?;
    connection.pragma_update(None, "foreign_keys", true)?;
    let (current, ready): (i64, bool) = connection.query_row(
        "SELECT user_version, (SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name IN ('article_features', 'revision_descriptions', 'revision_notes')) = 3
         FROM pragma_user_version",
        [], |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if current == SCHEMA_VERSION && ready {
        return Ok(connection);
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    match version {
        0 => {
            transaction.execute_batch(include_str!("schema.sql"))?;
            transaction.execute_batch(include_str!("revisions.sql"))?;
            transaction.execute_batch(include_str!("auth.sql"))?;
        }
        1 => {
            transaction.execute_batch(include_str!("schema.sql"))?;
            transaction.execute_batch(include_str!("revisions.sql"))?;
            transaction.execute_batch(include_str!("auth.sql"))?;
        }
        2 => transaction.execute_batch(include_str!("auth.sql"))?,
        3..=SCHEMA_VERSION => (),
        _ => bail!("unsupported SQLite schema version {version}"),
    }
    if version < 4 {
        transaction.execute_batch(include_str!("editorial.sql"))?;
    }
    if version < 5 {
        transaction.execute_batch(include_str!("withdrawals.sql"))?;
    }
    if version < 6 {
        transaction.execute_batch(include_str!("schedules.sql"))?;
    }
    transaction.execute_batch(include_str!("editorial_features.sql"))?;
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

pub fn open_admin(path: &Path) -> Result<Connection> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    connection.pragma_update(None, "foreign_keys", true)?;
    Ok(connection)
}

fn valid_slug(slug: &str) -> bool {
    slug.len() <= 120
        && slug.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

pub fn validate_slug(slug: &str) -> Result<()> {
    ensure!(valid_slug(slug), ClientError::Invalid);
    Ok(())
}

pub fn create_draft(
    connection: &mut Connection,
    slug: &str,
    title: &str,
    body: &str,
    meta: crate::editorial::Metadata,
) -> Result<()> {
    validate_slug(slug)?;
    let title = validate_text(title, body)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let rows = transaction.execute(
        "INSERT INTO articles (slug) VALUES (?1) ON CONFLICT (slug) DO NOTHING",
        [slug],
    )?;
    ensure!(rows == 1, ClientError::Conflict);
    append_revision(
        &transaction,
        transaction.last_insert_rowid(),
        title,
        body,
        false,
        &meta,
    )?;
    transaction.commit()?;
    Ok(())
}

pub const MAX_TITLE_CHARS: usize = 200;

/// Typed validation failure for an article title, carrying the limits so
/// callers can render their own wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleError {
    Empty,
    TooLong { chars: usize, max: usize },
}

impl std::fmt::Display for TitleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TitleError::Empty => write!(f, "title must not be empty"),
            TitleError::TooLong { chars, max } => {
                write!(f, "title must have at most {max} characters (got {chars})")
            }
        }
    }
}

impl std::error::Error for TitleError {}

/// Typed validation failure for an article body, carrying the limits so
/// callers can render their own wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyError {
    Empty,
    TooLong { bytes: usize, max: usize },
}

impl std::fmt::Display for BodyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BodyError::Empty => write!(f, "body must not be empty"),
            BodyError::TooLong { bytes, max } => {
                write!(
                    f,
                    "body must be at most {max} bytes of UTF-8 text (got {bytes})"
                )
            }
        }
    }
}

impl std::error::Error for BodyError {}

pub fn validate_title(title: &str) -> std::result::Result<(), TitleError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(TitleError::Empty);
    }
    let chars = title.chars().count();
    if chars > MAX_TITLE_CHARS {
        return Err(TitleError::TooLong {
            chars,
            max: MAX_TITLE_CHARS,
        });
    }
    Ok(())
}

pub fn validate_body(body: &str) -> std::result::Result<(), BodyError> {
    if body.trim().is_empty() {
        return Err(BodyError::Empty);
    }
    if body.len() > MAX_BODY_BYTES {
        return Err(BodyError::TooLong {
            bytes: body.len(),
            max: MAX_BODY_BYTES,
        });
    }
    Ok(())
}

pub fn validate_text<'a>(title: &'a str, body: &str) -> Result<&'a str> {
    validate_title(title).map_err(|_| ClientError::Invalid)?;
    validate_body(body).map_err(|_| ClientError::Invalid)?;
    Ok(title.trim())
}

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

fn summary(row: &Row<'_>) -> rusqlite::Result<ArticleSummary> {
    Ok(ArticleSummary {
        slug: row.get(0)?,
        title: row.get(1)?,
        published_at: row.get(2)?,
    })
}

pub struct SqliteReader(pub std::path::PathBuf);

impl crate::storage::ArticleReader for SqliteReader {
    fn check_readiness(&self) -> Result<()> {
        check_readiness(&self.0)
    }
    fn list_published_between(&self, start: i64, end: i64) -> Result<Vec<ArticleSummary>> {
        list_published_between(&self.0, start, end)
    }

    fn list_published(&self) -> Result<Vec<ArticleSummary>> {
        list_published(&self.0)
    }

    fn recent_published(&self) -> Result<Vec<ArticleSummary>> {
        recent_published(&self.0)
    }

    fn list_published_index(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<(ArticleSummary, String)>> {
        list_published_index(&self.0, limit, offset)
    }

    fn search_published(&self, term: &str) -> Result<Vec<ArticleSummary>> {
        search_published(&self.0, term)
    }

    fn get_published(&self, slug: &str) -> Result<Option<Article>> {
        get_published(&self.0, slug)
    }
}

pub fn list_published(path: &Path) -> Result<Vec<ArticleSummary>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut query = connection.prepare(
        "SELECT a.slug, r.title, a.published_at
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         WHERE a.published_revision_id IS NOT NULL ORDER BY a.published_at DESC, a.slug",
    )?;
    Ok(query
        .query_map([], summary)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn get_published(path: &Path, slug: &str) -> Result<Option<Article>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    Ok(connection
        .query_row(
            "SELECT a.slug, r.title, a.published_at, r.body, r.blocks, d.description
             FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
             LEFT JOIN revision_descriptions d ON d.revision_id = r.id
             WHERE a.slug = ?1",
            [slug],
            |row| {
                Ok(Article {
                    summary: summary(row)?,
                    body: row.get(3)?,
                    blocks: row.get(4)?,
                    meta_description: row.get(5)?,
                })
            },
        )
        .optional()?)
}

/// Read only the first part of each published body for the public index.
pub fn list_published_index(
    path: &Path,
    limit: i64,
    offset: i64,
) -> Result<Vec<(ArticleSummary, String)>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut query = connection.prepare(
        "SELECT a.slug, r.title, a.published_at, substr(r.body, 1, 512)
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         LEFT JOIN article_features f ON f.article_id = a.id
         WHERE a.published_revision_id IS NOT NULL
         ORDER BY (f.article_id IS NOT NULL) DESC, a.published_at DESC, a.slug LIMIT ?1 OFFSET ?2",
    )?;
    Ok(query
        .query_map([limit, offset], |row| {
            let body: String = row.get(3)?;
            Ok((summary(row)?, excerpt(&body)))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn excerpt(body: &str) -> String {
    let text = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(159).collect();
    if chars.nth(1).is_some() {
        format!("{}…", prefix.trim_end())
    } else {
        text
    }
}
