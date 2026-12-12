use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior, params};

pub const MAX_BODY_BYTES: usize = 1 << 20;
pub const DEFAULT_LANGUAGE: &str = "vi";
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

pub struct ArticleSummary {
    pub slug: String,
    pub title: String,
    pub published_at: i64,
    pub language: String,
    pub translation_id: String,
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

/// Schema version after the shared translation migration (`translations.sql`).
/// Version 2 is reserved for the revisions migration in PR #66, whose writer
/// applies the same `translations.sql` on top of its v2 articles table.
const TRANSLATION_SCHEMA_VERSION: i64 = 3;

pub fn open_for_write(path: &Path) -> Result<Connection> {
    let mut connection = open(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    match version {
        0 => {
            transaction.execute_batch(include_str!("schema.sql"))?;
            apply_translation_migration(&transaction)?;
        }
        1 => apply_translation_migration(&transaction)?,
        TRANSLATION_SCHEMA_VERSION => {
            ensure!(
                has_translation_columns(&transaction)?,
                "corrupt SQLite schema version {version}: translation columns missing"
            );
        }
        _ => bail!("unsupported SQLite schema version {version}"),
    }
    transaction.commit()?;
    Ok(connection)
}

fn column_exists(connection: &Connection, column: &str) -> Result<bool> {
    let mut query = connection.prepare("PRAGMA table_info(articles)")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn apply_translation_migration(connection: &Connection) -> Result<()> {
    if column_exists(connection, "language")? && column_exists(connection, "translation_id")? {
        // Database already touched by the pre-versioning code that added the
        // columns at user_version 1: finish the same backfill and advance
        // the version in this transaction instead of re-adding columns.
        connection.execute(
            "UPDATE articles SET language = 'vi' WHERE language IS NULL OR language = ''",
            [],
        )?;
        connection.execute(
            "UPDATE articles SET translation_id = slug WHERE translation_id IS NULL OR translation_id = ''",
            [],
        )?;
        connection.execute(
            "CREATE UNIQUE INDEX IF NOT EXISTS articles_translation_language
             ON articles (translation_id, language)",
            [],
        )?;
        connection.pragma_update(None, "user_version", TRANSLATION_SCHEMA_VERSION)?;
        return Ok(());
    }
    // Clean v1 (or, for the combined writer, v2) database: apply the shared
    // migration file. It backfills translation_id from slug and advances
    // user_version to TRANSLATION_SCHEMA_VERSION in the same transaction, so
    // a pre-translation writer rejects the database instead of inserting
    // unrelated articles with the empty translation_id default.
    connection.execute_batch(include_str!("translations.sql"))?;
    Ok(())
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

fn valid_language(language: &str) -> bool {
    !language.is_empty()
        && language.len() <= 35
        && language.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

fn normalize_language(language: &str) -> Result<String> {
    let language = language.trim().to_ascii_lowercase();
    ensure!(
        valid_language(&language),
        "language must have 1-35 lowercase ASCII letters or digits, with hyphens between words"
    );
    Ok(language)
}

pub fn create_draft(connection: &Connection, slug: &str, title: &str, body: &str) -> Result<()> {
    create_draft_with_translation(connection, slug, title, body, DEFAULT_LANGUAGE, None)
}

pub fn create_draft_with_translation(
    connection: &Connection,
    slug: &str,
    title: &str,
    body: &str,
    language: &str,
    translation_id: Option<&str>,
) -> Result<()> {
    ensure!(
        valid_slug(slug),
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
    let language = normalize_language(language)?;
    let translation_id = match translation_id {
        Some(translation_id) => {
            let translation_id = translation_id.trim();
            ensure!(
                !translation_id.is_empty() && translation_id.chars().count() <= 120,
                "translation id must have 1–120 characters"
            );
            translation_id.to_owned()
        }
        None => slug.to_owned(),
    };
    let slug_in_use: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM articles WHERE slug = ?1)",
        [slug],
        |row| row.get(0),
    )?;
    ensure!(!slug_in_use, "slug already in use");
    let translation_language_in_use: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM articles WHERE translation_id = ?1 AND language = ?2)",
        params![translation_id, language],
        |row| row.get(0),
    )?;
    ensure!(
        !translation_language_in_use,
        "translation already has an article in language {language}"
    );
    let rows = connection.execute(
        "INSERT INTO articles (slug, title, body, language, translation_id)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (slug) DO NOTHING",
        params![slug, title, body, language, translation_id],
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
        language: row.get(3)?,
        translation_id: row.get(4)?,
    })
}

fn has_translation_columns(connection: &Connection) -> Result<bool> {
    Ok(column_exists(connection, "language")? && column_exists(connection, "translation_id")?)
}

pub fn list_published(path: &Path) -> Result<Vec<ArticleSummary>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let query = if has_translation_columns(&connection)? {
        "SELECT slug, title, published_at, language, translation_id FROM articles
         WHERE published_at IS NOT NULL ORDER BY published_at DESC, slug"
    } else {
        "SELECT slug, title, published_at, 'vi' AS language, slug AS translation_id FROM articles
         WHERE published_at IS NOT NULL ORDER BY published_at DESC, slug"
    };
    let mut query = connection.prepare(query)?;
    Ok(query
        .query_map([], summary)?
        .collect::<rusqlite::Result<_>>()?)
}

