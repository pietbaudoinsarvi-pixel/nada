//! What a draft changes, in a musician's words, and a section-safe three-way merge.
use nada_core::nada_yoga::{AscentLevel, TuningSystem};
use nada_core::room_band::KAMERBAND_RETURN;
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
    pub proposed_listen_mode: nada_core::ListenMode,
    pub summary_lines: Vec<String>,
}

fn values_equal(a: &TomlValue, b: &TomlValue) -> bool {
    let int_eq_float = |i: i64, f: f64| -> bool {
        f.is_finite()
            && f.fract() == 0.0
            && f >= (i64::MIN as f64)
            && f < 9_223_372_036_854_775_808.0
            && (f as i64) == i
            && (i as f64) == f
    };
    match (a, b) {
        (TomlValue::String(x), TomlValue::String(y)) => x.value() == y.value(),
        (TomlValue::Integer(x), TomlValue::Integer(y)) => x.value() == y.value(),
        (TomlValue::Float(x), TomlValue::Float(y)) => {
            let (fx, fy) = (*x.value(), *y.value());
            (fx == 0.0 && fy == 0.0) || fx.to_bits() == fy.to_bits()
        }
        (TomlValue::Integer(x), TomlValue::Float(y)) => int_eq_float(*x.value(), *y.value()),
        (TomlValue::Float(x), TomlValue::Integer(y)) => int_eq_float(*y.value(), *x.value()),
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

fn channel_details(
    before: Option<&Item>,
    after: Option<&Item>,
) -> (Vec<String>, bool, Option<String>) {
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
    let mut mix_breath = false;
    let mut room_breath = None;
    for (fx_name, fx_after) in &new_fx {
        let fx_before = old_fx.get(fx_name).copied();
        let kind = fx_after.get("kind").and_then(Item::as_str).unwrap_or("fx");
        if matches!(fx_name.as_str(), "mix_breath_eq" | "kamerband_adem") {
            let changed = fx_before.is_none_or(|old| {
                old.len() != fx_after.len()
                    || old
                        .iter()
                        .any(|(key, prev)| !same_item(Some(prev), fx_after.get(key)))
            });
            if fx_name == "mix_breath_eq" && kind == "eq" {
                mix_breath = changed;
            } else if fx_name == "kamerband_adem" && kind == "compressor" {
                if changed && let Some(partner) = fx_after.get("sidechain").and_then(Item::as_str) {
                    room_breath = Some(format!("Ademt rond hoofdpartij {partner}"));
                }
                continue;
            }
        }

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
    (details, mix_breath, room_breath)
}

/// A short musical status for one validated tool step.
pub(crate) fn live_step_summary(
    before: Option<&nada_core::Project>,
    after: &nada_core::Project,
) -> String {
    let Some(before) = before else {
        return "Je stuk is weer speelbaar".into();
    };
    let track_line = |names: Vec<&String>, verb| match names.as_slice() {
        [] => None,
        [one] => Some(format!("Spoor ‘{one}’ {verb}")),
        [one, two] => Some(format!("Sporen ‘{one}’ en ‘{two}’ {verb}")),
        many => Some(format!("{} sporen {verb}", many.len())),
    };
    let added = after
        .tracks
        .keys()
        .filter(|name| !before.tracks.contains_key(*name));
    let removed = before
        .tracks
        .keys()
        .filter(|name| !after.tracks.contains_key(*name));
    let edited = after.tracks.iter().filter_map(|(name, track)| {
        before
            .tracks
            .get(name)
            .filter(|old| *old != track)
            .map(|_| name)
    });
    if let Some(line) = track_line(added.collect(), "toegevoegd")
        .or_else(|| track_line(removed.collect(), "verwijderd"))
        .or_else(|| track_line(edited.collect(), "aangepast"))
    {
        return line;
    }
    if before.tempo_bpm != after.tempo_bpm {
        return format!("Tempo naar {} BPM", after.tempo_bpm);
    }
    if before.key != after.key && !after.key.is_empty() {
        return format!("Toonsoort naar {}", after.key);
    }
    if let Some(sound) = after
        .sounds
        .keys()
        .find(|name| !before.sounds.contains_key(*name))
    {
        return format!("Klank ‘{sound}’ toegevoegd");
    }
    for (changed, label) in [
        (
            before.links != after.links || before.field_gravity != after.field_gravity,
            "Klankveld bijgewerkt",
        ),
        (
            before.master != after.master || before.returns != after.returns,
            "Mixbalans bijgewerkt",
        ),
        (
            before.sections != after.sections,
            "Opbouw van je stuk bijgewerkt",
        ),
        (before.tuning != after.tuning, "Stemming bijgewerkt"),
        (before.light != after.light, "Licht in je stuk aangepast"),
        (before.plan != after.plan, "Plan voor je stuk bijgewerkt"),
    ] {
        if changed {
            return label.into();
        }
    }
    "Voorstel bijgewerkt".into()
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
        let mode = |doc: &DocumentMut| {
            doc.get("listen_mode")
                .and_then(Item::as_str)
                .and_then(nada_core::ListenMode::from_slug)
                .unwrap_or_default()
        };
        let proposed_listen_mode = mode(&after);
        let mut lines = Vec::new();
        if mode(&before) != proposed_listen_mode {
            lines.push(format!("Luister via {}", proposed_listen_mode.slug()));
        }
        let returns_before = before.get("returns");
        let returns_after = after.get("returns");
        let room_before = table_entry(returns_before, KAMERBAND_RETURN);
        let room_after = table_entry(returns_after, KAMERBAND_RETURN);
        let mut room_only = false;
        if !same_item(room_before, room_after) {
            let room_change = match (room_before, room_after) {
                (None, Some(_)) => "toegevoegd",
                (Some(_), None) => "verwijderd",
                _ => "aangepast",
            };
            let (_, _, room_breath) = channel_details(room_before, room_after);
            let detail = room_breath.map_or_else(String::new, |breath| format!(" · {breath}"));
            lines.push(format!("Kamerband-ruimte {room_change}{detail}"));
            room_only = changes(returns_before, returns_after)
                .iter()
                .flatten()
                .all(|name| name == KAMERBAND_RETURN);
        }
        let breath_choir = |name: &str| {
            name == "stem_brug"
                && table_entry(
                    table_entry(table_entry(after.get("tracks"), name), "instrument"),
                    "kind",
                )
                .and_then(Item::as_str)
                    == Some("chimera")
        };
        for name in &tracks_added {
            if breath_choir(name) {
                lines.push("Een zacht koor zingt in de ademruimtes.".into());
                continue;
            }
            let (details, mix_breath, room_breath) =
                channel_details(None, table_entry(after.get("tracks"), name));
            if details.is_empty() {
                lines.push(format!("Added track {name}"));
            } else {
                lines.push(format!("Added track {name} ({})", details.join("; ")));
            }
            if mix_breath {
                lines.push(format!("Klankbalans op {name}"));
            }
            if let Some(breath) = room_breath {
                lines.push(format!("{name} · {breath}"));
            }
        }
        lines.extend(
            tracks_removed
                .iter()
                .map(|name| format!("Removed track {name}")),
        );
        for name in &tracks_modified {
            if breath_choir(name) {
                lines.push("De koorstem in de ademruimtes is aangepast.".into());
                continue;
            }
            let (details, mix_breath, room_breath) = channel_details(
                table_entry(before.get("tracks"), name),
                table_entry(after.get("tracks"), name),
            );
            if mix_breath {
                lines.push(format!("Klankbalans op {name}"));
            }
            if let Some(breath) = &room_breath {
                lines.push(format!("{name} · {breath}"));
            }
            if !details.is_empty() {
                lines.push(format!("Changed track {name} ({})", details.join("; ")));
            } else if !mix_breath && room_breath.is_none() {
                lines.push(format!("Changed track {name}"));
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
        let changed = |key| match (before.get(key), after.get(key)) {
            (Some(a), Some(b)) => !items_equal(a, b),
            (None, None) => false,
            _ => true,
        };
        if changed("chant_school") {
            let school = after
                .get("chant_school")
                .and_then(Item::as_str)
                .and_then(nada_core::samaveda::ChantSchool::from_slug)
                .unwrap_or_default();
            lines.push(format!("Stemkleur · {}", school.label_nl()));
        }
        if changed("tuning") {
            let label = after
                .get("tuning")
                .and_then(Item::as_str)
                .and_then(TuningSystem::from_slug)
                .unwrap_or_default()
                .label_nl();
            lines.push(format!("Stemming: {label}"));
        }
        if changed("raga") || changed("ascent") {
            let ascent = number(&after, "ascent", 0.5);
            let level = after
                .get("raga")
                .and_then(Item::as_str)
                .and_then(AscentLevel::from_slug)
                .unwrap_or_else(|| AscentLevel::from_unit(ascent));
            let label = level.label_nl();
            let detail = after
                .get("ascent")
                .filter(|_| changed("ascent"))
                .map_or_else(String::new, |_| format!(" · {:.0}%", ascent * 100.0));
            lines.push(format!("Resonantie: {label}{detail}"));
        }
        if changed("tanpura") {
            let ground = after.get("tanpura").and_then(Item::as_table_like);
            let enabled = ground
                .and_then(|table| table.get("enabled"))
                .and_then(Item::as_bool);
            let state = if enabled == Some(true) { "aan" } else { "uit" };
            let companion = ground
                .and_then(|table| table.get("string"))
                .and_then(Item::as_str);
            let detail = match companion {
                Some("sa_pa") => " · open kwint",
                Some("sa_ma") => " · zachte kwart",
                Some("sa_ni") => " · heldere grote septiem",
                _ => "",
            };
            let mut line = format!("Grondtoon: {state}{detail}");
            for (key, label) in [("jawari", "glans"), ("level_db", "niveau")] {
                if let Some(value) = ground.and_then(|table| table.get(key)).and_then(|item| {
                    item.as_float()
                        .or_else(|| item.as_integer().map(|n| n as f64))
                }) {
                    if key == "jawari" {
                        line.push_str(&format!(" · {label} {:.0}%", value * 100.0));
                    } else {
                        line.push_str(&format!(" · {label} {value} dB"));
                    }
                }
            }
            lines.push(line);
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
                .filter(|key| {
                    !(room_only && key == "returns")
                        && ![
                            "tracks",
                            "sounds",
                            "tempo_bpm",
                            "listen_mode",
                            "alive",
                            "tuning",
                            "chant_school",
                            "raga",
                            "ascent",
                            "tanpura",
                        ]
                        .contains(&key.as_str())
                })
                .map(|key| format!("Changed {key}")),
        );
        Self {
            tracks_added,
            tracks_removed,
            tracks_modified,
            sounds_added,
            tempo_change,
            proposed_listen_mode,
            summary_lines: lines,
        }
    }
}

/// Apply the draft's changes on top of an edit made meanwhile. None when both
/// touched the same value; tables and inline tables merge key by key, so different
/// tracks or knobs never clash.
pub fn merge(base: &str, ours: &str, theirs: &str) -> Option<String> {
    merge_with_policy(base, ours, theirs, false)
}

/// Apply a chronologically newer draft (`ours`) on top of an immediately preceding
/// preview (`theirs`) that was just kept in the same turn: disjoint edits in `theirs`
/// stay intact while `ours` wins when both modified the same leaf setting from `base`.
pub(crate) fn merge_sequential(base: &str, ours: &str, theirs: &str) -> Option<String> {
    merge_with_policy(base, ours, theirs, true)
}

fn doc_tempo(doc: &DocumentMut) -> Option<f64> {
    doc.get("tempo_bpm")
        .and_then(|i| i.as_float().or_else(|| i.as_integer().map(|v| v as f64)))
        .filter(|v| v.is_finite())
}

fn effective_merged_tempo(
    base: &DocumentMut,
    ours: &DocumentMut,
    theirs: &DocumentMut,
    prefer_ours_on_conflict: bool,
) -> f64 {
    let b = doc_tempo(base).unwrap_or(120.0);
    let m = doc_tempo(ours).unwrap_or(120.0);
    let t = doc_tempo(theirs).unwrap_or(120.0);
    let chosen = if m.to_bits() == b.to_bits() {
        t
    } else if t.to_bits() == b.to_bits() || prefer_ours_on_conflict {
        m
    } else {
        t
    };
    chosen.clamp(1.0, 999.0)
}

fn merge_with_policy(
    base: &str,
    ours: &str,
    theirs: &str,
    prefer_ours_on_conflict: bool,
) -> Option<String> {
    let base: DocumentMut = base.parse().ok()?;
    let ours: DocumentMut = ours.parse().ok()?;
    let mut merged: DocumentMut = theirs.parse().ok()?;
    let tempo_bpm = effective_merged_tempo(&base, &ours, &merged, prefer_ours_on_conflict);
    merge_table(
        base.as_table(),
        ours.as_table(),
        merged.as_table_mut(),
        prefer_ours_on_conflict,
        true,
        tempo_bpm,
    )?;
    reconcile_merged_root(&mut merged, &ours, prefer_ours_on_conflict)?;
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

fn as_string_vec(item: Option<&Item>) -> Option<Vec<String>> {
    match item {
        None => Some(Vec::new()),
        Some(item) => string_list(Some(item)),
    }
}

enum ListAttempt {
    NotApplicable,
    Merged(Item),
    Conflict,
}

/// Insert elements of `donor` that belong to `to_insert` into `out`, preserving relative position
/// before the next surviving anchor in `out` (or appending at the tail when placed after all anchors).
fn insert_with_anchors<K: Ord + Clone>(out: &mut Vec<K>, donor: &[K], to_insert: &BTreeSet<K>) {
    for (idx, k) in donor.iter().enumerate() {
        if !to_insert.contains(k) || out.contains(k) {
            continue;
        }
        if let Some(pos) = donor[idx + 1..]
            .iter()
            .find_map(|after| out.iter().position(|existing| existing == after))
        {
            out.insert(pos, k.clone());
        } else {
            out.push(k.clone());
        }
    }
}

/// Three-way order-preserving merge of unique key sequences (`order`, `return_order`, `fx`, `links`).
fn merge_ordered_keys<K: Ord + Clone>(
    old_v: &[K],
    mine_v: &[K],
    other_v: &[K],
    prefer_ours_on_conflict: bool,
) -> Option<Vec<K>> {
    let old_set: BTreeSet<K> = old_v.iter().cloned().collect();
    let mine_set: BTreeSet<K> = mine_v.iter().cloned().collect();
    let other_set: BTreeSet<K> = other_v.iter().cloned().collect();

    let common_in = |list: &[K]| -> Vec<K> {
        list.iter()
            .filter(|k| old_set.contains(k) && mine_set.contains(k) && other_set.contains(k))
            .cloned()
            .collect()
    };
    let old_c = common_in(old_v);
    let mine_c = common_in(mine_v);
    let other_c = common_in(other_v);
    let mine_reordered = mine_c != old_c;
    let other_reordered = other_c != old_c;

    if mine_reordered && other_reordered && mine_c != other_c && !prefer_ours_on_conflict {
        return None;
    }

    if mine_reordered && (!other_reordered || prefer_ours_on_conflict) {
        let removed_by_other: BTreeSet<K> = old_v
            .iter()
            .filter(|k| !other_set.contains(*k))
            .cloned()
            .collect();
        let mut out: Vec<K> = mine_v
            .iter()
            .filter(|k| !removed_by_other.contains(*k))
            .cloned()
            .collect();
        let added_by_other: BTreeSet<K> = other_v
            .iter()
            .filter(|k| !old_set.contains(*k))
            .cloned()
            .collect();
        insert_with_anchors(&mut out, other_v, &added_by_other);
        Some(out)
    } else {
        let removed_by_mine: BTreeSet<K> = old_v
            .iter()
            .filter(|k| !mine_set.contains(*k))
            .cloned()
            .collect();
        let mut out: Vec<K> = other_v
            .iter()
            .filter(|k| !removed_by_mine.contains(*k))
            .cloned()
            .collect();
        let added_by_mine: BTreeSet<K> = mine_v
            .iter()
            .filter(|k| !old_set.contains(*k))
            .cloned()
            .collect();
        insert_with_anchors(&mut out, mine_v, &added_by_mine);
        Some(out)
    }
}

fn merge_string_list(
    old: Option<&Item>,
    mine: &Item,
    other: Option<&Item>,
    prefer_ours_on_conflict: bool,
) -> ListAttempt {
    let (Some(old_v), Some(mine_v), Some(other_v)) = (
        as_string_vec(old),
        string_list(Some(mine)),
        as_string_vec(other),
    ) else {
        return ListAttempt::NotApplicable;
    };
    let Some(merged_strs) = merge_ordered_keys(&old_v, &mine_v, &other_v, prefer_ours_on_conflict)
    else {
        return ListAttempt::Conflict;
    };
    let mut arr = toml_edit::Array::new();
    for s in merged_strs {
        arr.push(s);
    }
    ListAttempt::Merged(Item::Value(TomlValue::Array(arr)))
}

fn is_nonempty_table_array(item: Option<&Item>) -> bool {
    match item {
        Some(Item::ArrayOfTables(_)) => true,
        Some(Item::Value(TomlValue::Array(arr))) => {
            !arr.is_empty() && arr.iter().all(|v| v.as_inline_table().is_some())
        }
        _ => false,
    }
}

pub(crate) fn as_table_list(item: Option<&Item>) -> Option<Vec<Table>> {
    match item {
        None => Some(Vec::new()),
        Some(Item::ArrayOfTables(aot)) => Some(aot.iter().cloned().collect()),
        Some(Item::Value(TomlValue::Array(arr)))
            if arr.iter().all(|v| v.as_inline_table().is_some()) =>
        {
            Some(
                arr.iter()
                    .filter_map(|v| v.as_inline_table().map(|it| it.clone().into_table()))
                    .collect(),
            )
        }
        _ => None,
    }
}

fn table_to_inline(table: &Table) -> InlineTable {
    let mut out = InlineTable::new();
    for (k, item) in table.iter() {
        match item {
            Item::Value(v) => {
                out.insert(k, v.clone());
            }
            Item::Table(sub) => {
                out.insert(k, TomlValue::InlineTable(table_to_inline(sub)));
            }
            Item::ArrayOfTables(aot) => {
                let mut arr = toml_edit::Array::new();
                for t in aot.iter() {
                    arr.push(TomlValue::InlineTable(table_to_inline(t)));
                }
                out.insert(k, TomlValue::Array(arr));
            }
            Item::None => {}
        }
    }
    out
}

fn clear_table_positions(table: &mut Table) {
    table.set_position(None);
    for (_, item) in table.iter_mut() {
        clear_item_positions(item);
    }
}

fn clear_item_positions(item: &mut Item) {
    match item {
        Item::Table(sub) => clear_table_positions(sub),
        Item::ArrayOfTables(aot) => {
            for sub in aot.iter_mut() {
                clear_table_positions(sub);
            }
        }
        _ => {}
    }
}

pub(crate) fn fresh_item(item: &Item) -> Item {
    let mut cloned = item.clone();
    clear_item_positions(&mut cloned);
    cloned
}

pub(crate) fn tables_to_item(tables: Vec<Table>, prefer_inline: bool) -> Item {
    if prefer_inline {
        let mut arr = toml_edit::Array::new();
        for t in &tables {
            arr.push(TomlValue::InlineTable(table_to_inline(t)));
        }
        Item::Value(TomlValue::Array(arr))
    } else {
        let mut aot = toml_edit::ArrayOfTables::new();
        for mut t in tables {
            clear_table_positions(&mut t);
            aot.push(t);
        }
        Item::ArrayOfTables(aot)
    }
}

pub(crate) fn table_eq(a: &Table, b: &Table) -> bool {
    items_equal(&Item::Table(a.clone()), &Item::Table(b.clone()))
}

fn merge_keyed_tables<K: Ord + Clone>(
    old_list: &[Table],
    mine_list: &[Table],
    other_list: &[Table],
    key_fn: impl Fn(&Table) -> Option<K>,
    prefer_ours_on_conflict: bool,
    tempo_bpm: f64,
) -> Option<Vec<Table>> {
    let build = |list: &[Table]| -> Option<(Vec<K>, BTreeMap<K, Table>)> {
        let mut order = Vec::with_capacity(list.len());
        let mut map = BTreeMap::new();
        for t in list {
            let k = key_fn(t)?;
            if map.insert(k.clone(), t.clone()).is_some() {
                return None;
            }
            order.push(k);
        }
        Some((order, map))
    };
    let (old_order, old_map) = build(old_list)?;
    let (mine_order, mine_map) = build(mine_list)?;
    let (other_order, other_map) = build(other_list)?;

    // Build merged sequence order via 3-way anchor-aware ordering, while keeping any key that
    // `ours` modified over a `theirs` deletion when `prefer_ours_on_conflict` is active.
    let mut keys_in_order = merge_ordered_keys(
        &old_order,
        &mine_order,
        &other_order,
        prefer_ours_on_conflict,
    )?;
    if prefer_ours_on_conflict {
        let resurrected: BTreeSet<K> = mine_order
            .iter()
            .filter(|k| {
                !other_map.contains_key(*k)
                    && old_map.get(*k).is_some_and(|o| !table_eq(o, &mine_map[*k]))
            })
            .cloned()
            .collect();
        if !resurrected.is_empty() {
            insert_with_anchors(&mut keys_in_order, &mine_order, &resurrected);
        }
    } else {
        // Check for delete-vs-modify conflicts on keys omitted by `merge_ordered_keys`.
        for (k, old_t) in &old_map {
            match (mine_map.get(k), other_map.get(k)) {
                (None, Some(th)) if !table_eq(old_t, th) => return None,
                (Some(mi), None) if !table_eq(old_t, mi) => return None,
                _ => {}
            }
        }
    }

    let mut out = Vec::new();
    for k in keys_in_order {
        let (old_t, mine_t, other_t) = (old_map.get(&k), mine_map.get(&k), other_map.get(&k));
        match (old_t, mine_t, other_t) {
            (Some(o), None, Some(th)) => {
                if table_eq(o, th) || prefer_ours_on_conflict {
                    continue;
                }
                return None;
            }
            (Some(o), Some(mi), None) => {
                if table_eq(o, mi) {
                    continue;
                }
                if prefer_ours_on_conflict {
                    out.push(mi.clone());
                    continue;
                }
                return None;
            }
            (_, None, None) => {}
            (None, Some(mi), None) => out.push(mi.clone()),
            (None, None, Some(th)) => out.push(th.clone()),
            (_, Some(mi), Some(th)) => {
                if table_eq(mi, th) {
                    out.push(th.clone());
                } else {
                    let base_t = old_t.cloned().unwrap_or_default();
                    let mut merged_t = th.clone();
                    merge_table(
                        &base_t,
                        mi,
                        &mut merged_t,
                        prefer_ours_on_conflict,
                        false,
                        tempo_bpm,
                    )?;
                    out.push(merged_t);
                }
            }
        }
    }
    Some(out)
}

fn table_num(t: &Table, key: &str) -> Option<f64> {
    t.get(key)
        .and_then(|i| i.as_float().or_else(|| i.as_integer().map(|v| v as f64)))
}

fn merge_table_list(
    key: &str,
    old: Option<&Item>,
    mine: Option<&Item>,
    other: Option<&Item>,
    prefer_ours_on_conflict: bool,
    tempo_bpm: f64,
) -> ListAttempt {
    if !is_nonempty_table_array(old)
        && !is_nonempty_table_array(mine)
        && !is_nonempty_table_array(other)
    {
        return ListAttempt::NotApplicable;
    }
    let (Some(old_list), Some(mine_list), Some(other_list)) = (
        as_table_list(old),
        as_table_list(mine),
        as_table_list(other),
    ) else {
        return ListAttempt::NotApplicable;
    };
    let prefer_inline = matches!(other, Some(Item::Value(TomlValue::Array(_))))
        || (other.is_none() && matches!(mine, Some(Item::Value(TomlValue::Array(_)))));

    // 1. Named effect chains (`fx`): merge by unique `"name"`.
    let all_named = (!mine_list.is_empty() || !other_list.is_empty())
        && old_list
            .iter()
            .chain(mine_list.iter())
            .chain(other_list.iter())
            .all(|t| t.get("name").and_then(Item::as_str).is_some());
    if all_named {
        return match merge_keyed_tables(
            &old_list,
            &mine_list,
            &other_list,
            |t| t.get("name").and_then(Item::as_str).map(str::to_owned),
            prefer_ours_on_conflict,
            tempo_bpm,
        ) {
            Some(merged) => ListAttempt::Merged(tables_to_item(merged, prefer_inline)),
            None => ListAttempt::Conflict,
        };
    }

    // 2. Field warp links (`links`): merge by `(from, to)`.
    if key == "links" {
        return match merge_keyed_tables(
            &old_list,
            &mine_list,
            &other_list,
            |t| {
                Some((
                    t.get("from")?.as_str()?.to_owned(),
                    t.get("to")?.as_str()?.to_owned(),
                ))
            },
            prefer_ours_on_conflict,
            tempo_bpm,
        ) {
            Some(merged) => ListAttempt::Merged(tables_to_item(merged, prefer_inline)),
            None => ListAttempt::Conflict,
        };
    }

    // 3. Global Tide curve (`tide`): merge by lossless `f64::to_bits` (`+0.0` canonicalized),
    // sort ascending, reject strict frame collisions, and preserve both points on sequential
    // merges via 1-frame nudge in `reconcile_merged_root`.
    if key == "tide" {
        let exact_beat_bits = |t: &Table| -> Option<u64> {
            let b = table_num(t, "beat")?;
            let f = b * (60.0 * 48_000.0 / tempo_bpm);
            if !b.is_finite() || b < 0.0 || f >= (1u64 << 53) as f64 {
                return None;
            }
            let canon = if b == 0.0 { 0.0 } else { b };
            Some(canon.to_bits())
        };
        let frame_of = |t: &Table| -> Option<u64> {
            let b = table_num(t, "beat")?;
            let f = b * (60.0 * 48_000.0 / tempo_bpm);
            (b.is_finite() && b >= 0.0 && f < (1u64 << 53) as f64).then(|| f.round() as u64)
        };
        return match merge_keyed_tables(
            &old_list,
            &mine_list,
            &other_list,
            exact_beat_bits,
            prefer_ours_on_conflict,
            tempo_bpm,
        ) {
            Some(mut merged) => {
                merged.sort_by(|a, b| {
                    let ba = table_num(a, "beat").unwrap_or(0.0);
                    let bb = table_num(b, "beat").unwrap_or(0.0);
                    ba.total_cmp(&bb)
                });
                if !prefer_ours_on_conflict {
                    for pair in merged.windows(2) {
                        let (Some(fa), Some(fb)) = (frame_of(&pair[0]), frame_of(&pair[1])) else {
                            return ListAttempt::Conflict;
                        };
                        if fb <= fa {
                            return ListAttempt::Conflict;
                        }
                    }
                }
                ListAttempt::Merged(tables_to_item(merged, prefer_inline))
            }
            None => ListAttempt::Conflict,
        };
    }

    // 4. General multiset + per-clip field-level 3-way merge (`clips`, etc.).
    let multiset_diff = |base: &[Table], side: &[Table]| -> (Vec<Table>, Vec<Table>) {
        let mut used = vec![false; side.len()];
        let mut removed = Vec::new();
        for b in base {
            if let Some(idx) = side
                .iter()
                .enumerate()
                .position(|(i, s)| !used[i] && table_eq(b, s))
            {
                used[idx] = true;
            } else {
                removed.push(b.clone());
            }
        }
        let added = side
            .iter()
            .enumerate()
            .filter(|(i, _)| !used[*i])
            .map(|(_, s)| s.clone())
            .collect();
        (removed, added)
    };

    let (removed_by_mine, added_by_mine) = multiset_diff(&old_list, &mine_list);
    let (removed_by_other, added_by_other) = multiset_diff(&old_list, &other_list);

    let clip_slot_same = |a: &Table, b: &Table| -> bool {
        match (
            a.get("kind").and_then(Item::as_str),
            b.get("kind").and_then(Item::as_str),
            table_num(a, "start_beats"),
            table_num(b, "start_beats"),
        ) {
            (Some(ka), Some(kb), Some(sa), Some(sb)) => ka == kb && (sa - sb).abs() < 1e-6,
            _ => false,
        }
    };
    let clip_content_loose = |a: &Table, b: &Table| -> bool {
        let Some(ka) = a.get("kind").and_then(Item::as_str) else {
            return false;
        };
        if b.get("kind").and_then(Item::as_str) != Some(ka) {
            return false;
        }
        match ka {
            "notes" => match (
                a.get("notes").and_then(Item::as_str),
                b.get("notes").and_then(Item::as_str),
            ) {
                (Some(na), Some(nb)) => !na.trim().is_empty() && na.trim() == nb.trim(),
                _ => false,
            },
            "audio" => match (
                a.get("sound").and_then(Item::as_str),
                b.get("sound").and_then(Item::as_str),
            ) {
                (Some(sa), Some(sb)) => {
                    !sa.is_empty()
                        && sa == sb
                        && (table_num(a, "offset_s").unwrap_or(0.0)
                            - table_num(b, "offset_s").unwrap_or(0.0))
                        .abs()
                            < 1e-6
                }
                _ => false,
            },
            _ => false,
        }
    };
    let clip_body_same = |a: &Table, b: &Table| -> bool {
        if !clip_content_loose(a, b) {
            return false;
        }
        let len_same = match (table_num(a, "length_beats"), table_num(b, "length_beats")) {
            (Some(la), Some(lb)) => (la - lb).abs() < 1e-6,
            _ => false,
        };
        if !len_same {
            return false;
        }
        match a.get("kind").and_then(Item::as_str) {
            Some("notes") => {
                let la = table_num(a, "loop_beats");
                let lb = table_num(b, "loop_beats");
                match (la, lb) {
                    (None, None) => true,
                    (Some(x), Some(y)) => (x - y).abs() < 1e-6,
                    _ => false,
                }
            }
            Some("audio") => {
                let bool_field =
                    |t: &Table, k: &str| t.get(k).and_then(Item::as_bool).unwrap_or(false);
                bool_field(a, "loop_on") == bool_field(b, "loop_on")
                    && bool_field(a, "reverse") == bool_field(b, "reverse")
                    && bool_field(a, "tempo_fit") == bool_field(b, "tempo_fit")
                    && (table_num(a, "transpose_semitones").unwrap_or(0.0)
                        - table_num(b, "transpose_semitones").unwrap_or(0.0))
                    .abs()
                        < 1e-6
            }
            _ => false,
        }
    };
    let clip_kind_same = |a: &Table, b: &Table| -> bool {
        matches!(
            (
                a.get("kind").and_then(Item::as_str),
                b.get("kind").and_then(Item::as_str)
            ),
            (Some(ka), Some(kb)) if ka == kb
        )
    };

    let pair_edits = |removed: &[Table], added: &[Table]| -> Vec<Option<usize>> {
        let mut r_pair = vec![None; removed.len()];
        let mut a_used = vec![false; added.len()];
        // Pass 0: exact same slot AND full body (including `length_beats`) for in-place gain/fade edits.
        // Pass 1: same full body at a new beat (moved/swapped clips (distinguishes 1-beat vs 2-beat clips)
        //         sharing the same sample BEFORE bare same-slot!).
        // Pass 2: same loose content (e.g. moved clip whose `length_beats` was also resized).
        // Pass 3: same slot with edited notes/sound.
        // Pass 4: single remaining unmatched clip of the same kind.
        for pass in 0..5 {
            for ri in 0..removed.len() {
                if r_pair[ri].is_some() {
                    continue;
                }
                let pred = |x: &Table, y: &Table| match pass {
                    0 => clip_slot_same(x, y) && clip_body_same(x, y),
                    1 => clip_body_same(x, y),
                    2 => clip_content_loose(x, y),
                    3 => clip_slot_same(x, y),
                    _ => clip_kind_same(x, y),
                };
                if pass == 4 {
                    let rem_left = r_pair.iter().filter(|p| p.is_none()).count();
                    let add_left = a_used.iter().filter(|u| !**u).count();
                    if rem_left != 1 || add_left != 1 {
                        break;
                    }
                }
                let r_matches = (0..removed.len())
                    .filter(|&rj| r_pair[rj].is_none() && pred(&removed[rj], &removed[ri]))
                    .count();
                if r_matches != 1 {
                    continue;
                }
                let a_cands: Vec<usize> = (0..added.len())
                    .filter(|&ai| !a_used[ai] && pred(&added[ai], &removed[ri]))
                    .collect();
                if a_cands.len() == 1 {
                    let ai = a_cands[0];
                    r_pair[ri] = Some(ai);
                    a_used[ai] = true;
                }
            }
        }
        r_pair
    };

    let mine_pairs = pair_edits(&removed_by_mine, &added_by_mine);
    let other_pairs = pair_edits(&removed_by_other, &added_by_other);
    let mut mine_add_used = vec![false; added_by_mine.len()];
    let mut other_add_used = vec![false; added_by_other.len()];
    let mut other_rem_matched = vec![false; removed_by_other.len()];
    let mut result = other_list;

    for (ri, r) in removed_by_mine.iter().enumerate() {
        let m_edit = mine_pairs[ri].map(|ai| {
            mine_add_used[ai] = true;
            &added_by_mine[ai]
        });
        let ro_idx = removed_by_other
            .iter()
            .enumerate()
            .position(|(j, ro)| !other_rem_matched[j] && table_eq(ro, r));

        if ro_idx.is_none() {
            // `other` left `r` untouched in `result`.
            if let Some(pos) = result.iter().position(|x| table_eq(x, r)) {
                match m_edit {
                    Some(mine_mod) => result[pos] = mine_mod.clone(),
                    None => {
                        result.remove(pos);
                    }
                }
            } else if let Some(mine_mod) = m_edit {
                result.push(mine_mod.clone());
            }
            continue;
        }

        let ro_i = ro_idx.unwrap();
        other_rem_matched[ro_i] = true;
        let o_edit = other_pairs[ro_i].map(|oi| {
            other_add_used[oi] = true;
            &added_by_other[oi]
        });

        match (m_edit, o_edit) {
            (Some(mine_mod), Some(other_mod)) => {
                let mut merged_clip = other_mod.clone();
                let Some(()) = merge_table(
                    r,
                    mine_mod,
                    &mut merged_clip,
                    prefer_ours_on_conflict,
                    false,
                    tempo_bpm,
                ) else {
                    return ListAttempt::Conflict;
                };
                if let Some(rpos) = result.iter().position(|x| table_eq(x, other_mod)) {
                    result[rpos] = merged_clip;
                } else {
                    result.push(merged_clip);
                }
            }
            (None, Some(other_mod)) => {
                // `mine` deleted `r`, `other` modified `r`.
                if !prefer_ours_on_conflict {
                    return ListAttempt::Conflict;
                }
                if let Some(rpos) = result.iter().position(|x| table_eq(x, other_mod)) {
                    result.remove(rpos);
                }
            }
            (Some(mine_mod), None) => {
                // `mine` modified `r`, `other` deleted `r`.
                if !prefer_ours_on_conflict {
                    return ListAttempt::Conflict;
                }
                result.push(mine_mod.clone());
            }
            (None, None) => {
                // Both deleted `r`; in strict mode guard against ambiguous un-paired edits.
                if !prefer_ours_on_conflict {
                    let any_unpaired_mine =
                        (0..added_by_mine.len()).any(|ai| !mine_pairs.contains(&Some(ai)));
                    let any_unpaired_other =
                        (0..added_by_other.len()).any(|oi| !other_pairs.contains(&Some(oi)));
                    if any_unpaired_mine && any_unpaired_other {
                        return ListAttempt::Conflict;
                    }
                }
            }
        }
    }

    for (ai, a) in added_by_mine.iter().enumerate() {
        if mine_add_used[ai] {
            continue;
        }
        if let Some(oi) = (0..added_by_other.len())
            .find(|&oi| !other_add_used[oi] && table_eq(&added_by_other[oi], a))
        {
            other_add_used[oi] = true;
            continue;
        }
        result.push(a.clone());
    }

    ListAttempt::Merged(tables_to_item(result, prefer_inline))
}

fn prune_channel_automation(
    chan_tbl: &mut dyn toml_edit::TableLike,
    has_instrument: bool,
    drum_pads: Option<&BTreeSet<String>>,
    fx_names: &BTreeSet<String>,
    send_names: &BTreeSet<String>,
) {
    let Some(auto_item) = chan_tbl.get_mut("automation") else {
        return;
    };
    let Some(auto_tbl) = auto_item.as_table_like_mut() else {
        return;
    };
    let stale: Vec<String> = auto_tbl
        .iter()
        .filter(|(addr, _)| {
            let parts: Vec<&str> = addr.split('.').collect();
            match parts.as_slice() {
                ["instrument", _] => !has_instrument,
                ["instrument", "pads", pad, _] => drum_pads.is_none_or(|pads| !pads.contains(*pad)),
                ["fx", name, _] => !fx_names.contains(*name),
                ["sends", name, "gain_db"] => !send_names.contains(*name),
                _ => false,
            }
        })
        .map(|(k, _)| k.to_owned())
        .collect();
    for k in stale {
        auto_tbl.remove(&k);
    }
}

fn channel_fx_names(chan_tbl: &dyn toml_edit::TableLike) -> BTreeSet<String> {
    chan_tbl
        .get("fx")
        .and_then(|fx| as_table_list(Some(fx)))
        .map(|list| {
            list.into_iter()
                .filter_map(|t| t.get("name").and_then(Item::as_str).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn reconcile_merged_root(
    merged: &mut DocumentMut,
    ours: &DocumentMut,
    prefer_ours_on_conflict: bool,
) -> Option<()> {
    let track_names: Vec<String> = merged
        .get("tracks")
        .and_then(Item::as_table_like)
        .map(|t| t.iter().map(|(k, _)| k.to_owned()).collect())
        .unwrap_or_default();
    let track_set: BTreeSet<&str> = track_names.iter().map(String::as_str).collect();

    if !track_names.is_empty() || merged.contains_key("order") {
        let cur_order = string_list(merged.get("order")).unwrap_or_default();
        let ours_order = string_list(ours.get("order")).unwrap_or_default();
        let mut seen = BTreeSet::new();
        let mut fixed_order = Vec::new();
        for name in &cur_order {
            if track_set.contains(name.as_str()) && seen.insert(name.clone()) {
                fixed_order.push(name.clone());
            }
        }
        let missing_in_ours: BTreeSet<String> = ours_order
            .iter()
            .filter(|n| track_set.contains(n.as_str()) && !seen.contains(*n))
            .cloned()
            .collect();
        if !missing_in_ours.is_empty() {
            insert_with_anchors(&mut fixed_order, &ours_order, &missing_in_ours);
            seen.extend(missing_in_ours);
        }
        for name in &track_names {
            if seen.insert(name.clone()) {
                fixed_order.push(name.clone());
            }
        }
        if fixed_order != cur_order || (!track_names.is_empty() && !merged.contains_key("order")) {
            let mut arr = toml_edit::Array::new();
            for s in fixed_order {
                arr.push(s);
            }
            merged["order"] = Item::Value(TomlValue::Array(arr));
        }
    }

    let return_names: Vec<String> = merged
        .get("returns")
        .and_then(Item::as_table_like)
        .map(|t| t.iter().map(|(k, _)| k.to_owned()).collect())
        .unwrap_or_default();
    let return_set: BTreeSet<&str> = return_names.iter().map(String::as_str).collect();

    if let Some(cur_ret_order) = string_list(merged.get("return_order"))
        && !cur_ret_order.is_empty()
    {
        if return_names.is_empty() {
            merged.remove("return_order");
        } else {
            let ours_ret = string_list(ours.get("return_order")).unwrap_or_default();
            let mut seen = BTreeSet::new();
            let mut fixed_ret = Vec::new();
            for name in &cur_ret_order {
                if return_set.contains(name.as_str()) && seen.insert(name.clone()) {
                    fixed_ret.push(name.clone());
                }
            }
            let missing_in_ours: BTreeSet<String> = ours_ret
                .iter()
                .filter(|n| return_set.contains(n.as_str()) && !seen.contains(*n))
                .cloned()
                .collect();
            if !missing_in_ours.is_empty() {
                insert_with_anchors(&mut fixed_ret, &ours_ret, &missing_in_ours);
                seen.extend(missing_in_ours);
            }
            for name in &return_names {
                if seen.insert(name.clone()) {
                    fixed_ret.push(name.clone());
                }
            }
            if fixed_ret != cur_ret_order {
                let mut arr = toml_edit::Array::new();
                for s in fixed_ret {
                    arr.push(s);
                }
                merged["return_order"] = Item::Value(TomlValue::Array(arr));
            }
        }
    }

    if prefer_ours_on_conflict {
        if let Some(links_item) = merged.get("links").cloned()
            && let Some(links) = as_table_list(Some(&links_item))
        {
            let prefer_inline = matches!(links_item, Item::Value(TomlValue::Array(_)));
            let valid_links: Vec<Table> = links
                .into_iter()
                .filter(|t| {
                    let from = t.get("from").and_then(Item::as_str).unwrap_or("");
                    let to = t.get("to").and_then(Item::as_str).unwrap_or("");
                    !from.is_empty()
                        && from != to
                        && track_set.contains(from)
                        && track_set.contains(to)
                })
                .collect();
            if valid_links.is_empty() {
                merged.remove("links");
            } else {
                merged["links"] = tables_to_item(valid_links, prefer_inline);
            }
        }

        let reconcile_channel_tbl = |tr_tbl: &mut Table, is_track: bool| {
            if is_track
                && let Some(sends_item) = tr_tbl.get_mut("sends")
                && let Some(sends_tbl) = sends_item.as_table_like_mut()
            {
                let stale: Vec<String> = sends_tbl
                    .iter()
                    .filter(|(k, _)| !return_set.contains(*k))
                    .map(|(k, _)| k.to_owned())
                    .collect();
                for k in stale {
                    sends_tbl.remove(&k);
                }
            }
            // Tracks, returns, AND master can all carry compressor/symbiosis sidechains!
            if let Some(fx_item) = tr_tbl.get("fx").cloned()
                && let Some(mut fx_list) = as_table_list(Some(&fx_item))
            {
                let prefer_inline = matches!(fx_item, Item::Value(TomlValue::Array(_)));
                let mut changed = false;
                for fx in &mut fx_list {
                    if let Some(sc) = fx.get("sidechain").and_then(Item::as_str)
                        && !track_set.contains(sc)
                    {
                        fx.remove("sidechain");
                        changed = true;
                    }
                }
                if changed && let Some(slot) = tr_tbl.get_mut("fx") {
                    *slot = tables_to_item(fx_list, prefer_inline);
                }
            }
            let has_inst = is_track
                && tr_tbl
                    .get("instrument")
                    .and_then(Item::as_table_like)
                    .is_some();
            let drum_pads = is_track
                .then(|| {
                    tr_tbl
                        .get("instrument")
                        .and_then(Item::as_table_like)
                        .filter(|inst| inst.get("kind").and_then(Item::as_str) == Some("drums"))
                        .map(|inst| {
                            inst.get("pads")
                                .and_then(Item::as_table_like)
                                .map(|p| p.iter().map(|(k, _)| k.to_owned()).collect())
                                .unwrap_or_default()
                        })
                })
                .flatten();
            let fx_names = channel_fx_names(tr_tbl);
            let send_names: BTreeSet<String> = if is_track {
                tr_tbl
                    .get("sends")
                    .and_then(Item::as_table_like)
                    .map(|s| s.iter().map(|(k, _)| k.to_owned()).collect())
                    .unwrap_or_default()
            } else {
                BTreeSet::new()
            };
            prune_channel_automation(tr_tbl, has_inst, drum_pads.as_ref(), &fx_names, &send_names);
        };
        let reconcile_channel_item = |item: &mut Item, is_track: bool| match item {
            Item::Table(tbl) => reconcile_channel_tbl(tbl, is_track),
            Item::Value(TomlValue::InlineTable(inline)) => {
                let mut promoted = inline.clone().into_table();
                reconcile_channel_tbl(&mut promoted, is_track);
                *inline = table_to_inline(&promoted);
            }
            _ => {}
        };
        let reconcile_group = |root: &mut DocumentMut, section: &str, is_track: bool| {
            let Some(sec_item) = root.get_mut(section) else {
                return;
            };
            match sec_item {
                Item::Table(tbl) => {
                    for (_, ch_item) in tbl.iter_mut() {
                        reconcile_channel_item(ch_item, is_track);
                    }
                }
                Item::Value(TomlValue::InlineTable(inline)) => {
                    let mut promoted = inline.clone().into_table();
                    for (_, ch_item) in promoted.iter_mut() {
                        reconcile_channel_item(ch_item, is_track);
                    }
                    *inline = table_to_inline(&promoted);
                }
                _ => {}
            }
        };

        reconcile_group(merged, "tracks", true);
        reconcile_group(merged, "returns", false);
        if let Some(master_item) = merged.get_mut("master") {
            reconcile_channel_item(master_item, false);
        }
    }

    if let Some(tide_item) = merged.get("tide").cloned()
        && let Some(tide_list) = as_table_list(Some(&tide_item))
    {
        let prefer_inline = matches!(tide_item, Item::Value(TomlValue::Array(_)));
        let tempo = doc_tempo(merged).unwrap_or(120.0).clamp(1.0, 999.0);
        let frames_per_beat = 60.0 * 48_000.0 / tempo;
        let frame_at = |beat: f64| (beat * frames_per_beat).round() as u64;
        if !prefer_ours_on_conflict {
            let mut prev_frame: Option<u64> = None;
            for pt in &tide_list {
                let b = table_num(pt, "beat").filter(|b| b.is_finite() && *b >= 0.0)?;
                if b * frames_per_beat >= (1u64 << 53) as f64 {
                    return None;
                }
                let f = frame_at(b);
                if prev_frame.is_some_and(|pf| f <= pf) {
                    return None;
                }
                prev_frame = Some(f);
            }
        } else {
            let mut adjusted: Vec<Table> = Vec::with_capacity(tide_list.len());
            for mut pt in tide_list {
                let Some(mut b) = table_num(&pt, "beat").filter(|b| b.is_finite() && *b >= 0.0)
                else {
                    continue;
                };
                if let Some(prev) = adjusted.last()
                    && let Some(pb) = table_num(prev, "beat")
                    && frame_at(b) <= frame_at(pb)
                {
                    let next_frame = frame_at(pb).saturating_add(1);
                    if (next_frame as f64) >= (1u64 << 53) as f64 {
                        continue;
                    }
                    b = (next_frame as f64) / frames_per_beat;
                    pt["beat"] = toml_edit::value(b);
                }
                adjusted.push(pt);
            }
            if adjusted.is_empty() {
                merged.remove("tide");
            } else {
                merged["tide"] = tables_to_item(adjusted, prefer_inline);
            }
        }
    }
    Some(())
}

fn merge_table(
    base: &Table,
    ours: &Table,
    theirs: &mut Table,
    prefer_ours_on_conflict: bool,
    is_root: bool,
    tempo_bpm: f64,
) -> Option<()> {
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
        // The plan is a single proposal. Do not splice two independently revised plans.
        let whole_plan = is_root && key == "plan";
        if same_item(old, other) || (whole_plan && prefer_ours_on_conflict) {
            match (mine, theirs.get_mut(&key)) {
                // Replace the value in place so the key keeps its formatting.
                (Some(item), Some(slot)) => *slot = fresh_item(item),
                (Some(item), None) => {
                    theirs.insert_formatted(ours.key(&key)?, fresh_item(item));
                }
                (None, _) => {
                    theirs.remove(&key);
                }
            }
            continue;
        }
        if whole_plan {
            return None;
        }
        // Merge root `order` / `return_order` element-by-element so adding/removing/inserting tracks
        // on both sides preserves relative placement and honours deletions cleanly.
        if is_root
            && matches!(key.as_str(), "order" | "return_order")
            && let Some(mine_item) = mine
        {
            match merge_string_list(old, mine_item, other, prefer_ours_on_conflict) {
                ListAttempt::Merged(merged_arr) => {
                    match theirs.get_mut(&key) {
                        Some(slot) => *slot = merged_arr,
                        None => {
                            theirs.insert_formatted(ours.key(&key)?, merged_arr);
                        }
                    }
                    continue;
                }
                ListAttempt::Conflict => return None,
                ListAttempt::NotApplicable => {}
            }
        }
        // Merge arrays of tables / inline-table lists (`clips`, `fx`, `links`, `tide`) element-by-element.
        match merge_table_list(&key, old, mine, other, prefer_ours_on_conflict, tempo_bpm) {
            ListAttempt::Merged(merged_list) => {
                let empty = match &merged_list {
                    Item::ArrayOfTables(aot) => aot.is_empty(),
                    Item::Value(TomlValue::Array(arr)) => arr.is_empty(),
                    _ => false,
                };
                if empty && mine.is_none() {
                    theirs.remove(&key);
                } else {
                    match theirs.get_mut(&key) {
                        Some(slot) => *slot = merged_list,
                        None => {
                            if let Some(k) = ours.key(&key) {
                                theirs.insert_formatted(k, merged_list);
                            } else {
                                theirs.insert(&key, merged_list);
                            }
                        }
                    }
                }
                continue;
            }
            ListAttempt::Conflict => return None,
            ListAttempt::NotApplicable => {}
        }
        // Keep inline tables inline when both sides edited keys inside the same inline table,
        // routing through the full `merge_table` so nested `clips` / `fx` arrays merge properly too!
        if let (
            Some(TomlValue::InlineTable(mine_inline)),
            Some(Item::Value(TomlValue::InlineTable(other_inline))),
        ) = (mine.and_then(Item::as_value), theirs.get_mut(&key))
        {
            let old_opt = match old {
                None => Some(Table::new()),
                Some(Item::Value(TomlValue::InlineTable(old_inline))) => {
                    Some(old_inline.clone().into_table())
                }
                _ => None,
            };
            if let Some(old_t) = old_opt {
                let mine_t = mine_inline.clone().into_table();
                let mut promoted = other_inline.clone().into_table();
                merge_table(
                    &old_t,
                    &mine_t,
                    &mut promoted,
                    prefer_ours_on_conflict,
                    false,
                    tempo_bpm,
                )?;
                *other_inline = table_to_inline(&promoted);
                continue;
            }
        }
        // Merge standard tables (and mixed inline/standard tables) key by key,
        // including when both sides added disjoint entries to a previously absent table.
        let (Some(old_t), Some(mine_t)) = (
            as_owned_table(old),
            mine.and_then(|m| as_owned_table(Some(m))),
        ) else {
            if prefer_ours_on_conflict {
                match (mine, theirs.get_mut(&key)) {
                    (Some(item), Some(slot)) => *slot = fresh_item(item),
                    (Some(item), None) => {
                        theirs.insert_formatted(ours.key(&key)?, fresh_item(item));
                    }
                    (None, _) => {
                        theirs.remove(&key);
                    }
                }
                continue;
            }
            return None;
        };
        let Some(other_slot) = theirs.get_mut(&key) else {
            if prefer_ours_on_conflict {
                if let Some(item) = mine {
                    theirs.insert_formatted(ours.key(&key)?, fresh_item(item));
                }
                continue;
            }
            return None;
        };
        if let Some(inline) = other_slot.as_inline_table() {
            let mut promoted = inline.clone().into_table();
            clear_table_positions(&mut promoted);
            merge_table(
                &old_t,
                &mine_t,
                &mut promoted,
                prefer_ours_on_conflict,
                false,
                tempo_bpm,
            )?;
            *other_slot = Item::Table(promoted);
        } else if let Some(other_t) = other_slot.as_table_mut() {
            merge_table(
                &old_t,
                &mine_t,
                other_t,
                prefer_ours_on_conflict,
                false,
                tempo_bpm,
            )?;
        } else if prefer_ours_on_conflict {
            if let Some(item) = mine {
                *other_slot = fresh_item(item);
            }
        } else {
            return None;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yoga_change_is_described_in_the_musicians_language() {
        let original = "";
        let proposed = r#"
tuning = "22_shruti"
raga = "desh"
ascent = 0.5
[tanpura]
enabled = true
string = "sa_pa"
jawari = 0.7
level_db = -16
"#;
        assert_eq!(
            ProjectDiff::between(original, proposed).summary_lines,
            [
                "Stemming: Reine klank",
                "Resonantie: Warm hart · 50%",
                "Grondtoon: aan · open kwint · glans 70% · niveau -16 dB",
            ],
        );
        assert_eq!(
            ProjectDiff::between(proposed, original).summary_lines,
            [
                "Stemming: Standaard",
                "Resonantie: Warm hart",
                "Grondtoon: uit"
            ],
        );
        assert!(
            ProjectDiff::between(proposed, proposed)
                .summary_lines
                .is_empty()
        );
    }
    #[test]
    fn kamerband_diff_names_the_room_and_changed_breathing() {
        let first = r#"
        [returns.kamerband]
        gain_db = -3.5
        [[tracks.koor.fx]]
        kind = "compressor"
        name = "kamerband_adem"
        sidechain = "fluit"
    "#;
        let added = ProjectDiff::between("", first).summary_lines;
        assert_eq!(added[0], "Kamerband-ruimte toegevoegd");
        assert!(
            added
                .iter()
                .any(|line| line == "koor · Ademt rond hoofdpartij fluit")
        );
        assert!(!added.iter().any(|line| line == "Changed returns"));
        let second = first.replace("-3.5", "-4.0").replace("fluit", "stem");
        assert_eq!(
            ProjectDiff::between(first, &second).summary_lines,
            [
                "Kamerband-ruimte aangepast",
                "koor · Ademt rond hoofdpartij stem"
            ]
        );
    }
}
