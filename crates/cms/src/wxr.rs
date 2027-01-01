//! Preview the posts in a small WordPress eXtended RSS export without opening SQLite.

use std::collections::HashSet;

use anyhow::{Context, Result, ensure};
use roxmltree::Document;
use serde_json::{Value, json};

use crate::content;

pub fn preview(export: &str) -> Result<Value> {
    let document = Document::parse(export).context("parse WXR export")?;
    let rss = document.root_element();
    ensure!(rss.has_tag_name("rss"), "expected a WXR RSS export");
    let channel = rss
        .children()
        .find(|node| node.has_tag_name("channel"))
        .context("missing WXR channel")?;
    let wp = channel
        .namespaces()
        .map(|ns| ns.uri())
        .find(|uri| {
            matches!(
                *uri,
                "http://wordpress.org/export/1.0/"
                    | "http://wordpress.org/export/1.1/"
                    | "http://wordpress.org/export/1.2/"
            )
        })
        .context("missing WordPress export namespace in WXR channel")?;

    let mut posts = Vec::new();
    let mut unsupported = Vec::new();
    let mut conflicts = Vec::new();
    let mut slugs = HashSet::new();
    let mut published = 0;

    for item in channel.children().filter(|node| node.has_tag_name("item")) {
        let field = |namespace, name| {
            item.children()
                .find(|node| {
                    node.is_element()
                        && node.tag_name().namespace() == namespace
                        && node.tag_name().name() == name
                })
                .and_then(|node| node.text())
                .unwrap_or_default()
        };
        let slug = field(Some(wp), "post_name");
        let kind = field(Some(wp), "post_type");
        let status = field(Some(wp), "status");
        let mut entry = json!({
            "id": field(Some(wp), "post_id"),
            "title": field(None, "title"),
            "slug": slug,
            "type": kind,
            "status": status,
        });

        let reason = if kind != "post" {
            Some("unsupported post type")
        } else if !matches!(status, "publish" | "draft") {
            Some("unsupported post status")
        } else if content::validate_slug(slug).is_err() {
            Some("invalid slug")
        } else {
            None
        };

        // Only eligible posts can reserve a slug. Keep the first in export order.
        if let Some(reason) = reason {
            entry["reason"] = json!(reason);
            unsupported.push(entry);
        } else if !slugs.insert(slug) {
            conflicts.push(entry);
        } else {
            if status == "publish" {
                published += 1;
            }
            posts.push(entry);
        }
    }

    Ok(json!({
        "counts": {
            "total": posts.len() + unsupported.len() + conflicts.len(),
            "published": published,
            "draft": posts.len() - published,
            "unsupported": unsupported.len(),
            "slug_conflicts": conflicts.len(),
        },
        "field_mappings": {
            "wp:post_id": "id",
            "title": "title",
            "wp:post_name": "slug",
            "wp:post_type": "type",
            "wp:status": "status",
        },
        "posts": posts,
        "unsupported": unsupported,
        "slug_conflicts": conflicts,
    }))
}
