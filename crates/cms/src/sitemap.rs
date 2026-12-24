use std::{
    fmt::Write as _,
    net::{IpAddr, SocketAddr},
};

use anyhow::{Context, Result, ensure};
use axum::http::Uri;
use chrono::DateTime;

use crate::content::ArticleSummary;

pub const SITEMAP_NAMESPACE: &str = "http://www.sitemaps.org/schemas/sitemap/0.9";

pub struct SitemapEntry {
    pub loc: String,
    pub lastmod: Option<String>,
}

fn is_loopback_host(host: &str) -> bool {
    host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

pub fn validate_origin(origin: &str) -> Result<()> {
    let uri: Uri = origin.parse()?;
    let valid = match (uri.scheme_str(), uri.authority()) {
        (Some(scheme), Some(auth)) => {
            !auth.as_str().contains('@')
                && (scheme == "https" || (scheme == "http" && is_loopback_host(auth.host())))
                && origin == format!("{scheme}://{auth}")
        }
        _ => false,
    };
    ensure!(
        valid,
        "origin must be an HTTPS origin or an HTTP loopback origin with no trailing slash"
    );
    Ok(())
}

pub fn canonical_origin(address: SocketAddr, origin: Option<&str>) -> Result<Option<String>> {
    if let Some(origin) = origin {
        validate_origin(origin)?;
        return Ok(Some(origin.to_owned()));
    }
    if address.ip().is_loopback() {
        return Ok(Some(format!("http://{address}")));
    }
    Ok(None)
}

fn encode_path_segment(segment: &str) -> String {
    let mut encoded = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~');
        if unreserved {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

pub fn canonical_article_url(origin: &str, slug: &str) -> String {
    format!("{origin}/articles/{}", encode_path_segment(slug))
}

pub fn escape_xml(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\t'
            | '\n'
            | '\r'
            | '\u{20}'..='\u{D7FF}'
            | '\u{E000}'..='\u{FFFD}'
            | '\u{10000}'..='\u{10FFFF}' => escaped.push(ch),
            _ => escaped.push('\u{FFFD}'),
        }
    }
    escaped
}

pub fn render_entries(entries: &[SitemapEntry]) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    if entries.is_empty() {
        let _ = writeln!(out, "<urlset xmlns=\"{SITEMAP_NAMESPACE}\"></urlset>");
        return out;
    }
    let _ = writeln!(out, "<urlset xmlns=\"{SITEMAP_NAMESPACE}\">");
    for entry in entries {
        out.push_str("  <url>\n");
        let _ = writeln!(out, "    <loc>{}</loc>", escape_xml(&entry.loc));
        if let Some(lastmod) = &entry.lastmod {
            let _ = writeln!(out, "    <lastmod>{}</lastmod>", escape_xml(lastmod));
        }
        out.push_str("  </url>\n");
    }
    out.push_str("</urlset>\n");
    out
}

pub fn render(origin: &str, articles: &[ArticleSummary]) -> Result<String> {
    let mut entries = Vec::with_capacity(articles.len());
    for article in articles {
        let date = DateTime::from_timestamp(article.published_at, 0)
            .context("invalid publication time")?;
        entries.push(SitemapEntry {
            loc: canonical_article_url(origin, &article.slug),
            lastmod: Some(date.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
        });
    }
    Ok(render_entries(&entries))
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::{SitemapEntry, canonical_origin, escape_xml, render, render_entries};
    use crate::content::ArticleSummary;

    #[test]
    fn escapes_all_xml_special_characters() {
        let raw = "https://example.com/articles/a&b?x=<tag>&y=\"quoted\"&z='single'";
        assert_eq!(
            escape_xml(raw),
            "https://example.com/articles/a&amp;b?x=&lt;tag&gt;&amp;y=&quot;quoted&quot;&amp;z=&apos;single&apos;"
        );

        let injected =
            "https://example.com/articles/a&b</loc><url><loc>https://evil.test</loc></url>";
        let xml = render_entries(&[SitemapEntry {
            loc: injected.to_owned(),
            lastmod: Some("2026-12-17T02:00:00Z".to_owned()),
        }]);
        assert_eq!(xml.matches("<url>").count(), 1);
        assert_eq!(xml.matches("<loc>").count(), 1);
        assert!(xml.contains("&amp;b&lt;/loc&gt;&lt;url&gt;&lt;loc&gt;"));
        assert!(!xml.contains("https://evil.test</loc>"));
    }

    #[test]
    fn renders_empty_and_published_entries_in_order() {
        let empty = render("https://example.com", &[]).unwrap();
        assert_eq!(
            empty,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\"></urlset>\n"
        );

        let articles = vec![
            ArticleSummary {
                slug: "second-post".to_owned(),
                title: "Second".to_owned(),
                published_at: 1_700_000_200,
                language: "vi".to_owned(),
                translation_id: "second-post".to_owned(),
            },
            ArticleSummary {
                slug: "first-post".to_owned(),
                title: "First".to_owned(),
                published_at: 1_700_000_100,
                language: "vi".to_owned(),
                translation_id: "first-post".to_owned(),
            },
        ];
        let xml = render("https://example.com", &articles).unwrap();
        let expected = "\
<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">
  <url>
    <loc>https://example.com/articles/second-post</loc>
    <lastmod>2023-11-14T22:16:40Z</lastmod>
  </url>
  <url>
    <loc>https://example.com/articles/first-post</loc>
    <lastmod>2023-11-14T22:15:00Z</lastmod>
  </url>
</urlset>
";
        assert_eq!(xml, expected);
    }

    #[test]
    fn validates_configured_and_default_origins() {
        let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8098);
        let public_bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8098);

        assert_eq!(
            canonical_origin(loopback, None).unwrap().as_deref(),
            Some("http://127.0.0.1:8098")
        );
        assert_eq!(canonical_origin(public_bind, None).unwrap(), None);
        assert_eq!(
            canonical_origin(public_bind, Some("https://news.example.com"))
                .unwrap()
                .as_deref(),
            Some("https://news.example.com")
        );

        for invalid in [
            "http://news.example.com",
            "https://news.example.com/",
            "https://news.example.com/subpath",
            "https://user:pass@news.example.com",
            "ftp://news.example.com",
        ] {
            assert!(
                canonical_origin(loopback, Some(invalid)).is_err(),
                "expected invalid origin: {invalid}"
            );
        }
    }
}
