mod atom;

use std::{net::SocketAddr, path::PathBuf, sync::Arc};

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{MatchedPath, Path, Request, State},
    http::{StatusCode, header},
    middleware,
    response::{Html, IntoResponse, Response},
    routing::get,
};
use chrono::DateTime;
use minijinja::{Environment, context};
use serde::Serialize;
use tokio::{net::TcpListener, task::spawn_blocking};
use tracing_subscriber::{EnvFilter, fmt};

use crate::{
    content::{self, ArticleSummary},
    editorial,
};

mod etag;

const PAGE: &str = "page.html";

mod search;

struct Site {
    articles: Arc<dyn crate::storage::ArticleReader>,
    templates: Environment<'static>,
    origin: Option<String>,
}

pub(crate) mod metrics;
pub(crate) mod static_export;
mod template_override;

#[derive(Serialize)]
struct Summary {
    published_at_iso: String,
    slug: String,
    title: String,
    day: String,
    date_label: String,
    language: String,
    translation_id: String,
    excerpt: String,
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
            published_at_iso: date.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            date_label: date.format("%d/%m/%Y").to_string(),
            language: article.language,
            translation_id: article.translation_id,
            excerpt: String::new(),
        })
    }
}

#[derive(Serialize)]
struct ApiSummary {
    slug: String,
    title: String,
    published_at: i64,
}

impl From<ArticleSummary> for ApiSummary {
    fn from(article: ArticleSummary) -> Self {
        Self {
            slug: article.slug,
            title: article.title,
            published_at: article.published_at,
        }
    }
}

#[derive(Serialize)]
struct ApiArticle {
    slug: String,
    title: String,
    published_at: i64,
    body: String,
}

impl From<content::Article> for ApiArticle {
    fn from(article: content::Article) -> Self {
        Self {
            slug: article.summary.slug,
            title: article.summary.title,
            published_at: article.summary.published_at,
            body: article.body,
        }
    }
}

mod headings;

#[derive(Serialize)]
struct ApiError {
    error: &'static str,
}

pub(crate) async fn serve(
    db: PathBuf,
    addr: &str,
    origin: Option<&str>,
    metrics_addr: Option<&str>,
    templates_dir: Option<&std::path::Path>,
    trusted_proxies: Vec<crate::admin::TrustedProxy>,
) -> Result<()> {
    let checkpoint_db = db.clone();
    fmt()
        .json()
        .with_writer(std::io::stderr)
        .with_env_filter(EnvFilter::new("info"))
        .init();
    let mut templates = Environment::new();
    templates.add_filter("article_description", article_description);
    templates.add_template(PAGE, include_str!("page.html"))?;
    templates.add_function("article_jsonld", article_jsonld);
    let listener = TcpListener::bind(addr)
        .await
        .context("listen for HTTP requests")?;
    templates.add_template("search.html", include_str!("search.html"))?;
    let address = listener.local_addr()?;
    let canonical_origin = crate::sitemap::canonical_origin(address, origin)?;
    templates.add_function("heading_outline", headings::outline);
    template_override::load(&mut templates, templates_dir)?;
    let app = Router::new()
        .route("/search", get(search::search))
        .route("/admin", get(shell))
        .route("/admin/", get(shell))
        .route(
            "/admin/app.js",
            get(|| async {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("../../../adminui/dist/app.js"),
                )
            }),
        )
        .route(
            "/admin/app.css",
            get(|| async {
                asset(
                    "text/css; charset=utf-8",
                    include_str!("../../../adminui/dist/app.css"),
                )
            }),
        )
        .route(
            "/admin/licenses.txt",
            get(|| async {
                asset(
                    "text/plain; charset=utf-8",
                    include_str!("../../../adminui/dist/licenses.txt"),
                )
            }),
        )
        .route("/healthz", get(liveness))
        .route("/readyz", get(readiness))
        .route("/", get(index))
        .route("/articles/{slug}", get(article))
        .route("/articles/{slug}/translations/{language}", get(translation))
        .route("/archive/{year}", get(archive_year))
        .route("/archive/{year}/{month}", get(archive_month))
        .route("/sitemap.xml", get(sitemap))
        .route("/robots.txt", get(robots))
        .route("/api/v1/public/articles", get(public_api_index))
        .route("/api/v1/public/articles/{slug}", get(public_api_article))
        .route("/feed.atom", get(atom::atom))
        .with_state(Arc::new(Site {
            articles: Arc::new(content::SqliteReader(db.clone())),
            templates,
            origin: canonical_origin,
        }));
    let app = app
        .layer(axum::middleware::from_fn(etag::conditional_pages))
        .merge(crate::admin::routes(db, address, origin, trusted_proxies)?);
    eprintln!("Serving CMS at http://{address}");
    let app = app.layer(middleware::from_fn(log_requests));
    let (stopping, stopped) = tokio::sync::oneshot::channel();
    let (app, _metrics) = match metrics_addr {
        Some(address) => (
            app.layer(axum::middleware::from_fn(metrics::observe)),
            Some(metrics::listen(address).await?),
        ),
        None => (app, None),
    };
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown().await;
        let _ = stopping.send(());
    });
    let mut server = std::pin::pin!(std::future::IntoFuture::into_future(server));
    let shutdown_timeout = std::time::Duration::from_secs(5);
    let deadline = tokio::select! {
        result = &mut server => {
            // With no active connections the server can finish in the same
            // poll that observes the shutdown signal.
            result?;
            tokio::time::Instant::now() + shutdown_timeout
        }
        _ = stopped => {
            let deadline = tokio::time::Instant::now() + shutdown_timeout;
            tokio::time::timeout_at(deadline, &mut server)
                .await
                .context("HTTP shutdown timed out")??;
            deadline
        }
    };
    let checkpoint = spawn_blocking(move || content::checkpoint_after_shutdown(&checkpoint_db));
    match tokio::time::timeout_at(deadline, checkpoint).await {
        Ok(Ok(Ok(()))) => (),
        Ok(Ok(Err(error))) => eprintln!("SQLite shutdown checkpoint: {error}"),
        Ok(Err(error)) => eprintln!("SQLite shutdown checkpoint: {error}"),
        Err(_) => eprintln!("SQLite shutdown checkpoint: timed out"),
    }
    Ok(())
}

