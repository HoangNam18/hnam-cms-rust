use anyhow::{Result, ensure};
use regex_lite::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

use crate::auth::ClientError;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    kind: String,
    runs: Vec<Run>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    language: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    level: Option<u8>,
}

impl Block {
    pub(crate) fn heading_title(&self) -> Option<String> {
        (self.kind == "heading").then(|| {
            self.runs
                .iter()
                .map(|run| run.text.as_str())
                .collect::<String>()
                .trim()
                .to_owned()
        })
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Run {
    text: String,
    #[serde(default)]
    bold: bool,
    #[serde(default)]
    href: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    code: bool,
}

#[derive(Default)]
pub struct Metadata {
    pub author: Option<i64>,
    pub blocks: Option<Vec<Block>>,
    pub(crate) meta_description: Option<String>,
}

static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^https?://[a-zA-Z0-9.-]+(:[0-9]{1,5})?([/?#][^[:space:][:cntrl:]<>"\\]*)?$"#)
        .expect("valid link pattern")
});

fn valid_link(href: &str) -> bool {
    if href.is_empty() {
        return true;
    }
    if href.len() > 2048
        || href.contains(['<', '>', '"', '\\'])
        || href.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return false;
    }
    if href.starts_with('/') {
        return !href.starts_with("//");
    }
    LINK.is_match(href)
}

const MAX_CODE_BYTES: usize = 64 << 10;

static CODE_LANGUAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_+-]{0,31}$").expect("valid code language pattern")
});

impl Metadata {
    pub fn encode(&self, body: &str) -> Result<Option<String>> {
        let Some(blocks) = &self.blocks else {
            return Ok(None);
        };
        let mut plain = String::new();
        for (i, block) in blocks.iter().enumerate() {
            ensure!(
                matches!(
                    block.kind.as_str(),
                    "paragraph"
                        | "heading"
                        | "bullet"
                        | "blockquote"
                        | "ordered"
                        | "divider"
                        | "code"
                ),
                ClientError::Invalid
            );
            ensure!(
                block.kind != "divider" || block.runs.is_empty(),
                ClientError::Invalid
            );
            if let Some(level) = block.level {
                ensure!(
                    block.kind == "heading" && matches!(level, 2 | 3),
                    ClientError::Invalid
                );
            }
            if block.kind == "code" {
                ensure!(
                    block.runs.len() <= 1
                        && (block.language.is_empty() || CODE_LANGUAGE.is_match(&block.language))
                        && block.runs.iter().all(|run| run.text.len() <= MAX_CODE_BYTES
                            && !run.bold
                            && !run.italic
                            && !run.code
                            && run.href.is_empty()),
                    ClientError::Invalid
                );
            } else {
                ensure!(block.language.is_empty(), ClientError::Invalid);
            }
            if i > 0 {
                plain.push('\n')
            }
            for run in &block.runs {
                ensure!(
                    !run.text.is_empty() && !run.text.contains('\0') && valid_link(&run.href),
                    ClientError::Invalid
                );
                plain.push_str(&run.text);
            }
        }
        ensure!(plain == body, ClientError::Invalid);
        Ok(Some(serde_json::to_string(&blocks)?))
    }
}

pub fn decode(raw: Option<String>) -> Result<Option<Vec<Block>>> {
    Ok(raw.map(|value| serde_json::from_str(&value)).transpose()?)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    state: String,
    q: String,
    page: Option<i64>,
}

#[derive(Serialize)]
pub struct Listing {
    items: Vec<Item>,
    total: i64,
}

#[derive(Serialize)]
struct Item {
    slug: String,
    title: String,
    revision: i64,
    created_at: Option<i64>,
    author: Option<String>,
    state: String,
}

pub fn list(db: &Connection, filter: Filter) -> Result<Listing> {
    let page = filter.page.unwrap_or(1);
    ensure!(
        (1..=1_000_000).contains(&page)
            && filter.q.len() <= 1024
            && matches!(
                filter.state.as_str(),
                "" | "draft" | "published" | "modified"
            ),
        ClientError::Invalid
    );
    let mut statement = db.prepare(include_str!("list.sql"))?;
    let mut rows = statement.query(params![filter.state, filter.q.trim(), (page - 1) * 10])?;
    let mut listing = Listing {
        items: Vec::new(),
        total: 0,
    };
    while let Some(row) = rows.next()? {
        listing.total = row.get(6)?;
        let state: String = row.get(5)?;
        if state.is_empty() {
            continue;
        }
        listing.items.push(Item {
            slug: row.get(0)?,
            title: row.get(1)?,
            revision: row.get(2)?,
            created_at: row.get(3)?,
            author: row.get(4)?,
            state,
        });
    }
    Ok(listing)
}

