use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{ErrorKind, Read},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use super::{SCHEMA_VERSION, open_for_write, open_read_only};
use crate::editorial::{self, Metadata};

const MAX_SNAPSHOT_BYTES: u64 = 64 << 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    format_version: u32,
    articles: Vec<Article>,
    revisions: Vec<Revision>,
    publication_events: Vec<Publication>,
    withdrawals: Vec<Withdrawal>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Article {
    id: i64,
    slug: String,
    draft_revision_id: i64,
    published_revision_id: Option<i64>,
    published_at: Option<i64>,
    lock_version: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revision {
    id: i64,
    article_id: i64,
    title: String,
    body: String,
    created_at: Option<i64>,
    blocks: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Publication {
    id: i64,
    article_id: i64,
    revision_id: i64,
    published_at: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Withdrawal {
    article_id: i64,
    revision_id: i64,
    lock_version: i64,
    withdrawn_at: i64,
}

#[derive(Serialize)]
pub(crate) struct Report {
    dry_run: bool,
    articles: usize,
    revisions: usize,
    publication_events: usize,
    withdrawals: usize,
}

struct Offsets {
    article: i64,
    revision: i64,
    event: i64,
    actor: Option<i64>,
}

fn read_snapshot(file: &Path) -> Result<Snapshot> {
    let mut bytes = Vec::new();
    File::open(file)?
        .take(MAX_SNAPSHOT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_SNAPSHOT_BYTES,
        "snapshot must be at most 64 MiB of UTF-8 JSON"
    );
    let snapshot: Snapshot = serde_json::from_slice(&bytes).context("decode content snapshot")?;
    snapshot.validate()?;
    Ok(snapshot)
}

impl Snapshot {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.format_version == 1,
            "expected content snapshot format version 1"
        );
        let mut articles = HashMap::new();
        let mut slugs = HashSet::new();
        for item in &self.articles {
            let valid_slug = item.slug.len() <= 120
                && item.slug.split('-').all(|word| {
                    !word.is_empty()
                        && word
                            .bytes()
                            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
                });
            ensure!(
                item.id > 0
                    && item.lock_version > 0
                    && valid_slug
                    && item.published_revision_id.is_some() == item.published_at.is_some()
                    && articles.insert(item.id, item.lock_version).is_none()
                    && slugs.insert(item.slug.as_str()),
                "invalid or duplicate snapshot article {:?}",
                item.slug
            );
        }
        let mut revisions = HashMap::new();
        for item in &self.revisions {
            ensure!(
                item.id > 0
                    && articles.contains_key(&item.article_id)
                    && revisions.insert(item.id, item.article_id).is_none(),
                "invalid or duplicate snapshot revision {}",
                item.id
            );
            super::validate_text(&item.title, &item.body)?;
            let blocks = if item.blocks.is_null() {
                None
            } else {
                editorial::decode(Some(item.blocks.to_string()))?
            };
            Metadata {
                blocks,
                ..Metadata::default()
            }
            .encode(&item.body)?;
        }
        for item in &self.articles {
            ensure!(
                revisions.get(&item.draft_revision_id) == Some(&item.id)
                    && item
                        .published_revision_id
                        .is_none_or(|id| revisions.get(&id) == Some(&item.id)),
                "invalid revision pointers for {:?}",
                item.slug
            );
        }
        let mut events = HashSet::new();
        for item in &self.publication_events {
            ensure!(
                item.id > 0
                    && events.insert(item.id)
                    && revisions.get(&item.revision_id) == Some(&item.article_id),
                "invalid or duplicate publication event {}",
                item.id
            );
        }
        let mut withdrawals = HashSet::new();
        for item in &self.withdrawals {
            ensure!(
                item.lock_version > 0
                    && articles
                        .get(&item.article_id)
                        .is_some_and(|version| item.lock_version <= *version)
                    && revisions.get(&item.revision_id) == Some(&item.article_id)
                    && withdrawals.insert((item.article_id, item.lock_version)),
                "invalid or duplicate withdrawal for snapshot article {}",
                item.article_id
            );
        }
        Ok(())
    }

    fn inspect(&self, db: &Connection, actor: Option<&str>) -> Result<Offsets> {
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        ensure!(
            version == SCHEMA_VERSION,
            "import-json requires SQLite schema version {SCHEMA_VERSION}, found {version}"
        );
        let (article, revision, event): (i64, i64, i64) = db.query_row(
            "SELECT MAX(0, COALESCE((SELECT MAX(id) FROM articles), 0)),
                    MAX(0, COALESCE((SELECT MAX(id) FROM article_revisions), 0)),
                    MAX(0, COALESCE((SELECT MAX(id) FROM publication_events), 0))",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let mut exists = db.prepare("SELECT EXISTS (SELECT 1 FROM articles WHERE slug = ?1)")?;
        for item in &self.articles {
            ensure!(
                !exists.query_row([&item.slug], |row| row.get::<_, bool>(0))?,
                "article slug already exists: {}",
                item.slug
            );
            ensure!(
                item.id.checked_add(article).is_some(),
                "article ID range exhausted"
            );
        }
        for item in &self.revisions {
            ensure!(
                item.id.checked_add(revision).is_some(),
                "revision ID range exhausted"
            );
        }
        for item in &self.publication_events {
            ensure!(
                item.id.checked_add(event).is_some(),
                "publication event ID range exhausted"
            );
        }
        let mut actor_id = None;
        if !self.withdrawals.is_empty() {
            actor_id = db.query_row(
                "SELECT id FROM users WHERE username = ?1 AND role = 'administrator' AND disabled = 0",
                [actor], |row| row.get(0),
            ).optional()?;
            ensure!(
                actor_id.is_some(),
                "snapshot withdrawals require --withdrawal-actor naming an active administrator"
            );
        }
        Ok(Offsets {
            article,
            revision,
            event,
            actor: actor_id,
        })
    }

    fn apply(&self, tx: &Transaction<'_>, ids: &Offsets) -> Result<()> {
        for item in &self.articles {
            tx.execute(
                "INSERT INTO articles(id, slug, lock_version, translation_id) VALUES (?1, ?2, ?3, ?2)",
                params![item.id + ids.article, item.slug, item.lock_version],
            )?;
        }
        for item in &self.revisions {
            let blocks = (!item.blocks.is_null()).then(|| item.blocks.to_string());
            tx.execute(
                "INSERT INTO article_revisions(id, article_id, title, body, created_at, blocks)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    item.id + ids.revision,
                    item.article_id + ids.article,
                    item.title,
                    item.body,
                    item.created_at,
                    blocks
                ],
            )?;
        }
        for item in &self.articles {
            tx.execute(
                "UPDATE articles SET draft_revision_id = ?1, published_revision_id = ?2, published_at = ?3 WHERE id = ?4",
                params![item.draft_revision_id + ids.revision, item.published_revision_id.map(|id| id + ids.revision), item.published_at, item.id + ids.article],
            )?;
        }
        for item in &self.publication_events {
            tx.execute(
                "INSERT INTO publication_events(id, article_id, revision_id, published_at) VALUES (?1, ?2, ?3, ?4)",
                params![item.id + ids.event, item.article_id + ids.article, item.revision_id + ids.revision, item.published_at],
            )?;
        }
        for item in &self.withdrawals {
            tx.execute(
                "INSERT INTO article_withdrawals(article_id, revision_id, lock_version, actor_id, withdrawn_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![item.article_id + ids.article, item.revision_id + ids.revision, item.lock_version, ids.actor, item.withdrawn_at],
            )?;
        }
        Ok(())
    }
}

pub(crate) fn import_json(
    path: &Path,
    file: &Path,
    actor: Option<&str>,
    dry_run: bool,
) -> Result<Report> {
    let snapshot = read_snapshot(file)?;
    let report = Report {
        dry_run,
        articles: snapshot.articles.len(),
        revisions: snapshot.revisions.len(),
        publication_events: snapshot.publication_events.len(),
        withdrawals: snapshot.withdrawals.len(),
    };
    match fs::metadata(path) {
        Ok(_) => {
            let mut db = open_read_only(path)?;
            let tx = db.transaction()?;
            snapshot.inspect(&tx, actor)?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => ensure!(
            snapshot.withdrawals.is_empty(),
            "create an active administrator in the target database before importing withdrawals"
        ),
        Err(error) => return Err(error.into()),
    }
    if !dry_run {
        let mut db = open_for_write(path)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let ids = snapshot.inspect(&tx, actor)?;
        snapshot.apply(&tx, &ids)?;
        tx.commit()?;
    }
    Ok(report)
}
