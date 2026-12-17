-- Shared translation migration (issue #42).
--
-- Apply inside an immediate transaction on top of the v5 schema
-- (schema.sql -> revisions.sql -> auth.sql -> editorial.sql -> withdrawals.sql)
-- and only when the translation columns are absent.
--
-- Existing rows get a stable identity from their slug. The backfill runs in
-- the same transaction as the version bump to user_version 6, so no writer
-- can observe the empty translation_id default.
ALTER TABLE articles ADD COLUMN language TEXT NOT NULL DEFAULT 'vi';
ALTER TABLE articles ADD COLUMN translation_id TEXT NOT NULL DEFAULT '';
UPDATE articles SET translation_id = slug WHERE translation_id = '';
CREATE UNIQUE INDEX IF NOT EXISTS articles_translation_language
ON articles (translation_id, language);
PRAGMA user_version = 6;
