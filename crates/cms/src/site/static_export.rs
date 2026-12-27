use std::{fs, path::Path, sync::LazyLock};

use anyhow::{Context, Result, ensure};
use minijinja::{Environment, context};
use regex_lite::Regex;

use super::{PAGE, Summary, headings};
use crate::{
    content, editorial,
    sitemap::{self, SitemapEntry},
};

const MARKER: &str = ".hnam-static-export";
const SIGNATURE: &str = "hnam-cms static export v1\n";

static SLUG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9]+(-[a-z0-9]+)*$").expect("valid article slug pattern"));

pub(crate) fn export(db: &Path, output: &Path, origin: Option<&str>) -> Result<()> {
    let origin = origin.unwrap_or("http://127.0.0.1:8098");
    sitemap::validate_origin(origin)?;
    let filename = output
        .file_name()
        .context("export needs a named output directory")?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = parent.canonicalize()?;
    let target = parent.join(filename);
    let existing = known_export(&target)?;
    let stage = tempfile::Builder::new()
        .prefix(".hnam-static-stage-")
        .tempdir_in(&parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(stage.path(), fs::Permissions::from_mode(0o755))?;
    }
    let article_root = stage.path().join("articles");
    fs::create_dir(&article_root)?;
    let mut templates = Environment::new();
    templates.add_function("heading_outline", headings::outline);
    templates.add_template(PAGE, include_str!("../page.html"))?;
    let page = templates.get_template(PAGE)?;
    let mut summaries = Vec::new();
    let mut urls = vec![SitemapEntry {
        loc: format!("{origin}/"),
        lastmod: None,
    }];
    read_published_snapshot(db, |article| {
        let summary = Summary::try_from(article.summary)?;
        ensure!(
            summary.slug.len() <= 120 && SLUG.is_match(&summary.slug),
            "invalid published slug"
        );
        let directory = article_root.join(&summary.slug);
        fs::create_dir(&directory)?;
        let blocks = editorial::decode(article.blocks)?;
        let canonical = sitemap::canonical_article_url(origin, &summary.slug);
        fs::write(
            directory.join("index.html"),
            page.render(
                context! {title=>&summary.title, article=>minijinja::value::Serde(&summary), body=>article.body, blocks=>minijinja::value::Serde(blocks),
                origin=>origin},
            )?,
        )?;
        urls.push(SitemapEntry {
            loc: canonical + "/",
            lastmod: None,
        });
        summaries.push(summary);
        Ok(())
    })?;
    fs::write(
        stage.path().join("index.html"),
        page.render(context! {title=>"Bài viết", articles=>minijinja::value::Serde(summaries), origin=>origin})?,
    )?;
    fs::write(
        stage.path().join("sitemap.xml"),
        sitemap::render_entries(&urls),
    )?;
    fs::write(stage.path().join(MARKER), SIGNATURE)?;
    if !existing {
        fs::rename(stage.path(), target)?;
        return Ok(());
    }
    let backup = tempfile::Builder::new()
        .prefix(".hnam-static-old-")
        .tempdir_in(&parent)?;
    let old = backup.path().join("export");
    fs::rename(&target, &old)?;
    if let Err(error) = fs::rename(stage.path(), &target) {
        // A failed restore must leave the previous export for manual recovery.
        if let Err(restore) = fs::rename(&old, &target) {
            let location = backup.keep();
            anyhow::bail!("cannot publish export: {error}; cannot restore {location:?}: {restore}");
        }
        return Err(error.into());
    }
    backup.close()?;
    Ok(())
}

fn known_export(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(entry) => ensure!(entry.is_dir(), "export output must be a real directory"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    }
    let mut entries = path.read_dir()?.peekable();
    if entries.peek().is_none() {
        return Ok(true);
    }
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        if name == "articles" {
            ensure!(
                entry.file_type()?.is_dir(),
                "export articles must be a real directory"
            );
            for article in entry.path().read_dir()? {
                let article = article?;
                ensure!(
                    article.file_type()?.is_dir()
                        && SLUG.is_match(&article.file_name().to_string_lossy()),
                    "unexpected entry in export articles",
                );
                for page in article.path().read_dir()? {
                    let page = page?;
                    ensure!(
                        page.file_name() == "index.html" && page.file_type()?.is_file(),
                        "unexpected or linked export file"
                    );
                }
            }
        } else {
            ensure!(
                entry.file_type()?.is_file()
                    && (name == MARKER || name == "index.html" || name == "sitemap.xml"),
                "unexpected or linked file in export directory"
            );
        }
    }
    ensure!(
        fs::read_to_string(path.join(MARKER))? == SIGNATURE,
        "output directory is not a managed static export"
    );
    Ok(true)
}

fn read_published_snapshot(
    path: &Path,
    mut consume: impl FnMut(content::Article) -> Result<()>,
) -> Result<()> {
    let connection = content::open_read_only(path)?;
    let mut query = connection.prepare(
        "SELECT a.slug, r.title, a.published_at, r.body, r.blocks
         FROM articles a JOIN article_revisions r ON r.id = a.published_revision_id
         ORDER BY a.published_at DESC, a.slug",
    )?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        consume(content::Article {
            summary: content::ArticleSummary {
                slug: row.get(0)?,
                title: row.get(1)?,
                published_at: row.get(2)?,
            },
            body: row.get(3)?,
            blocks: row.get(4)?,
        })?;
    }
    Ok(())
}
