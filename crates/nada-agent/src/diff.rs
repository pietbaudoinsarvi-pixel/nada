//! What a draft changes, in a musician's words, and a section-safe three-way merge.
use std::collections::BTreeSet;
use toml_edit::{DocumentMut, Item, Table};

/// A readable summary of a draft against the project it started from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectDiff {
    pub tracks_added: Vec<String>,
    pub tracks_removed: Vec<String>,
    pub tracks_modified: Vec<String>,
    pub sounds_added: Vec<String>,
    /// BPM before and after.
    pub tempo_change: Option<(f64, f64)>,
    pub summary_lines: Vec<String>,
}

fn changes(before: Option<&Item>, after: Option<&Item>) -> [Vec<String>; 3] {
    let keys = |item: Option<&Item>| -> BTreeSet<String> {
        item.and_then(Item::as_table_like)
            .map(|table| table.iter().map(|(key, _)| key.to_owned()).collect())
            .unwrap_or_default()
    };
    let (old, new) = (keys(before), keys(after));
    let entry = |item: Option<&Item>, key: &str| {
        item.and_then(Item::as_table_like)
            .and_then(|table| table.get(key))
            .map(Item::to_string)
    };
    [
        new.difference(&old).cloned().collect(),
        old.difference(&new).cloned().collect(),
        old.intersection(&new)
            .filter(|key| entry(before, key) != entry(after, key))
            .cloned()
            .collect(),
    ]
}

impl ProjectDiff {
    pub fn between(original: &str, proposed: &str) -> Self {
        let (Ok(before), Ok(after)) = (
            original.parse::<DocumentMut>(),
            proposed.parse::<DocumentMut>(),
        ) else {
            return Self {
                summary_lines: vec!["Rewrote project.toml".into()],
                ..Self::default()
            };
        };
        let [tracks_added, tracks_removed, tracks_modified] =
            changes(before.get("tracks"), after.get("tracks"));
        let [sounds_added, sounds_removed, sounds_modified] =
            changes(before.get("sounds"), after.get("sounds"));
        let tempo = |doc: &DocumentMut| {
            doc.get("tempo_bpm")
                .and_then(|item| {
                    item.as_float()
                        .or_else(|| item.as_integer().map(|i| i as f64))
                })
                .unwrap_or(120.0)
        };
        let tempo_change = Some((tempo(&before), tempo(&after))).filter(|(a, b)| a != b);
        let mut lines = Vec::new();
        for (names, verb) in [
            (&tracks_added, "Added track"),
            (&tracks_removed, "Removed track"),
            (&tracks_modified, "Changed track"),
            (&sounds_added, "Made sound"),
            (&sounds_removed, "Removed sound"),
            (&sounds_modified, "Changed sound"),
        ] {
            lines.extend(names.iter().map(|name| format!("{verb} {name}")));
        }
        if let Some((from, to)) = tempo_change {
            lines.push(format!("Tempo {from} to {to} BPM"));
        }
        let [added, removed, modified] = changes(
            Some(&Item::Table(before.as_table().clone())),
            Some(&Item::Table(after.as_table().clone())),
        );
        lines.extend(
            added
                .into_iter()
                .chain(removed)
                .chain(modified)
                .filter(|key| !["tracks", "sounds", "tempo_bpm"].contains(&key.as_str()))
                .map(|key| format!("Changed {key}")),
        );
        Self {
            tracks_added,
            tracks_removed,
            tracks_modified,
            sounds_added,
            tempo_change,
            summary_lines: lines,
        }
    }
}

/// Apply the draft's changes on top of an edit made meanwhile. None when both
/// touched the same value; tables merge key by key, so different tracks never clash.
pub(crate) fn merge(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let base: DocumentMut = base.parse().ok()?;
    let ours: DocumentMut = ours.parse().ok()?;
    let mut merged: DocumentMut = theirs.parse().ok()?;
    merge_table(base.as_table(), ours.as_table(), merged.as_table_mut())?;
    Some(merged.to_string())
}

fn merge_table(base: &Table, ours: &Table, theirs: &mut Table) -> Option<()> {
    let same = |a: Option<&Item>, b: Option<&Item>| {
        a.map(|item| item.to_string().trim().to_owned())
            == b.map(|item| item.to_string().trim().to_owned())
    };
    let keys: BTreeSet<String> = base
        .iter()
        .chain(ours.iter())
        .map(|(key, _)| key.to_owned())
        .collect();
    for key in keys {
        let (old, mine) = (base.get(&key), ours.get(&key));
        let other = theirs.get(&key);
        if same(old, mine) || same(mine, other) {
            continue;
        }
        if same(old, other) {
            match (mine, theirs.get_mut(&key)) {
                // Replace the value in place so the key keeps its formatting.
                (Some(item), Some(slot)) => *slot = item.clone(),
                (Some(item), None) => {
                    theirs.insert_formatted(ours.key(&key)?, item.clone());
                }
                (None, _) => {
                    theirs.remove(&key);
                }
            }
            continue;
        }
        match (
            old.and_then(Item::as_table),
            mine.and_then(Item::as_table),
            theirs.get_mut(&key).and_then(Item::as_table_mut),
        ) {
            (Some(old), Some(mine), Some(other)) => merge_table(old, mine, other)?,
            _ => return None,
        }
    }
    Some(())
}
