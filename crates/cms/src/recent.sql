SELECT a.slug, r.title, a.published_at
FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
WHERE a.published_revision_id IS NOT NULL ORDER BY a.published_at DESC, a.slug
LIMIT 20;
