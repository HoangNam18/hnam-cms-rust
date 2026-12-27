use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use rusqlite::Connection;
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_hnam-cms-rust");
const WAIT: Duration = Duration::from_secs(15);

fn cli(db: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .arg("-db")
        .arg(db)
        .args(args)
        .output()
        .unwrap()
}

fn success(output: Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn draft(db: &Path, slug: &str, title: &str, body: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("article.txt");
    fs::write(&file, body).unwrap();
    success(cli(
        db,
        &[
            "draft",
            "--slug",
            slug,
            "--title",
            title,
            "--file",
            file.to_str().unwrap(),
        ],
    ));
}

fn publish(db: &Path, slug: &str) {
    success(cli(db, &["publish", "--slug", slug]));
}

struct Server(Child);

impl Server {
    fn start(db: &Path) -> (Self, String) {
        let child = Command::new(BIN)
            .arg("--db")
            .arg(db)
            .args(["serve", "--addr", "127.0.0.1:0"])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut server = Self(child);
        let stderr = server.0.stderr.take().unwrap();
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let mut lines = BufReader::new(stderr).lines();
            let _ = send.send(lines.next().transpose());
            for line in lines.map_while(Result::ok) {
                eprintln!("{line}");
            }
        });
        let line = receive
            .recv_timeout(WAIT)
            .expect("server startup timed out")
            .unwrap()
            .expect("server exited before listening");
        let address = line.strip_prefix("Serving CMS at http://").expect(&line);
        (server, address.to_owned())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn get(address: &str, path: &str) -> (String, String) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    (headers.to_ascii_lowercase(), body.to_owned())
}

#[test]
fn lists_only_published_articles_in_a_stable_order() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    draft(&db, "later-alpha", "Alpha", "Alpha body");
    draft(&db, "later-beta", "Beta", "Beta body");
    draft(&db, "still-draft", "Draft", "Draft body");
    publish(&db, "later-alpha");
    publish(&db, "later-beta");
    {
        let connection = Connection::open(&db).unwrap();
        connection
            .execute(
                "UPDATE articles SET published_at = 1700000000
                 WHERE slug IN ('later-alpha', 'later-beta')",
                [],
            )
            .unwrap();
    }

    let (_server, address) = Server::start(&db);
    let (headers, body) = get(&address, "/api/v1/public/articles");
    assert!(headers.starts_with("http/1.1 200"));
    assert!(headers.contains("content-type: application/json"));
    assert!(headers.contains("cache-control: no-cache"));
    let articles: Value = serde_json::from_str(&body).unwrap();
    let articles = articles.as_array().unwrap();
    let slugs: Vec<&str> = articles
        .iter()
        .map(|article| article["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, ["later-alpha", "later-beta"]);
    assert_eq!(articles[0]["title"], "Alpha");
    assert_eq!(articles[0]["published_at"], 1_700_000_000);
}

#[test]
fn serves_published_articles_and_returns_404_for_drafts() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    draft(&db, "published", "Published", "Visible body");
    draft(&db, "hidden", "Hidden", "Secret body");
    publish(&db, "published");

    let (_server, address) = Server::start(&db);
    let (headers, body) = get(&address, "/api/v1/public/articles/published");
    assert!(headers.starts_with("http/1.1 200"));
    assert!(headers.contains("content-type: application/json"));
    assert!(headers.contains("cache-control: no-cache"));
    let article: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(article["slug"], "published");
    assert_eq!(article["title"], "Published");
    assert_eq!(article["body"], "Visible body");
    assert!(article["published_at"].as_i64().unwrap() > 0);

    for slug in ["hidden", "unknown"] {
        let (headers, body) = get(&address, &format!("/api/v1/public/articles/{slug}"));
        assert!(headers.starts_with("http/1.1 404"));
        assert!(headers.contains("content-type: application/json"));
        assert!(headers.contains("cache-control: no-store"));
        let error: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(error["error"], "article not found");
    }
}

#[test]
fn public_api_serves_only_published_content_under_the_public_namespace() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    draft(&db, "published-old", "Old", "Old body");
    draft(&db, "draft-new", "New", "New draft body");
    publish(&db, "published-old");
    {
        let connection = Connection::open(&db).unwrap();
        connection
            .execute(
                "UPDATE articles SET published_at = 1700000000
                 WHERE slug = 'published-old'",
                [],
            )
            .unwrap();
    }

    let (_server, address) = Server::start(&db);
    let (headers, body) = get(&address, "/api/v1/public/articles");
    assert!(headers.starts_with("http/1.1 200"));
    assert!(headers.contains("content-type: application/json"));
    let articles: Value = serde_json::from_str(&body).unwrap();
    let articles = articles.as_array().unwrap();
    let slugs: Vec<&str> = articles
        .iter()
        .map(|article| article["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, ["published-old"]);
    assert_eq!(articles[0]["title"], "Old");
    assert_eq!(articles[0]["published_at"], 1_700_000_000);

    let (headers, body) = get(&address, "/api/v1/public/articles/published-old");
    assert!(headers.starts_with("http/1.1 200"));
    assert!(headers.contains("cache-control: no-cache"));
    let article: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(article["slug"], "published-old");
    assert_eq!(article["title"], "Old");
    assert_eq!(article["body"], "Old body");

    for slug in ["draft-new", "unknown"] {
        let (headers, body) = get(&address, &format!("/api/v1/public/articles/{slug}"));
        assert!(headers.starts_with("http/1.1 404"));
        assert!(headers.contains("content-type: application/json"));
        assert!(headers.contains("cache-control: no-store"));
        let error: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(error["error"], "article not found");
    }
}
