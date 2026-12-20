use std::{
    fmt::Write as _,
    net::SocketAddr,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use anyhow::{Result, ensure};
use axum::{
    Router,
    extract::Request,
    http::header,
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use tokio::{net::TcpListener, task::JoinHandle};

const BOUNDS: [f64; 6] = [0.005, 0.025, 0.1, 0.5, 1.0, 5.0];

struct Statistics {
    status: [u64; 6],
    buckets: [u64; BOUNDS.len()],
    count: u64,
    sum: f64,
}

static STATS: Mutex<Statistics> = Mutex::new(Statistics {
    status: [0; 6],
    buckets: [0; BOUNDS.len()],
    count: 0,
    sum: 0.0,
});
static SQLITE_ERRORS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn sqlite_error(error: &anyhow::Error) {
    if error.downcast_ref::<rusqlite::Error>().is_some() {
        SQLITE_ERRORS.fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) async fn observe(request: Request, next: Next) -> Response {
    let start = Instant::now();
    let response = next.run(request).await;
    let seconds = start.elapsed().as_secs_f64();
    let mut stats = STATS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let class = usize::from(response.status().as_u16() / 100);
    if let Some(count) = stats.status.get_mut(class) {
        *count += 1;
    }
    for (count, bound) in stats.buckets.iter_mut().zip(BOUNDS) {
        if seconds <= bound {
            *count += 1;
        }
    }
    stats.count += 1;
    stats.sum += seconds;
    response
}

fn scrape() -> String {
    let stats = STATS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut out = String::from("# TYPE hnam_cms_http_requests_total counter\n");
    for (class, count) in stats.status.iter().enumerate().skip(1) {
        let _ = writeln!(
            out,
            "hnam_cms_http_requests_total{{status_class=\"{class}xx\"}} {count}"
        );
    }
    out.push_str("# TYPE hnam_cms_http_request_duration_seconds histogram\n");
    for (count, bound) in stats.buckets.iter().zip(BOUNDS) {
        let _ = writeln!(
            out,
            "hnam_cms_http_request_duration_seconds_bucket{{le=\"{bound}\"}} {count}"
        );
    }
    let _ = writeln!(
        out,
        "hnam_cms_http_request_duration_seconds_bucket{{le=\"+Inf\"}} {}",
        stats.count
    );
    let _ = writeln!(
        out,
        "hnam_cms_http_request_duration_seconds_sum {}",
        stats.sum
    );
    let _ = writeln!(
        out,
        "hnam_cms_http_request_duration_seconds_count {}",
        stats.count
    );
    let _ = writeln!(
        out,
        "# TYPE hnam_cms_sqlite_errors_total counter\nhnam_cms_sqlite_errors_total {}",
        SQLITE_ERRORS.load(Ordering::Relaxed)
    );
    out
}

pub(crate) struct Listener(JoinHandle<()>);

impl Drop for Listener {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) async fn listen(address: &str) -> Result<Listener> {
    let address: SocketAddr = address
        .parse()
        .map_err(|_| anyhow::anyhow!("metrics address must be a loopback IP and port"))?;
    ensure!(
        address.ip().is_loopback(),
        "metrics address must be a loopback IP and port"
    );
    let listener = TcpListener::bind(address).await?;
    eprintln!("Serving metrics at http://{}", listener.local_addr()?);
    let app = Router::new().route(
        "/metrics",
        get(|| async {
            (
                [
                    (
                        header::CONTENT_TYPE,
                        "text/plain; version=0.0.4; charset=utf-8",
                    ),
                    (header::CACHE_CONTROL, "no-store"),
                ],
                scrape(),
            )
                .into_response()
        }),
    );
    Ok(Listener(tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, app).await {
            eprintln!("metrics: {error}");
        }
    })))
}
