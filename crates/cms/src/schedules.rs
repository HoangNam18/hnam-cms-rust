use crate::storage::{JobClaim, JobStore};
use std::{path::PathBuf, time::Duration};

use anyhow::{Result, ensure};
use rusqlite::{Connection, ErrorCode, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;

use crate::{
    auth::{self, ClientError},
    content,
    revisions::{now, publish_in_transaction},
    site,
};

#[derive(Serialize)]
pub struct Schedule {
    id: i64,
    revision: i64,
    due_at: i64,
    status: String,
    attempts: i64,
    last_error: Option<String>,
}

fn publisher(db: &Connection, session: &str) -> Result<i64> {
    let user = auth::session_user(db, session)?;
    ensure!(
        matches!(user.role.as_str(), "publisher" | "administrator"),
        ClientError::Forbidden
    );
    Ok(user.id)
}

pub(crate) fn cancel_active(db: &Connection, article: i64) -> Result<()> {
    db.execute("UPDATE publication_jobs SET status='canceled',lease_token=NULL,lease_until=NULL WHERE article_id=?1 AND status IN ('pending','running')", [article])?;
    Ok(())
}

pub fn schedule(
    db: &mut Connection,
    slug: &str,
    session: &str,
    target: (i64, i64),
    due: i64,
) -> Result<Schedule> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let actor = publisher(&tx, session)?;
    ensure!(due > now()?, ClientError::Invalid);
    let (id,revision,version,live): (i64,i64,i64,Option<i64>) = tx.query_row(
        "SELECT id,draft_revision_id,lock_version,published_revision_id FROM articles WHERE slug=?1",
        [slug], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))
    ).optional()?.ok_or(ClientError::NotFound)?;
    ensure!(
        target == (revision, version) && live != Some(revision),
        ClientError::Conflict
    );
    cancel_active(&tx, id)?;
    let job_id=tx.query_row("INSERT INTO publication_jobs(article_id,revision_id,draft_version,actor_id,due_at,available_at) VALUES(?1,?2,?3,?4,?5,?5) RETURNING id",
        params![id,revision,version,actor,due], |r| r.get(0))?;
    tx.commit()?;
    Ok(Schedule {
        id: job_id,
        revision,
        due_at: due,
        status: "pending".into(),
        attempts: 0,
        last_error: None,
    })
}

pub fn latest(db: &Connection, slug: &str) -> Result<Option<Schedule>> {
    Ok(db.query_row("SELECT j.id,j.revision_id,j.due_at,j.status,j.attempts,j.last_error FROM publication_jobs j JOIN articles a ON a.id=j.article_id WHERE a.slug=?1 ORDER BY j.id DESC LIMIT 1",
        [slug],|r|Ok(Schedule{id:r.get(0)?,revision:r.get(1)?,due_at:r.get(2)?,status:r.get(3)?,attempts:r.get(4)?,last_error:r.get(5)?})).optional()?)
}

pub fn cancel(db: &mut Connection, slug: &str, session: &str, id: i64) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    publisher(&tx, session)?;
    ensure!(tx.execute("UPDATE publication_jobs SET status='canceled',lease_token=NULL,lease_until=NULL WHERE id=?1 AND article_id=(SELECT id FROM articles WHERE slug=?2) AND status IN ('pending','running')",params![id,slug])? == 1, ClientError::Conflict);
    tx.commit()?;
    Ok(())
}

const DUE: &str = "SELECT id FROM publication_jobs WHERE (status='pending' AND available_at<=?1) OR (status='running' AND lease_until<=?1) ORDER BY available_at,id LIMIT 1";
const MAX_ATTEMPTS: i64 = 5;

fn run_job(db: &mut impl JobStore, clock: fn() -> Result<i64>) -> Result<bool> {
    let Some(claim) = db.claim_due(clock()?)? else {
        return Ok(false);
    };
    db.process_claim(claim, clock)?;
    Ok(true)
}