async fn log_requests(request: Request, next: middleware::Next) -> Response {
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|path| path.as_str().to_owned())
        .unwrap_or_else(|| "unmatched".to_owned());
    let start = std::time::Instant::now();
    let response = next.run(request).await;
    let latency = start.elapsed();
    tracing::info!(
        method = %method,
        route = %route,
        status = response.status().as_u16(),
        latency = ?latency,
        "http request",
    );
    response
}

pub(crate) async fn shutdown() {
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

async fn robots(State(site): State<Arc<Site>>) -> Response {
    let mut body =
        "User-agent: *\nDisallow: /admin$\nDisallow: /admin/\nDisallow: /api/\n".to_owned();
    if let Some(origin) = &site.origin {
        body.push_str(&format!("Sitemap: {origin}/sitemap.xml\n"));
    }
    (
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
        .into_response()
}

#[derive(serde::Deserialize)]
struct IndexQuery {
    page: Option<String>,
}

async fn index(
    State(site): State<Arc<Site>>,
    query: Result<axum::extract::Query<IndexQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    const PAGE_SIZE: usize = 20;
    let invalid = || {
        (
            StatusCode::BAD_REQUEST,
            [(header::CACHE_CONTROL, "no-store")],
            "Invalid page number.\n",
        )
            .into_response()
    };
    let Ok(axum::extract::Query(query)) = query else {
        return invalid();
    };
    let number = match query.page.as_deref() {
        None | Some("") => 1,
        Some(raw) => match raw.parse::<i64>() {
            Ok(number @ 1..=10000) => number,
            _ => return invalid(),
        },
    };
    let articles = site.articles.clone();
    match spawn_blocking(move || {
        articles
            .list_published_index(PAGE_SIZE as i64 + 1, (number - 1) * PAGE_SIZE as i64)?
            .into_iter()
            .map(|(article, excerpt)| {
                let mut summary = Summary::try_from(article)?;
                summary.excerpt = excerpt;
                Ok(summary)
            })
            .collect::<Result<Vec<_>>>()
    })
    .await
    {
        Ok(Ok(mut articles)) => {
            if number > 1 && articles.is_empty() {
                return (StatusCode::NOT_FOUND, [(header::CACHE_CONTROL, "no-store")])
                    .into_response();
            }
            let next_page = (articles.len() > PAGE_SIZE && number < 10000).then_some(number + 1);
            let previous_page = (number > 1).then_some(number - 1);
            articles.truncate(PAGE_SIZE);
            render(
                &site,
                context! {title => "Bài viết", articles => minijinja::value::Serde(articles), previous_page, next_page},
            )
        }
        Ok(Err(error)) => server_error(error),
        Err(error) => server_error(error),
    }
}

async fn article(State(site): State<Arc<Site>>, Path(slug): Path<String>) -> Response {
    let articles = site.articles.clone();
    match spawn_blocking(move || articles.get_published(&slug)).await {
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
    let articles = site.articles.clone();
    match spawn_blocking(move || articles.find_counterpart(&slug, &language)).await {
        Ok(Ok(Some(article))) => render_published(&site, article).await,
        Ok(Ok(None)) => not_found(),
        Ok(Err(error)) => server_error(error),
        Err(error) => server_error(error),
    }
}

async fn render_published(site: &Site, article: content::Article) -> Response {
    let canonical_url = site
        .origin
        .as_deref()
        .map(|origin| crate::sitemap::canonical_article_url(origin, &article.summary.slug));
    let description = article
        .meta_description
        .unwrap_or_else(|| article_description(&article.body));
    let slug = article.summary.slug.clone();
    let articles = site.articles.clone();
    let translation_slug = slug.clone();
    let translations = match spawn_blocking(move || {
        articles
            .published_translations(&translation_slug)?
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
    match (
        Summary::try_from(article.summary),
        editorial::decode(article.blocks),
    ) {
        (Ok(summary), Ok(blocks)) => render(
            site,
            context! {
                title => &summary.title,
                article => minijinja::value::Serde(&summary),
                body => article.body,
                blocks => minijinja::value::Serde(blocks),
                translations => minijinja::value::Serde(translations),
                canonical_url,
                description,
            },
        ),
        (Err(error), _) | (_, Err(error)) => server_error(error),
    }
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Html(include_str!("not-found.html")),
    )
        .into_response()
}

fn article_description(body: &str) -> String {
    let text = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(159).collect();
    if chars.nth(1).is_some() {
        format!("{}…", prefix.trim_end())
    } else {
        text
    }
}

async fn sitemap(State(site): State<Arc<Site>>) -> Response {
    let Some(origin) = site.origin.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            [
                (header::CACHE_CONTROL, "no-store"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            "Public site origin is not configured.\n",
        )
            .into_response();
    };
    let articles = site.articles.clone();
    match spawn_blocking(move || {
        let articles = articles.list_published()?;
        crate::sitemap::render(&origin, &articles)
    })
    .await
    {
        Ok(Ok(xml)) => (
            [
                (header::CONTENT_TYPE, "application/xml; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            xml,
        )
            .into_response(),
        Ok(Err(error)) => server_error(error),
        Err(error) => server_error(error),
    }
}
async fn public_api_index(State(site): State<Arc<Site>>) -> Response {
    let articles = site.articles.clone();
    match spawn_blocking(move || articles.list_published()).await {
        Ok(Ok(articles)) => {
            let articles: Vec<ApiSummary> = articles.into_iter().map(ApiSummary::from).collect();
            ([(header::CACHE_CONTROL, "no-cache")], Json(articles)).into_response()
        }
        Ok(Err(error)) => api_server_error(error),
        Err(error) => api_server_error(error),
    }
}

async fn public_api_article(State(site): State<Arc<Site>>, Path(slug): Path<String>) -> Response {
    let articles = site.articles.clone();
    match spawn_blocking(move || articles.get_published(&slug)).await {
        Ok(Ok(Some(article))) => (
            [(header::CACHE_CONTROL, "no-cache")],
            Json(ApiArticle::from(article)),
        )
            .into_response(),
        Ok(Ok(None)) => (
            StatusCode::NOT_FOUND,
            [
                (header::CACHE_CONTROL, "no-store"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            Json(ApiError {
                error: "article not found",
            }),
        )
            .into_response(),
        Ok(Err(error)) => api_server_error(error),
        Err(error) => api_server_error(error),
    }
}

fn article_jsonld(title: &str, day: &str, url: &str) -> minijinja::Value {
    let encoded = serde_json::json!({
        "@context": "https://schema.org",
        "@type": "Article",
        "headline": title,
        "datePublished": day,
        "url": url,
    })
    .to_string()
    .replace('<', r"\u003c")
    .replace('>', r"\u003e")
    .replace('&', r"\u0026");
    // HTML delimiters are escaped before embedding this JSON in a script.
    minijinja::Value::from_safe_string(encoded)
}

fn api_server_error(error: impl std::fmt::Display) -> Response {
    eprintln!("serve API: {error}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        [(header::CACHE_CONTROL, "no-store")],
        Json(ApiError {
            error: "internal server error",
        }),
    )
        .into_response()
}

fn render(site: &Site, data: minijinja::Value) -> Response {
    let mut response = match site
        .templates
        .get_template(PAGE)
        .and_then(|page| page.render(data))
    {
        Ok(html) => (
            [
                (header::CACHE_CONTROL, "no-cache".to_owned()),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
                (header::ETAG, etag::html_etag(&html)),
            ],
            Html(html),
        )
            .into_response(),
        Err(error) => server_error(error),
    };
    if response.status().is_success() {
        response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static("default-src 'none'; script-src 'none'; style-src 'unsafe-inline'; img-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'self'"));
        response.headers_mut().insert(
            header::REFERRER_POLICY,
            header::HeaderValue::from_static("strict-origin-when-cross-origin"),
        );
    }
    response
}

fn server_error(error: impl Into<anyhow::Error>) -> Response {
    let error = error.into();
    metrics::sqlite_error(&error);
    eprintln!("serve page: {error}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        [(header::CACHE_CONTROL, "no-store")],
        "Không thể tải trang.\n",
    )
        .into_response()
}

fn asset(media: &'static str, data: &'static str) -> Response {
    ([(header::CONTENT_TYPE,media),(header::CACHE_CONTROL,"no-store"),(header::X_CONTENT_TYPE_OPTIONS,"nosniff"),
      (header::CONTENT_SECURITY_POLICY,"default-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; style-src 'self' 'unsafe-inline'")], data).into_response()
}

async fn shell() -> Response {
    asset(
        "text/html; charset=utf-8",
        include_str!("../../../adminui/dist/index.html"),
    )
}

pub fn preview(article: editorial::Preview) -> Response {
    let mut templates = Environment::new();
    templates.add_function("heading_outline", headings::outline);
    let data = context! {title=>article.title,body=>article.body,blocks=>minijinja::value::Serde(&article.blocks),article=>true,preview=>true};
    match templates.add_template(PAGE,include_str!("page.html"))
      .and_then(|()| templates.get_template(PAGE)?.render(data)) {
        Ok(html)=>([(header::CONTENT_SECURITY_POLICY.as_str(),"default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'self'; sandbox"),("x-robots-tag","noindex")],Html(html)).into_response(),
        Err(error)=>server_error(error),
    }
}

async fn archive_year(State(site): State<Arc<Site>>, Path(year): Path<String>) -> Response {
    archive(site, year, None).await
}

async fn archive_month(
    State(site): State<Arc<Site>>,
    Path((year, month)): Path<(String, String)>,
) -> Response {
    archive(site, year, Some(month)).await
}

async fn archive(site: Arc<Site>, year: String, month: Option<String>) -> Response {
    let Some((lo, hi, period)) = archive_bounds(&year, month.as_deref()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let articles = site.articles.clone();
    match spawn_blocking(move || {
        articles
            .list_published_between(lo, hi)?
            .into_iter()
            .map(Summary::try_from)
            .collect::<Result<Vec<_>>>()
    })
    .await
    {
        Ok(Ok(articles)) => render(
            &site,
            context! {title => format!("Lưu trữ · {period}"), articles => minijinja::value::Serde(articles)},
        ),
        Ok(Err(error)) => server_error(error),
        Err(error) => server_error(error),
    }
}

fn archive_bounds(year: &str, month: Option<&str>) -> Option<(i64, i64, String)> {
    use chrono::{Months, NaiveDate};

    if year.len() != 4 || !year.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let year_number: i32 = year.parse().ok()?;
    if year_number == 0 {
        return None;
    }
    let (first, duration, label) = match month {
        Some(month) if month.len() == 2 && month.bytes().all(|byte| byte.is_ascii_digit()) => {
            (month.parse().ok()?, 1, format!("{year}-{month}"))
        }
        Some(_) => return None,
        None => (1, 12, year.to_owned()),
    };
    let start = NaiveDate::from_ymd_opt(year_number, first, 1)?;
    let end = start.checked_add_months(Months::new(duration))?;
    let timestamp = |date: NaiveDate| Some(date.and_hms_opt(0, 0, 0)?.and_utc().timestamp());
    Some((timestamp(start)?, timestamp(end)?, label))
}

async fn liveness() -> Response {
    health_response(StatusCode::OK, "ok\n")
}

async fn readiness(State(site): State<Arc<Site>>) -> Response {
    let articles = site.articles.clone();
    match spawn_blocking(move || articles.check_readiness()).await {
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
