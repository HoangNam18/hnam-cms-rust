use std::{collections::HashSet, fs, io::ErrorKind, path::Path, sync::LazyLock};

use anyhow::{Context, Result, ensure};
use regex_lite::Regex;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;

use super::{open_for_write, open_read_only};

static LOCALE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([a-zA-Z]{2,8})(-[a-zA-Z]{4})?(-[a-zA-Z]{2}|-[0-9]{3})?((-[a-zA-Z0-9]{5,8}|-[0-9][a-zA-Z0-9]{3})*)$").expect("valid locale pattern")
});

#[derive(Serialize)]
pub(crate) struct SiteLocales {
    default: String,
    enabled: Vec<String>,
}

impl Default for SiteLocales {
    fn default() -> Self {
        Self {
            default: "vi".into(),
            enabled: vec!["vi".into()],
        }
    }
}

fn normalize(input: &str) -> Result<String> {
    let parts = LOCALE
        .captures(input)
        .with_context(|| format!("invalid locale tag {input:?}"))?;
    let mut output = parts[1].to_ascii_lowercase();
    if let Some(script) = parts.get(2) {
        output.push_str(&script.as_str()[..2].to_ascii_uppercase());
        output.push_str(&script.as_str()[2..].to_ascii_lowercase());
    }
    if let Some(region) = parts.get(3) {
        output.push_str(&region.as_str().to_ascii_uppercase());
    }
    let variants = parts[4].to_ascii_lowercase();
    let mut seen = HashSet::new();
    for tag in variants.split('-').skip(1) {
        ensure!(
            seen.insert(tag),
            "duplicate variant in locale tag {input:?}"
        );
    }
    output.push_str(&variants);
    Ok(output)
}

fn read(db: &Connection) -> Result<SiteLocales> {
    let present: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'site_locales')",
        [], |row| row.get(0),
    )?;
    if present {
        let row: Option<(String, String)> = db
            .query_row(
                "SELECT default_locale, enabled_locales FROM site_locales WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((default, enabled)) = row {
            return Ok(SiteLocales {
                default,
                enabled: serde_json::from_str(&enabled)?,
            });
        }
    }
    Ok(SiteLocales::default())
}

pub(crate) fn manage(
    path: &Path,
    new_default: Option<&str>,
    enabled: Option<&str>,
) -> Result<SiteLocales> {
    if new_default.is_none() && enabled.is_none() {
        return match fs::metadata(path) {
            Ok(_) => {
                let mut db = open_read_only(path)?;
                let tx = db.transaction()?;
                read(&tx)
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(SiteLocales::default()),
            Err(error) => Err(error.into()),
        };
    }
    let new_default = new_default.map(normalize).transpose()?;
    let enabled = enabled
        .map(|list| {
            let items = list.split(',').map(normalize).collect::<Result<Vec<_>>>()?;
            let mut seen = HashSet::new();
            for tag in &items {
                ensure!(seen.insert(tag), "duplicate enabled locale {tag:?}");
            }
            Ok(items)
        })
        .transpose()?;

    let mut db = open_for_write(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut settings = read(&tx)?;
    if let Some(default) = new_default {
        settings.default = default;
    }
    if let Some(enabled) = enabled {
        settings.enabled = enabled;
    }
    ensure!(
        settings.enabled.contains(&settings.default),
        "default locale must remain enabled"
    );
    tx.execute(
        "CREATE TABLE IF NOT EXISTS site_locales (
         id INTEGER PRIMARY KEY CHECK (id = 1), default_locale TEXT NOT NULL,
         enabled_locales TEXT NOT NULL CHECK (json_valid(enabled_locales)))",
        [],
    )?;
    tx.execute(
        "INSERT INTO site_locales(id, default_locale, enabled_locales) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET default_locale = excluded.default_locale, enabled_locales = excluded.enabled_locales",
        params![settings.default, serde_json::to_string(&settings.enabled)?],
    )?;
    tx.commit()?;
    Ok(settings)
}
