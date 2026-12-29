use std::sync::Arc;

use axum::{
    extract::{Query, State, rejection::QueryRejection},
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use minijinja::context;
use serde::Deserialize;
use tokio::task::spawn_blocking;

use super::{Site, Summary, server_error};

#[derive(Deserialize)]
pub(super) struct SearchQuery {
    q: Option<String>,
}

pub(super) async fn search(
    State(site): State<Arc<Site>>,
    query: Result<Query<SearchQuery>, QueryRejection>,
) -> Response {
    let term = match query {
        Ok(Query(query)) => query.q.unwrap_or_default().trim().to_owned(),
        Err(_) => return invalid_query(),
    };
    if term.contains('\u{fffd}') || term.contains('\0') || term.chars().count() > 120 {
        return invalid_query();
    }
    let results = if term.is_empty() {
        Vec::new()
    } else {
        let articles = site.articles.clone();
        let needle = term.clone();
        let result = spawn_blocking(move || {
            articles
                .search_published(&needle)?
                .into_iter()
                .map(Summary::try_from)
                .collect::<anyhow::Result<Vec<_>>>()
        })
        .await;
        match result {
            Ok(Ok(articles)) => articles,
            Ok(Err(error)) => return server_error(error),
            Err(error) => return server_error(error),
        }
    };
    match site
        .templates
        .get_template("search.html")
        .and_then(|template| {
            template.render(context! {query => term, results => minijinja::value::Serde(results)})
        }) {
        Ok(html) => (
            [
                (header::CACHE_CONTROL, "no-store"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            Html(html),
        )
            .into_response(),
        Err(error) => server_error(error),
    }
}

fn invalid_query() -> Response {
    (
        StatusCode::BAD_REQUEST,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        "Invalid search query.\n",
    )
        .into_response()
}
