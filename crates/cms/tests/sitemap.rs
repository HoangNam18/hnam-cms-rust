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
        .arg("--db")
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

fn edit(db: &Path, slug: &str, title: &str, body: &str, version: i64) {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("edit.txt");
    fs::write(&file, body).unwrap();
    let version = version.to_string();
    success(cli(
        db,
        &[
            "edit",
            "--slug",
            slug,
            "--title",
            title,
            "--file",
            file.to_str().unwrap(),
            "--version",
            &version,
        ],
    ));
}

fn publish(db: &Path, slug: &str) {
    success(cli(db, &["publish", "--slug", slug]));
}

struct Server(Child);

impl Server {
    fn start(db: &Path, origin: Option<&str>) -> (Self, String) {
        let mut command = Command::new(BIN);
        command
            .arg("--db")
            .arg(db)
            .args(["serve", "--addr", "127.0.0.1:0"]);
        if let Some(origin) = origin {
            command.args(["--origin", origin]);
        }
        let child = command.stderr(Stdio::piped()).spawn().unwrap();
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

fn get_with_host(address: &str, path: &str, host: &str) -> (String, String) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    (headers.to_ascii_lowercase(), body.to_owned())
}

fn extract_tag_values<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut values = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find(&open) {
        let after_open = &rest[start + open.len()..];
        let end = after_open
            .find(&close)
            .expect("unclosed XML element in sitemap");
        values.push(&after_open[..end]);
        rest = &after_open[end + close.len()..];
    }
    values
}

#[test]
fn sitemap_excludes_drafts_and_unpublished_revisions_and_updates_on_publish() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    draft(&db, "draft-only", "Draft Only", "Never published");
    draft(&db, "first-post", "First Post", "Initial body");

    let (_server, address) = Server::start(&db, None);

    let (headers, body) = get_with_host(&address, "/sitemap.xml", "localhost");
    assert!(headers.starts_with("http/1.1 200"));
    assert!(headers.contains("content-type: application/xml; charset=utf-8"));
    assert!(headers.contains("cache-control: no-cache"));
    assert!(headers.contains("x-content-type-options: nosniff"));
    assert_eq!(
        body,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\"></urlset>\n"
    );

    publish(&db, "first-post");
    {
        let connection = Connection::open(&db).unwrap();
        connection
            .execute(
                "UPDATE articles SET published_at = 1700000100 WHERE slug = 'first-post'",
                [],
            )
            .unwrap();
    }

    let (headers, body) = get_with_host(&address, "/sitemap.xml", "localhost");
    assert!(headers.starts_with("http/1.1 200"));
    let expected_first_url = format!("http://{address}/articles/first-post");
    assert_eq!(
        extract_tag_values(&body, "loc"),
        [expected_first_url.as_str()]
    );
    assert_eq!(
        extract_tag_values(&body, "lastmod"),
        ["2023-11-14T22:15:00Z"]
    );
    assert!(!body.contains("draft-only"));

    // Create an unpublished draft revision on the published article.
    edit(
        &db,
        "first-post",
        "First Post Draft Revision",
        "Unpublished draft revision body",
        1,
    );
    let (headers, body) = get_with_host(&address, "/sitemap.xml", "localhost");
    assert!(headers.starts_with("http/1.1 200"));
    assert_eq!(
        extract_tag_values(&body, "loc"),
        [expected_first_url.as_str()]
    );
    assert_eq!(
        extract_tag_values(&body, "lastmod"),
        ["2023-11-14T22:15:00Z"]
    );
    assert!(!body.contains("preview"));
    assert!(!body.contains("draft-only"));

    // Publish a second article and verify ordering and immediate visibility.
    draft(&db, "second-post", "Second Post", "Second body");
    publish(&db, "second-post");
    {
        let connection = Connection::open(&db).unwrap();
        connection
            .execute(
                "UPDATE articles SET published_at = 1700000200 WHERE slug = 'second-post'",
                [],
            )
            .unwrap();
    }

    let (headers, body) = get_with_host(&address, "/sitemap.xml", "localhost");
    assert!(headers.starts_with("http/1.1 200"));
    let expected_second_url = format!("http://{address}/articles/second-post");
    assert_eq!(
        extract_tag_values(&body, "loc"),
        [expected_second_url.as_str(), expected_first_url.as_str()]
    );
    assert_eq!(
        extract_tag_values(&body, "lastmod"),
        ["2023-11-14T22:16:40Z", "2023-11-14T22:15:00Z"]
    );
    assert!(!body.contains("draft-only"));
}

#[test]
fn sitemap_uses_configured_origin_and_ignores_untrusted_host_header() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    draft(&db, "canonical-post", "Canonical", "Canonical body");
    publish(&db, "canonical-post");

    let (_server, address) = Server::start(&db, Some("https://news.example.com"));
    let (headers, body) = get_with_host(&address, "/sitemap.xml", "evil.example");
    assert!(headers.starts_with("http/1.1 200"));
    assert_eq!(
        extract_tag_values(&body, "loc"),
        ["https://news.example.com/articles/canonical-post"]
    );
    assert!(!body.contains("evil.example"));
}
