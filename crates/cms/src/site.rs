use std::{path::PathBuf, sync::Arc};

use anyhow::{Context, Result};
use axum::{
    Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use chrono::DateTime;
use minijinja::{Environment, context};
use serde::Serialize;
use tokio::{net::TcpListener, task::spawn_blocking};

use crate::content::{self, ArticleSummary};

const PAGE: &str = "page.html";

struct Site {
    db: PathBuf,
    templates: Environment<'static>,
}

#[derive(Serialize)]
struct Summary {
    slug: String,
    title: String,
    day: String,
    date_label: String,
    language: String,
    translation_id: String,
}

impl TryFrom<ArticleSummary> for Summary {
    type Error = anyhow::Error;

    fn try_from(article: ArticleSummary) -> Result<Self> {
        let date = DateTime::from_timestamp(article.published_at, 0)
            .context("invalid publication time")?;
        Ok(Self {
            slug: article.slug,
            title: article.title,
            day: date.format("%Y-%m-%d").to_string(),
            date_label: date.format("%d/%m/%Y").to_string(),
            language: article.language,
            translation_id: article.translation_id,
        })
    }
}

pub async fn serve(db: PathBuf, addr: &str) -> Result<()> {
    let mut templates = Environment::new();
    templates.add_template(PAGE, include_str!("page.html"))?;
    let app = Router::new()
        .route("/", get(index))
        .route("/articles/{slug}", get(article))
        .route("/articles/{slug}/translations/{language}", get(translation))
        .with_state(Arc::new(Site { db, templates }));
    let listener = TcpListener::bind(addr)
        .await
        .context("listen for HTTP requests")?;
    eprintln!("Serving CMS at http://{}", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        if let Ok(mut terminate) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = terminate.recv() => {},
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

async fn index(State(site): State<Arc<Site>>) -> Response {
    let db = site.db.clone();
    match spawn_blocking(move || {
        content::list_published(&db)?
            .into_iter()
            .map(Summary::try_from)
            .collect::<Result<Vec<_>>>()
    })
    .await
    {
        Ok(Ok(articles)) => render(&site, context! {title => "Bài viết", articles}),
        Ok(Err(error)) => server_error(error),
        Err(error) => server_error(error),
    }
}

async fn article(State(site): State<Arc<Site>>, Path(slug): Path<String>) -> Response {
    let db = site.db.clone();
    match spawn_blocking(move || content::get_published(&db, &slug)).await {
        Ok(Ok(Some(article))) => render_published(&site, article).await,
        Ok(Ok(None)) => not_found(),
        Ok(Err(error)) => server_error(error),
        Err(error) => server_error(error),
    }
}

async fn translation(
    State(site): State<Arc<Site>>,
    Path((slug, language)): Path<(String, String)>,
) -> Response {
    let db = site.db.clone();
    match spawn_blocking(move || content::find_counterpart(&db, &slug, &language)).await {
        Ok(Ok(Some(article))) => render_published(&site, article).await,
        Ok(Ok(None)) => not_found(),
        Ok(Err(error)) => server_error(error),
        Err(error) => server_error(error),
    }
}

async fn render_published(site: &Site, article: content::Article) -> Response {
    let slug = article.summary.slug.clone();
    let db = site.db.clone();
    let translation_slug = slug.clone();
    let translations = match spawn_blocking(move || {
        content::published_translations(&db, &translation_slug)?
            .into_iter()
            .map(Summary::try_from)
            .collect::<Result<Vec<_>>>()
    })
    .await
    {
        Ok(Ok(translations)) => translations
            .into_iter()
            .filter(|item| item.slug != slug)
            .collect::<Vec<_>>(),
        Ok(Err(error)) => return server_error(error),
        Err(error) => return server_error(error),
    };
    match Summary::try_from(article.summary) {
        Ok(summary) => render(
            site,
            context! {
                title => &summary.title,
                article => &summary,
                body => article.body,
                translations,
            },
        ),
        Err(error) => server_error(error),
    }
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        "404 page not found\n",
    )
        .into_response()
}

fn render(site: &Site, data: minijinja::Value) -> Response {
    match site
        .templates
        .get_template(PAGE)
        .and_then(|page| page.render(data))
    {
        Ok(html) => (
            [
                (header::CACHE_CONTROL, "no-cache"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            Html(html),
        )
            .into_response(),
        Err(error) => server_error(error),
    }
}

fn server_error(error: impl std::fmt::Display) -> Response {
    eprintln!("serve page: {error}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        [(header::CACHE_CONTROL, "no-store")],
        "Không thể tải trang.\n",
    )
        .into_response()
}
