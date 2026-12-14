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

#[cfg(unix)]
fn cli_in(db: &Path, dir: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .current_dir(dir)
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

fn run_args(args: &[String]) -> Output {
    Command::new(BIN).args(args).output().unwrap()
}

/// Render `value` in one of the four documented spellings of a flag:
/// `-flag value`, `-flag=value`, `--flag value`, and `--flag=value`.
fn flag_form(flag: &str, value: &str, form: usize) -> Vec<String> {
    match form {
        0 => vec![format!("-{flag}"), value.to_owned()],
        1 => vec![format!("-{flag}={value}")],
        2 => vec![format!("--{flag}"), value.to_owned()],
        _ => vec![format!("--{flag}={value}")],
    }
}

struct Server(Child);

impl Server {
    fn start(db: &Path) -> (Self, String) {
        Self::start_with(db, None)
    }

    #[cfg(unix)]
    fn start_in(db: &Path, dir: &Path) -> (Self, String) {
        Self::start_with(db, Some(dir))
    }

    fn start_with(db: &Path, dir: Option<&Path>) -> (Self, String) {
        let mut command = Command::new(BIN);
        if let Some(dir) = dir {
            command.current_dir(dir);
        }
        let child = command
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

// Published title/body live in different tables depending on the
// schema version (articles on v1, article_revisions once revisions
// land), so assert through the public detail page, which renders
// both on either schema, instead of querying schema-specific
// columns/tables that do not exist on the other base.
#[cfg(unix)]
fn assert_published_via_page(db: &Path, dir: Option<&Path>, title: &str, body: &str) {
    let (server, address) = match dir {
        Some(dir) => Server::start_in(db, dir),
        None => Server::start(db),
    };
    let (headers, page) = get(&address, "/articles/literal-path");
    assert!(headers.starts_with("http/1.1 200"), "{headers}");
    assert!(
        page.contains(title),
        "title missing from detail page: {page}"
    );
    assert!(page.contains(body), "body missing from detail page: {page}");
    drop(server);
}

// Filenames containing "?" or ":" can only be created on Unix. SQLite
// would otherwise treat some of these spellings as special paths
// (":memory:", "file:...?mode=memory...") instead of regular files.
#[cfg(unix)]
#[test]
fn uses_literal_regular_files_for_punctuation_and_special_sqlite_names() {
    // An absolute path with spaces, a hash and a question mark.
    {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("cms with spaces #1?.db");
        let file = tmp.path().join("article.txt");
        fs::write(&file, "Literal path body.").unwrap();
        let draft = [
            "draft",
            "--slug",
            "literal-path",
            "--title",
            "Literal Path",
            "--file",
            file.to_str().unwrap(),
        ];
        success(cli(&db, &draft));
        assert!(db.is_file());
        success(cli(&db, &["publish", "--slug", "literal-path"]));
        assert_published_via_page(&db, None, "Literal Path", "Literal path body.");
    }

    // Bare relative names must also stay regular files in the working
    // directory, readable by later invocations of the CLI and server.
    for name in [
        ":memory:",
        ":memory:?cache=shared",
        "file:cms.db?mode=memory&cache=shared",
        "file::memory:?cache=shared",
        "cms.db?mode=ro",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("article.txt");
        fs::write(&file, "Literal path body.").unwrap();
        let db = Path::new(name);
        let draft = [
            "draft",
            "--slug",
            "literal-path",
            "--title",
            "Literal Path",
            "--file",
            file.to_str().unwrap(),
        ];
        success(cli_in(db, tmp.path(), &draft));
        let expected = tmp.path().join(name);
        assert!(expected.is_file(), "{name}");
        success(cli_in(
            db,
            tmp.path(),
            &["publish", "--slug", "literal-path"],
        ));
        assert_published_via_page(db, Some(tmp.path()), "Literal Path", "Literal path body.");
    }

    // An empty path must not silently create a temporary database
    // whose contents vanish when the process exits.
    {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("article.txt");
        fs::write(&file, "Literal path body.").unwrap();
        let draft = [
            "draft",
            "--slug",
            "literal-path",
            "--title",
            "Literal Path",
            "--file",
            file.to_str().unwrap(),
        ];
        assert!(!cli_in(Path::new(""), tmp.path(), &draft).status.success());
    }
}

#[test]
fn draft_accepts_all_flag_dash_and_equals_forms() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("article.txt");
    fs::write(&file, "content").unwrap();
    let stored = |db: &Path, slug: &str, title: &str| {
        let connection = Connection::open(db).unwrap();
        let has_revisions: bool = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master
                  WHERE type = 'table' AND name = 'article_revisions')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        // Only the revisions schema keeps article text in revisions; the
        // translation writer keeps title/body on articles even at v3.
        let (stored_slug, stored_title, body): (String, String, String) = if has_revisions {
            connection
                .query_row(
                    "SELECT a.slug, r.title, r.body
                     FROM articles a JOIN article_revisions r ON r.id = a.draft_revision_id
                     WHERE a.slug = ?1",
                    [slug],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .unwrap()
        } else {
            connection
                .query_row(
                    "SELECT slug, title, body FROM articles WHERE slug = ?1",
                    [slug],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .unwrap()
        };
        assert_eq!(stored_slug, slug);
        assert_eq!(stored_title, title);
        assert_eq!(body, "content");
    };
    let mut case = 0;
    // Vary one flag at a time so each spelling is exercised for the
    // database, slug, title, and input file flags.
    for flag in ["db", "slug", "title", "file"] {
        for form in 0..4 {
            case += 1;
            let db = tmp.path().join(format!("vary-{case}.db"));
            let slug = format!("vary-{case}");
            let title = format!("Title {case} = details");
            let mut forms = [
                flag_form("db", db.to_str().unwrap(), 2),
                flag_form("slug", &slug, 2),
                flag_form("title", &title, 2),
                flag_form("file", file.to_str().unwrap(), 2),
            ];
            let index = match flag {
                "db" => 0,
                "slug" => 1,
                "title" => 2,
                _ => 3,
            };
            forms[index] = flag_form(
                flag,
                match flag {
                    "db" => db.to_str().unwrap(),
                    "slug" => &slug,
                    "title" => &title,
                    _ => file.to_str().unwrap(),
                },
                form,
            );
            let mut args = forms[0].clone();
            args.push("draft".to_owned());
            args.extend(forms[1].iter().chain(&forms[2]).chain(&forms[3]).cloned());
            success(run_args(&args));
            stored(&db, &slug, &title);
        }
    }
    // Use one spelling for every flag at a time, including the inline
    // equals forms back to back.
    for form in 0..4 {
        case += 1;
        let db = tmp.path().join(format!("same-{case}.db"));
        let slug = format!("same-{case}");
        let title = format!("Title {case} = details");
        let mut args = flag_form("db", db.to_str().unwrap(), form);
        args.push("draft".to_owned());
        args.extend(flag_form("slug", &slug, form));
        args.extend(flag_form("title", &title, form));
        args.extend(flag_form("file", file.to_str().unwrap(), form));
        success(run_args(&args));
        stored(&db, &slug, &title);
    }
}

#[test]
fn publish_accepts_all_slug_flag_dash_and_equals_forms() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("article.txt");
    fs::write(&file, "content").unwrap();
    for form in 0..4 {
        let db = tmp.path().join(format!("publish-{form}.db"));
        let slug = format!("publish-{form}");
        success(cli(
            &db,
            &[
                "draft",
                "--slug",
                &slug,
                "--title",
                "Title",
                "--file",
                file.to_str().unwrap(),
            ],
        ));
        let mut args = flag_form("db", db.to_str().unwrap(), form);
        args.push("publish".to_owned());
        args.extend(flag_form("slug", &slug, form));
        success(run_args(&args));
        let connection = Connection::open(&db).unwrap();
        let published_at: i64 = connection
            .query_row(
                "SELECT published_at FROM articles WHERE slug = ?1",
                [&slug],
                |row| row.get(0),
            )
            .unwrap();
        assert!(published_at > 0);
    }
}

#[test]
fn serve_accepts_all_addr_flag_dash_and_equals_forms() {
    let tmp = tempfile::tempdir().unwrap();
    for form in 0..4 {
        let db = tmp.path().join(format!("serve-{form}.db"));
        let mut args = flag_form("db", db.to_str().unwrap(), form);
        args.push("serve".to_owned());
        args.extend(flag_form("addr", "127.0.0.1:0", form));
        let (server, address) = Server::start_with(&db, None);
        let (headers, _) = get(&address, "/");
        assert!(headers.starts_with("http/1.1 200"), "{headers}");
        drop(server);
    }
}

#[test]
fn concurrent_first_open_initializes_once_for_two_servers() {
    let tmp = tempfile::tempdir().unwrap();
    let versions = |path: &Path| {
        let db =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let user: i64 = db
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        let schema: i64 = db
            .pragma_query_value(None, "schema_version", |row| row.get(0))
            .unwrap();
        assert!(user > 0 && schema > 0);
        (user, schema)
    };

    // Use a single cold start as the reference across schema upgrades.
    let control = tmp.path().join("single.db");
    drop(Server::start(&control));
    let expected = versions(&control);
    eprintln!(
        "single initialization user_version={} schema_version={}",
        expected.0, expected.1
    );

    let db = tmp.path().join("shared.db");
    let gate = std::sync::Barrier::new(2);
    let start = || {
        gate.wait();
        Server::start(&db)
    };
    let (first, second) = thread::scope(|scope| {
        let first = scope.spawn(start);
        let second = start();
        (first.join().unwrap(), second)
    });
    assert_eq!(versions(&db), expected);
    for (_, address) in [&first, &second] {
        let (headers, _) = get(address, "/");
        assert!(headers.starts_with("http/1.1 200"), "{headers}");
    }

    let file = tmp.path().join("body.txt");
    fs::write(&file, "Visible from both servers").unwrap();
    success(cli(
        &db,
        &[
            "draft",
            "--slug",
            "shared",
            "--title",
            "Shared",
            "--file",
            file.to_str().unwrap(),
        ],
    ));
    success(cli(&db, &["publish", "--slug", "shared"]));
    for (_, address) in [&first, &second] {
        let (headers, body) = get(address, "/articles/shared");
        assert!(headers.starts_with("http/1.1 200"), "{headers}");
        assert!(body.contains("Visible from both servers"));
    }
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
fn index_orders_tied_publication_times_by_slug_and_hides_drafts() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("fixture.db");
    let file = tmp.path().join("article.txt");
    fs::write(&file, "content").unwrap();
    for slug in ["zulu", "alpha", "mike"] {
        success(cli(
            &db,
            &[
                "draft",
                "-slug",
                slug,
                "-title",
                &format!("Title {slug}"),
                "-file",
                file.to_str().unwrap(),
            ],
        ));
    }
    success(cli(
        &db,
        &[
            "draft",
            "-slug",
            "draft-only",
            "-title",
            "Private headline",
            "-file",
            file.to_str().unwrap(),
        ],
    ));
    for slug in ["zulu", "alpha", "mike"] {
        success(cli(&db, &["publish", "-slug", slug]));
    }
    let timestamp = 1_700_000_000_i64;
    {
        let connection = Connection::open(&db).unwrap();
        connection
            .execute(
                "UPDATE articles SET published_at = ?1 WHERE slug IN ('zulu', 'alpha', 'mike')",
                [timestamp],
            )
            .unwrap();
    }

    let (server, address) = Server::start(&db);
    let (headers, index) = get(&address, "/");
    assert!(headers.starts_with("http/1.1 200"));
    let alpha = index.find("/articles/alpha").expect(&index);
    let mike = index.find("/articles/mike").expect(&index);
    let zulu = index.find("/articles/zulu").expect(&index);
    assert!(alpha < mike && mike < zulu, "{index}");
    assert!(!index.contains("/articles/draft-only"));
    assert!(!index.contains("Private headline"));
    drop(server);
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
fn reads_go_version_one_database_copy_without_exposing_its_draft() {
    let tmp = tempfile::tempdir().unwrap();
    let go_db = tmp.path().join("go-cms.db");
    Connection::open(&go_db)
        .unwrap()
        .execute_batch(include_str!("fixtures/go_cli_v1.sql"))
        .unwrap();
    let copy = tmp.path().join("rust-cms.db");
    fs::copy(&go_db, &copy).unwrap();

    let (_server, address) = Server::start(&copy);
    let (headers, index) = get(&address, "/");
    assert!(headers.starts_with("http/1.1 200"));
    assert!(index.contains("/articles/go-published"));
    assert!(!index.contains("Nháp từ Go"));

    let (headers, page) = get(&address, "/articles/go-published");
    assert!(headers.starts_with("http/1.1 200"));
    assert!(page.contains("Bài từ Go"));
    assert!(page.contains("Bài đã xuất bản từ Go."));

    let (headers, page) = get(&address, "/articles/go-draft");
    assert!(headers.starts_with("http/1.1 404"));
    assert!(headers.contains("cache-control: no-store"));
    assert!(!page.contains("Nháp từ Go"));

    success(cli(&copy, &["publish", "--slug", "go-draft"]));
    let (_, index) = get(&address, "/");
    assert!(index.contains("/articles/go-draft"));
    assert!(index.contains("Nháp từ Go"));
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