impl JobStore for Connection {
    fn claim_due(&mut self, time: i64) -> Result<Option<JobClaim>> {
        let Some(id) = self
            .query_row(DUE, [time], |r| r.get::<_, i64>(0))
            .optional()?
        else {
            return Ok(None);
        };
        let claim:Option<(String,i64)>=self.query_row("UPDATE publication_jobs SET status='running',attempts=attempts+1,lease_token=lower(hex(randomblob(16))),lease_until=?2+60 WHERE id=?1 AND ((status='pending' AND available_at<=?2) OR (status='running' AND lease_until<=?2)) RETURNING lease_token,attempts",
        params![id,time],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        Ok(claim.map(|(token, attempts)| JobClaim {
            id,
            token,
            attempts,
        }))
    }

    fn process_claim(&mut self, claim: JobClaim, clock: fn() -> Result<i64>) -> Result<()> {
        let JobClaim {
            id,
            token,
            attempts,
        } = claim;
        if let Err(error) = execute_job(self, id, &token, clock) {
            let transient = error
                .downcast_ref::<rusqlite::Error>()
                .and_then(rusqlite::Error::sqlite_error_code)
                .is_some_and(|code| {
                    matches!(code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
                });
            let (status, reason, delay) = match (transient, attempts < MAX_ATTEMPTS) {
                (true, true) => ("pending", "storage_busy", 1_i64 << attempts),
                (true, false) => ("failed", "storage_busy", 0),
                _ => ("failed", "execution_failed", 0),
            };
            self.execute("UPDATE publication_jobs SET status=?1,last_error=?2,available_at=?3,lease_token=NULL,lease_until=NULL WHERE id=?4 AND lease_token=?5",
            params![status,reason,clock()?+delay,id,token])?;
            return Err(error.context(format!("publication job {id}")));
        }
        Ok(())
    }
}

struct ClaimedJob {
    kind: String,
    version: i64,
    slug: String,
    target: (i64, i64),
    actor: i64,
    attempts: i64,
    allowed: bool,
}

fn execute_job(
    db: &mut Connection,
    id: i64,
    token: &str,
    clock: fn() -> Result<i64>,
) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let time = clock()?;
    let job=tx.query_row("SELECT j.kind,j.payload_version,a.slug,j.revision_id,j.draft_version,j.actor_id,j.attempts,
        EXISTS(SELECT 1 FROM users u WHERE u.id=j.actor_id AND u.disabled=0 AND u.role IN ('publisher','administrator'))
        FROM publication_jobs j JOIN articles a ON a.id=j.article_id WHERE j.id=?1 AND j.status='running' AND j.lease_token=?2 AND j.lease_until>?3",
        params![id,token,time],|r|Ok(ClaimedJob{kind:r.get(0)?,version:r.get(1)?,slug:r.get(2)?,target:(r.get(3)?,r.get(4)?),actor:r.get(5)?,attempts:r.get(6)?,allowed:r.get(7)?})).optional()?;
    let Some(job) = job else { return Ok(()) };
    let (status, reason) = match job {
        job if job.attempts > MAX_ATTEMPTS => ("failed", Some("attempts_exhausted")),
        job if !job.allowed => ("forbidden", Some("permission_revoked")),
        job if job.kind == "article.publish" && job.version == 1 => {
            match publish_in_transaction(&tx, &job.slug, Some(job.target), Some(job.actor), time) {
                Ok(_) => ("published", None),
                Err(e)
                    if matches!(
                        e.downcast_ref::<ClientError>(),
                        Some(ClientError::Conflict | ClientError::NotFound)
                    ) =>
                {
                    ("conflict", Some("revision_changed"))
                }
                Err(e) => return Err(e),
            }
        }
        _ => ("failed", Some("unsupported_job")),
    };
    tx.execute("UPDATE publication_jobs SET status=?1,last_error=?2,lease_token=NULL,lease_until=NULL WHERE id=?3 AND lease_token=?4",
        params![status,reason,id,token])?;
    tx.commit()?;
    Ok(())
}

pub fn open_worker(path: &std::path::Path) -> Result<Connection> {
    for attempt in 1..=4 {
        match content::open_for_write(path) {
            Err(error) if storage_busy(&error) => {
                std::thread::sleep(Duration::from_millis(100 * attempt))
            }
            result => return result,
        }
    }
    content::open_for_write(path)
}

fn storage_busy(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<rusqlite::Error>()
        .and_then(rusqlite::Error::sqlite_error_code)
        .is_some_and(|code| matches!(code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked))
}

pub async fn worker(path: PathBuf, once: bool) -> Result<()> {
    let shutdown = site::shutdown();
    tokio::pin!(shutdown);
    let mut retries = 0;
    loop {
        let db_path = path.clone();
        let job =
            tokio::task::spawn_blocking(move || run_job(&mut content::open_admin(&db_path)?, now));
        let result = job.await?;
        if once {
            if retries == 4 || !result.as_ref().err().is_some_and(storage_busy) {
                return result.map(|_| ());
            }
            retries += 1;
        }
        let delay = match result {
            Ok(true) => Duration::ZERO,
            Ok(false) => Duration::from_secs(1),
            Err(error) => {
                eprintln!("{error:#}");
                Duration::from_secs(1)
            }
        };
        tokio::select! {
            _=&mut shutdown=>return Ok(()),
            _=tokio::time::sleep(delay)=>{},
        }
    }
}

#[derive(Serialize)]
pub struct QueueStatus {
    pending: i64,
    running: i64,
    failed: i64,
    retries: i64,
    oldest_due_at: Option<i64>,
}

pub fn status(db: &Connection) -> Result<QueueStatus> {
    Ok(db.query_row(
        "SELECT COUNT(CASE WHEN status='pending' THEN 1 END),
        COUNT(CASE WHEN status='running' THEN 1 END), COUNT(CASE WHEN status='failed' THEN 1 END),
        COUNT(CASE WHEN status='pending' AND attempts>0 THEN 1 END),
        MIN(CASE WHEN status IN ('pending','running') AND due_at<=?1 THEN due_at END)
        FROM publication_jobs",
        [now()?],
        |r| {
            Ok(QueueStatus {
                pending: r.get(0)?,
                running: r.get(1)?,
                failed: r.get(2)?,
                retries: r.get(3)?,
                oldest_due_at: r.get(4)?,
            })
        },
    )?)
}
