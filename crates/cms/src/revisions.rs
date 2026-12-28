use crate::storage::{RevisionWriter, TransactionManager};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;

use crate::{
    auth::{self, ClientError},
    content::validate_text,
    editorial::{self, Block, Metadata},
};

#[derive(Serialize)]
struct Revision {
    #[serde(skip_serializing_if = "Option::is_none")]
    meta_description: Option<String>,
    author: Option<String>,
    blocks: Option<Vec<Block>>,
    id: i64,
    title: String,
    body: String,
    created_at: Option<i64>,
}

#[derive(Serialize)]
pub struct History {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    featured: bool,
    lock_version: i64,
    draft_revision_id: i64,
    published_revision_id: Option<i64>,
    revisions: Vec<Revision>,
}

pub fn now() -> Result<i64> {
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
    meta: &Metadata,
) -> Result<()> {
    let description = meta.meta_description.as_deref().map(str::trim);
    ensure!(
        description
            .is_none_or(|text| !text.contains('\0') && text.chars().take(161).count() <= 160),
        ClientError::Invalid
    );
    transaction.execute(
        "INSERT INTO article_revisions (article_id, title, body, created_at, author_id, blocks) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![article, title, body, now()?, meta.author, meta.encode(body)?],
    )?;
    let revision = transaction.last_insert_rowid();
    match description {
        Some(text) if !text.is_empty() => {
            transaction.execute(
                "INSERT INTO revision_descriptions (revision_id, description) VALUES (?1, ?2)",
                params![revision, text],
            )?;
        }
        None if edit => {
            transaction.execute(
                "INSERT INTO revision_descriptions (revision_id, description) SELECT ?1, d.description
                 FROM articles a JOIN revision_descriptions d ON d.revision_id = a.draft_revision_id WHERE a.id = ?2",
                params![revision, article],
            )?;
        }
        _ => (),
    }
    transaction.execute(
        "UPDATE articles SET draft_revision_id = ?1, lock_version = lock_version + ?2 WHERE id = ?3",
        params![revision, edit, article],
    )?;
    Ok(())
}

pub fn save_draft(
    connection: &mut impl TransactionManager,
    slug: &str,
    title: &str,
    body: &str,
    expected: i64,
    meta: Metadata,
) -> Result<()> {
    let title = validate_text(title, body)?;
    connection.with_revision_tx(|writer| writer.append_draft(slug, title, body, expected, &meta))
}

impl TransactionManager for Connection {
    fn with_revision_tx(
        &mut self,
        write: impl FnOnce(&dyn RevisionWriter) -> Result<()>,
    ) -> Result<()> {
        let tx = self.transaction_with_behavior(TransactionBehavior::Immediate)?;
        write(&tx)?;
        tx.commit()?;
        Ok(())
    }
}

impl RevisionWriter for Transaction<'_> {
    fn append_draft(
        &self,
        slug: &str,
        title: &str,
        body: &str,
        expected: i64,
        meta: &Metadata,
    ) -> Result<()> {
        let (article, version): (i64, i64) = self
            .query_row(
                "SELECT id, lock_version FROM articles WHERE slug = ?1",
                [slug],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(ClientError::NotFound)?;
        ensure!(version == expected, ClientError::Conflict);
        append_revision(self, article, title, body, true, meta)
    }
}

pub fn history(connection: &Connection, slug: &str) -> Result<History> {
    let mut statement = connection.prepare(
        "SELECT a.lock_version, a.draft_revision_id, a.published_revision_id, r.id, r.title, r.body, r.created_at,u.username,r.blocks,
                EXISTS(SELECT 1 FROM article_features f WHERE f.article_id = a.id), d.description
         FROM articles a JOIN article_revisions r ON r.article_id = a.id LEFT JOIN users u ON u.id=r.author_id
         LEFT JOIN revision_descriptions d ON d.revision_id=r.id WHERE a.slug = ?1 ORDER BY r.id DESC",
    )?;
    let mut rows = statement.query([slug])?;
    let first = rows.next()?.ok_or(ClientError::NotFound)?;
    let mut history = History {
        featured: first.get(9)?,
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
            author: revision.get(7)?,
            blocks: editorial::decode(revision.get(8)?)?,
            meta_description: revision.get(10)?,
        });
        row = rows.next()?;
    }
    Ok(history)
}

pub fn publish(
    connection: &mut Connection,
    slug: &str,
    target: Option<(i64, i64)>,
    session: Option<&str>,
) -> Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let actor = if let Some(token) = session {
        let user = auth::session_user(&transaction, token)?;
        ensure!(
            matches!(user.role.as_str(), "publisher" | "administrator"),
            ClientError::Forbidden
        );
        Some(user.id)
    } else {
        None
    };
    let article = publish_in_transaction(&transaction, slug, target, actor, now()?)?;
    crate::schedules::cancel_active(&transaction, article)?;
    transaction.commit()?;
    Ok(())
}

