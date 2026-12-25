-- Additive tables preserve compatibility with earlier schema-version-6 runners.
CREATE TABLE IF NOT EXISTS article_features (
    article_id INTEGER PRIMARY KEY REFERENCES articles(id) ON DELETE CASCADE
);
