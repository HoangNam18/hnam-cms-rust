use std::{fmt::Write as _, sync::Arc};

use anyhow::{Context, Result};
use axum::{
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, SecondsFormat};

use super::{Site, server_error};
use crate::{
    content::{self, ArticleSummary},
    sitemap::{canonical_article_url, escape_xml},
};

fn xml_text(value: &str) -> String {
    // SQLite article titles can contain characters outside the XML 1.0 repertoire.
    let valid: String = value
        .chars()
        .map(|ch| match ch {
            '\u{9}'
            | '\u{a}'
            | '\u{d}'
            | '\u{20}'..='\u{d7ff}'
            | '\u{e000}'..='\u{fffd}'
            | '\u{10000}'..='\u{10ffff}' => ch,
            _ => '\u{fffd}',
        })
        .collect();
    escape_xml(&valid)
}

fn timestamp(value: i64) -> Result<String> {
    Ok(DateTime::from_timestamp(value, 0)
        .context("invalid publication time")?
        .to_rfc3339_opts(SecondsFormat::Secs, true))
}

fn render(origin: &str, articles: &[ArticleSummary]) -> Result<String> {
    let id = xml_text(&format!("{origin}/feed.atom"));
    let alt = xml_text(&format!("{origin}/"));
    let updated = timestamp(articles.first().map_or(0, |article| article.published_at))?;
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<feed xmlns=\"http://www.w3.org/2005/Atom\"><id>{id}</id><title>HNAM CMS</title><updated>{updated}</updated><author><name>HNAM CMS</name></author><link rel=\"self\" href=\"{id}\"/><link rel=\"alternate\" href=\"{alt}\"/>"
    );
    for article in articles {
        let link = xml_text(&canonical_article_url(origin, &article.slug));
        let title = xml_text(&article.title);
        let date = timestamp(article.published_at)?;
        write!(
            xml,
            "<entry><id>{link}</id><title>{title}</title><updated>{date}</updated><link rel=\"alternate\" href=\"{link}\"/></entry>"
        )?;
    }
    xml.push_str("</feed>");
    Ok(xml)
}

pub(super) async fn atom(State(site): State<Arc<Site>>) -> Response {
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
    let db = site.db.clone();
    match tokio::task::spawn_blocking(move || render(&origin, &content::recent_published(&db)?))
        .await
    {
        Ok(Ok(body)) => (
            [
                (header::CONTENT_TYPE, "application/atom+xml; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            body,
        )
            .into_response(),
        Ok(Err(error)) => server_error(error),
        Err(error) => server_error(error),
    }
}
