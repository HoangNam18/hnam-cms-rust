# Contributing

Follow the [local development guide](docs/contributing-guide.md) to build the CMS, verify the embedded assets, and run the browser suite.

See [acceptance checks](tests/README.md) for CLI, HTTP and cross-runtime SQLite tests.

Use English for source comments, developer documentation, CLI output, logs, and errors intended for developers or operators. Keep interface translations and multilingual test data where they are needed.

Report bugs or propose features through GitHub Issues. In a pull request, describe the change, the behavior you checked, and how to reproduce it.

Install the Rust toolchain and native C toolchain described in the [build prerequisites](README.md#build-prerequisites) before building or testing. Run these commands from the repository root with Rust 1.85 or later and the rustfmt and Clippy components.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## Admin interface

The React, TypeScript and Tiptap sources are in `adminui/src`. The Go and Rust repositories ship the same UI source, lockfile, browser tests and compiled assets. Keep those files in sync when changing the interface. The compiled files are checked in so building the server alone does not require Node.js. Bundle notices are available at `/admin/licenses.txt`.

Use Node.js 22.12 or newer for frontend work. From the repository root, run the following commands. Rebuild the executable after changing the assets.

```sh
(cd adminui && npm ci && npm run build)
cargo build --locked
cd adminui
npx playwright install chromium --only-shell
CMS_BIN=../target/debug/hnam-cms-rust npm test
```

The tests start temporary servers on loopback, create disposable users and databases, and check the Editor, Publisher, Administrator and guest views in independent Chromium contexts. Set `CMS_BIN` to your build path if it differs from the example.
