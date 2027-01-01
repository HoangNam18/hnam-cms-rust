use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use rusqlite::Connection;

const BIN: &str = env!("CARGO_BIN_EXE_hnam-cms-rust");

fn cli(db: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .arg("-db")
        .arg(db)
        .args(args)
        .output()
        .unwrap()
}

fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn article_count(db: &Path) -> i64 {
    let connection = Connection::open(db).unwrap();
    connection
        .query_row("SELECT COUNT(*) FROM articles", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn dry_run_reports_conflicts_and_missing_media_without_writing_rows() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    let body = tmp.path().join("existing.txt");
    fs::write(&body, "already here").unwrap();
    success(cli(
        &db,
        &[
            "draft",
            "--slug",
            "already-there",
            "--title",
            "Existing",
            "--file",
            body.to_str().unwrap(),
        ],
    ));
    assert_eq!(article_count(&db), 1);
    let db_bytes_before = fs::read(&db).unwrap();

    let media = tmp.path().join("media");
    fs::create_dir(&media).unwrap();
    fs::write(media.join("present.jpg"), "jpeg").unwrap();
    let export = tmp.path().join("joomla-export.json");
    fs::write(
        &export,
        r#"[
            {"id": 1, "alias": "fresh-post", "title": "Fresh", "introtext": "a", "state": 1,
             "images": {"image_intro": "present.jpg", "image_fulltext": "gone.jpg"}},
            {"id": 2, "alias": "already-there", "title": "Dupe", "introtext": "b", "state": 1},
            {"id": 3, "alias": "fresh-post", "title": "Dupe", "introtext": "c", "state": 0},
            {"id": 4, "alias": "Bad Slug", "title": "Broken", "introtext": "d", "state": 1}
        ]"#,
    )
    .unwrap();

    let stdout = success(cli(
        &db,
        &[
            "import-dry-run",
            "--file",
            export.to_str().unwrap(),
            "--media-dir",
            media.to_str().unwrap(),
        ],
    ));
    assert!(stdout.contains("Total rows: 4"), "{stdout}");
    assert!(stdout.contains("Candidates: 1"), "{stdout}");
    assert!(stdout.contains("alias -> slug"), "{stdout}");
    assert!(stdout.contains("introtext + fulltext -> body"), "{stdout}");
    assert!(
        stdout.contains("slug already-there at rows 2 (already in database)"),
        "{stdout}"
    );
    assert!(stdout.contains("slug fresh-post at rows 1, 3"), "{stdout}");
    assert!(
        stdout.contains("row 1 (id 1) images.image_fulltext: gone.jpg (missing)"),
        "{stdout}"
    );
    assert!(stdout.contains("Missing media: 1"), "{stdout}");
    assert!(stdout.contains("Unchecked media: 0"), "{stdout}");
    assert!(
        !stdout.contains("row 1 (id 1) images.image_intro: present.jpg"),
        "present.jpg must not be reported as missing:\n{stdout}"
    );
    assert!(stdout.contains("row 4 (id 4) alias:"), "{stdout}");
    assert!(
        stdout.ends_with("No article rows were written.\n"),
        "{stdout}"
    );

    // The dry run neither added rows nor touched the database file.
    assert_eq!(article_count(&db), 1);
    assert_eq!(fs::read(&db).unwrap(), db_bytes_before);
}

#[test]
fn dry_run_does_not_create_a_database() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("never-created.db");
    let export = tmp.path().join("joomla-export.json");
    fs::write(
        &export,
        r#"[{"id": 1, "alias": "first-post", "title": "First", "introtext": "a", "state": 1}]"#,
    )
    .unwrap();

    let stdout = success(cli(
        &db,
        &["import-dry-run", "-file", export.to_str().unwrap()],
    ));
    assert!(stdout.contains("Candidates: 1"), "{stdout}");
    assert!(!db.exists(), "dry run created the database file");
}

#[test]
fn wxr_preview_maps_posts_in_order_without_touching_sqlite() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    let export = tmp.path().join("export.xml");
    fs::write(&export, include_str!("fixtures/wordpress.xml")).unwrap();
    let args = ["preview-wxr", export.to_str().unwrap()];

    let stdout = success(cli(&db, &args));
    assert!(!db.exists());
    assert!(!stdout.contains("Article body"));
    let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(
        report["counts"],
        serde_json::json!({
            "total": 6, "published": 1, "draft": 1, "unsupported": 3, "slug_conflicts": 1
        })
    );
    assert_eq!(report["field_mappings"]["wp:post_name"], "slug");
    assert_eq!(
        report["posts"],
        serde_json::json!([
            {"id":"17","title":"早安 & Welcome","slug":"first-post","type":"post","status":"publish"},
            {"id":"19","title":"Draft & notes","slug":"next-post","type":"post","status":"draft"}
        ])
    );
    assert_eq!(report["slug_conflicts"][0]["id"], "20");
    assert_eq!(report["unsupported"][0]["id"], "18");
    assert_eq!(report["unsupported"][1]["id"], "21");
    assert_eq!(report["unsupported"][2]["id"], "22");

    let connection = Connection::open(&db).unwrap();
    connection
        .execute_batch("CREATE TABLE marker (id INTEGER);")
        .unwrap();
    drop(connection);
    let before = fs::read(&db).unwrap();
    assert_eq!(success(cli(&db, &args)), stdout);
    assert_eq!(fs::read(&db).unwrap(), before);
}

#[test]
fn wxr_preview_rejects_malformed_xml_and_unrelated_feeds() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    let export = tmp.path().join("export.xml");
    for text in ["<rss><channel>", "<rss><channel><item/></channel></rss>"] {
        fs::write(&export, text).unwrap();
        let output = cli(&db, &["preview-wxr", export.to_str().unwrap()]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("WXR"));
        assert!(output.stdout.is_empty());
        assert!(!db.exists());
    }
}

#[test]
fn dry_run_rejects_a_malformed_export_file() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    let export = tmp.path().join("joomla-export.json");
    fs::write(&export, "{not json").unwrap();
    let output = cli(&db, &["import-dry-run", "--file", export.to_str().unwrap()]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Joomla export"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!db.exists());
}
