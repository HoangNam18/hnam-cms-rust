# HNAM CMS for Rust

An early-stage CMS for self-hosted websites. The CLI creates drafts and publishes articles to a public site backed by SQLite.

## Quick start

Install Rust 1.85 or later and a C toolchain for bundled SQLite. From the repository root:

```sh
demo_dir=$(mktemp -d)
printf 'Hello from HNAM CMS.\n' > "$demo_dir/article.txt"

cargo run --locked -- --db "$demo_dir/cms.db" draft \
  --slug hello --title 'Hello' --file "$demo_dir/article.txt"
cargo run --locked -- --db "$demo_dir/cms.db" publish --slug hello
cargo run --locked -- --db "$demo_dir/cms.db" serve
```

Open [the published article](http://127.0.0.1:8098/articles/hello). The server binds to loopback by default. A new draft appears on the public site when it is published.

The CLI accepts the Go-style flags `-db`, `-slug`, `-title`, `-file`, and `-addr`. To try an existing version 1 SQLite database from HNAM CMS for Go, stop the Go process and pass a copy of its database to `--db`.

## Edit in a browser

Create an account with the [editorial guide](docs/editorial-api.md) using the same database as the server. Open [the editor](http://127.0.0.1:8098/admin/) and sign in. The executable includes the web interface and serves it locally.

Editors can write and preview saved revisions. Publishers and Administrators can confirm publication after reviewing a preview. Saving an edit leaves the current public page in place until the new revision is published. Use the language control to switch between Vietnamese and English.

## Edit a draft without changing the public article

The local `revisions -slug hello` command returns the current `lock_version`, the draft and published revision IDs, and the saved revisions. Pass that lock version to `edit -slug hello -title 'Updated title' -file article.txt -version VERSION`. Saving creates a new draft revision. Use `revisions` again to review it and then `publish -slug hello -revision ID -version VERSION` to publish that exact draft.

The CLI also accepts `publish -slug hello` to publish the current draft. Use the explicit ID and version when a review must apply to a specific revision. Repeating the same successful publication keeps its original timestamp and event record.

## Upgrade an existing SQLite database

Stop the CMS and any other writers, then make a consistent SQLite backup. Start the upgraded binary using a copy first. The first command that opens the database migrates it to the current schema in one transaction. Check the public site and local revision history on the copy before using it as the active database. To go back to an older binary, stop the upgraded process and restore the pre-upgrade backup.

See the [editorial API guide](docs/editorial-api.md) for local account creation, login and Editor/Publisher permissions.

See [how to contribute](CONTRIBUTING.md) and the [Apache License 2.0](LICENSE).