fn read_article(row: &Row<'_>) -> rusqlite::Result<Article> {
    Ok(Article {
        summary: summary(row)?,
        body: row.get(5)?,
    })
}

pub fn get_published(path: &Path, slug: &str) -> Result<Option<Article>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let query = if has_translation_columns(&connection)? {
        "SELECT slug, title, published_at, language, translation_id, body FROM articles
         WHERE slug = ?1 AND published_at IS NOT NULL"
    } else {
        "SELECT slug, title, published_at, 'vi' AS language, slug AS translation_id, body FROM articles
         WHERE slug = ?1 AND published_at IS NOT NULL"
    };
    Ok(connection
        .query_row(query, [slug], read_article)
        .optional()?)
}

fn article_by_translation_id(
    connection: &Connection,
    translation_id: &str,
    language: &str,
) -> Result<Option<Article>> {
    let query = if has_translation_columns(connection)? {
        "SELECT slug, title, published_at, language, translation_id, body FROM articles
         WHERE translation_id = ?1 AND language = ?2 AND published_at IS NOT NULL"
    } else {
        "SELECT slug, title, published_at, 'vi' AS language, slug AS translation_id, body FROM articles
         WHERE slug = ?1 AND ?2 = 'vi' AND published_at IS NOT NULL"
    };
    Ok(connection
        .query_row(query, params![translation_id, language], read_article)
        .optional()?)
}

fn read_language(language: &str) -> String {
    language.trim().to_ascii_lowercase()
}

pub fn find_counterpart(path: &Path, slug: &str, language: &str) -> Result<Option<Article>> {
    let language = read_language(language);
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    if !has_translation_columns(&connection)? {
        return connection
            .query_row(
                "SELECT slug, title, published_at, 'vi' AS language, slug AS translation_id, body FROM articles
                 WHERE slug = ?1 AND ?2 = 'vi' AND published_at IS NOT NULL",
                params![slug, language],
                read_article,
            )
            .optional()
            .map_err(Into::into);
    }
    // A public counterpart may only be resolved from a published source:
    // an unpublished source slug must not expose that a translation of a
    // draft has been published.
    let translation_id: Option<String> = connection
        .query_row(
            "SELECT translation_id FROM articles WHERE slug = ?1 AND published_at IS NOT NULL",
            [slug],
            |row| row.get(0),
        )
        .optional()?;
    match translation_id {
        Some(translation_id) => {
            find_counterpart_by_translation_id(path, &translation_id, &language)
        }
        None => Ok(None),
    }
}

pub fn find_counterpart_by_translation_id(
    path: &Path,
    translation_id: &str,
    language: &str,
) -> Result<Option<Article>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let language = read_language(language);
    article_by_translation_id(&connection, translation_id, &language)
}

pub fn published_translations(path: &Path, slug: &str) -> Result<Vec<ArticleSummary>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let query = if has_translation_columns(&connection)? {
        "SELECT slug, title, published_at, language, translation_id FROM articles
         WHERE translation_id = (SELECT translation_id FROM articles WHERE slug = ?1
                                   AND published_at IS NOT NULL)
           AND published_at IS NOT NULL
         ORDER BY language, slug"
    } else {
        "SELECT slug, title, published_at, 'vi' AS language, slug AS translation_id FROM articles
         WHERE slug = ?1 AND published_at IS NOT NULL
         ORDER BY slug"
    };
    let mut query = connection.prepare(query)?;
    Ok(query
        .query_map([slug], summary)?
        .collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_published_counterpart_by_translation_id() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("cms.db");
        {
            let connection = open_for_write(&db).unwrap();
            create_draft(&connection, "hello", "Hello", "Body").unwrap();
            publish(&connection, "hello").unwrap();
        }
        let article = find_counterpart_by_translation_id(&db, "hello", DEFAULT_LANGUAGE)
            .unwrap()
            .unwrap();
        assert_eq!(article.summary.slug, "hello");
        assert_eq!(article.summary.translation_id, "hello");
        assert_eq!(article.summary.language, DEFAULT_LANGUAGE);
    }
}
