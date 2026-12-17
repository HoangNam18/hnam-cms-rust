mod admin;
mod auth;
mod content;
mod editorial;
mod revisions;
mod site;
mod sitemap;

use std::{
    env,
    ffi::OsString,
    fs::File,
    io::{self, IsTerminal, Read},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, ensure};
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
        #[arg(long)]
        origin: Option<String>,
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
    /// Find a published counterpart by language.
    Counterpart {
        #[arg(long, allow_hyphen_values = true)]
        slug: String,
        #[arg(long, allow_hyphen_values = true)]
        language: String,
    },
    /// Manage local editorial accounts.
    User {
        #[command(subcommand)]
        action: UserCommand,
    },
}

#[derive(Subcommand)]
enum UserCommand {
    /// Create an account. Read its password from stdin.
    Create {
        #[arg(long)]
        username: String,
        #[arg(long)]
        role: String,
    },
    /// Disable an account and revoke its sessions.
    Disable {
        #[arg(long)]
        username: String,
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
            Some(
                "db" | "addr"
                    | "slug"
                    | "title"
                    | "file"
                    | "language"
                    | "translation-id"
                    | "revision"
                    | "version"
                    | "origin"
                    | "username"
                    | "role"
            )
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
        Command::Serve { addr, origin } => {
            drop(content::open_for_write(&db)?);
            tokio::runtime::Runtime::new()?.block_on(site::serve(db, &addr, origin.as_deref()))?;
        }
        Command::Draft {
            slug,
            title,
            file,
            language,
            translation_id,
        } => {
            let body = read_body(&file)?;
            let mut connection = content::open_for_write(&db)?;
            if translation_id.is_none() && language == content::DEFAULT_LANGUAGE {
                content::create_draft(&mut connection, &slug, &title, &body, Default::default())?;
            } else {
                content::create_draft_with_translation(
                    &mut connection,
                    &slug,
                    &title,
                    &body,
                    Default::default(),
                    &language,
                    translation_id.as_deref(),
                )?;
            }
            println!("Saved draft {slug}");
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
                None,
            )?;
            println!("Published article at /articles/{slug}");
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
                Default::default(),
            )?;
        }
        Command::Revisions { slug } => {
            let history = revisions::history(&content::open_for_write(&db)?, &slug)?;
            println!("{}", serde_json::to_string(&history)?);
        }
        Command::Counterpart { slug, language } => {
            drop(content::open_for_write(&db)?);
            let article = content::find_counterpart(&db, &slug, &language)?
                .with_context(|| format!("no published counterpart in language {language}"))?;
            println!("Published at /articles/{}", article.summary.slug);
        }
        Command::User { action } => {
            let mut connection = content::open_for_write(&db)?;
            match action {
                UserCommand::Create { username, role } => {
                    ensure!(
                        !io::stdin().is_terminal(),
                        "read password from a non-echoing source on stdin"
                    );
                    let mut password = Vec::new();
                    io::stdin().take(1027).read_to_end(&mut password)?;
                    let secret = password.strip_suffix(b"\n").unwrap_or(&password);
                    let secret = secret.strip_suffix(b"\r").unwrap_or(secret);
                    let result = auth::create_user(&connection, &username, &role, secret);
                    password.fill(0);
                    result?;
                }
                UserCommand::Disable { username } => {
                    auth::disable_user(&mut connection, &username)?
                }
            }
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
