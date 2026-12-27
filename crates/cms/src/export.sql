SELECT json_object(
    'format_version', 1,
    'articles', json((
        SELECT json_group_array(json(item)) FROM (
            SELECT json_object(
                'id', id, 'slug', slug, 'draft_revision_id', draft_revision_id,
                'published_revision_id', published_revision_id, 'published_at', published_at,
                'lock_version', lock_version
            ) AS item FROM articles ORDER BY slug
        )
    )),
    'revisions', json((
        SELECT json_group_array(json(item)) FROM (
            SELECT json_object(
                'id', id, 'article_id', article_id, 'title', title, 'body', body,
                'created_at', created_at, 'blocks', json(blocks)
            ) AS item FROM article_revisions ORDER BY article_id, id
        )
    )),
    'publication_events', json((
        SELECT json_group_array(json(item)) FROM (
            SELECT json_object(
                'id', id, 'article_id', article_id, 'revision_id', revision_id,
                'published_at', published_at
            ) AS item FROM publication_events ORDER BY id
        )
    )),
    'withdrawals', json((
        SELECT json_group_array(json(item)) FROM (
            SELECT json_object(
                'article_id', article_id, 'revision_id', revision_id,
                'lock_version', lock_version, 'withdrawn_at', withdrawn_at
            ) AS item FROM article_withdrawals ORDER BY article_id, lock_version
        )
    ))
);
