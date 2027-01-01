mod admin;
pub mod auth;
pub mod content;
pub mod editorial;
mod import;
pub mod revisions;
mod schedules;
pub mod site;
mod sitemap;
pub mod storage;
mod wxr;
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

#[cfg(test)]
mod input_properties;

#[derive(Parser)]
#[command(version, about = "Self-hosted CMS for publishing articles")]
struct Cli {
    /// Storage adapter for the database path.
    #[arg(long, default_value = "sqlite")]
    db_driver: String,
    #[arg(long, allow_hyphen_values = true, default_value = "cms.db")]
    db: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show or update the default and enabled site locales.
    Locales {
        #[arg(long)]
        default: Option<String>,
        #[arg(long)]
        enabled: Option<String>,
    },
    /// Inspect the SQLite database.
    Db {
        #[command(subcommand)]
        action: DatabaseCommand,
    },
    /// Process scheduled publication jobs.
    Worker {
        #[arg(long)]
        once: bool,
        #[arg(long, conflicts_with = "once")]
        status: bool,
    },
    /// Export the published site as static HTML and a sitemap.
    ExportStatic {
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        origin: Option<String>,
    },
    /// Serve the public website.
    Serve {
        #[arg(long, allow_hyphen_values = true, default_value = "127.0.0.1:8098")]
        addr: String,
        #[arg(long)]
        origin: Option<String>,
        #[arg(long)]
        metrics_addr: Option<String>,
        #[arg(long)]
        templates_dir: Option<PathBuf>,
        #[arg(long)]
        trusted_proxy: Vec<admin::TrustedProxy>,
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
        slug: Option<String>,
        #[command(subcommand)]
        action: Option<RevisionAction>,
    },
    /// Write a read-only JSON content snapshot to stdout.
    ExportJson,
    /// Import or validate a versioned content snapshot.
    ImportJson {
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        withdrawal_actor: Option<String>,
    },
    /// Find a published counterpart by language.
    Counterpart {
        #[arg(long, allow_hyphen_values = true)]
        slug: String,
        #[arg(long, allow_hyphen_values = true)]
        language: String,
    },
    /// Preview posts and slug conflicts in a WordPress WXR export without opening SQLite.
    PreviewWxr { file: PathBuf },
    /// Validate a Joomla export and report mapped fields, slug conflicts,
    /// and missing media without writing article rows.
    ImportDryRun {
        #[arg(long, allow_hyphen_values = true)]
        file: PathBuf,
        #[arg(long, allow_hyphen_values = true)]
        media_dir: Option<PathBuf>,
    },
    /// Manage local editorial accounts.
    User {
        #[command(subcommand)]
        action: UserCommand,
    },
}

#[derive(Subcommand)]
enum DatabaseCommand {
    /// Report schema version, journal mode, and row counts without migrating.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Make and verify a SQLite snapshot while the CMS is running.
    Backup {
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum RevisionAction {
    /// Delete unreferenced historical revisions after retaining the newest entries.
    Prune {
        #[arg(long)]
        slug: String,
        #[arg(long)]
        keep: u32,
        #[arg(long)]
        dry_run: bool,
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
    /// List active session expiries without exposing credentials.
    Sessions {
        #[arg(long)]
        username: String,
    },
    /// Revoke all sessions for an account.
    RevokeSessions {
        #[arg(long)]
        username: String,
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
                    | "media-dir"
                    | "revision"
                    | "version"
                    | "origin"
                    | "username"
                    | "role"
                    | "keep"
                    | "out"
                    | "metrics-addr"
                    | "templates-dir"
                    | "trusted-proxy"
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
    ensure!(cli.db_driver == "sqlite", "unsupported database driver");
    let db = std::path::absolute(&cli.db).context("resolve SQLite path")?;
    match cli.command {
        Command::Locales { default, enabled } => {
            let settings = content::locales::manage(&db, default.as_deref(), enabled.as_deref())?;
            println!("{}", serde_json::to_string(&settings)?);
        }
        Command::Db {
            action: DatabaseCommand::Status { json },
        } => {
            let status = content::database::status(&db)?;
            if json {
                println!("{}", serde_json::to_string(&status)?);
            } else {
                println!("{status}");
            }
        }
        Command::Db {
            action: DatabaseCommand::Backup { out },
        } => content::database::backup(&db, &out)?,
        Command::Worker { once, status } => {
            if status {
                println!(
                    "{}",
                    serde_json::to_string(&schedules::status(&schedules::open_worker(&db)?)?)?
                );
                return Ok(());
            }
            drop(schedules::open_worker(&db)?);
            tokio::runtime::Runtime::new()?.block_on(schedules::worker(db, once))?;
        }
        Command::ExportStatic { out, origin } => {
            site::static_export::export(&db, &out, origin.as_deref())?
        }
        Command::Serve {
            addr,
            origin,
            metrics_addr,
            templates_dir,
            trusted_proxy,
        } => {
            drop(content::open_for_write(&db)?);
            tokio::runtime::Runtime::new()?.block_on(site::serve(
                db,
                &addr,
                origin.as_deref(),
                metrics_addr.as_deref(),
                templates_dir.as_deref(),
                trusted_proxy,
            ))?;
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
        Command::PreviewWxr { file } => {
            let export = std::fs::read_to_string(file).context("read WXR export file")?;
            println!("{}", wxr::preview(&export)?);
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
        Command::ExportJson => {
            use std::io::Write as _;
            writeln!(io::stdout().lock(), "{}", content::export_json(&db)?)?;
        }
        Command::ImportJson {
            file,
            dry_run,
            withdrawal_actor,
        } => {
            let report =
                content::import::import_json(&db, &file, withdrawal_actor.as_deref(), dry_run)?;
            println!("{}", serde_json::to_string(&report)?);
        }
        Command::Revisions { slug, action } => {
            if let Some(RevisionAction::Prune {
                slug: target,
                keep,
                dry_run,
            }) = action
            {
                ensure!(slug.is_none(), "place -slug after the prune subcommand");
                let mut conn = if dry_run {
                    content::open_read_only(&db)?
                } else {
                    content::open_for_write(&db)?
                };
                println!(
                    "{}",
                    serde_json::to_string(&revisions::prune(&mut conn, &target, keep, dry_run)?)?
                );
            } else {
                let slug = slug.context("-slug is required")?;
                let history = revisions::history(&content::open_for_write(&db)?, &slug)?;
                println!("{}", serde_json::to_string(&history)?);
            }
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
                UserCommand::Sessions { username } => {
                    let expiries = auth::session_expiries(&connection, &username)?;
                    println!(
                        "{}",
                        serde_json::json!({
                            "username": username, "count": expiries.len(), "expires_at": expiries,
                        })
                    );
                }
                UserCommand::RevokeSessions { username } => {
                    let count = auth::revoke_sessions(&mut connection, &username)?;
                    println!(
                        "{}",
                        serde_json::json!({"username": username, "revoked": count})
                    );
                }
                UserCommand::Disable { username } => {
                    auth::disable_user(&mut connection, &username)?
                }
            }
        }
    }
    Ok(())
}

pub fn run_cli() -> ExitCode {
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
