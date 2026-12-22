# Export a content snapshot

Run `hnam-cms-rust --db /path/to/cms.db export-json` to write one JSON snapshot to stdout.
Redirect stdout to a file in a directory accessible only to the operator if
you need to save it. Keep any snapshots private because they include drafts
and all revisions.

The command opens an existing schema-v6 database read-only. The JSON uses
`format_version: 1` and contains articles, revisions, publication events,
and withdrawals. Array order is deterministic. Timestamps use Unix seconds
where present. Account data, sessions, actor IDs, and queued jobs are
outside the export format. The output is a content snapshot and does not
replace a complete SQLite backup.
