use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use crate::auth::{self, ClientError};

pub(crate) fn set_featured(
    db: &mut Connection,
    slug: &str,
    token: &str,
    featured: bool,
) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let user = auth::session_user(&tx, token)?;
    ensure!(
        matches!(user.role.as_str(), "publisher" | "administrator"),
        ClientError::Forbidden
    );
    let id: i64 = tx
        .query_row("SELECT id FROM articles WHERE slug = ?1", [slug], |row| {
            row.get(0)
        })
        .optional()?
        .ok_or(ClientError::NotFound)?;
    let statement = if featured {
        "INSERT INTO article_features (article_id) VALUES (?1) ON CONFLICT DO NOTHING"
    } else {
        "DELETE FROM article_features WHERE article_id = ?1"
    };
    tx.execute(statement, [id])?;
    Ok(tx.commit()?)
}
