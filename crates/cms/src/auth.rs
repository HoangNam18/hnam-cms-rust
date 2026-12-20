use std::str;

use anyhow::{Result, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::revisions::now;

pub const SESSION_SECONDS: i64 = 12 * 60 * 60;
pub const COOKIE: &str = "hnam_session";

#[derive(Debug)]
pub enum ClientError {
    Unauthorized,
    Forbidden,
    NotFound,
    Conflict,
    Invalid,
}
impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unauthorized => "authentication required",
            Self::Forbidden => "permission denied",
            Self::NotFound => "article or user not found",
            Self::Conflict => "slug, draft revision or version changed",
            Self::Invalid => "invalid article data",
        })
    }
}
impl std::error::Error for ClientError {}

#[derive(Serialize)]
pub struct User {
    pub id: i64,
    username: String,
    pub role: String,
}

fn valid_username(username: &str) -> bool {
    !username.is_empty()
        && username.len() <= 64
        && username.bytes().enumerate().all(|(i, byte)| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || (i != 0 && matches!(byte, b'-' | b'_'))
        })
}

fn password_hash(password: &[u8], salt: &[u8]) -> Result<[u8; 32]> {
    let params = Params::new(19 * 1024, 2, 1, Some(32)).map_err(anyhow::Error::msg)?;
    let mut result = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password, salt, &mut result)
        .map_err(anyhow::Error::msg)?;
    Ok(result)
}

fn validate_provisioned_password(password: &[u8]) -> Result<()> {
    ensure!(
        password.len() <= 1024
            && str::from_utf8(password)
                .is_ok_and(|text| text.chars().take(12).count() == 12 && !text.trim().is_empty()),
        "password must contain at least 12 Unicode characters, include a non-whitespace character, and use at most 1024 UTF-8 bytes"
    );
    Ok(())
}

pub fn create_user(
    connection: &Connection,
    username: &str,
    role: &str,
    password: &[u8],
) -> Result<()> {
    ensure!(
        valid_username(username),
        "username must have 1–64 lowercase ASCII letters, digits, hyphens or underscores and start with a letter or digit"
    );
    ensure!(
        matches!(role, "editor" | "publisher" | "administrator"),
        "role must be editor, publisher, or administrator"
    );
    validate_provisioned_password(password)?;
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(anyhow::Error::msg)?;
    connection.execute(
        "INSERT INTO users (username, role, salt, password_hash) VALUES (?1, ?2, ?3, ?4)",
        params![username, role, salt, password_hash(password, &salt)?],
    )?;
    Ok(())
}

