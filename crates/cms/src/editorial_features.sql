-- Additive tables preserve compatibility with earlier schema-version-6 runners.
CREATE TABLE IF NOT EXISTS article_features (
    article_id INTEGER PRIMARY KEY REFERENCES articles(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS revision_descriptions (
    revision_id INTEGER PRIMARY KEY REFERENCES article_revisions(id) ON DELETE CASCADE,
    description TEXT NOT NULL CHECK (length(description) BETWEEN 1 AND 160)
);
