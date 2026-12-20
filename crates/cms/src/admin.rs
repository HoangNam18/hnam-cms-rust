use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{ConnectInfo, MatchedPath, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use rusqlite::Connection;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use tokio::{sync::Semaphore, task::spawn_blocking};

use crate::{
    auth::{self, ClientError},
    content,
    editorial::{self, Metadata},
    revisions, site,
};

mod proxy;
mod review_notes;
pub(crate) use proxy::TrustedProxy;

struct Attempt {
    expires: Instant,
    count: u8,
}

#[derive(Default)]
struct LoginAttempts(Mutex<HashMap<IpAddr, Attempt>>);

struct Admin {
    db: PathBuf,
    origins: Vec<String>,
    secure: bool,
    slots: Arc<Semaphore>,
    attempts: LoginAttempts,
    proxies: Vec<TrustedProxy>,
}

fn loopback(host: &str) -> bool {
    host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

pub fn routes(
    db: PathBuf,
    address: SocketAddr,
    origin: Option<&str>,
    proxies: Vec<TrustedProxy>,
) -> Result<Router> {
    let (origins, secure) = if let Some(origin) = origin {
        let uri: Uri = origin.parse()?;
        let valid = match (uri.scheme_str(), uri.authority()) {
            (Some(scheme), Some(auth)) => {
                !auth.as_str().contains('@')
                    && (scheme == "https" || (scheme == "http" && loopback(auth.host())))
                    && origin == format!("{scheme}://{auth}")
            }
            _ => false,
        };
        ensure!(
            valid,
            "origin must be an HTTPS origin or an HTTP loopback origin with no trailing slash"
        );
        (vec![origin.to_owned()], uri.scheme_str() == Some("https"))
    } else if address.ip().is_loopback() {
        (
            vec![
                format!("http://{address}"),
                format!("http://localhost:{}", address.port()),
            ],
            false,
        )
    } else {
        (Vec::new(), false)
    };
    let state = Arc::new(Admin {
        db,
        origins,
        secure,
        slots: Arc::new(Semaphore::new(2)),
        attempts: LoginAttempts::default(),
        proxies,
    });
    Ok(Router::new()
        .route("/api/v1/auth/login", post(dispatch))
        .route("/api/v1/auth/logout", post(dispatch))
        .route("/api/v1/auth/me", get(dispatch))
        .route("/api/v1/articles", get(dispatch).post(dispatch))
        .route("/api/v1/articles/{slug}/preview/{id}", get(dispatch))
        .route("/api/v1/articles/{slug}", get(dispatch))
        .route("/api/v1/articles/{slug}/revisions", get(dispatch))
        .route(
            "/api/v1/articles/{slug}/revisions/{id}/notes",
            get(dispatch).post(dispatch),
        )
        .route("/api/v1/articles/{slug}/draft", put(dispatch))
        .route("/api/v1/articles/{slug}/featured", put(dispatch))
        .route("/api/v1/articles/{slug}/duplicate", post(dispatch))
        .route(
            "/api/v1/articles/{slug}/schedule",
            get(dispatch).put(dispatch),
        )
        .route(
            "/api/v1/articles/{slug}/schedule/{id}",
            axum::routing::delete(dispatch),
        )
        .route("/api/v1/articles/{slug}/publish", post(dispatch))
        .route("/api/v1/articles/{slug}/unpublish", post(dispatch))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            origin_guard,
        ))
        .with_state(state))
}

async fn origin_guard(State(state): State<Arc<Admin>>, request: Request, next: Next) -> Response {
    let method = request.method();
    let mut origins = request.headers().get_all(header::ORIGIN).iter();
    let allowed = origins
        .next()
        .is_some_and(|value| state.origins.iter().any(|origin| value == origin))
        && origins.next().is_none();
    let mut response = if method == Method::GET || method == Method::HEAD || allowed {
        next.run(request).await
    } else {
        failure(StatusCode::FORBIDDEN, "origin_forbidden")
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

fn cookie(headers: &HeaderMap) -> String {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(name, token)| (name == auth::COOKIE).then_some(token.to_owned()))
        .unwrap_or_default()
}

fn with_cookie(mut response: Response, token: &str, age: i64, secure: bool) -> Response {
    let security = if secure { "; Secure" } else { "" };
    let cookie = format!(
        "{}={token}; Path=/api/v1; Max-Age={age}; HttpOnly; SameSite=Strict{security}",
        auth::COOKIE
    );
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).expect("valid session cookie"),
    );
    response
}

