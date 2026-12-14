# Contributing

See [acceptance checks](tests/README.md) for CLI, HTTP and cross-runtime SQLite tests.

Use English for source comments, developer documentation, CLI output, logs, and errors intended for developers or operators. Keep interface translations and multilingual test data where they are needed.

Report bugs or propose features through GitHub Issues. In a pull request, describe the change, the behavior you checked, and how to reproduce it.

Install the Rust toolchain and native C toolchain described in the [build prerequisites](README.md#build-prerequisites) before building or testing. Run these commands from the repository root with Rust 1.85 or later and the rustfmt and Clippy components.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```
