WITH drafts AS (
  SELECT a.slug, r.title, r.id AS revision, r.created_at, u.username,
    CASE WHEN a.published_revision_id IS NULL THEN 'draft'
         WHEN a.published_revision_id = r.id THEN 'published'
         ELSE 'modified' END AS state
  FROM articles a
  JOIN article_revisions r ON r.id = a.draft_revision_id
  LEFT JOIN users u ON u.id = r.author_id
), matches AS (
  SELECT * FROM drafts
  WHERE (?1 = '' OR state = ?1) AND instr(lower(title), lower(?2)) > 0
), page AS (
  SELECT * FROM matches ORDER BY revision DESC, slug LIMIT 10 OFFSET ?3
)
-- Keep the total even when the requested page is empty.
SELECT COALESCE(slug, ''), COALESCE(title, ''), COALESCE(revision, 0),
       created_at, username, COALESCE(state, ''), total
FROM (SELECT COUNT(*) AS total FROM matches)
LEFT JOIN page ON TRUE
ORDER BY revision DESC, slug
