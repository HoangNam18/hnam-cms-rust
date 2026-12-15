-- Legacy and CLI revisions remain plain text with no attributed account.
ALTER TABLE article_revisions ADD COLUMN author_id INTEGER REFERENCES users(id);
ALTER TABLE article_revisions ADD COLUMN blocks TEXT;
PRAGMA user_version = 4;
