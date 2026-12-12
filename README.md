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

To preview importing articles from a Joomla export, run a dry run. The export is a JSON array of objects with Joomla content fields (`id`, `alias`, `title`, `introtext`, `fulltext`, `state`, `created`, and `images`). The report lists the mapped CMS fields, slug conflicts (rows repeating a slug or matching a slug already in the database), media files that are missing under `--media-dir`, and per-row validation errors. A dry run writes no article rows and does not create the database.

```sh
cargo run --locked -- --db "$demo_dir/cms.db" import-dry-run \
  --file "$demo_dir/joomla-export.json" --media-dir "$demo_dir/media"
```

See [how to contribute](CONTRIBUTING.md) and the [Apache License 2.0](LICENSE).
