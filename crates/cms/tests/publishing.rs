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

fn request(address: &str, method: &str, path: &str) -> (String, String) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    (headers.to_ascii_lowercase(), body.to_owned())
}

fn get(address: &str, path: &str) -> (String, String) {
    request(address, "GET", path)
}

fn head(address: &str, path: &str) -> (String, String) {
    request(address, "HEAD", path)
}

fn header_value<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    let prefix = format!("{name}: ");
    headers
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .map(str::trim)
}

fn status_line(headers: &str) -> &str {
    headers.lines().next().unwrap()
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
fn head_matches_get_status_and_cache_headers_with_empty_body() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    let file = tmp.path().join("article.txt");
    fs::write(&file, "Content for HEAD checks.").unwrap();
    let (_server, address) = Server::start(&db);
    for (slug, title) in [
        ("head-published", "Published for HEAD"),
        ("head-draft", "Draft for HEAD"),
    ] {
        success(cli(
            &db,
            &[
                "draft",
                "-slug",
                slug,
                "-title",
                title,
                "-file",
                file.to_str().unwrap(),
            ],
        ));
    }
    success(cli(&db, &["publish", "--slug", "head-published"]));

    // (path, expected status, expected Cache-Control)
    for (path, status, cache_control) in [
        ("/", "http/1.1 200", "no-cache"),
        ("/articles/head-published", "http/1.1 200", "no-cache"),
        ("/articles/head-draft", "http/1.1 404", "no-store"),
    ] {
        let (get_headers, get_body) = get(&address, path);
        let (head_headers, head_body) = head(&address, path);
        assert!(
            status_line(&get_headers).starts_with(status),
            "GET {path}: {}",
            status_line(&get_headers)
        );
        assert_eq!(
            status_line(&head_headers),
            status_line(&get_headers),
            "HEAD {path}"
        );
        assert_eq!(
            header_value(&head_headers, "cache-control"),
            Some(cache_control),
            "HEAD {path}"
        );
        // Assert required headers are present in both responses before
        // comparing them, so two missing values cannot compare equal.
        for name in [
            "cache-control",
            "content-type",
            "content-length",
            "x-content-type-options",
        ] {
            let get_value = header_value(&get_headers, name);
            let head_value = header_value(&head_headers, name);
            assert!(
                get_value.is_some_and(|value| !value.is_empty()),
                "GET {path} missing required header {name}"
            );
            assert!(
                head_value.is_some_and(|value| !value.is_empty()),
                "HEAD {path} missing required header {name}"
            );
            assert_eq!(head_value, get_value, "HEAD {path} header {name}");
        }
        assert!(!get_body.is_empty(), "GET {path} should have a body");
        assert!(head_body.is_empty(), "HEAD {path} should have no body");
    }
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
    connection.pragma_update(None, "user_version", 2).unwrap();
    let output = cli(&db, &["publish", "--slug", "good-slug"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unsupported SQLite schema version 2")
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
        .query_row("SELECT title FROM articles", [], |row| row.get(0))
        .unwrap();
    assert_eq!(title, "-slug");
}