impl LoginAttempts {
    // Count pending checks so concurrent failures share the same limit.
    fn reserve(&self, host: IpAddr, now: Instant) -> Option<Instant> {
        let mut attempts = self.0.lock().ok()?;
        if attempts.len() >= 4096 {
            attempts.retain(|_, attempt| now < attempt.expires);
            if attempts.len() >= 4096 && !attempts.contains_key(&host) {
                return None;
            }
        }
        let entry = attempts.entry(host).or_insert(Attempt {
            expires: now + Duration::from_secs(60),
            count: 0,
        });
        if now >= entry.expires {
            entry.expires = now + Duration::from_secs(60);
            entry.count = 0;
        }
        if entry.count >= 5 {
            return None;
        }
        entry.count += 1;
        Some(entry.expires)
    }

    fn release(&self, host: IpAddr, expires: Instant) {
        let Ok(mut attempts) = self.0.lock() else {
            return;
        };
        let Some(entry) = attempts.get_mut(&host) else {
            return;
        };
        // A slow success cannot refund a failure in the next window.
        if entry.expires != expires {
            return;
        }
        entry.count -= 1;
        if entry.count == 0 {
            attempts.remove(&host);
        }
    }
}

fn failure(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({ "error": code }))).into_response()
}

fn response_error(error: anyhow::Error) -> Response {
    crate::site::metrics::sqlite_error(&error);
    match error.downcast::<ClientError>() {
        Ok(ClientError::Unauthorized) => {
            failure(StatusCode::UNAUTHORIZED, "authentication_required")
        }
        Ok(ClientError::Forbidden) => failure(StatusCode::FORBIDDEN, "permission_denied"),
        Ok(ClientError::NotFound) => failure(StatusCode::NOT_FOUND, "not_found"),
        Ok(ClientError::Conflict) => failure(StatusCode::CONFLICT, "conflict"),
        Ok(ClientError::Invalid) => failure(StatusCode::BAD_REQUEST, "invalid_input"),
        Err(error) => {
            eprintln!("admin store: {error}");
            failure(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
        }
    }
}

async fn run<T: Send + 'static>(
    admin: &Admin,
    operation: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
) -> Result<T> {
    let db = admin.db.clone();
    spawn_blocking(move || operation(&mut content::open_admin(&db)?)).await?
}

