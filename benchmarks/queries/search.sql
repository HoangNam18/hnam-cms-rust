SELECT a.slug, r.title, a.published_at
FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
WHERE a.published_revision_id IS NOT NULL
  AND (instr(lower(r.title), lower(?1)) > 0 OR instr(lower(r.body), lower(?1)) > 0)
ORDER BY a.published_at DESC, a.slug
LIMIT 50;
