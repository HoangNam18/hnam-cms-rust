# HNAM CMS for Rust

An early-stage CMS for self-hosted websites. The CLI creates drafts and publishes articles to a public site backed by SQLite.

## Build prerequisites

The CMS uses `rusqlite` with the `bundled` feature, so Cargo compiles the SQLite C source shipped with the crate. You need:

- Rust 1.85 or later. The recommended installer is [rustup](https://rustup.rs):

  ```sh
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
  rustup component add rustfmt clippy
  ```

- A working C toolchain for your platform: a C compiler, an archiver, and the system linker. SQLite is compiled and linked during `cargo build` and `cargo test`.

You do not need a system SQLite installation or SQLite development headers, because the bundled feature builds SQLite from source.

Common Linux and macOS setups:

```sh
# Debian or Ubuntu
sudo apt-get update && sudo apt-get install build-essential

# Fedora (DNF5: install the C toolchain group by ID)
sudo dnf group install c-development

# RHEL
sudo dnf group install "Development Tools"

# Arch Linux
sudo pacman -S --needed base-devel

# macOS
xcode-select --install
```

On Windows, install [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the "Desktop development with C++" workload. It provides the MSVC compiler, the Windows SDK, and `link.exe`. Cargo finds them automatically; run commands from a Developer Command Prompt if the linker is not on `PATH`. The GNU toolchain with MinGW-w64 also works if you configure the corresponding Rust target.

To check the native setup, run the test suite from the repository root:

```sh
cargo test --workspace --locked
```

SQLite is the default storage adapter. To select it explicitly, pass `--db-driver sqlite` before the subcommand. Use `--db` for the file path. Other driver names are rejected before opening a database.

## Quick start

With the prerequisites above installed, run these commands from the repository root:

```sh
demo_dir=$(mktemp -d)
printf 'Hello from HNAM CMS.\n' > "$demo_dir/article.txt"

cargo run --locked -- --db "$demo_dir/cms.db" draft \
  --slug hello --title 'Hello' --file "$demo_dir/article.txt"
cargo run --locked -- --db "$demo_dir/cms.db" publish --slug hello
cargo run --locked -- --db "$demo_dir/cms.db" serve
```

Open [the published article](http://127.0.0.1:8098/articles/hello). The server binds to loopback by default. A new draft appears on the public site when it is published.

`GET /healthz` answers `ok` while the process is running. `GET /readyz` answers `ready` only while the SQLite database can be opened and queried at the supported schema version; it answers `503 not ready` otherwise, while `/healthz` stays healthy.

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

## Database and server settings

See the [deployment guide](docs/deployment.md) for systemd, Nginx, and Caddy examples.

Every command opens one SQLite database, and `serve` also binds one TCP address. Both settings can be set per invocation, so several isolated instances can run from the same checkout.

### Flags and defaults

| Flag | Applies to | Default | Purpose |
| --- | --- | --- | --- |
| `--db PATH` | every command, before the subcommand | `cms.db` | SQLite database file |
| `--addr ADDR` | `serve` | `127.0.0.1:8098` | address the public site listens on |
| `--slug SLUG` | `draft`, `publish` | required | article identifier |
| `--title TITLE` | `draft` | required | article title |
| `--file PATH` | `draft` | required | UTF-8 text file with the article body |

Each flag also has a single-dash Go-style form such as `-db`, `-addr`, and `-slug`.

### Database location

`--db` is a global option, so it goes before the subcommand. The default is `cms.db` in the current working directory. Relative paths are resolved against the current working directory before the file is opened, so the database has a fixed absolute location even if the process changes directory later.

To locate the database, either pass an absolute path or record the directory you start `cargo run` from and use the default file name there. Running from this repository root, the default database is `cms.db` in that same directory. `pwd` shows the directory, and `ls cms.db` confirms the file after the first command that opens it:

```sh
pwd
# /home/me/hnam-cms-rust
ls -l cms.db
# -rw-r--r-- 1 me me 8192 cms.db
```

Passing `--db` with an absolute path makes the database location explicit on every command, which is the safer choice when several instances run at once.

The database file and its schema are created automatically when the file is missing, or when an existing file reports `user_version` 0. The parent directory must already exist. Opening a database for writing migrates supported older schemas, including version 1, to the schema used by the executable. Use a backup copy when moving a database between versions. The literal string `:memory:` is treated as a normal file name, not as an in-memory database.

### Testing the migration on a copy

When making changes to your database schema or testing migrations, always work on a copy of your database file first. To test migration:

```sh
cp cms.db cms-copy.db
cargo run --locked -- --db cms-copy.db serve
```

The CMS migrates the copy on opening and leaves the original available for rollback.

### Editorial origin for proxied deployments

When serving the editor behind an HTTPS reverse proxy, pass the browser-facing origin to `serve --origin`. The server uses it to validate editorial requests and secure session cookies. For example:

```sh
cargo run --locked -- serve --origin https://cms.example.org
```

### Server address and port

`serve` listens on loopback at `127.0.0.1:8098` by default. Pass `--addr` to `serve` to use a different loopback port. Changing the port does not move or change the database; the settings are independent.

```sh
cargo run --locked -- --db /tmp/hnam-site/cms.db serve --addr 127.0.0.1:8099
```

If the requested address is already in use, startup fails instead of picking another port. Use port `0` to let the operating system choose a free loopback port. The actual URL is printed to standard error when the listener is ready:

```
Serving CMS at http://127.0.0.1:54321
```

### Running a second isolated instance

Give each instance its own database file and its own loopback port. For example, from two terminals:

```sh
mkdir -p /tmp/hnam-a /tmp/hnam-b

# First instance
cargo run --locked -- --db /tmp/hnam-a/cms.db serve --addr 127.0.0.1:8098

# Second instance
cargo run --locked -- --db /tmp/hnam-b/cms.db serve --addr 127.0.0.1:8099
```

The first instance uses the database `/tmp/hnam-a/cms.db` and serves http://127.0.0.1:8098. The second uses `/tmp/hnam-b/cms.db` and serves http://127.0.0.1:8099. Drafts and published articles created with `--db /tmp/hnam-a/cms.db` do not appear on the second site, and vice versa. Stop each server with Ctrl-C.

## Benchmarks

The `lookup` benchmark builds a deterministic SQLite fixture with mixed published and draft articles, then times published article detail lookups and the public listing. It prints the fixture size and per-query latency (mean, p50, p95) so the same run can be repeated on another machine:

```sh
cargo bench --bench lookup --locked
```

Use `CMS_BENCH_ARTICLES`, `CMS_BENCH_DETAIL_ITERATIONS`, and `CMS_BENCH_LIST_ITERATIONS` to change the fixture size or sample count. The fixture seed and row contents are fixed.

## Preview a WordPress export

Run `preview-wxr` on a small WordPress eXtended RSS (WXR) file. The preview reads only the export. It does not open SQLite or download media.

```sh
cargo run --locked -- preview-wxr crates/cms/tests/fixtures/wordpress.xml
```

The JSON report includes field mappings and counts. `posts` lists published and draft posts in export order, with the WordPress ID, title, slug, type and status. Other types and statuses and invalid CMS slugs appear in `unsupported` with a reason. The first eligible post keeps its slug. Later matches appear in `slug_conflicts` and do not count as published or draft candidates.

## Preview a Joomla import

To preview importing articles from a Joomla export, run a dry run. The export is a JSON array of objects with Joomla content fields (`id`, `alias`, `title`, `introtext`, `fulltext`, `state`, `created`, and `images`). The report lists the mapped CMS fields, slug conflicts (rows repeating a slug or matching a slug already in the database), media files that are missing under `--media-dir` (reported as unchecked when no media directory is supplied), and per-row validation errors. A dry run writes no article rows and does not create the database.

```sh
cargo run --locked -- --db "$demo_dir/cms.db" import-dry-run \
  --file "$demo_dir/joomla-export.json" --media-dir "$demo_dir/media"
```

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
