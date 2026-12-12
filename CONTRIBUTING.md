# Contributing

Report bugs or propose features through GitHub Issues. In a pull request, describe the change, the behavior you checked, and how to reproduce it.

Run these commands from the repository root with Rust 1.85 or later and the rustfmt and Clippy components.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## Acceptance checks

Use Python 3.8 or later. Build the executable and run the shared suite from the repository root.

```sh
acceptance_dir=$(mktemp -d)
cargo build --locked --target-dir "$acceptance_dir/target"
python3 tests/acceptance.py --rust "$acceptance_dir/target/debug/hnam-cms-rust" --work-dir "$acceptance_dir"
```

To test both implementations, build the executable from [HNAM CMS for Go](https://github.com/HoangNam18/hnam-cms-go) and also pass `--go /path/to/hnam-cms-go`. The suite starts each server on an available loopback port, runs the same CLI and HTTP checks, and opens and updates copies of SQLite databases in both directions when the binaries use the same schema version. Databases and server logs are temporary.

Keep `tests/acceptance.py` identical in both repositories. Put implementation-specific assertions into the respective Go or Rust test suite.
