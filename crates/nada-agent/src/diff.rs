//! What a draft changes, in a musician's words, and a section-safe three-way merge.
use std::collections::{BTreeMap, BTreeSet};
use toml_edit::{DocumentMut, InlineTable, Item, Table, Value as TomlValue};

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

fn values_equal(a: &TomlValue, b: &TomlValue) -> bool {
    match (a, b) {
        (TomlValue::String(x), TomlValue::String(y)) => x.value() == y.value(),
        (TomlValue::Integer(x), TomlValue::Integer(y)) => x.value() == y.value(),
        (TomlValue::Float(x), TomlValue::Float(y)) => x.value().to_bits() == y.value().to_bits(),
        (TomlValue::Boolean(x), TomlValue::Boolean(y)) => x.value() == y.value(),
        (TomlValue::Datetime(x), TomlValue::Datetime(y)) => x.value() == y.value(),
        (TomlValue::Array(x), TomlValue::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(l, r)| values_equal(l, r))
        }
        (TomlValue::InlineTable(x), TomlValue::InlineTable(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|yv| values_equal(v, yv)))
        }
        _ => false,
    }
}

fn items_equal(a: &Item, b: &Item) -> bool {
    if let (Some(ta), Some(tb)) = (a.as_table_like(), b.as_table_like()) {
        return ta.len() == tb.len()
            && ta
                .iter()
                .all(|(k, v)| tb.get(k).is_some_and(|vb| items_equal(v, vb)));
    }
    match (a, b) {
        (Item::None, Item::None) => true,
        (Item::Value(va), Item::Value(vb)) => values_equal(va, vb),
        (Item::ArrayOfTables(aa), Item::ArrayOfTables(ab)) => {
            aa.len() == ab.len()
                && aa.iter().zip(ab.iter()).all(|(ta, tb)| {
                    ta.len() == tb.len()
                        && ta
                            .iter()
                            .all(|(k, v)| tb.get(k).is_some_and(|vb| items_equal(v, vb)))
                })
        }
        _ => a.to_string().trim() == b.to_string().trim(),
    }
}

fn same_item(a: Option<&Item>, b: Option<&Item>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => items_equal(x, y),
        _ => false,
    }
}

fn table_entry<'a>(item: Option<&'a Item>, key: &str) -> Option<&'a Item> {
    item?.as_table_like()?.get(key)
}

fn changes(before: Option<&Item>, after: Option<&Item>) -> [Vec<String>; 3] {
    let keys = |item: Option<&Item>| -> BTreeSet<String> {
        item.and_then(Item::as_table_like)
            .map(|table| table.iter().map(|(key, _)| key.to_owned()).collect())
            .unwrap_or_default()
    };
    let (old, new) = (keys(before), keys(after));
    [
        new.difference(&old).cloned().collect(),
        old.difference(&new).cloned().collect(),
        old.intersection(&new)
            .filter(|key| !same_item(table_entry(before, key), table_entry(after, key)))
            .cloned()
            .collect(),
    ]
}

fn string_list(item: Option<&Item>) -> Option<Vec<String>> {
    let arr = item?.as_value()?.as_array()?;
    let values: Option<Vec<String>> = arr.iter().map(|v| v.as_str().map(str::to_owned)).collect();
    values
}

fn fx_map(track: Option<&Item>) -> BTreeMap<String, &dyn toml_edit::TableLike> {
    let mut map = BTreeMap::new();
    let Some(fx) = track
        .and_then(Item::as_table_like)
        .and_then(|t| t.get("fx"))
    else {
        return map;
    };
    if let Some(aot) = fx.as_array_of_tables() {
        for (i, table) in aot.iter().enumerate() {
            let name = table
                .get("name")
                .and_then(Item::as_str)
                .map_or_else(|| format!("#{i}"), str::to_owned);
            map.insert(name, table as &dyn toml_edit::TableLike);
        }
    } else if let Some(arr) = fx.as_value().and_then(TomlValue::as_array) {
        for (i, value) in arr.iter().enumerate() {
            if let Some(table) = value.as_inline_table() {
                let name = table
                    .get("name")
                    .and_then(TomlValue::as_str)
                    .map_or_else(|| format!("#{i}"), str::to_owned);
                map.insert(name, table as &dyn toml_edit::TableLike);
            }
        }
    }
    map
}

