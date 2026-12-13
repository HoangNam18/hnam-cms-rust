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
        })
    }
}

pub async fn serve(db: PathBuf, addr: &str) -> Result<()> {
    let mut templates = Environment::new();
    templates.add_template(PAGE, include_str!("page.html"))?;
    let app = Router::new()
        .route("/", get(index))
        .route("/articles/{slug}", get(article))
        .route("/healthz", get(liveness))
        .route("/readyz", get(readiness))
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
        Ok(Ok(Some(article))) => match Summary::try_from(article.summary) {
            Ok(summary) => render(
                &site,
                context! {title => &summary.title, article => &summary, body => article.body},
            ),
            Err(error) => server_error(error),
        },
        Ok(Ok(None)) => (
            StatusCode::NOT_FOUND,
            [
                (header::CACHE_CONTROL, "no-store"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            "404 page not found\n",
        )
            .into_response(),
        Ok(Err(error)) => server_error(error),
        Err(error) => server_error(error),
    }
}

async fn liveness() -> Response {
    health_response(StatusCode::OK, "ok\n")
}

async fn readiness(State(site): State<Arc<Site>>) -> Response {
    let db = site.db.clone();
    match spawn_blocking(move || content::check_readiness(&db)).await {
        Ok(Ok(())) => health_response(StatusCode::OK, "ready\n"),
        _ => health_response(StatusCode::SERVICE_UNAVAILABLE, "not ready\n"),
    }
}

fn health_response(status: StatusCode, body: &'static str) -> Response {
    (
        status,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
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
