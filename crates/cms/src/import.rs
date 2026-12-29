//! Dry-run import of a synthetic Joomla article export.
//!
//! The export is a JSON array of objects mirroring the columns of Joomla's
//! content table (`#__content`): `id`, `alias`, `title`, `introtext`,
//! `fulltext`, `state`, `created`, and `images` (an object with
//! `image_intro` / `image_fulltext` paths). Parsing produces typed
//! [`ArticleCandidate`] records for rows that pass validation and collects
//! row-level [`RowError`]s for the rest, plus [`SlugConflict`]s and
//! [`MediaFinding`] references. Nothing here writes article rows: the dry
//! run takes the slugs already in the database as plain data and a media
//! root to stat files against, and touches neither.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::Path,
};

use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use serde::Deserialize;
use serde_json::Value;

use crate::content;

/// A source field and the CMS field it is mapped to in a candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedField {
    pub source: &'static str,
    pub target: &'static str,
}

/// Joomla export fields and where each one lands in a candidate record.
pub const MAPPED_FIELDS: &[MappedField] = &[
    MappedField {
        source: "id",
        target: "source_id",
    },
    MappedField {
        source: "alias",
        target: "slug",
    },
    MappedField {
        source: "title",
        target: "title",
    },
    MappedField {
        source: "introtext + fulltext",
        target: "body",
    },
    MappedField {
        source: "state",
        target: "published (1) / draft (0)",
    },
    MappedField {
        source: "created",
        target: "created",
    },
    MappedField {
        source: "images.image_intro",
        target: "media",
    },
    MappedField {
        source: "images.image_fulltext",
        target: "media",
    },
];

/// A Joomla row translated to CMS fields. Candidates passed every check,
/// so a real import could write them as-is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArticleCandidate {
    pub source_id: i64,
    pub slug: String,
    pub title: String,
    pub body: String,
    pub published: bool,
    pub created: Option<String>,
    pub media: Vec<String>,
}

/// The kind of a row-level problem, so callers can branch on what went
/// wrong without parsing English messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowErrorKind {
    /// A field value failed validation or the row could not be parsed.
    Invalid,
    /// The slug repeats an earlier export row.
    DuplicateInExport,
    /// The slug already exists in the target database.
    AlreadyInDatabase,
}

/// A single validation problem on a single export row. Rows are counted
/// from 1 in export order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowError {
    pub row: usize,
    pub source_id: Option<i64>,
    pub field: &'static str,
    pub kind: RowErrorKind,
    pub message: String,
}

/// What a media reference resolution found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaStatus {
    /// The reference is not a file under the supplied media root (or is
    /// an absolute path or escapes the root with `..`).
    Missing,
    /// No media root was supplied, so the reference could not be
    /// checked at all.
    Unchecked,
}

impl MediaStatus {
    fn label(self) -> &'static str {
        match self {
            MediaStatus::Missing => "missing",
            MediaStatus::Unchecked => "unchecked",
        }
    }
}

/// A media path referenced by a row, with whether the file is missing
/// or simply unchecked because no media root was supplied. Media
/// findings do not stop the row from becoming a candidate; they are
/// reported so the operator can copy the files over before a real
/// import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaFinding {
    pub row: usize,
    pub source_id: Option<i64>,
    pub field: &'static str,
    pub reference: String,
    pub status: MediaStatus,
}

/// A slug claimed by more than one export row, or already present in the
/// database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlugConflict {
    pub slug: String,
    pub rows: Vec<usize>,
    pub source_ids: Vec<Option<i64>>,
    pub existing: bool,
}

/// The outcome of a dry run over one export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DryRunReport {
    pub total_rows: usize,
    pub candidates: Vec<ArticleCandidate>,
    pub errors: Vec<RowError>,
    pub media_findings: Vec<MediaFinding>,
    pub slug_conflicts: Vec<SlugConflict>,
}

