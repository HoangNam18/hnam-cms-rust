use std::{fs, path::Path, process::Command};

use rusqlite::Connection;
use serde_json::Value;

fn cli(db: &Path, args: &[&str], success: bool) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_hnam-cms-rust"))
        .arg("-db")
        .arg(db)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(result.status.success(), success, "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn keeps_a_separate_draft_and_retries_publication_without_a_second_event() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("cms.db");
    let body = tmp.path().join("article.txt");
    let file = body.to_str().unwrap();
    fs::write(&body, "First body").unwrap();
    cli(
        &db,
        &[
            "draft",
            "-slug",
            "demo",
            "-title",
            "First title",
            "-file",
            file,
        ],
        true,
    );
    cli(&db, &["publish", "-slug", "demo"], true);
    fs::write(&body, "Second body").unwrap();
    let edit = [
        "edit",
        "-slug",
        "demo",
        "-title",
        "Second title",
        "-file",
        file,
        "-version",
        "1",
    ];
    cli(&db, &edit, true);
    cli(&db, &edit, false);
    let history: Value =
        serde_json::from_str(&cli(&db, &["revisions", "-slug", "demo"], true)).unwrap();
    assert_eq!(history["lock_version"], 2);
    assert_ne!(
        history["draft_revision_id"],
        history["published_revision_id"]
    );
    assert_eq!(history["revisions"][0]["body"], "Second body");
    assert_eq!(history["revisions"][1]["body"], "First body");
    let stale = history["published_revision_id"].to_string();
    cli(
        &db,
        &[
            "publish",
            "-slug",
            "demo",
            "-revision",
            &stale,
            "-version",
            "1",
        ],
        false,
    );
    let target = history["draft_revision_id"].to_string();
    let publish = [
        "publish",
        "-slug",
        "demo",
        "-revision",
        &target,
        "-version",
        "2",
    ];
    cli(&db, &publish, true);
    cli(&db, &publish, true);
    let connection = Connection::open(&db).unwrap();
    let events: i64 = connection
        .query_row("SELECT count(*) FROM publication_events", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(events, 2);
}
