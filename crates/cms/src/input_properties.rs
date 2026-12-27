use crate::{
    auth::ClientError,
    content,
    editorial::{Block, Metadata, decode},
    sitemap::{SitemapEntry, canonical_article_url, render_entries},
};

struct Cases(u32);

impl Cases {
    fn pick(&mut self, count: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((self.0 >> 16) as usize) % count
    }
}

#[test]
fn accepts_slug_words_and_rejects_invalid_boundaries() {
    let mut cases = Cases(23);
    let alphabet = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let dir = tempfile::tempdir().unwrap();
    let mut db = content::open_for_write(&dir.path().join("cms.db")).unwrap();
    let mut create = |slug: &str| {
        content::create_draft(
            &mut db,
            slug,
            "Test article",
            "Article text",
            Metadata::default(),
        )
    };
    let invalid = |result: anyhow::Error| {
        assert!(matches!(result.downcast_ref(), Some(ClientError::Invalid)));
    };
    for count in 1..=40 {
        let slug: String = (0..count)
            .map(|_| char::from(alphabet[cases.pick(alphabet.len())]))
            .collect();
        create(&format!("{slug}-{slug}")).unwrap();
        for marker in [" ", "/", "\n", "\0", "_", "ạ", "A", "-"] {
            invalid(create(&format!("{slug}{marker}-{slug}")).unwrap_err());
        }
    }
    create(&"x".repeat(120)).unwrap();
    invalid(create(&"x".repeat(121)).unwrap_err());
    invalid(create("").unwrap_err());
}

#[test]
fn property_structured_blocks_round_trip_only_matching_text() {
    let tokens = ["a", " Việt", "&", "\n", "🙂", " <tag> "];
    let mut cases = Cases(41);
    for count in 1..=100 {
        let body: String = (0..count)
            .map(|_| tokens[cases.pick(tokens.len())])
            .collect();
        let value = serde_json::json!([{ "kind": "paragraph", "runs": [{ "text": &body }] }]);
        let metadata = Metadata {
            blocks: decode(Some(value.to_string())).unwrap(),
            ..Metadata::default()
        };
        let encoded = metadata.encode(&body).unwrap();
        let rebuilt = Metadata {
            blocks: decode(encoded.clone()).unwrap(),
            ..Metadata::default()
        };
        assert_eq!(rebuilt.encode(&body).unwrap(), encoded);
        assert!(metadata.encode(&format!("{body}!")).is_err());
    }
    let null = r#"[{"kind":"paragraph","runs":[{"text":"nul\u0000"}]}]"#;
    let metadata = Metadata {
        blocks: decode(Some(null.to_owned())).unwrap(),
        ..Metadata::default()
    };
    assert!(metadata.encode("nul\0").is_err());
    assert!(
        serde_json::from_slice::<Vec<Block>>(
            b"[{\"kind\":\"paragraph\",\"runs\":[{\"text\":\"\xff\"}]}]"
        )
        .is_err()
    );
}

#[test]
fn sitemap_escapes_sampled_text_and_quotes_in_one_location() {
    let tokens = [
        ("ạ", "ạ"),
        (" & ", " &amp; "),
        ("<tag>", "&lt;tag&gt;"),
        ("\"", "&quot;"),
        ("'", "&apos;"),
        ("\0", "\u{FFFD}"),
        ("\u{001F}", "\u{FFFD}"),
        ("\u{FFFE}", "\u{FFFD}"),
    ];
    let mut cases = Cases(53);
    for count in 1..=100 {
        let mut raw = String::new();
        let mut escaped = String::new();
        for _ in 0..count {
            let (token, entity) = tokens[cases.pick(tokens.len())];
            raw.push_str(token);
            escaped.push_str(entity);
        }
        let path = canonical_article_url("https://example.test", &raw);
        assert!(
            path.strip_prefix("https://example.test/articles/")
                .is_some_and(|tail| {
                    tail.bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'%')
                })
        );
        let sitemap = render_entries(&[SitemapEntry {
            loc: raw,
            lastmod: None,
        }]);
        assert_eq!(sitemap.matches("<loc>").count(), 1);
        assert!(sitemap.contains(&format!("<loc>{escaped}</loc>")));
    }
}
