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

The CLI accepts the Go-style flags `-db`, `-slug`, `-title`, `-file`, and `-addr`. To try an existing version 1 SQLite database from HNAM CMS for Go, stop the Go process and pass a copy of its database to `--db`.

See [how to contribute](CONTRIBUTING.md) and the [Apache License 2.0](LICENSE).
