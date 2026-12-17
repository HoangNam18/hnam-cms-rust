CREATE TABLE IF NOT EXISTS articles (
    id INTEGER PRIMARY KEY,
    slug TEXT UNIQUE NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    published_at INTEGER
);

CREATE INDEX IF NOT EXISTS articles_published ON articles (published_at DESC, slug)
WHERE published_at IS NOT NULL;

PRAGMA user_version = 1;
