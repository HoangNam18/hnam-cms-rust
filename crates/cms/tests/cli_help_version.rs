use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_hnam-cms-rust");
const PACKAGE_NAME: &str = env!("CARGO_PKG_NAME");
const PACKAGE_VERSION: &str = env!("CARGO_PKG_VERSION");

fn run(args: &[&str]) -> Output {
    Command::new(BIN).args(args).output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed\nstdout:\n{}\nstderr:\n{}",
        stdout(output),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_commands_and_options_discoverable(help: &str) {
    for command in ["serve", "draft", "publish", "help"] {
        assert!(
            help.contains(command),
            "missing command `{command}` in help:\n{help}"
        );
    }
    for option in ["--db", "--help", "--version"] {
        assert!(
            help.contains(option),
            "missing option `{option}` in help:\n{help}"
        );
    }
}

#[test]
fn no_arguments_prints_discoverable_help() {
    let output = run(&[]);
    assert_success(&output);
    assert_commands_and_options_discoverable(&stdout(&output));
}

#[test]
fn help_flag_prints_discoverable_help() {
    let output = run(&["--help"]);
    assert_success(&output);
    assert_commands_and_options_discoverable(&stdout(&output));
}

#[test]
fn version_flag_prints_version() {
    let output = run(&["--version"]);
    assert_success(&output);
    assert_eq!(
        stdout(&output).trim(),
        format!("{PACKAGE_NAME} {PACKAGE_VERSION}")
    );
}

#[test]
fn subcommand_help_lists_options() {
    let output = run(&["serve", "--help"]);
    assert_success(&output);
    assert!(stdout(&output).contains("--addr"));

    let output = run(&["draft", "--help"]);
    assert_success(&output);
    let help = stdout(&output);
    for option in ["--slug", "--title", "--file"] {
        assert!(
            help.contains(option),
            "missing option `{option}` in help:\n{help}"
        );
    }

    let output = run(&["publish", "--help"]);
    assert_success(&output);
    assert!(stdout(&output).contains("--slug"));
}
