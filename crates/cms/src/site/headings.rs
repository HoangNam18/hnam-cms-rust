use std::collections::{HashMap, HashSet};

use minijinja::value::ViaDeserialize;
use serde::Serialize;

use crate::editorial::Block;

#[derive(Serialize)]
struct Link {
    id: String,
    title: String,
}

#[derive(Serialize, Default)]
pub(super) struct Outline {
    ids: HashMap<usize, String>,
    links: Vec<Link>,
}

pub(super) fn outline(ViaDeserialize(blocks): ViaDeserialize<Vec<Block>>) -> minijinja::Value {
    let mut outline = Outline::default();
    let mut used = HashSet::new();
    let mut next = HashMap::new();
    for (index, block) in blocks.iter().enumerate() {
        let Some(title) = block.heading_title() else {
            continue;
        };
        let mut base = title
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        base.make_ascii_lowercase();
        base.truncate(80);
        let base = base.trim_end_matches('-');
        let base = if base.is_empty() { "section" } else { base };
        let mut id = base.to_owned();
        while used.contains(&id) {
            let number = next.entry(base.to_owned()).or_insert(1);
            *number += 1;
            id = format!("{base}-{number}");
        }
        used.insert(id.clone());
        outline.ids.insert(index, id.clone());
        if !title.is_empty() {
            outline.links.push(Link { id, title });
        }
    }
    minijinja::Value::from_serialize(outline)
}