impl DryRunReport {
    /// Human-readable report: mapped fields, slug conflicts, missing
    /// media, and row errors.
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str("Joomla import dry run\n");
        out.push_str(&format!("Total rows: {}\n", self.total_rows));
        out.push_str(&format!("Candidates: {}\n", self.candidates.len()));
        out.push_str("Mapped fields:\n");
        for field in MAPPED_FIELDS {
            out.push_str(&format!("  {} -> {}\n", field.source, field.target));
        }
        out.push_str(&format!("Slug conflicts: {}\n", self.slug_conflicts.len()));
        if self.slug_conflicts.is_empty() {
            out.push_str("  none\n");
        }
        for conflict in &self.slug_conflicts {
            let rows = conflict
                .rows
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let existing = if conflict.existing {
                " (already in database)"
            } else {
                ""
            };
            out.push_str(&format!(
                "  slug {} at rows {}{}\n",
                conflict.slug, rows, existing
            ));
        }
        let missing_count = self
            .media_findings
            .iter()
            .filter(|finding| finding.status == MediaStatus::Missing)
            .count();
        let unchecked_count = self.media_findings.len() - missing_count;
        out.push_str(&format!("Missing media: {missing_count}\n"));
        out.push_str(&format!("Unchecked media: {unchecked_count}\n"));
        if self.media_findings.is_empty() {
            out.push_str("  none\n");
        }
        for finding in &self.media_findings {
            out.push_str(&format!(
                "  {} {}: {} ({})\n",
                locate(finding.row, finding.source_id),
                finding.field,
                finding.reference,
                finding.status.label()
            ));
        }
        out.push_str(&format!("Row errors: {}\n", self.errors.len()));
        if self.errors.is_empty() {
            out.push_str("  none\n");
        }
        for error in &self.errors {
            out.push_str(&format!(
                "  {} {}: {}\n",
                locate(error.row, error.source_id),
                error.field,
                error.message
            ));
        }
        out.push_str("No article rows were written.\n");
        out
    }
}

impl fmt::Display for DryRunReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}

fn locate(row: usize, source_id: Option<i64>) -> String {
    match source_id {
        Some(id) => format!("row {row} (id {id})"),
        None => format!("row {row}"),
    }
}

#[derive(Debug, Deserialize)]
struct JoomlaRow {
    id: Option<i64>,
    alias: Option<String>,
    title: Option<String>,
    #[serde(default)]
    introtext: String,
    #[serde(default)]
    fulltext: String,
    #[serde(default)]
    state: i64,
    #[serde(default)]
    created: Option<String>,
    images: Option<serde_json::Value>,
}

struct ConflictBuilder {
    rows: Vec<usize>,
    source_ids: Vec<Option<i64>>,
    existing: bool,
}

