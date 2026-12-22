SELECT r.id FROM article_revisions r
JOIN articles a ON a.id = r.article_id
WHERE a.id = ?1
  AND r.id <> a.draft_revision_id
  AND r.id <> COALESCE(a.published_revision_id, 0)
  AND NOT EXISTS (SELECT 1 FROM publication_events e WHERE e.revision_id = r.id)
  AND NOT EXISTS (SELECT 1 FROM article_withdrawals e WHERE e.revision_id = r.id)
  AND NOT EXISTS (SELECT 1 FROM publication_jobs j WHERE j.revision_id = r.id)
  AND r.id NOT IN (
    SELECT id FROM article_revisions WHERE article_id = ?1 ORDER BY id DESC LIMIT ?2
  )
ORDER BY r.id;
