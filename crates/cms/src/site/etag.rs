use axum::{
    extract::Request,
    http::{Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};

pub fn html_etag(html: &str) -> String {
    format!("W/\"{}\"", hex::encode(Sha256::digest(html.as_bytes())))
}

fn weak_match(value: &str, tag: &str) -> bool {
    let mut value = value.trim_matches([' ', '\t']);
    if value == "*" {
        return true;
    }
    let tag = tag.strip_prefix("W/").unwrap_or(tag);
    let mut matched = false;
    loop {
        value = value.trim_start_matches([' ', '\t', ',']);
        if value.is_empty() {
            return matched;
        }
        let opaque = value.strip_prefix("W/").unwrap_or(value);
        let Some(end) = opaque
            .strip_prefix('"')
            .and_then(|rest| rest.find('"'))
            .map(|offset| offset + 2)
        else {
            return false;
        };
        matched |= &opaque[..end] == tag;
        value = opaque[end..].trim_start_matches([' ', '\t']);
        if !value.is_empty() && !value.starts_with(',') {
            return false;
        }
    }
}

pub async fn conditional_pages(request: Request, next: Next) -> Response {
    if !matches!(*request.method(), Method::GET | Method::HEAD)
        || !request.headers().contains_key(header::IF_NONE_MATCH)
    {
        return next.run(request).await;
    }
    let validators = request
        .headers()
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .map(|value| value.to_str())
        .collect::<Result<Vec<_>, _>>()
        .map(|values| values.join(","));
    let response = next.run(request).await;
    if response.status() != StatusCode::OK {
        return response;
    }
    let tag = response
        .headers()
        .get(header::ETAG)
        .and_then(|tag| tag.to_str().ok());
    if validators
        .as_deref()
        .ok()
        .zip(tag)
        .is_some_and(|(value, tag)| weak_match(value, tag))
    {
        let (mut parts, _) = response.into_parts();
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_LENGTH);
        parts.headers.remove(header::CONTENT_TYPE);
        return parts.into_response();
    }
    response
}
