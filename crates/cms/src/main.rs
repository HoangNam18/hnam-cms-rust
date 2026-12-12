use std::{env, process::ExitCode};

const HELP: &str =
    "Usage: hnam-cms-rust [--help | --version]\n\nRust workspace scaffold for HNAM CMS.";

fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1);
    match (arguments.next(), arguments.next()) {
        (None, None) => println!("{HELP}"),
        (Some(flag), None) if flag == "-h" || flag == "--help" => println!("{HELP}"),
        (Some(flag), None) if flag == "-V" || flag == "--version" => {
            println!("hnam-cms-rust {}", env!("CARGO_PKG_VERSION"));
        }
        _ => {
            eprintln!("{HELP}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
