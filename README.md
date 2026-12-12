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

## Hand off a database from HNAM CMS for Go

Rust and Go share the same version 1 SQLite schema, so Rust can work with a database created by the Go CLI. Stop the Go process before copying so no write is in flight, and keep the copy separate from the original:

1. Stop the Go process with Ctrl+C or by sending it `SIGTERM`, then wait for it to exit.
2. Copy the database file and leave the original untouched:
   ```sh
   cp /path/to/cms.db /path/to/cms-copy.db
   ```
3. Run the Rust CLI against the copy:
   ```sh
   cargo run --locked -- --db /path/to/cms-copy.db serve
   ```

A published article from the Go CLI appears in the index and at `/articles/<slug>`. A draft from the Go CLI stays hidden and returns 404 until it is published:

```sh
cargo run --locked -- --db /path/to/cms-copy.db publish --slug draft-slug
```

The Rust CLI accepts the Go-style flags `-db`, `-slug`, `-title`, `-file`, and `-addr`. Both CLIs store the schema version in `PRAGMA user_version`. Version 1 databases are also the migration input for later releases, so use a copy when moving a database between tools or versions.

See [how to contribute](CONTRIBUTING.md) and the [Apache License 2.0](LICENSE).