async fn decode<T: DeserializeOwned>(
    request: Request,
    limit: usize,
) -> std::result::Result<T, Response> {
    let json = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"))
        });
    if !json {
        return Err(failure(StatusCode::UNSUPPORTED_MEDIA_TYPE, "json_required"));
    }
    let body = to_bytes(request.into_body(), limit)
        .await
        .map_err(|_| failure(StatusCode::BAD_REQUEST, "invalid_input"))?;
    serde_json::from_slice(&body).map_err(|_| failure(StatusCode::BAD_REQUEST, "invalid_input"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Credentials {
    username: String,
    password: String,
}

fn rate_limited(seconds: &'static str) -> Response {
    let mut response = failure(StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static(seconds));
    response
}

async fn login(admin: &Admin, client: IpAddr, token: String, request: Request) -> Response {
    let input: Credentials = match decode(request, 8 << 10).await {
        Ok(input) => input,
        Err(error) => return error,
    };
    let Ok(permit) = Arc::clone(&admin.slots).try_acquire_owned() else {
        return rate_limited("1");
    };
    let Some(expires) = admin.attempts.reserve(client, Instant::now()) else {
        return rate_limited("60");
    };
    match run(admin, move |db| {
        let _permit = permit;
        auth::login(db, &input.username, &input.password, &token)
    })
    .await
    {
        Ok((user, token)) => {
            admin.attempts.release(client, expires);
            with_cookie(
                Json(user).into_response(),
                &token,
                auth::SESSION_SECONDS,
                admin.secure,
            )
        }
        Err(error) => response_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    slug: String,
    title: String,
    body: String,
    blocks: Option<Vec<editorial::Block>>,
    meta_description: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Duplicate {
    slug: String,
    revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    title: String,
    body: String,
    blocks: Option<Vec<editorial::Block>>,
    meta_description: Option<String>,
    version: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Publication {
    revision: i64,
    version: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleInput {
    revision: i64,
    version: i64,
    run_at: String,
}

async fn dispatch(
    State(admin): State<Arc<Admin>>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    matched: MatchedPath,
    Path(mut params): Path<HashMap<String, String>>,
    request: Request,
) -> Response {
    let token = cookie(request.headers());
    if matched.as_str() == "/api/v1/auth/login" {
        let client_ip = proxy::login_address(client.ip(), request.headers(), &admin.proxies);
        return login(&admin, client_ip, token, request).await;
    }
    if matched.as_str() == "/api/v1/auth/logout" {
        return match run(&admin, move |db| auth::logout(db, &token)).await {
            Ok(()) => with_cookie(StatusCode::NO_CONTENT.into_response(), "", 0, admin.secure),
            Err(error) => response_error(error),
        };
    }
    let verify = token.clone();
    let user = match run(&admin, move |db| auth::session_user(db, &verify)).await {
        Ok(user) => user,
        Err(error) => return response_error(error),
    };
    if matched.as_str() == "/api/v1/auth/me" {
        return Json(user).into_response();
    }
    let slug = params.remove("slug").unwrap_or_default();
    match matched.as_str() {
        "/api/v1/articles/{slug}/revisions/{id}/notes" => {
            review_notes::dispatch(&admin, slug, params.get("id"), token, request).await
        }
        "/api/v1/articles/{slug}/featured" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Input {
                featured: bool,
            }
            let input: Input = match decode(request, 1024).await {
                Ok(input) => input,
                Err(error) => return error,
            };
            match run(&admin, move |db| {
                content::features::set_featured(db, &slug, &token, input.featured)
            })
            .await
            {
                Ok(()) => StatusCode::NO_CONTENT.into_response(),
                Err(error) => response_error(error),
            }
        }
        "/api/v1/articles" if request.method() != Method::POST => {
            let Ok(Query(filter)) = Query::<editorial::Filter>::try_from_uri(request.uri()) else {
                return failure(StatusCode::BAD_REQUEST, "invalid_input");
            };
            match run(&admin, move |db| editorial::list(db, filter)).await {
                Ok(list) => Json(list).into_response(),
                Err(error) => response_error(error),
            }
        }
        "/api/v1/articles/{slug}/preview/{id}" => {
            let Some(id) = params
                .get("id")
                .and_then(|id| id.parse::<i64>().ok())
                .filter(|id| *id > 0)
            else {
                return failure(StatusCode::BAD_REQUEST, "invalid_input");
            };
            match run(&admin, move |db| editorial::preview(db, &slug, id)).await {
                Ok(article) => site::preview(article),
                Err(error) => response_error(error),
            }
        }
        "/api/v1/articles" => {
            let input: Draft = match decode(request, 7 << 20).await {
                Ok(input) => input,
                Err(error) => return error,
            };
            match run(&admin, move |db| {
                content::create_draft(
                    db,
                    &input.slug,
                    &input.title,
                    &input.body,
                    Metadata {
                        author: Some(user.id),
                        blocks: input.blocks,
                        meta_description: input.meta_description,
                    },
                )?;
                Ok(input.slug)
            })
            .await
            {
                Ok(slug) => (StatusCode::CREATED, Json(json!({ "slug": slug }))).into_response(),
                Err(error) => response_error(error),
            }
        }
        "/api/v1/articles/{slug}" | "/api/v1/articles/{slug}/revisions" => {
            match run(&admin, move |db| revisions::history(db, &slug)).await {
                Ok(history) => Json(history).into_response(),
                Err(error) => response_error(error),
            }
        }
        "/api/v1/articles/{slug}/duplicate" => {
            let input: Duplicate = match decode(request, 8 << 10).await {
                Ok(input) => input,
                Err(error) => return error,
            };
            if input.revision < 1 {
                return failure(StatusCode::BAD_REQUEST, "invalid_input");
            }
            match run(&admin, move |db| {
                let revision = editorial::preview(db, &slug, input.revision)?;
                content::create_draft(
                    db,
                    &input.slug,
                    &revision.title,
                    &revision.body,
                    Metadata {
                        author: Some(user.id),
                        blocks: revision.blocks,
                        meta_description: revision.meta_description,
                    },
                )?;
                Ok(input.slug)
            })
            .await
            {
                Ok(slug) => (StatusCode::CREATED, Json(json!({ "slug": slug }))).into_response(),
                Err(error) => response_error(error),
            }
        }
        "/api/v1/articles/{slug}/draft" => {
            let input: Edit = match decode(request, 7 << 20).await {
                Ok(input) => input,
                Err(error) => return error,
            };
            if input.version < 1 {
                return failure(StatusCode::BAD_REQUEST, "invalid_input");
            }
            match run(&admin, move |db| {
                revisions::save_draft(
                    db,
                    &slug,
                    &input.title,
                    &input.body,
                    input.version,
                    Metadata {
                        author: Some(user.id),
                        blocks: input.blocks,
                        meta_description: input.meta_description,
                    },
                )
            })
            .await
            {
                Ok(()) => StatusCode::NO_CONTENT.into_response(),
                Err(error) => response_error(error),
            }
        }
        "/api/v1/articles/{slug}/schedule" if request.method() != Method::PUT => {
            match run(&admin, move |db| crate::schedules::latest(db, &slug)).await {
                Ok(job) => Json(job).into_response(),
                Err(error) => response_error(error),
            }
        }
        "/api/v1/articles/{slug}/schedule" => {
            if user.role == "editor" {
                return response_error(ClientError::Forbidden.into());
            }
            let input: ScheduleInput = match decode(request, 8 << 10).await {
                Ok(input) => input,
                Err(error) => return error,
            };
            let Ok(due) = chrono::DateTime::parse_from_rfc3339(&input.run_at) else {
                return response_error(ClientError::Invalid.into());
            };
            if input.revision < 1
                || input.version < 1
                || due.timestamp_subsec_nanos() >= 1_000_000_000
            {
                return response_error(ClientError::Invalid.into());
            }
            match run(&admin, move |db| {
                crate::schedules::schedule(
                    db,
                    &slug,
                    &token,
                    (input.revision, input.version),
                    due.timestamp(),
                )
            })
            .await
            {
                Ok(job) => Json(job).into_response(),
                Err(error) => response_error(error),
            }
        }
        "/api/v1/articles/{slug}/schedule/{id}" => {
            if user.role == "editor" {
                return response_error(ClientError::Forbidden.into());
            }
            let Some(id) = params
                .get("id")
                .and_then(|v| v.parse::<i64>().ok())
                .filter(|id| *id > 0)
            else {
                return response_error(ClientError::Invalid.into());
            };
            match run(&admin, move |db| {
                crate::schedules::cancel(db, &slug, &token, id)
            })
            .await
            {
                Ok(()) => StatusCode::NO_CONTENT.into_response(),
                Err(error) => response_error(error),
            }
        }
        "/api/v1/articles/{slug}/publish" | "/api/v1/articles/{slug}/unpublish" => {
            let withdraw = matched.as_str().ends_with("/unpublish");
            if user.role == "editor" {
                return failure(StatusCode::FORBIDDEN, "permission_denied");
            }
            let input: Publication = match decode(request, 8 << 10).await {
                Ok(input) => input,
                Err(error) => return error,
            };
            if input.revision < 1 || input.version < 1 {
                return failure(StatusCode::BAD_REQUEST, "invalid_input");
            }
            match run(&admin, move |db| {
                if withdraw {
                    return revisions::unpublish(db, &slug, input.revision, input.version, &token);
                }
                revisions::publish(
                    db,
                    &slug,
                    Some((input.revision, input.version)),
                    Some(&token),
                )
            })
            .await
            {
                Ok(()) => StatusCode::NO_CONTENT.into_response(),
                Err(error) => response_error(error),
            }
        }
        _ => failure(StatusCode::NOT_FOUND, "not_found"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, IpAddr, LoginAttempts};
    use std::net::Ipv4Addr;

    const HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));

    #[test]
    fn login_limit_retains_failures_across_success_and_expires() {
        let limiter = LoginAttempts::default();
        let now = Instant::now();
        for _ in 0..4 {
            limiter.reserve(HOST, now).unwrap();
        }
        let window = limiter.reserve(HOST, now).unwrap();
        assert_eq!(window, now + Duration::from_secs(60));
        assert!(limiter.reserve(HOST, now).is_none());
        limiter.release(HOST, window);
        limiter.reserve(HOST, now).unwrap();
        assert!(
            limiter
                .reserve(HOST, window - Duration::from_nanos(1))
                .is_none()
        );
        limiter
            .reserve(Ipv4Addr::new(192, 0, 2, 2).into(), now)
            .unwrap();
        limiter.reserve(HOST, window).unwrap();
    }

    #[test]
    fn delayed_login_cannot_release_new_window() {
        let limiter = LoginAttempts::default();
        let old = limiter.reserve(HOST, Instant::now()).unwrap();
        for _ in 0..5 {
            limiter.reserve(HOST, old).unwrap();
        }
        limiter.release(HOST, old);
        assert!(limiter.reserve(HOST, old).is_none());
    }

    #[test]
    fn successful_login_releases_address() {
        let limiter = LoginAttempts::default();
        let window = limiter.reserve(HOST, Instant::now()).unwrap();
        limiter.release(HOST, window);
        assert!(limiter.0.lock().unwrap().is_empty());
    }
}
