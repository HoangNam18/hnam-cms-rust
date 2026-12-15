use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;

use crate::content::validate_text;

#[derive(Serialize)]
struct Revision {
    id: i64,
    title: String,
    body: String,
    created_at: Option<i64>,
}

#[derive(Serialize)]
pub struct History {
    lock_version: i64,
    draft_revision_id: i64,
    published_revision_id: Option<i64>,
    revisions: Vec<Revision>,
}

fn now() -> Result<i64> {
    Ok(i64::try_from(
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
    )?)
}

pub fn append_revision(
    transaction: &Transaction<'_>,
    article: i64,
    title: &str,
    body: &str,
    edit: bool,
) -> Result<()> {
    transaction.execute(
        "INSERT INTO article_revisions (article_id, title, body, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![article, title, body, now()?],
    )?;
    transaction.execute(
        "UPDATE articles SET draft_revision_id = ?1, lock_version = lock_version + ?2 WHERE id = ?3",
        params![transaction.last_insert_rowid(), edit, article],
    )?;
    Ok(())
}

pub fn save_draft(
    connection: &mut Connection,
    slug: &str,
    title: &str,
    body: &str,
    expected: i64,
) -> Result<()> {
    let title = validate_text(title, body)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (article, version): (i64, i64) = transaction
        .query_row(
            "SELECT id, lock_version FROM articles WHERE slug = ?1",
            [slug],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .context("article not found")?;
    ensure!(version == expected, "draft version changed");
    append_revision(&transaction, article, title, body, true)?;
    transaction.commit()?;
    Ok(())
}

pub fn history(connection: &Connection, slug: &str) -> Result<History> {
    let mut statement = connection.prepare(
        "SELECT a.lock_version, a.draft_revision_id, a.published_revision_id, r.id, r.title, r.body, r.created_at
         FROM articles a JOIN article_revisions r ON r.article_id = a.id WHERE a.slug = ?1 ORDER BY r.id DESC",
    )?;
    let mut rows = statement.query([slug])?;
    let first = rows.next()?.context("article not found")?;
    let mut history = History {
        lock_version: first.get(0)?,
        draft_revision_id: first.get(1)?,
        published_revision_id: first.get(2)?,
        revisions: Vec::new(),
    };
    let mut row = Some(first);
    while let Some(revision) = row {
        history.revisions.push(Revision {
            id: revision.get(3)?,
            title: revision.get(4)?,
            body: revision.get(5)?,
            created_at: revision.get(6)?,
        });
        row = rows.next()?;
    }
    Ok(history)
}

pub fn publish(connection: &mut Connection, slug: &str, target: Option<(i64, i64)>) -> Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (article, draft, published, version): (i64, i64, Option<i64>, i64) = transaction.query_row(
        "SELECT id, draft_revision_id, published_revision_id, lock_version FROM articles WHERE slug = ?1",
        [slug],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    ).optional()?.context("article not found")?;
    ensure!(
        target.is_none_or(|expected| expected == (draft, version)),
        "draft revision or version changed"
    );
    if published == Some(draft) {
        return Ok(());
    }
    let time = now()?;
    transaction.execute(
        "UPDATE articles SET published_revision_id = ?1, published_at = ?2 WHERE id = ?3",
        params![draft, time, article],
    )?;
    transaction.execute(
        "INSERT INTO publication_events (article_id, revision_id, published_at) VALUES (?1, ?2, ?3)",
        params![article, draft, time],
    )?;
    transaction.commit()?;
    Ok(())
}
