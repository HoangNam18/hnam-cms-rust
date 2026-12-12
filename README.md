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

## Benchmarks

The `lookup` benchmark builds a deterministic SQLite fixture with mixed published and draft articles, then times published article detail lookups and the public listing. It prints the fixture size and per-query latency (mean, p50, p95) so the same run can be repeated on another machine:

```sh
cargo bench --bench lookup --locked
```

Use `CMS_BENCH_ARTICLES`, `CMS_BENCH_DETAIL_ITERATIONS`, and `CMS_BENCH_LIST_ITERATIONS` to change the fixture size or sample count. The fixture seed and row contents are fixed.

See [how to contribute](CONTRIBUTING.md) and the [Apache License 2.0](LICENSE).
