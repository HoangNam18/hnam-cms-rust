-- A scheduled publication and its durable job have the same lifecycle and ID.
CREATE TABLE publication_jobs (
    id INTEGER PRIMARY KEY,
    article_id INTEGER NOT NULL REFERENCES articles(id),
    revision_id INTEGER NOT NULL REFERENCES article_revisions(id),
    draft_version INTEGER NOT NULL,
    actor_id INTEGER NOT NULL REFERENCES users(id),
    due_at INTEGER NOT NULL,
    available_at INTEGER NOT NULL CHECK(available_at >= due_at),
    kind TEXT NOT NULL DEFAULT 'article.publish',
    payload_version INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK(status IN ('pending','running','published','canceled','conflict','forbidden','failed')),
    attempts INTEGER NOT NULL DEFAULT 0,
    lease_token TEXT,
    lease_until INTEGER,
    last_error TEXT
);
CREATE UNIQUE INDEX publication_jobs_active ON publication_jobs(article_id)
    WHERE status IN ('pending','running');
CREATE INDEX publication_jobs_due ON publication_jobs(status, available_at, lease_until, id);
PRAGMA user_version = 6;
