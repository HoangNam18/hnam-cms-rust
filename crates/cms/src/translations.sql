-- Add translation metadata without taking over the scheduler version.
ALTER TABLE articles ADD COLUMN language TEXT NOT NULL DEFAULT 'vi';
ALTER TABLE articles ADD COLUMN translation_id TEXT NOT NULL DEFAULT '';
UPDATE articles SET translation_id = slug WHERE translation_id = '';
CREATE UNIQUE INDEX IF NOT EXISTS articles_translation_language
ON articles (translation_id, language);