fn track_details(before: Option<&Item>, after: Option<&Item>) -> Vec<String> {
    let mut details = Vec::new();
    let corners_of = |track: Option<&Item>| {
        string_list(
            track
                .and_then(Item::as_table_like)
                .and_then(|t| t.get("instrument"))
                .and_then(Item::as_table_like)
                .and_then(|inst| inst.get("corners")),
        )
    };
    let old_corners = corners_of(before);
    let new_corners = corners_of(after);
    if old_corners != new_corners {
        match new_corners {
            Some(corners) => details.push(format!("chimera corners: {}", corners.join(", "))),
            None => details.push("chimera corners reset to default".into()),
        }
    }

    let old_fx = fx_map(before);
    let new_fx = fx_map(after);
    for (fx_name, fx_after) in &new_fx {
        let fx_before = old_fx.get(fx_name).copied();
        let kind = fx_after.get("kind").and_then(Item::as_str).unwrap_or("fx");

        let mut model_changes = Vec::new();
        for field in ["model_a", "model_b"] {
            let prev = fx_before.and_then(|t| t.get(field)).and_then(Item::as_str);
            let next = fx_after.get(field).and_then(Item::as_str);
            if prev != next {
                match next {
                    Some(model) => model_changes.push(format!("{field} = {model}")),
                    None => model_changes.push(format!("{field} reset to default")),
                }
            }
        }
        if !model_changes.is_empty() {
            details.push(format!("{kind} {fx_name}: {}", model_changes.join(", ")));
        }

        let prev_sc = fx_before
            .and_then(|t| t.get("sidechain"))
            .and_then(Item::as_str);
        let next_sc = fx_after.get("sidechain").and_then(Item::as_str);
        if prev_sc != next_sc {
            match next_sc {
                Some(partner) => details.push(format!("{kind} {fx_name}: sidechain -> {partner}")),
                None => details.push(format!("{kind} {fx_name}: sidechain removed")),
            }
        }
    }
    details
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
        let number = |doc: &DocumentMut, key: &str, default: f64| {
            doc.get(key)
                .and_then(|item| {
                    item.as_float()
                        .or_else(|| item.as_integer().map(|i| i as f64))
                })
                .unwrap_or(default)
        };
        let tempo_change = Some((
            number(&before, "tempo_bpm", 120.0),
            number(&after, "tempo_bpm", 120.0),
        ))
        .filter(|(a, b)| a != b);
        let alive_change = Some((number(&before, "alive", 0.0), number(&after, "alive", 0.0)))
            .filter(|(a, b)| a != b);
        let mut lines = Vec::new();
        for name in &tracks_added {
            let details = track_details(None, table_entry(after.get("tracks"), name));
            if details.is_empty() {
                lines.push(format!("Added track {name}"));
            } else {
                lines.push(format!("Added track {name} ({})", details.join("; ")));
            }
        }
        lines.extend(
            tracks_removed
                .iter()
                .map(|name| format!("Removed track {name}")),
        );
        for name in &tracks_modified {
            let details = track_details(
                table_entry(before.get("tracks"), name),
                table_entry(after.get("tracks"), name),
            );
            if details.is_empty() {
                lines.push(format!("Changed track {name}"));
            } else {
                lines.push(format!("Changed track {name} ({})", details.join("; ")));
            }
        }
        for (names, verb) in [
            (&sounds_added, "Made sound"),
            (&sounds_removed, "Removed sound"),
            (&sounds_modified, "Changed sound"),
        ] {
            lines.extend(names.iter().map(|name| format!("{verb} {name}")));
        }
        if let Some((from, to)) = tempo_change {
            lines.push(format!("Tempo {from} to {to} BPM"));
        }
        if let Some((from, to)) = alive_change {
            lines.push(format!("Alive: {:.0}% → {:.0}%", from * 100.0, to * 100.0));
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
                .filter(|key| !["tracks", "sounds", "tempo_bpm", "alive"].contains(&key.as_str()))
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
/// touched the same value; tables and inline tables merge key by key, so different
/// tracks or knobs never clash.
pub(crate) fn merge(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let base: DocumentMut = base.parse().ok()?;
    let ours: DocumentMut = ours.parse().ok()?;
    let mut merged: DocumentMut = theirs.parse().ok()?;
    merge_table(base.as_table(), ours.as_table(), merged.as_table_mut())?;
    Some(merged.to_string())
}

fn as_owned_table(item: Option<&Item>) -> Option<Table> {
    match item {
        None => Some(Table::new()),
        Some(Item::Table(table)) => Some(table.clone()),
        Some(Item::Value(TomlValue::InlineTable(inline))) => Some(inline.clone().into_table()),
        _ => None,
    }
}

fn merge_inline_table(
    base: &InlineTable,
    ours: &InlineTable,
    theirs: &mut InlineTable,
) -> Option<()> {
    let same = |a: Option<&TomlValue>, b: Option<&TomlValue>| match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => values_equal(x, y),
        _ => false,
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
                (Some(val), Some(slot)) => *slot = val.clone(),
                (Some(val), None) => {
                    theirs.insert_formatted(ours.key(&key)?, val.clone());
                }
                (None, _) => {
                    theirs.remove(&key);
                }
            }
            continue;
        }
        match (
            old.and_then(TomlValue::as_inline_table),
            mine.and_then(TomlValue::as_inline_table),
            theirs
                .get_mut(&key)
                .and_then(TomlValue::as_inline_table_mut),
        ) {
            (Some(old), Some(mine), Some(other)) => merge_inline_table(old, mine, other)?,
            (None, Some(mine), Some(other)) => {
                merge_inline_table(&InlineTable::new(), mine, other)?
            }
            _ => return None,
        }
    }
    Some(())
}