/// Parse a synthetic Joomla export and validate every row without writing
/// anything. `existing_slugs` are the slugs already in the target
/// database; `media_dir`, when given, is the root that referenced media
/// paths are resolved against.
pub fn dry_run(
    export: &str,
    existing_slugs: &BTreeSet<String>,
    media_dir: Option<&Path>,
) -> Result<DryRunReport> {
    let values: Vec<Value> =
        serde_json::from_str(export).context("parse Joomla export as a JSON array of rows")?;

    let mut candidates = Vec::new();
    let mut errors: Vec<RowError> = Vec::new();
    let mut media_findings = Vec::new();
    let mut conflicts: BTreeMap<String, ConflictBuilder> = BTreeMap::new();
    let mut first_row_by_slug: BTreeMap<String, usize> = BTreeMap::new();

    for (index, value) in values.iter().enumerate() {
        let row_number = index + 1;
        let source_id = value.get("id").and_then(Value::as_i64);
        let parsed: JoomlaRow = match serde_json::from_value(value.clone()) {
            Ok(parsed) => parsed,
            Err(error) => {
                errors.push(RowError {
                    row: row_number,
                    source_id,
                    field: "row",
                    kind: RowErrorKind::Invalid,
                    message: format!("cannot parse row: {error}"),
                });
                continue;
            }
        };
        let errors_before = errors.len();
        let mut push_error = |field: &'static str, kind: RowErrorKind, message: String| {
            errors.push(RowError {
                row: row_number,
                source_id: parsed.id,
                field,
                kind,
                message,
            });
        };

        if parsed.id.is_none() {
            push_error("id", RowErrorKind::Invalid, "id is required".to_owned());
        }

        let slug = match &parsed.alias {
            Some(alias) => match content::validate_slug(alias) {
                Ok(()) => Some(alias.clone()),
                Err(error) => {
                    push_error("alias", RowErrorKind::Invalid, format!("{error:#}"));
                    None
                }
            },
            None => {
                push_error(
                    "alias",
                    RowErrorKind::Invalid,
                    "alias is required".to_owned(),
                );
                None
            }
        };

        let title = match &parsed.title {
            Some(title) => match content::validate_title(title) {
                Ok(()) => Some(title.trim().to_owned()),
                Err(error) => {
                    push_error("title", RowErrorKind::Invalid, error.to_string());
                    None
                }
            },
            None => {
                push_error(
                    "title",
                    RowErrorKind::Invalid,
                    "title is required".to_owned(),
                );
                None
            }
        };

        let body = join_body(&parsed.introtext, &parsed.fulltext);
        if let Err(error) = content::validate_body(&body) {
            push_error("body", RowErrorKind::Invalid, error.to_string());
        }

        let published = match parsed.state {
            0 => Some(false),
            1 => Some(true),
            state => {
                push_error(
                    "state",
                    RowErrorKind::Invalid,
                    format!("state must be 0 (unpublished) or 1 (published), got {state}"),
                );
                None
            }
        };

        let created = match &parsed.created {
            Some(created) if !created.trim().is_empty() => {
                let created = created.trim().to_owned();
                if valid_created(&created) {
                    Some(created.clone())
                } else {
                    push_error(
                        "created",
                        RowErrorKind::Invalid,
                        format!("created must be YYYY-MM-DD HH:MM:SS or RFC 3339, got {created}"),
                    );
                    None
                }
            }
            _ => None,
        };

        let media = media_references(parsed.images.as_ref());
        for (field, reference) in &media {
            if let Some(status) = media_status(reference, media_dir) {
                media_findings.push(MediaFinding {
                    row: row_number,
                    source_id: parsed.id,
                    field,
                    reference: reference.clone(),
                    status,
                });
            }
        }

        if let Some(slug) = &slug {
            let builder = conflicts.entry(slug.clone()).or_insert(ConflictBuilder {
                rows: Vec::new(),
                source_ids: Vec::new(),
                existing: false,
            });
            builder.rows.push(row_number);
            builder.source_ids.push(parsed.id);
            if existing_slugs.contains(slug) {
                builder.existing = true;
                push_error(
                    "alias",
                    RowErrorKind::AlreadyInDatabase,
                    format!("slug already exists in the database: {slug}"),
                );
            } else if let Some(first_row) = first_row_by_slug.get(slug) {
                push_error(
                    "alias",
                    RowErrorKind::DuplicateInExport,
                    format!("duplicate slug in export (first seen at row {first_row}): {slug}"),
                );
            }
            first_row_by_slug.entry(slug.clone()).or_insert(row_number);
        }

        if errors.len() == errors_before {
            candidates.push(ArticleCandidate {
                source_id: parsed.id.unwrap_or_default(),
                slug: slug.unwrap_or_default(),
                title: title.unwrap_or_default(),
                body,
                published: published.unwrap_or_default(),
                created,
                media: media.into_iter().map(|(_, reference)| reference).collect(),
            });
        }
    }

    let slug_conflicts = conflicts
        .into_iter()
        .filter(|(_, builder)| builder.rows.len() > 1 || builder.existing)
        .map(|(slug, builder)| SlugConflict {
            slug,
            rows: builder.rows,
            source_ids: builder.source_ids,
            existing: builder.existing,
        })
        .collect();

    Ok(DryRunReport {
        total_rows: values.len(),
        candidates,
        errors,
        media_findings,
        slug_conflicts,
    })
}

