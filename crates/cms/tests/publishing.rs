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
    connection.pragma_update(None, "user_version", 4).unwrap();
    let output = cli(&db, &["publish", "--slug", "good-slug"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unsupported SQLite schema version 4")
    );
}

#[test]
fn translations_share_identity_without_sharing_content_publication_or_drafts() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    let vi_file = tmp.path().join("vi.txt");
    let en_file = tmp.path().join("en.txt");
    let fr_file = tmp.path().join("fr.txt");
    fs::write(&vi_file, "Nội dung tiếng Việt riêng.").unwrap();
    fs::write(&en_file, "Independent English body.").unwrap();
    fs::write(&fr_file, "Secret French draft body.").unwrap();
    let vi_file = vi_file.to_str().unwrap();
    let en_file = en_file.to_str().unwrap();
    let fr_file = fr_file.to_str().unwrap();

    let vi_draft = [
        "draft",
        "--slug",
        "hello",
        "--title",
        "Xin chào riêng",
        "--file",
        vi_file,
        "--language",
        "vi",
        "--translation-id",
        "hello",
    ];
    let en_draft = [
        "draft",
        "--slug",
        "hello-en",
        "--title",
        "Published English",
        "--file",
        en_file,
        "--language",
        "en",
        "--translation-id",
        "hello",
    ];
    let fr_draft = [
        "draft",
        "--slug",
        "hello-fr",
        "--title",
        "Secret French draft",
        "--file",
        fr_file,
        "--language",
        "fr",
        "--translation-id",
        "hello",
    ];

    success(cli(&db, &vi_draft));
    success(cli(&db, &en_draft));
    success(cli(&db, &fr_draft));
    assert!(
        !cli(
            &db,
            &[
                "draft",
                "--slug",
                "hello-en-copy",
                "--title",
                "Copy",
                "--file",
                en_file,
                "--language",
                "en",
                "--translation-id",
                "hello",
            ],
        )
        .status
        .success()
    );
    let connection = Connection::open(&db).unwrap();
    let groups: i64 = connection
        .query_row(
            "SELECT COUNT(DISTINCT translation_id) FROM articles",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(groups, 1);
    let articles: i64 = connection
        .query_row("SELECT COUNT(*) FROM articles", [], |row| row.get(0))
        .unwrap();
    assert_eq!(articles, 3);
    drop(connection);

    let (server, address) = Server::start(&db);
    assert!(
        !cli(&db, &["counterpart", "--slug", "hello", "--language", "en"])
            .status
            .success()
    );
    let (headers, page) = get(&address, "/articles/hello-en");
    assert!(headers.starts_with("http/1.1 404"));
    assert!(!page.contains("Independent English body."));

    success(cli(&db, &["publish", "--slug", "hello-en"]));
    // The source slug must itself be published before a public counterpart
    // is resolved: the Vietnamese source is still a draft, so its published
    // English translation must not be exposed through it yet.
    assert!(
        !cli(&db, &["counterpart", "--slug", "hello", "--language", "en"])
            .status
            .success()
    );
    assert!(
        !cli(&db, &["counterpart", "--slug", "hello", "--language", "fr"])
            .status
            .success()
    );
    assert!(
        !cli(&db, &["counterpart", "--slug", "hello", "--language", "vi"])
            .status
            .success()
    );
    let (headers, page) = get(&address, "/articles/hello/translations/en");
    assert!(headers.starts_with("http/1.1 404"));
    assert!(!page.contains("Independent English body."));
    let (headers, page) = get(&address, "/articles/hello-en/translations/fr");
    assert!(headers.starts_with("http/1.1 404"));
    assert!(!page.contains("Secret French draft"));
    let (_, page) = get(&address, "/articles/hello-en");
    assert!(!page.contains("hello-fr"));
    assert!(!page.contains("Secret French draft"));
    let (headers, _) = get(&address, "/articles/hello");
    assert!(headers.starts_with("http/1.1 404"));

    success(cli(&db, &["publish", "--slug", "hello"]));
    let output = cli(&db, &["counterpart", "--slug", "hello", "--language", "en"]);
    success(output.clone());
    assert!(String::from_utf8_lossy(&output.stdout).contains("/articles/hello-en"));
    assert!(
        !cli(&db, &["counterpart", "--slug", "hello", "--language", "fr"])
            .status
            .success()
    );
    let (headers, page) = get(&address, "/articles/hello/translations/en");
    assert!(headers.starts_with("http/1.1 200"));
    assert!(page.contains("Independent English body."));
    assert!(!page.contains("Nội dung tiếng Việt riêng."));
    assert!(!page.contains("Secret French draft"));
    assert!(!page.contains("hello-fr"));
    let output = cli(
        &db,
        &["counterpart", "--slug", "hello-en", "--language", "vi"],
    );
    success(output.clone());
    assert!(String::from_utf8_lossy(&output.stdout).contains("/articles/hello"));
    let (_, page) = get(&address, "/articles/hello-en");
    assert!(page.contains("href=\"/articles/hello\""));
    assert!(page.contains("hreflang=\"vi\""));
    assert!(!page.contains("hello-fr"));
    assert!(!page.contains("Secret French draft"));

    let connection = Connection::open(&db).unwrap();
    let independently_published: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM articles WHERE translation_id = 'hello' AND published_at IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(independently_published, 2);
    let contents_are_independent: i64 = connection
        .query_row(
            "SELECT COUNT(DISTINCT body) FROM articles WHERE translation_id = 'hello'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(contents_are_independent, 3);
    drop(server);
}

#[test]
fn migrates_v1_database_with_multiple_unrelated_drafts_and_an_unpublished_translation() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    // Build a genuine pre-translation (user_version 1) database with several
    // unrelated articles, mixing a published article and drafts.
    {
        let connection = Connection::open(&db).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE articles (
                     id INTEGER PRIMARY KEY,
                     slug TEXT UNIQUE NOT NULL,
                     title TEXT NOT NULL,
                     body TEXT NOT NULL,
                     published_at INTEGER
                 );
                 CREATE INDEX articles_published ON articles (published_at DESC, slug)
                 WHERE published_at IS NOT NULL;
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO articles (slug, title, body, published_at) VALUES
                 ('alpha', 'Alpha', 'Alpha body', 1700000000),
                 ('beta', 'Beta', 'Beta draft body', NULL),
                 ('gamma', 'Gamma', 'Gamma draft body', NULL)",
                [],
            )
            .unwrap();
    }

    let file = tmp.path().join("article.txt");
    fs::write(&file, "Delta body").unwrap();
    let file = file.to_str().unwrap();
    // The first write through the new binary migrates the database. Several
    // further unrelated drafts must be accepted: under the old unversioned
    // schema the empty translation_id default would collide on the second
    // unrelated article.
    for slug in ["delta", "epsilon", "zeta"] {
        success(cli(
            &db,
            &["draft", "--slug", slug, "--title", "Extra", "--file", file],
        ));
    }
    {
        let connection = Connection::open(&db).unwrap();
        let version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 3);
        // Every pre-existing row was backfilled with its own stable identity.
        let identities: Vec<(String, String, String)> = {
            let mut statement = connection
                .prepare("SELECT slug, translation_id, language FROM articles ORDER BY slug")
                .unwrap();
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .unwrap();
            rows.collect::<Result<_, _>>().unwrap()
        };
        assert_eq!(
            identities,
            vec![
                ("alpha".to_owned(), "alpha".to_owned(), "vi".to_owned()),
                ("beta".to_owned(), "beta".to_owned(), "vi".to_owned()),
                ("delta".to_owned(), "delta".to_owned(), "vi".to_owned()),
                ("epsilon".to_owned(), "epsilon".to_owned(), "vi".to_owned()),
                ("gamma".to_owned(), "gamma".to_owned(), "vi".to_owned()),
                ("zeta".to_owned(), "zeta".to_owned(), "vi".to_owned()),
            ]
        );
    }

    // An unpublished translation of the migrated published article.
    success(cli(
        &db,
        &[
            "draft",
            "--slug",
            "alpha-en",
            "--title",
            "Alpha English",
            "--file",
            file,
            "--language",
            "en",
            "--translation-id",
            "alpha",
        ],
    ));
    // Not resolvable while the English translation is unpublished, and not
    // resolvable from the unrelated unpublished draft "beta" either.
    assert!(
        !cli(&db, &["counterpart", "--slug", "alpha", "--language", "en"])
            .status
            .success()
    );
    assert!(
        !cli(&db, &["counterpart", "--slug", "beta", "--language", "vi"])
            .status
            .success()
    );

    success(cli(&db, &["publish", "--slug", "alpha-en"]));
    let output = cli(&db, &["counterpart", "--slug", "alpha", "--language", "en"]);
    success(output.clone());
    assert!(String::from_utf8_lossy(&output.stdout).contains("/articles/alpha-en"));
    let output = cli(
        &db,
        &["counterpart", "--slug", "alpha-en", "--language", "vi"],
    );
    success(output.clone());
    assert!(String::from_utf8_lossy(&output.stdout).contains("/articles/alpha"));
    assert!(
        !cli(&db, &["counterpart", "--slug", "beta", "--language", "vi"])
            .status
            .success()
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
