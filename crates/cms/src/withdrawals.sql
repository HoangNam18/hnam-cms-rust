CREATE TABLE article_withdrawals (
    article_id INTEGER NOT NULL,
    revision_id INTEGER NOT NULL,
    lock_version INTEGER NOT NULL CHECK (lock_version >= 1),
    actor_id INTEGER NOT NULL REFERENCES users (id),
    withdrawn_at INTEGER NOT NULL,
    PRIMARY KEY (article_id, lock_version),
    FOREIGN KEY (revision_id, article_id) REFERENCES article_revisions (id, article_id)
);
PRAGMA user_version = 5;
