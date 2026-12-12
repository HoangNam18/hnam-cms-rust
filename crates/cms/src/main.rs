mod content;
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
        #[arg(long, allow_hyphen_values = true, default_value = content::DEFAULT_LANGUAGE)]
        language: String,
        #[arg(long, allow_hyphen_values = true)]
        translation_id: Option<String>,
    },
    /// Publish an article by slug.
    Publish {
        #[arg(long, allow_hyphen_values = true)]
        slug: String,
    },
    /// Find a published counterpart by language.
    Counterpart {
        #[arg(long, allow_hyphen_values = true)]
        slug: String,
        #[arg(long, allow_hyphen_values = true)]
        language: String,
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
            Some("db" | "addr" | "slug" | "title" | "file" | "language" | "translation-id")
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
        Command::Draft {
            slug,
            title,
            file,
            language,
            translation_id,
        } => {
            let body = read_body(&file)?;
            let connection = content::open_for_write(&db)?;
            if translation_id.is_none() && language == content::DEFAULT_LANGUAGE {
                content::create_draft(&connection, &slug, &title, &body)?;
            } else {
                content::create_draft_with_translation(
                    &connection,
                    &slug,
                    &title,
                    &body,
                    &language,
                    translation_id.as_deref(),
                )?;
            }
            println!("Đã lưu bản nháp {slug}");
        }
        Command::Publish { slug } => {
            content::publish(&content::open_for_write(&db)?, &slug)?;
            println!("Bài viết đã xuất bản tại /articles/{slug}");
        }
        Command::Counterpart { slug, language } => {
            drop(content::open_for_write(&db)?);
            let article = content::find_counterpart(&db, &slug, &language)?
                .with_context(|| format!("no published counterpart in language {language}"))?;
            println!(
                "Bài viết đã xuất bản tại /articles/{}",
                article.summary.slug
            );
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
