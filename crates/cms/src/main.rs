mod content;
mod revisions;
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
        #[arg(long, requires = "version", value_parser = clap::value_parser!(i64).range(1..))]
        revision: Option<i64>,
        #[arg(long, requires = "revision", value_parser = clap::value_parser!(i64).range(1..))]
        version: Option<i64>,
    },
    /// Save a new revision of an existing article.
    Edit {
        #[arg(long, allow_hyphen_values = true)]
        slug: String,
        #[arg(long, allow_hyphen_values = true)]
        title: String,
        #[arg(long, allow_hyphen_values = true)]
        file: PathBuf,
        #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
        version: i64,
    },
    /// Print the local revision history for an article as JSON.
    Revisions {
        #[arg(long, allow_hyphen_values = true)]
        slug: String,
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
            Some("db" | "addr" | "slug" | "title" | "file" | "revision" | "version")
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
            content::create_draft(&mut content::open_for_write(&db)?, &slug, &title, &body)?;
            println!("Đã lưu bản nháp {slug}");
        }
        Command::Publish {
            slug,
            revision,
            version,
        } => {
            revisions::publish(
                &mut content::open_for_write(&db)?,
                &slug,
                revision.zip(version),
            )?;
            println!("Bài viết đã xuất bản tại /articles/{slug}");
        }
        Command::Edit {
            slug,
            title,
            file,
            version,
        } => {
            let body = read_body(&file)?;
            revisions::save_draft(
                &mut content::open_for_write(&db)?,
                &slug,
                &title,
                &body,
                version,
            )?;
        }
        Command::Revisions { slug } => {
            let history = revisions::history(&content::open_for_write(&db)?, &slug)?;
            println!("{}", serde_json::to_string(&history)?);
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