pub struct Preview {
    pub title: String,
    pub body: String,
    pub blocks: Option<Vec<Block>>,
    pub(crate) meta_description: Option<String>,
}

pub fn preview(db: &Connection, slug: &str, id: i64) -> Result<Preview> {
    let (title, body, raw, meta_description) = db
        .query_row(
            "SELECT r.title, r.body, r.blocks, d.description FROM article_revisions r
          JOIN articles a ON a.id=r.article_id LEFT JOIN revision_descriptions d ON d.revision_id=r.id WHERE a.slug=?1 AND r.id=?2",
            params![slug, id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?
        .ok_or(ClientError::NotFound)?;
    Ok(Preview {
        title,
        body,
        blocks: decode(raw)?,
        meta_description,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structured_draft_links_and_plain_text() {
        for (href, valid) in [
            ("https://example.org/read?id=1&lang=vi", true),
            ("http://example.org", true),
            ("javascript:void(0)", false),
            ("https://example.org/\nline", false),
            ("//example.org", false),
            ("https://guest@example.org/", false),
        ] {
            let metadata = Metadata {
                author: None,
                meta_description: None,
                blocks: Some(vec![Block {
                    kind: "paragraph".into(),
                    language: String::new(),
                    level: None,
                    runs: vec![Run {
                        text: "Đọc".into(),
                        href: href.into(),
                        bold: true,
                        italic: false,
                        code: false,
                    }],
                }]),
            };
            assert_eq!(metadata.encode("Đọc").is_ok(), valid, "{href}");
            assert!(metadata.encode("Khác").is_err());
        }
    }

    #[test]
    fn rejected_links_leave_the_revision_history_unchanged() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = crate::content::open_for_write(&tmp.path().join("cms.db"))?;
        let slug = "link-fixture";
        crate::content::create_draft(
            &mut db,
            slug,
            "Link fixture",
            "Initial text",
            Metadata::default(),
        )?;
        let mut edit = |href: &str, version| {
            let blocks = decode(Some(
                serde_json::json!([{
                    "kind": "paragraph", "runs": [{"text": "Read more", "href": href}]
                }])
                .to_string(),
            ))?;
            crate::revisions::save_draft(
                &mut db,
                slug,
                "Link fixture",
                "Read more",
                version,
                Metadata {
                    blocks,
                    ..Metadata::default()
                },
            )
        };
        let oversized = "/".to_owned() + &"a".repeat(2048);
        for href in [
            "javascript:",
            "JaVaScRiPt:",
            "data:",
            "vbscript:",
            "ftp://example.test",
            " https://example.test",
            "https://example.test/\titem",
            "https://example.test/\nitem",
            "/news/\u{a0}item",
            "/news/\0item",
            "//example.test/path",
            "/\\example.test/path",
            "https://user@example.test",
            &oversized,
        ] {
            let error = edit(href, 1).expect_err("invalid href written to history");
            assert!(matches!(error.downcast_ref(), Some(ClientError::Invalid)));
        }
        for (version, href) in [
            "https://example.test/?q=one&lang=vi",
            "http://example.test",
            "/articles/site-news?q=1#start",
            "/",
        ]
        .into_iter()
        .enumerate()
        {
            edit(href, i64::try_from(version)? + 1)?;
        }
        let history = crate::revisions::history(&db, slug)?;
        let value = serde_json::to_value(history)?;
        assert_eq!(value["lock_version"], 5);
        assert_eq!(value["revisions"].as_array().unwrap().len(), 5);
        Ok(())
    }

    #[test]
    fn list_past_last_page_keeps_total() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = crate::content::open_for_write(&tmp.path().join("test.db"))?;
        crate::content::create_draft(&mut db, "tin", "Hà Nội", "Bài viết", Metadata::default())?;
        let page = list(
            &db,
            Filter {
                state: "draft".into(),
                q: "Hà Nội".into(),
                page: Some(2),
            },
        )?;
        assert!(page.items.is_empty());
        assert_eq!(page.total, 1);
        Ok(())
    }
}
