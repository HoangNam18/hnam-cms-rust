use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use rusqlite::Connection;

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

struct Server {
    child: Child,
    logs: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start(db: &Path) -> (Self, String) {
        let child = Command::new(BIN)
            .arg("--db")
            .arg(db)
            .args(["serve", "--addr", "127.0.0.1:0"])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let logs = Arc::new(Mutex::new(Vec::new()));
        let logs_clone = logs.clone();
        let mut server = Self { child, logs };
        let stderr = server.child.stderr.take().unwrap();
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let mut lines = BufReader::new(stderr).lines();
            let _ = send.send(lines.next().transpose());
            for line in lines.map_while(Result::ok) {
                eprintln!("{line}");
                logs_clone.lock().unwrap().push(line);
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

    fn logs(&self) -> Vec<String> {
        self.logs.lock().unwrap().clone()
    }

    fn wait_for_log(&self, needle: &str) -> String {
        self.wait_for_log_occurrence(needle, 1)
    }

    fn wait_for_log_occurrence(&self, needle: &str, occurrence: usize) -> String {
        assert!(occurrence > 0, "occurrence must be at least 1");
        let deadline = Instant::now() + WAIT;
        loop {
            let logs = self.logs();
            let mut matches = logs.iter().filter(|line| line.contains(needle));
            if let Some(line) = matches.nth(occurrence - 1) {
                return line.clone();
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for occurrence {occurrence} of {needle:?} in logs: {}",
                logs.join("\n")
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn get(address: &str, path: &str) -> (String, String) {
    request(address, path, &[])
}

fn request(address: &str, path: &str, headers: &[&str]) -> (String, String) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    let mut head = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    for header in headers {
        head.push_str(header);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    write!(stream, "{head}").unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    (headers.to_ascii_lowercase(), body.to_owned())
}

#[test]
fn publishes_without_exposing_drafts_and_keeps_data_after_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms with spaces #1.db");
    let file = tmp.path().join("article.txt");
    fs::write(&file, "Dòng đầu & <dòng sau>.").unwrap();
    let draft = [
        "draft",
        "-slug",
        "bai-viet-dau-tien",
        "-title",
        "Bài tiếng Việt",
        "-file",
        file.to_str().unwrap(),
    ];
    let path = "/articles/bai-viet-dau-tien";
    let (server, address) = Server::start(&db);
    success(cli(&db, &draft));
    assert!(!cli(&db, &draft).status.success());
    assert!(!cli(&db, &["publish", "--slug", "unknown"]).status.success());
    let (headers, index) = get(&address, "/");
    assert!(headers.starts_with("http/1.1 200"));
    assert!(!index.contains("Bài tiếng Việt"));
    let (headers, page) = get(&address, path);
    assert!(headers.starts_with("http/1.1 404"));
    assert!(headers.contains("cache-control: no-store"));
    assert!(!page.contains("Bài tiếng Việt"));

    success(cli(&db, &["publish", "--slug", "bai-viet-dau-tien"]));
    let (_, index) = get(&address, "/");
    assert!(index.contains(path) && index.contains("Bài tiếng Việt"));
    {
        let connection = Connection::open(&db).unwrap();
        let published: i64 = connection
            .query_row(
                "SELECT published_at FROM articles WHERE slug = 'bai-viet-dau-tien'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(published > 0);
        let fixed_timestamp = 1_700_000_000_i64;
        connection
            .execute("UPDATE articles SET published_at = ?1", [fixed_timestamp])
            .unwrap();
        success(cli(&db, &["publish", "--slug", "bai-viet-dau-tien"]));
        let republished: i64 = connection
            .query_row("SELECT published_at FROM articles", [], |row| row.get(0))
            .unwrap();
        assert_eq!(republished, fixed_timestamp);
    }

    drop(server);
    let (_restarted, address) = Server::start(&db);
    let (headers, page) = get(&address, path);
    assert!(headers.starts_with("http/1.1 200"));
    assert!(headers.contains("cache-control: no-cache"));
    assert!(headers.contains("content-type: text/html; charset=utf-8"));
    assert!(headers.contains("x-content-type-options: nosniff"));
    assert!(page.contains("Dòng đầu &amp; &lt;dòng sau&gt;."));
    assert!(page.contains("datetime=\"2023-11-14\""));
}

#[test]
fn rejects_invalid_articles_and_unknown_schema_versions() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    let file = tmp.path().join("article.txt");
    fs::write(&file, "content").unwrap();
    let save = |slug, title| {
        cli(
            &db,
            &[
                "draft",
                "--slug",
                slug,
                "--title",
                title,
                "--file",
                file.to_str().unwrap(),
            ],
        )
    };
    assert!(!save("a--b", "Title").status.success());
    assert!(!save("good-slug", "   ").status.success());
    fs::write(&file, [0xff]).unwrap();
    assert!(!save("good-slug", "Title").status.success());
    fs::write(&file, vec![b'x'; (1 << 20) + 1]).unwrap();
    assert!(!save("good-slug", "Title").status.success());
    let connection = Connection::open(&db).unwrap();
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM articles", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
    connection.pragma_update(None, "user_version", 99).unwrap();
    let output = cli(&db, &["publish", "--slug", "good-slug"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unsupported SQLite schema version 99")
    );
}

#[test]
fn preserves_go_style_flag_values() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    let file = tmp.path().join("article.txt");
    fs::write(&file, "content").unwrap();
    success(cli(
        &db,
        &[
            "draft",
            "-slug=flag-values",
            "-title",
            "-slug",
            "-file",
            file.to_str().unwrap(),
        ],
    ));
    let connection = Connection::open(&db).unwrap();
    let title: String = connection
        .query_row("SELECT title FROM article_revisions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(title, "-slug");
}

#[test]
fn logs_requests_without_exposing_body_or_credentials() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    let file = tmp.path().join("article.txt");
    fs::write(&file, "top secret body material").unwrap();
    let slug = "logged-article";
    success(cli(
        &db,
        &[
            "draft",
            "--slug",
            slug,
            "--title",
            "Logged Article",
            "--file",
            file.to_str().unwrap(),
        ],
    ));
    success(cli(&db, &["publish", "--slug", slug]));
    let path = format!("/articles/{slug}");
    let (server, address) = Server::start(&db);
    let (headers, page) = get(&address, &path);
    assert!(headers.starts_with("http/1.1 200"));
    assert!(page.contains("top secret body material"));
    let event = server.wait_for_log("\"route\":\"/articles/{slug}\"");
    let method = "\"method\":\"GET\"";
    assert!(
        event.contains(method),
        "expected GET method in logs: {event}"
    );
    assert!(
        event.contains("\"status\":200"),
        "expected 200 status in logs: {event}"
    );
    assert!(
        event.contains("\"latency\""),
        "expected latency in logs: {event}"
    );
    assert!(
        !event.contains("top secret body material"),
        "article body must not appear in logs: {event}"
    );

    let canary_query = "canary-query-7f3a";
    let canary_cookie = "canary-cookie-7f3a";
    let canary_auth = "canary-auth-7f3a";
    let (headers, _) = request(
        &address,
        &format!("{path}?token={canary_query}"),
        &[
            &format!("Cookie: session={canary_cookie}"),
            &format!("Authorization: Bearer {canary_auth}"),
        ],
    );
    assert!(headers.starts_with("http/1.1 200"));
    let event = server.wait_for_log_occurrence("\"route\":\"/articles/{slug}\"", 2);
    assert!(
        event.contains("\"status\":200"),
        "expected 200 status in canary request log: {event}"
    );
    let (headers, _) = get(&address, "/missing");
    assert!(headers.starts_with("http/1.1 404"));
    let event = server.wait_for_log("\"route\":\"unmatched\"");
    assert!(
        event.contains("\"status\":404"),
        "expected 404 status in logs: {event}"
    );
    let logs = server.logs().join("\n");
    drop(server);
    for canary in [canary_query, canary_cookie, canary_auth] {
        assert!(
            !logs.contains(canary),
            "sensitive value {canary:?} must not appear in logs: {logs}"
        );
    }
}