pub fn session_expiries(connection: &Connection, username: &str) -> Result<Vec<i64>> {
    let user: i64 = connection
        .query_row(
            "SELECT id FROM users WHERE username = ?1",
            [username],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(ClientError::NotFound)?;
    let mut query = connection.prepare(
        "SELECT expires_at FROM sessions WHERE user_id = ?1 AND expires_at > ?2 ORDER BY expires_at",
    )?;
    Ok(query
        .query_map(params![user, now()?], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn revoke_sessions(connection: &mut Connection, username: &str) -> Result<usize> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let user: i64 = tx
        .query_row(
            "SELECT id FROM users WHERE username = ?1",
            [username],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(ClientError::NotFound)?;
    let count = tx.execute("DELETE FROM sessions WHERE user_id = ?1", [user])?;
    tx.commit()?;
    Ok(count)
}

pub fn disable_user(connection: &mut Connection, username: &str) -> Result<()> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let count = tx.execute(
        "UPDATE users SET disabled = 1 WHERE username = ?1",
        [username],
    )?;
    ensure!(count == 1, ClientError::NotFound);
    tx.execute(
        "DELETE FROM sessions WHERE user_id = (SELECT id FROM users WHERE username = ?1)",
        [username],
    )?;
    Ok(tx.commit()?)
}

fn token_hash(token: &str) -> Option<[u8; 32]> {
    let mut raw = [0u8; 32];
    hex::decode_to_slice(token.as_bytes(), &mut raw).ok()?;
    Some(Sha256::digest(raw).into())
}

fn read_user(row: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: row.get(0)?,
        username: row.get(1)?,
        role: row.get(2)?,
    })
}

pub fn login(
    connection: &mut Connection,
    username: &str,
    password: &str,
    old_token: &str,
) -> Result<(User, String)> {
    ensure!(
        valid_username(username) && password.len() <= 1024,
        ClientError::Unauthorized
    );
    let account = connection
        .query_row(
            "SELECT id, username, role, salt, password_hash
        FROM users WHERE username = ?1 AND disabled = 0",
            [username],
            |row| {
                Ok((
                    read_user(row)?,
                    row.get::<_, Vec<u8>>(3)?,
                    row.get::<_, Vec<u8>>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((user, salt, expected)) = account else {
        // Keep the password hashing cost for unknown or disabled accounts.
        let mut salt = [0u8; 16];
        getrandom::fill(&mut salt).map_err(anyhow::Error::msg)?;
        password_hash(password.as_bytes(), &salt)?;
        return Err(ClientError::Unauthorized.into());
    };
    let calculated = password_hash(password.as_bytes(), &salt)?;
    ensure!(
        bool::from(calculated.as_slice().ct_eq(&expected)),
        ClientError::Unauthorized
    );

    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).map_err(anyhow::Error::msg)?;
    let hash: [u8; 32] = Sha256::digest(raw).into();
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let time = now()?;
    tx.execute("DELETE FROM sessions WHERE expires_at <= ?1", [time])?;
    if let Some(previous) = token_hash(old_token) {
        tx.execute("DELETE FROM sessions WHERE token_hash = ?1", [previous])?;
    }
    let count = tx.execute(
        "INSERT INTO sessions (token_hash, user_id, expires_at)
        SELECT ?1, id, ?2 FROM users WHERE id = ?3 AND disabled = 0",
        params![hash, time + SESSION_SECONDS, user.id],
    )?;
    ensure!(count == 1, ClientError::Unauthorized);
    tx.commit()?;
    Ok((user, hex::encode(raw)))
}

pub fn session_user(connection: &Connection, token: &str) -> Result<User> {
    let digest = token_hash(token).ok_or(ClientError::Unauthorized)?;
    connection
        .query_row(
            "SELECT u.id, u.username, u.role FROM sessions s JOIN users u ON u.id = s.user_id
        WHERE s.token_hash = ?1 AND s.expires_at > ?2 AND u.disabled = 0",
            params![digest, now()?],
            read_user,
        )
        .optional()?
        .ok_or_else(|| ClientError::Unauthorized.into())
}

pub fn logout(connection: &Connection, token: &str) -> Result<()> {
    if let Some(digest) = token_hash(token) {
        connection.execute("DELETE FROM sessions WHERE token_hash = ?1", [digest])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{content, revisions};

    #[test]
    fn authorizes_publication_and_credits_the_current_publisher() {
        let tmp = tempfile::tempdir().unwrap();
        let mut db = content::open_for_write(&tmp.path().join("cms.db")).unwrap();
        let mut password_bytes = [0u8; 16];
        getrandom::fill(&mut password_bytes).unwrap();
        let password = hex::encode(password_bytes);
        let password = password.as_str();
        let missing = login(&mut db, "missing", password, "")
            .err()
            .expect("unknown account must be rejected");
        assert!(matches!(
            missing.downcast_ref::<ClientError>(),
            Some(ClientError::Unauthorized)
        ));
        create_user(&db, "staff", "editor", password.as_bytes()).unwrap();
        create_user(&db, "reviewer", "publisher", password.as_bytes()).unwrap();
        let (_, editor) = login(&mut db, "staff", password, "").unwrap();
        let (publisher, token) = login(&mut db, "reviewer", password, "").unwrap();
        content::create_draft(&mut db, "demo", "Demo", "First draft", Default::default()).unwrap();
        let target = db
            .query_row(
                "SELECT draft_revision_id, lock_version FROM articles",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        let rejected =
            revisions::publish(&mut db, "demo", Some(target), Some(&editor)).unwrap_err();
        assert!(matches!(
            rejected.downcast::<ClientError>().unwrap(),
            ClientError::Forbidden
        ));
        revisions::publish(&mut db, "demo", Some(target), Some(&token)).unwrap();
        let actor: i64 = db
            .query_row("SELECT actor_id FROM publication_events", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(actor, publisher.id);

        let forbidden =
            revisions::unpublish(&mut db, "demo", target.0, target.1, &editor).unwrap_err();
        assert!(matches!(
            forbidden.downcast::<ClientError>().unwrap(),
            ClientError::Forbidden
        ));
        for _ in 0..2 {
            revisions::unpublish(&mut db, "demo", target.0, target.1, &token).unwrap();
        }
        let stale = revisions::publish(&mut db, "demo", Some(target), Some(&token)).unwrap_err();
        assert!(matches!(
            stale.downcast::<ClientError>().unwrap(),
            ClientError::Conflict
        ));
        let state: (Option<i64>, i64, i64, i64, i64) = db
            .query_row(
                "SELECT published_revision_id, draft_revision_id, lock_version,
             (SELECT count(*) FROM article_withdrawals),
             (SELECT actor_id FROM article_withdrawals) FROM articles",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(state, (None, target.0, target.1 + 1, 1, publisher.id));
        disable_user(&mut db, "reviewer").unwrap();
        assert!(session_user(&db, &token).is_err());
        assert!(login(&mut db, "reviewer", password, "").is_err());
    }
}
