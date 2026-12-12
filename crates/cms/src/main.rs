mod content;
mod import;
mod site;

use std::{
    env,
    ffi::OsString,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about = "Self-hosted CMS for publishing articles")]
struct Cli {
    #[arg(long, allow_hyphen_values = true, default_value = "cms.db")]
    db: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the public website.
    Serve {
        #[arg(long, allow_hyphen_values = true, default_value = "127.0.0.1:8098")]
        addr: String,
    },
    /// Save a new unpublished article from a UTF-8 text file.
    Draft {
        #[arg(long, allow_hyphen_values = true)]
        slug: String,
        #[arg(long, allow_hyphen_values = true)]
        title: String,
        #[arg(long, allow_hyphen_values = true)]
        file: PathBuf,
    },
    /// Publish an article by slug.
    Publish {
        #[arg(long, allow_hyphen_values = true)]
        slug: String,
    },
    /// Validate a Joomla export and report mapped fields, slug conflicts,
    /// and missing media without writing article rows.
    ImportDryRun {
        #[arg(long, allow_hyphen_values = true)]
        file: PathBuf,
        #[arg(long, allow_hyphen_values = true)]
        media_dir: Option<PathBuf>,
    },
}

fn normalize_flags(args: impl Iterator<Item = OsString>) -> impl Iterator<Item = OsString> {
    args.scan(false, |expect_value, arg| {
        if std::mem::take(expect_value) {
            return Some(arg);
        }
        let Some(flag) = arg.to_str() else {
            return Some(arg);
        };
        let name = flag.split_once('=').map_or(flag, |(name, _)| name);
        let option = name.strip_prefix("--").or_else(|| name.strip_prefix('-'));
        if matches!(
            option,
            Some("db" | "addr" | "slug" | "title" | "file" | "media-dir")
        ) {
            *expect_value = name == flag;
            if !name.starts_with("--") {
                return Some(format!("-{flag}").into());
            }
        }
        Some(arg)
    })
}

fn read_body(path: &Path) -> Result<String> {
    let mut body = String::new();
    File::open(path)
        .context("open article file")?
        .take((content::MAX_BODY_BYTES + 1) as u64)
        .read_to_string(&mut body)
        .context("read UTF-8 article file")?;
    Ok(body)
}

fn run(cli: Cli) -> Result<()> {
    let db = std::path::absolute(&cli.db).context("resolve SQLite path")?;
    match cli.command {
        Command::Serve { addr } => {
            drop(content::open_for_write(&db)?);
            tokio::runtime::Runtime::new()?.block_on(site::serve(db, &addr))?;
        }
        Command::Draft { slug, title, file } => {
            let body = read_body(&file)?;
            content::create_draft(&content::open_for_write(&db)?, &slug, &title, &body, false)?;
            println!("Đã lưu bản nháp {slug}");
        }
        Command::Publish { slug } => {
            content::publish(&content::open_for_write(&db)?, &slug)?;
            println!("Bài viết đã xuất bản tại /articles/{slug}");
        }
        Command::ImportDryRun { file, media_dir } => {
            let export = std::fs::read_to_string(&file).context("read Joomla export file")?;
            // Read-only on purpose: a dry run must not create the database
            // or write article rows. A missing database means no slugs
            // exist yet.
            let existing = content::existing_slugs(&db)?;
            let report = import::dry_run(&export, &existing, media_dir.as_deref())?;
            print!("{report}");
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut arguments = env::args_os();
    let program = arguments.next();
    let help = (arguments.len() == 0).then(|| OsString::from("--help"));
    let cli = Cli::parse_from(
        program
            .into_iter()
            .chain(normalize_flags(arguments))
            .chain(help),
    );
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