fn join_body(introtext: &str, fulltext: &str) -> String {
    [introtext.trim(), fulltext.trim()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn image_paths(images: &serde_json::Value) -> (String, String) {
    let string = |value: Option<&serde_json::Value>| -> String {
        value
            .and_then(|value| value.as_str())
            .map(str::to_owned)
            .unwrap_or_default()
    };
    (
        string(images.get("image_intro")),
        string(images.get("image_fulltext")),
    )
}

fn media_references(images: Option<&serde_json::Value>) -> Vec<(&'static str, String)> {
    let Some(images) = images else {
        return Vec::new();
    };
    let (intro, fulltext) = match images {
        serde_json::Value::Object(_) => image_paths(images),
        serde_json::Value::String(encoded) => {
            match serde_json::from_str::<serde_json::Value>(encoded) {
                Ok(parsed) => image_paths(&parsed),
                Err(_) => (encoded.clone(), String::new()),
            }
        }
        _ => (String::new(), String::new()),
    };
    let mut references = Vec::new();
    for (field, path) in [
        ("images.image_intro", intro.as_str()),
        ("images.image_fulltext", fulltext.as_str()),
    ] {
        let path = path.trim();
        if !path.is_empty() {
            references.push((field, path.to_owned()));
        }
    }
    references
}

fn media_status(reference: &str, media_dir: Option<&Path>) -> Option<MediaStatus> {
    let Some(media_dir) = media_dir else {
        return Some(MediaStatus::Unchecked);
    };
    let relative = Path::new(reference);
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Some(MediaStatus::Missing);
    }
    (!media_dir.join(relative).is_file()).then_some(MediaStatus::Missing)
}

fn valid_created(value: &str) -> bool {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S").is_ok()
        || NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S").is_ok()
        || NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
        || DateTime::parse_from_rfc3339(value).is_ok()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn slugs(values: &[&str]) -> BTreeSet<String> {
        values.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn maps_fields_and_keeps_valid_rows_as_candidates() {
        let export = r#"[
            {"id": 7, "alias": "hello-world", "title": " Hello ", "introtext": "Intro.",
             "fulltext": "Full text.", "state": 1, "created": "2024-01-15 10:30:00",
             "images": {"image_intro": "images/hello.jpg", "image_fulltext": ""}},
            {"id": 8, "alias": "draft-post", "title": "Draft", "introtext": "Only intro.",
             "state": 0}
        ]"#;
        let report = dry_run(export, &slugs(&[]), None).unwrap();
        assert_eq!(report.total_rows, 2);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.candidates.len(), 2);
        let first = &report.candidates[0];
        assert_eq!(first.source_id, 7);
        assert_eq!(first.slug, "hello-world");
        assert_eq!(first.title, "Hello");
        assert_eq!(first.body, "Intro.\n\nFull text.");
        assert!(first.published);
        assert_eq!(first.created.as_deref(), Some("2024-01-15 10:30:00"));
        assert_eq!(first.media, ["images/hello.jpg"]);
        let second = &report.candidates[1];
        assert_eq!(second.body, "Only intro.");
        assert!(!second.published);
    }

    #[test]
    fn collects_row_errors_without_losing_other_rows() {
        let export = r#"[
            {"id": 1, "alias": "Bad Slug", "title": "T", "introtext": "b", "state": 0},
            {"id": 2, "alias": "ok-slug", "title": "Nice", "introtext": "body", "state": 1},
            {"alias": "no-id", "title": "T", "introtext": "b", "state": 0},
            {"id": 4, "alias": "no-body", "title": "T", "introtext": " ", "fulltext": "", "state": 3},
            {"id": "five", "alias": "bad-type", "title": "T", "introtext": "b"}
        ]"#;
        let report = dry_run(export, &slugs(&[]), None).unwrap();
        assert_eq!(report.total_rows, 5);
        assert_eq!(report.candidates.len(), 1);
        assert_eq!(report.candidates[0].slug, "ok-slug");
        let fields: Vec<(usize, &str)> = report
            .errors
            .iter()
            .map(|error| (error.row, error.field))
            .collect();
        assert_eq!(
            fields,
            [
                (1, "alias"),
                (3, "id"),
                (4, "body"),
                (4, "state"),
                (5, "row"),
            ]
        );
        assert_eq!(report.errors[1].source_id, None);
        assert_eq!(report.errors[2].source_id, Some(4));
        assert_eq!(report.errors[4].source_id, None);
    }

    #[test]
    fn reports_duplicate_and_existing_slug_conflicts() {
        let export = r#"[
            {"id": 1, "alias": "dup-slug", "title": "One", "introtext": "a", "state": 1},
            {"id": 2, "alias": "dup-slug", "title": "Two", "introtext": "b", "state": 1},
            {"id": 3, "alias": "already-there", "title": "Three", "introtext": "c", "state": 1}
        ]"#;
        let report = dry_run(export, &slugs(&["already-there"]), None).unwrap();
        assert_eq!(report.candidates.len(), 1);
        assert_eq!(report.candidates[0].source_id, 1);
        assert_eq!(report.slug_conflicts.len(), 2);
        // Conflicts are sorted by slug.
        let existing = &report.slug_conflicts[0];
        assert_eq!(existing.slug, "already-there");
        let duplicate = &report.slug_conflicts[1];
        assert_eq!(duplicate.slug, "dup-slug");
        assert_eq!(duplicate.rows, [1, 2]);
        assert_eq!(duplicate.source_ids, [Some(1), Some(2)]);
        assert!(!duplicate.existing);
        assert_eq!(existing.rows, [3]);
        assert!(existing.existing);
        let kinds: Vec<(usize, RowErrorKind)> = report
            .errors
            .iter()
            .map(|error| (error.row, error.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                (2, RowErrorKind::DuplicateInExport),
                (3, RowErrorKind::AlreadyInDatabase),
            ]
        );
    }

    #[test]
    fn identifies_missing_media_and_keeps_candidates() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("present.jpg"), "x").unwrap();
        let export = r#"[
            {"id": 9, "alias": "with-media", "title": "T", "introtext": "b", "state": 1,
             "images": {"image_intro": "present.jpg", "image_fulltext": "gone.jpg"}}
        ]"#;
        let report = dry_run(export, &slugs(&[]), Some(tmp.path())).unwrap();
        assert_eq!(report.candidates.len(), 1);
        assert_eq!(report.candidates[0].media, ["present.jpg", "gone.jpg"]);
        assert_eq!(report.media_findings.len(), 1);
        let missing = &report.media_findings[0];
        assert_eq!(missing.reference, "gone.jpg");
        assert_eq!(missing.field, "images.image_fulltext");
        assert_eq!(missing.source_id, Some(9));
        assert_eq!(missing.status, MediaStatus::Missing);

        // Without a media root, nothing can be checked: the references
        // are reported as unchecked rather than missing.
        let unrooted = dry_run(export, &slugs(&[]), None).unwrap();
        assert_eq!(unrooted.media_findings.len(), 2);
        assert!(
            unrooted
                .media_findings
                .iter()
                .all(|finding| finding.status == MediaStatus::Unchecked)
        );
        let unchecked: Vec<&str> = unrooted
            .media_findings
            .iter()
            .map(|finding| finding.reference.as_str())
            .collect();
        assert_eq!(unchecked, ["present.jpg", "gone.jpg"]);
    }

    #[test]
    fn rejects_a_malformed_export_but_accepts_an_empty_one() {
        assert!(dry_run("{not json", &slugs(&[]), None).is_err());
        assert!(dry_run(r#"{"id": 1}"#, &slugs(&[]), None).is_err());
        let report = dry_run("[]", &slugs(&[]), None).unwrap();
        assert_eq!(report.total_rows, 0);
        assert!(report.candidates.is_empty());
        assert!(report.errors.is_empty());
    }

    #[test]
    fn render_lists_mapped_fields_conflicts_media_and_errors() {
        let export = r#"[
            {"id": 1, "alias": "dup-slug", "title": "One", "introtext": "a", "state": 1,
             "images": {"image_intro": "missing.jpg"}},
            {"id": 2, "alias": "dup-slug", "title": "", "introtext": "b", "state": 1}
        ]"#;
        let report = dry_run(export, &slugs(&[]), None).unwrap();
        let text = report.to_string();
        assert!(text.contains("alias -> slug"), "{text}");
        assert!(text.contains("introtext + fulltext -> body"), "{text}");
        assert!(text.contains("images.image_intro -> media"), "{text}");
        assert!(text.contains("slug dup-slug at rows 1, 2"), "{text}");
        assert!(
            text.contains("row 1 (id 1) images.image_intro: missing.jpg (unchecked)"),
            "{text}"
        );
        assert!(text.contains("row 2 (id 2) title:"), "{text}");
        assert!(text.contains("duplicate slug in export"), "{text}");
        assert!(text.ends_with("No article rows were written.\n"), "{text}");
        for field in MAPPED_FIELDS {
            assert!(text.contains(&format!("{} -> {}", field.source, field.target)));
        }
    }

    #[test]
    fn accepts_export_with_images_object_and_numeric_state() {
        let export = r#"[
            {"id": 1, "alias": "published-post", "title": "Published", "introtext": "Intro", "fulltext": "Full", "state": 1, "created": "2024-01-15 10:00:00",
             "images": {"image_intro": "img1.jpg", "image_fulltext": "img2.jpg"}},
            {"id": 2, "alias": "draft-post", "title": "Draft", "introtext": "Only intro", "state": 0}
        ]"#;
        let report = dry_run(export, &slugs(&[]), None).unwrap();
        assert_eq!(report.total_rows, 2);
        assert_eq!(report.candidates.len(), 2);
        assert!(report.candidates[0].published);
        assert!(!report.candidates[1].published);
        assert_eq!(report.candidates[0].media, ["img1.jpg", "img2.jpg"]);
        assert!(report.candidates[1].media.is_empty());
    }

    #[test]
    fn accepts_json_encoded_images_string() {
        let export = r#"[
            {"id": 1, "alias": "string-images", "title": "T", "introtext": "b", "state": 1,
             "images": "{\"image_intro\": \"img.jpg\", \"image_fulltext\": \"\"}"}
        ]"#;
        let report = dry_run(export, &slugs(&[]), None).unwrap();
        assert_eq!(report.total_rows, 1);
        assert_eq!(report.candidates.len(), 1);
        assert!(report.candidates[0].published);
        assert_eq!(report.candidates[0].media, ["img.jpg"]);
    }

    #[test]
    fn accepts_export_with_images_as_plain_string_path() {
        let export = r#"[
            {"id": 1, "alias": "plain-path", "title": "T", "introtext": "b", "state": 0,
             "images": {"image_intro": "images/cover.jpg", "image_fulltext": ""}}
        ]"#;
        let report = dry_run(export, &slugs(&[]), None).unwrap();
        assert_eq!(report.total_rows, 1);
        assert_eq!(report.candidates.len(), 1);
        assert!(!report.candidates[0].published);
        assert_eq!(report.candidates[0].media, ["images/cover.jpg"]);
    }
}
