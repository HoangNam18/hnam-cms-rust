# Import a content snapshot

Use `export-json` on the source CMS to produce a format version 1 snapshot.
Check the input and target first, then run the same command without
`--dry-run` to apply it.

```sh
cms --db source.db export-json > snapshot.json
cms --db target.db import-json --file snapshot.json --dry-run
cms --db target.db import-json --file snapshot.json
```

The dry run validates the snapshot and checks an existing destination for
conflicting slugs. It leaves a missing target uncreated. Applying a
snapshot imports the article rows, draft and published revision pointers,
and publication history in one transaction. IDs are shifted when
necessary to avoid colliding with existing rows. Existing slugs cause
the whole import to fail. An existing destination must use the current
schema.

Snapshots exclude accounts, passwords, sessions, and queued jobs.
For snapshots that contain withdrawals, create an administrator in
the destination and pass `--withdrawal-actor USERNAME` for both dry run
and apply. The export omits account identities, so this local operator
is recorded as the actor of the imported withdrawal events.
The command accepts up to 64 MiB of UTF-8 JSON and reports counts as JSON.
