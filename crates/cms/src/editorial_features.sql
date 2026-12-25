-- Additive tables preserve compatibility with earlier schema-version-6 runners.
CREATE TABLE IF NOT EXISTS article_features (
    article_id INTEGER PRIMARY KEY REFERENCES articles(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS revision_descriptions (
    revision_id INTEGER PRIMARY KEY REFERENCES article_revisions(id) ON DELETE CASCADE,
    description TEXT NOT NULL CHECK (length(description) BETWEEN 1 AND 160)
);

CREATE TABLE IF NOT EXISTS revision_notes (
    id INTEGER PRIMARY KEY,
    revision_id INTEGER NOT NULL REFERENCES article_revisions(id),
    author_id INTEGER NOT NULL REFERENCES users(id),
    note TEXT NOT NULL CHECK (length(note) BETWEEN 1 AND 500),
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS revision_notes_by_revision ON revision_notes(revision_id, id DESC);
