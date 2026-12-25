use anyhow::{Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Serialize;

use crate::{
    auth::{self, ClientError},
    revisions::now,
};

#[derive(Serialize)]
pub(crate) struct ReviewNote {
    id: i64,
    author: String,
    text: String,
    created_at: i64,
}

pub(crate) fn list(db: &Connection, slug: &str, revision: i64) -> Result<Vec<ReviewNote>> {
    let mut query = db.prepare(
        "SELECT COALESCE(n.id, 0), COALESCE(u.username, ''), COALESCE(n.note, ''), COALESCE(n.created_at, 0)
         FROM articles a JOIN article_revisions r ON r.article_id = a.id
         LEFT JOIN revision_notes n ON n.revision_id = r.id LEFT JOIN users u ON u.id = n.author_id
         WHERE a.slug = ?1 AND r.id = ?2 ORDER BY n.id DESC LIMIT 100",
    )?;
    let mut rows = query.query(params![slug, revision])?;
    let mut row = Some(rows.next()?.ok_or(ClientError::NotFound)?);
    let mut notes = Vec::new();
    while let Some(item) = row {
        let id = item.get(0)?;
        if id != 0 {
            notes.push(ReviewNote {
                id,
                author: item.get(1)?,
                text: item.get(2)?,
                created_at: item.get(3)?,
            });
        }
        row = rows.next()?;
    }
    Ok(notes)
}

pub(crate) fn add(
    db: &mut Connection,
    slug: &str,
    revision: i64,
    token: &str,
    text: &str,
) -> Result<()> {
    let text = text.trim();
    ensure!(
        !text.is_empty() && !text.contains('\0') && text.chars().take(501).count() <= 500,
        ClientError::Invalid
    );
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let author = auth::session_user(&tx, token)?;
    let changed = tx.execute(
        "INSERT INTO revision_notes (revision_id, author_id, note, created_at)
         SELECT r.id, ?1, ?2, ?3 FROM articles a JOIN article_revisions r ON r.article_id = a.id
         WHERE a.slug = ?4 AND r.id = ?5",
        params![author.id, text, now()?, slug, revision],
    )?;
    ensure!(changed == 1, ClientError::NotFound);
    Ok(tx.commit()?)
}