fn merge_table(base: &Table, ours: &Table, theirs: &mut Table) -> Option<()> {
    let keys: BTreeSet<String> = base
        .iter()
        .chain(ours.iter())
        .map(|(key, _)| key.to_owned())
        .collect();
    for key in keys {
        let (old, mine) = (base.get(&key), ours.get(&key));
        let other = theirs.get(&key);
        if same_item(old, mine) || same_item(mine, other) {
            continue;
        }
        if same_item(old, other) {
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
        // Keep inline tables inline when both sides edited keys inside the same inline table.
        if let (
            Some(TomlValue::InlineTable(mine_inline)),
            Some(Item::Value(TomlValue::InlineTable(other_inline))),
        ) = (mine.and_then(Item::as_value), theirs.get_mut(&key))
        {
            match old {
                None => {
                    merge_inline_table(&InlineTable::new(), mine_inline, other_inline)?;
                    continue;
                }
                Some(Item::Value(TomlValue::InlineTable(old_inline))) => {
                    merge_inline_table(old_inline, mine_inline, other_inline)?;
                    continue;
                }
                _ => {}
            }
        }
        // Merge standard tables (and mixed inline/standard tables) key by key,
        // including when both sides added disjoint entries to a previously absent table.
        let (Some(old_t), Some(mine_t)) = (
            as_owned_table(old),
            mine.and_then(|m| as_owned_table(Some(m))),
        ) else {
            return None;
        };
        let other_slot = theirs.get_mut(&key)?;
        if let Some(inline) = other_slot.as_inline_table() {
            let mut promoted = inline.clone().into_table();
            merge_table(&old_t, &mine_t, &mut promoted)?;
            *other_slot = Item::Table(promoted);
        } else {
            let other_t = other_slot.as_table_mut()?;
            merge_table(&old_t, &mine_t, other_t)?;
        }
    }
    Some(())
}
