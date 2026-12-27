# SQLite migration status

Run `cms --db /path/to/cms.db db status` to inspect the database before
upgrading. Add `--json` to get the same fields as JSON for automation.

The command opens an existing file read-only. It reports the actual and
expected schema versions, the journal mode, article and revision row counts,
and the number of pending migrations. A table absent from an older schema
is reported with a count of zero. A missing file is an error.