pub(crate) fn publish_in_transaction(
    tx: &Transaction<'_>,
    slug: &str,
    target: Option<(i64, i64)>,
    actor: Option<i64>,
    time: i64,
) -> Result<i64> {
    let (article, draft, published, version): (i64, i64, Option<i64>, i64) = tx.query_row(
        "SELECT id, draft_revision_id, published_revision_id, lock_version FROM articles WHERE slug = ?1",
        [slug],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    ).optional()?.ok_or(ClientError::NotFound)?;
    ensure!(
        target.is_none_or(|expected| expected == (draft, version)),
        ClientError::Conflict
    );
    if published == Some(draft) {
        return Ok(article);
    }
    tx.execute(
        "UPDATE articles SET published_revision_id = ?1, published_at = ?2 WHERE id = ?3",
        params![draft, time, article],
    )?;
    tx.execute(
        "INSERT INTO publication_events (article_id, revision_id, published_at, actor_id) VALUES (?1, ?2, ?3, ?4)",
        params![article, draft, time, actor],
    )?;
    Ok(article)
}

/// Remove only the reviewed public revision and retain any newer draft.
pub fn unpublish(
    connection: &mut Connection,
    slug: &str,
    revision: i64,
    version: i64,
    token: &str,
) -> Result<()> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let user = auth::session_user(&tx, token)?;
    ensure!(
        matches!(user.role.as_str(), "publisher" | "administrator"),
        ClientError::Forbidden
    );
    let (article, current, live, applied): (i64, i64, Option<i64>, bool) = tx
        .query_row(
            "SELECT a.id, a.lock_version, a.published_revision_id,
                EXISTS (SELECT 1 FROM article_withdrawals w
                        WHERE w.article_id=a.id AND w.lock_version=?1 AND w.revision_id=?2)
             FROM articles a WHERE a.slug=?3",
            params![version, revision, slug],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?
        .ok_or(ClientError::NotFound)?;
    if live.is_none() && applied && current - 1 == version {
        return Ok(());
    }
    ensure!(
        live == Some(revision) && current == version,
        ClientError::Conflict
    );
    // Invalidate earlier publication requests before returning.
    tx.execute(
        "UPDATE articles SET published_revision_id=NULL, published_at=NULL,
         lock_version=lock_version+1 WHERE id=?1",
        [article],
    )?;
    tx.execute(
        "INSERT INTO article_withdrawals
         (article_id, revision_id, lock_version, actor_id, withdrawn_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![article, revision, version, user.id, now()?],
    )?;
    crate::schedules::cancel_active(&tx, article)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn prune(db: &mut Connection, slug: &str, keep: u32, dry_run: bool) -> Result<Vec<i64>> {
    let tx = db.transaction_with_behavior(if dry_run {
        TransactionBehavior::Deferred
    } else {
        TransactionBehavior::Immediate
    })?;
    let article: i64 = tx
        .query_row("SELECT id FROM articles WHERE slug = ?1", [slug], |row| {
            row.get(0)
        })
        .optional()?
        .ok_or(ClientError::NotFound)?;
    let ids = {
        let has_notes: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'revision_notes')", [], |row| row.get(0),
        )?;
        let statement = include_str!("prune.sql");
        let guarded;
        let statement = if has_notes {
            guarded = statement.replace("ORDER BY r.id;", "AND NOT EXISTS (SELECT 1 FROM revision_notes n WHERE n.revision_id = r.id) ORDER BY r.id;");
            guarded.as_str()
        } else {
            statement
        };
        let mut query = tx.prepare(statement)?;
        query
            .query_map(params![article, keep], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?
    };
    if !dry_run && !ids.is_empty() {
        // Hold the SQLite write lock until the deletion guard is restored.
        // A rollback restores the guard and the deleted rows together.
        let delete_guard: String = tx.query_row(
            "SELECT sql FROM sqlite_schema
             WHERE type = 'trigger' AND name = 'article_revisions_immutable_delete'",
            [],
            |row| row.get(0),
        )?;
        tx.execute("DROP TRIGGER article_revisions_immutable_delete", [])?;
        for id in &ids {
            tx.execute("DELETE FROM article_revisions WHERE id = ?1", [id])?;
        }
        tx.execute(&delete_guard, [])?;
    }
    tx.commit()?;
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_transaction_rolls_back_after_append() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = crate::content::open_for_write(&tmp.path().join("cms.db"))?;
        crate::content::create_draft(&mut db, "sample", "Initial", "Body", Metadata::default())?;
        let before = history(&db, "sample")?;
        let result = db.with_revision_tx(|writer| {
            writer.append_draft(
                "sample",
                "Changed",
                "Updated",
                before.lock_version,
                &Metadata::default(),
            )?;
            anyhow::bail!("abort after append")
        });
        assert_eq!(result.unwrap_err().to_string(), "abort after append");
        let after = history(&db, "sample")?;
        assert_eq!(after.lock_version, before.lock_version);
        assert_eq!(after.draft_revision_id, before.draft_revision_id);
        assert_eq!(after.revisions.len(), 1);
        Ok(())
    }
}
