use std::{path::Path, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior, params};

use crate::{auth::ClientError, revisions::append_revision};

pub const MAX_BODY_BYTES: usize = 1 << 20;
pub const DEFAULT_LANGUAGE: &str = "vi";
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const TRANSLATION_SCHEMA_VERSION: i64 = 6;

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
    pub blocks: Option<String>,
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
    connection.pragma_update(None, "foreign_keys", true)?;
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
        3..=5 => (),
        TRANSLATION_SCHEMA_VERSION => {
            ensure!(
                has_translation_columns(&transaction)?,
                "corrupt SQLite schema version {version}: translation columns missing"
            );
        }
        _ => bail!("unsupported SQLite schema version {version}"),
    }
    if version < 4 {
        transaction.execute_batch(include_str!("editorial.sql"))?;
    }
    if version < 5 {
        transaction.execute_batch(include_str!("withdrawals.sql"))?;
    }
    if version < TRANSLATION_SCHEMA_VERSION {
        apply_translation_migration(&transaction)?;
    }
    transaction.commit()?;
    Ok(connection)
}

pub fn open_admin(path: &Path) -> Result<Connection> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    connection.pragma_update(None, "foreign_keys", true)?;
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

fn has_translation_columns(connection: &Connection) -> Result<bool> {
    Ok(column_exists(connection, "language")? && column_exists(connection, "translation_id")?)
}

fn apply_translation_migration(connection: &Connection) -> Result<()> {
    if has_translation_columns(connection)? {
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

pub fn create_draft(
    connection: &mut Connection,
    slug: &str,
    title: &str,
    body: &str,
    meta: crate::editorial::Metadata,
) -> Result<()> {
    create_draft_with_translation(connection, slug, title, body, meta, DEFAULT_LANGUAGE, None)
}

pub fn create_draft_with_translation(
    connection: &mut Connection,
    slug: &str,
    title: &str,
    body: &str,
    meta: crate::editorial::Metadata,
    language: &str,
    translation_id: Option<&str>,
) -> Result<()> {
    ensure!(valid_slug(slug), ClientError::Invalid);
    let title = validate_text(title, body)?;
    let language = normalize_language(language)?;
    let translation_id = match translation_id {
        Some(translation_id) => {
            let translation_id = translation_id.trim();
            ensure!(
                !translation_id.is_empty() && translation_id.chars().count() <= 120,
                "translation id must have 1-120 characters"
            );
            translation_id.to_owned()
        }
        None => slug.to_owned(),
    };
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let slug_in_use: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM articles WHERE slug = ?1)",
        [slug],
        |row| row.get(0),
    )?;
    ensure!(!slug_in_use, ClientError::Conflict);
    let translation_language_in_use: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM articles WHERE translation_id = ?1 AND language = ?2)",
        params![translation_id, language],
        |row| row.get(0),
    )?;
    ensure!(
        !translation_language_in_use,
        "translation already has an article in language {language}"
    );
    let rows = transaction.execute(
        "INSERT INTO articles (slug, language, translation_id)
         VALUES (?1, ?2, ?3)
         ON CONFLICT (slug) DO NOTHING",
        params![slug, language, translation_id],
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

pub fn validate_text<'a>(title: &'a str, body: &str) -> Result<&'a str> {
    let title = title.trim();
    ensure!(
        !title.is_empty() && title.chars().count() <= 200,
        ClientError::Invalid
    );
    ensure!(
        !body.trim().is_empty() && body.len() <= MAX_BODY_BYTES,
        ClientError::Invalid
    );
    Ok(title)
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

fn read_article(row: &Row<'_>) -> rusqlite::Result<Article> {
    Ok(Article {
        summary: summary(row)?,
        body: row.get(5)?,
        blocks: row.get(6)?,
    })
}

pub fn list_published(path: &Path) -> Result<Vec<ArticleSummary>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let query = if has_translation_columns(&connection)? {
        "SELECT a.slug, r.title, a.published_at, a.language, a.translation_id
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         WHERE a.published_revision_id IS NOT NULL ORDER BY a.published_at DESC, a.slug"
    } else {
        "SELECT a.slug, r.title, a.published_at, 'vi' AS language, a.slug AS translation_id
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         WHERE a.published_revision_id IS NOT NULL ORDER BY a.published_at DESC, a.slug"
    };
    let mut query = connection.prepare(query)?;
    Ok(query
        .query_map([], summary)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn get_published(path: &Path, slug: &str) -> Result<Option<Article>> {
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let query = if has_translation_columns(&connection)? {
        "SELECT a.slug, r.title, a.published_at, a.language, a.translation_id, r.body, r.blocks
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         WHERE a.slug = ?1"
    } else {
        "SELECT a.slug, r.title, a.published_at, 'vi' AS language, a.slug AS translation_id, r.body, r.blocks
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         WHERE a.slug = ?1"
    };
    Ok(connection
        .query_row(query, [slug], read_article)
        .optional()?)
}

fn read_language(language: &str) -> String {
    language.trim().to_ascii_lowercase()
}

fn article_by_translation_id(
    connection: &Connection,
    translation_id: &str,
    language: &str,
) -> Result<Option<Article>> {
    let query = if has_translation_columns(connection)? {
        "SELECT a.slug, r.title, a.published_at, a.language, a.translation_id, r.body, r.blocks
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         WHERE a.translation_id = ?1 AND a.language = ?2 AND a.published_revision_id IS NOT NULL"
    } else {
        "SELECT a.slug, r.title, a.published_at, 'vi' AS language, a.slug AS translation_id, r.body, r.blocks
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         WHERE a.slug = ?1 AND ?2 = 'vi' AND a.published_revision_id IS NOT NULL"
    };
    Ok(connection
        .query_row(query, params![translation_id, language], read_article)
        .optional()?)
}

pub fn find_counterpart(path: &Path, slug: &str, language: &str) -> Result<Option<Article>> {
    let language = read_language(language);
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    if !has_translation_columns(&connection)? {
        return connection
            .query_row(
                "SELECT a.slug, r.title, a.published_at, 'vi' AS language, a.slug AS translation_id, r.body, r.blocks
                 FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
                 WHERE a.slug = ?1 AND ?2 = 'vi' AND a.published_revision_id IS NOT NULL",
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
            "SELECT translation_id FROM articles
             WHERE slug = ?1 AND published_revision_id IS NOT NULL",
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
        "SELECT a.slug, r.title, a.published_at, a.language, a.translation_id
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         WHERE a.translation_id = (SELECT translation_id FROM articles WHERE slug = ?1
                                     AND published_revision_id IS NOT NULL)
           AND a.published_revision_id IS NOT NULL
         ORDER BY a.language, a.slug"
    } else {
        "SELECT a.slug, r.title, a.published_at, 'vi' AS language, a.slug AS translation_id
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         WHERE a.slug = ?1 AND a.published_revision_id IS NOT NULL
         ORDER BY a.slug"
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
            let mut connection = open_for_write(&db).unwrap();
            create_draft(
                &mut connection,
                "hello",
                "Hello",
                "Body",
                Default::default(),
            )
            .unwrap();
            crate::revisions::publish(&mut connection, "hello", None, None).unwrap();
        }
        let article = find_counterpart_by_translation_id(&db, "hello", DEFAULT_LANGUAGE)
            .unwrap()
            .unwrap();
        assert_eq!(article.summary.slug, "hello");
        assert_eq!(article.summary.translation_id, "hello");
        assert_eq!(article.summary.language, DEFAULT_LANGUAGE);
    }
}
