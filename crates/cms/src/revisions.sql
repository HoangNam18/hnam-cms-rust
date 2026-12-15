-- This migration runs inside an immediate transaction in both implementations.
ALTER TABLE articles RENAME TO articles_v1;
DROP INDEX articles_published;

CREATE TABLE articles (
    id INTEGER PRIMARY KEY,
    slug TEXT UNIQUE NOT NULL,
    draft_revision_id INTEGER,
    published_revision_id INTEGER,
    published_at INTEGER,
    lock_version INTEGER NOT NULL DEFAULT 1 CHECK (lock_version >= 1),
    CHECK ((published_revision_id IS NULL) = (published_at IS NULL)),
    FOREIGN KEY (draft_revision_id, id) REFERENCES article_revisions (id, article_id),
    FOREIGN KEY (published_revision_id, id) REFERENCES article_revisions (id, article_id)
);

CREATE TABLE article_revisions (
    id INTEGER PRIMARY KEY,
    article_id INTEGER NOT NULL REFERENCES articles (id),
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at INTEGER,
    UNIQUE (id, article_id)
);

CREATE INDEX article_revisions_history ON article_revisions (article_id, id DESC);
CREATE INDEX articles_published ON articles (published_at DESC, slug)
WHERE published_revision_id IS NOT NULL;

CREATE TABLE publication_events (
    id INTEGER PRIMARY KEY,
    article_id INTEGER NOT NULL,
    revision_id INTEGER NOT NULL,
    published_at INTEGER NOT NULL,
    FOREIGN KEY (revision_id, article_id) REFERENCES article_revisions (id, article_id)
);

CREATE TRIGGER article_revisions_immutable_update
BEFORE UPDATE ON article_revisions
BEGIN
    SELECT RAISE(ABORT, 'article revision is immutable');
END;

CREATE TRIGGER article_revisions_immutable_delete
BEFORE DELETE ON article_revisions
BEGIN
    SELECT RAISE(ABORT, 'article revision is immutable');
END;

INSERT INTO articles (id, slug) SELECT id, slug FROM articles_v1;
INSERT INTO article_revisions (id, article_id, title, body, created_at)
SELECT id, id, title, body, published_at FROM articles_v1;

UPDATE articles SET
    draft_revision_id = articles.id,
    published_revision_id = CASE WHEN old.published_at IS NOT NULL THEN articles.id END,
    published_at = old.published_at
FROM articles_v1 AS old WHERE old.id = articles.id;

DROP TABLE articles_v1;
PRAGMA user_version = 2;
