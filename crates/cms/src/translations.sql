-- Shared translation migration (issue #42).
--
-- Apply inside an immediate transaction, after the articles table exists,
-- and only when the translation columns are absent. This file is the single
-- migration shared by both writers of the articles table:
--   * this standalone writer applies it on top of the v1 schema, and
--   * the revisions writer (PR #66, user_version 2) applies the same file
--     on top of its v2 articles table.
-- Both paths end at user_version 3, so a writer that predates translations
-- rejects a migrated database as unsupported instead of inserting rows with
-- the empty defaults below. Version 2 is reserved for the revisions
-- migration in PR #66; this standalone writer therefore does not accept
-- user_version 2 databases.
--
-- Existing rows get a stable identity from their slug. The backfill runs in
-- the same transaction as the version bump, so no writer can observe the
-- empty translation_id default.
ALTER TABLE articles ADD COLUMN language TEXT NOT NULL DEFAULT 'vi';
ALTER TABLE articles ADD COLUMN translation_id TEXT NOT NULL DEFAULT '';
UPDATE articles SET translation_id = slug WHERE translation_id = '';
CREATE UNIQUE INDEX IF NOT EXISTS articles_translation_language
ON articles (translation_id, language);
PRAGMA user_version = 3;
