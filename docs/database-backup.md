# SQLite backup command

Run `cms --db /path/to/cms.db db backup --out /path/to/backup.db` to
create a consistent snapshot of committed data while the CMS is
running. The destination must be new and its parent directory must
exist. Create the backup on a filesystem that supports hard links.

The command verifies the snapshot with SQLite's `integrity_check`
before publishing the output file. The backup is self-contained. To
check its metadata from a fresh process, run
`cms --db /path/to/backup.db db status --json`.
