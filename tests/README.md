# Acceptance checks

Use Python 3.8 or later. Build the executable and run the shared suite from the repository root.

```sh
acceptance_dir=$(mktemp -d)
cargo build --locked --target-dir "$acceptance_dir/target"
python3 tests/acceptance.py --rust "$acceptance_dir/target/debug/hnam-cms-rust" --work-dir "$acceptance_dir"
```

To test both implementations, build the executable from [HNAM CMS for Go](https://github.com/HoangNam18/hnam-cms-go) and also pass `--go /path/to/hnam-cms-go`. The suite starts each server on an available loopback port, runs the same CLI and HTTP checks, and opens and updates copies of SQLite databases in both directions when the binaries use the same schema version. Databases and server logs are temporary.

Keep `tests/acceptance.py` identical in both repositories. Put implementation-specific assertions into the respective Go or Rust test suite.

For scheduled publication, run `python3 tests/scheduled_publication.py --producer
/path/to/cms --consumer /path/to/cms --work-dir /path/to/scratch` (as one command).
Use the same binary for a local smoke test. Then use Go as producer and Rust as
consumer, and repeat with the binaries reversed to check the shared SQLite job
contract.
