# SQLite query comparison

This standalone Cargo workspace compares SeaQuery 0.32.7 with fixed SQL on rusqlite. It adds no dependency to the server. Rust 1.85 and Python 3 with SQLite 3.35+ are required.

From the repository root on Linux, run

```sh
out=$(mktemp -d)
export CARGO_TARGET_DIR="$out/target"
cargo build --locked --bin hnam-cms-rust
cd benchmarks/queries
cargo build --release --locked
for rows in 10000 100000 1000000; do
  python3 run.py "$out/target/release/query-comparison" --cms "$out/target/debug/hnam-cms-rust" \
    --rows "$rows" --samples 30 > "$out/$rows.csv" 2> "$out/$rows.log" || exit 1
done
```

Omit `--cms` for an idle database. For a quick parity check use `--rows 200 --samples 2`. Each run uses a new temporary WAL database. With `--cms`, the worker publishes one scheduled revision before measurement and keeps polling. A separate process edits an unpublished draft every 100 ms plus command time. The draft matches neither measured term. The log records successful saves. Keep machine, storage and workload fixed across runs.

## What is measured

- **list** reads the public listing SQL from content.rs and drains all published rows in timestamp and slug order.
- **admin** reads the current list.sql. Only the matching subquery is built dynamically. The existing CTEs, total count, page size and ordering remain intact. The state filter is empty and offset is zero.
- **public** uses a snapshot of the proposed [public search SQL](https://github.com/HoangNam18/hnam-cms-rust/blob/e343c247ac16f73c32f6b919d0cdd4c21061f37c/crates/cms/src/search.sql) from #185. It searches titles and bodies with a 50-row limit. This is an experimental workload.

Both variants use bound parameters. The runner checks ordered values before timing, including missing terms and a literal containing quotes and wildcard characters. SQL and bindings go to stderr. The generated predicates retain SQLite's `instr` semantics. Another backend would still need its own text matching policy.

The CSV reports nearest-rank p95 in nanoseconds. Construction measures 1,000 builds including parameter preparation. Allocations per build use stats_alloc with the system allocator, excluding reallocations. Read timing starts from prebuilt SQL, prepares and binds it for each iteration, then drains the cursor. Order alternates between variants. Decoding into application models and HTTP rendering are excluded. Compare within one language. Driver and allocator instrumentation differ between languages. Timing is diagnostic and has no CI threshold.
